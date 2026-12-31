// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! Linux only: the check that the Tap's own 1 millisecond audio threads run in real time (bottleneck `tap-rt`).
//!
//! Why: each audio thread asks real time as its first line (`wbs_common::real_time::promote`, Ward-Beck-Audio-Tap#34). When
//! the user has no `rtprio` limit and rtkit says no, they run SCHED_OTHER and lose passes under load (COMS 35,964
//! dropouts in 73 minutes). The fix is one line for the user, as for PipeWire (pipewire.rs).
//!
//! Why it reads /proc and not a flag of `promote`: in a split Tap (`WBS_PROCESSES=racks`) the threads are in other
//! processes; /proc sees them all, and it sees a thread that dropped back at the runaway limit too. The processes:
//! this one, and when its parent is the Tap's supervisor, the supervisor and each sibling process.
//!
//! Used by: sampler.rs (one `check` each tick, a new read each 10 seconds; `tap_process_ids` for every process it watches).

use crate::pipewire::{policy, real_time};
use std::time::{Duration, Instant};

/// The time between two reads. Why: a thread asks once at its start; a rack module starts when it gets a source.
const EVERY: Duration = Duration::from_secs(10);

/// The bottleneck's key. Why: the face and the log key on it.
pub(crate) const KEY: &str = "tap-rt";

/// The names of the 1 millisecond audio threads (whole name, or a prefix ending in `-` / a kind). Why: the same threads that
/// call `promote`: router, COMS mix and its endpoints, MICROCOM, faders, STAGE, venues, rack modules, AES67 (Audio Engineering Society standard 67) transmitters.
const EXACT: [&str; 6] = ["router", "coms", "faders", "stage", "microcom-mix", "aes67-tx"];
const PREFIX: [&str; 5] = ["rack-", "venue-", "coms-line", "coms-pnl", "coms-stn"];

/// The host's own threads of a split Tap (racks/*.rs), without their number. Why: their names start with `rack-`, but
/// they have no audio.
const NOT_AUDIO: [&str; 5] = ["rack-lifeline", "rack-stdout", "rack-birth", "rack-adopt", "rack-tunnel"];

/// Tells if a thread name is one of the 1 millisecond audio threads.
pub(crate) fn is_audio(name: &str) -> bool {
    // `coms-line2-link` waits for the network of `coms-line2`: no audio.
    !NOT_AUDIO.contains(&crate::group_of(name).as_str()) && !name.ends_with("-link") && (EXACT.contains(&name) || PREFIX.iter().any(|prefix| name.starts_with(prefix)))
}

/// The fix when the account is not in the group yet, and when it is but this login started before (Ward-Beck-Audio-Tap#59).
const FIX_JOIN: &str = "add the user to the pipewire group (or give @audio rtprio) and log in again";
const FIX_LOG_IN_AGAIN: &str = "you are in the pipewire group: log out and in once";

/// Tells if `group_file` (the text of /etc/group) lists `user` in the group `pipewire`, and gives its group id.
///
/// Why: the installer adds the user (`usermod -aG pipewire`), but a running login keeps its old groups and its old
/// `rtprio` limit (pam_limits sets it at login); only /etc/group shows the new membership.
fn pipewire_group_id(group_file: &str, user: &str) -> Option<u32> {
    group_file.lines().find_map(|line| {
        let mut fields = line.split(':');
        let (name, _, group_id, members) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
        (name == "pipewire" && members.split(',').any(|member| member.trim() == user)).then(|| group_id.parse().ok()).flatten()
    })
}

/// Gives the fix for the line: log out and in once when /etc/group has the user in `pipewire` but the process
/// (`status`: the text of /proc/self/status) lacks that group; else join the group.
fn fix(group_file: &str, user: &str, status: &str) -> &'static str {
    let Some(group_id) = pipewire_group_id(group_file, user) else { return FIX_JOIN };
    let has = status
        .lines()
        .filter(|line| line.starts_with("Groups:") || line.starts_with("Gid:"))
        .flat_map(|line| line.split_whitespace().skip(1))
        .any(|group| group.parse() == Ok(group_id));
    if has { FIX_JOIN } else { FIX_LOG_IN_AGAIN }
}

/// Gives the user name of this process: $USER, else /etc/passwd by the real user id.
fn user_name(status: &str) -> String {
    if let Ok(user) = std::env::var("USER") {
        return user;
    }
    let user_id = status.lines().find(|line| line.starts_with("Uid:")).and_then(|line| line.split_whitespace().nth(1)).unwrap_or("");
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    passwd.lines().find_map(|line| {
        let fields: Vec<&str> = line.split(':').collect();
        (fields.len() > 2 && fields[2] == user_id).then(|| fields[0].to_string())
    }).unwrap_or_default()
}

/// Gives the fix for this machine and this process.
fn fix_here() -> &'static str {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
    fix(&group, &user_name(&status), &status)
}

/// Gives the line of the bottleneck: how many of the audio threads run without real time, the first names, the fix.
pub(crate) fn what(not_real_time: &[String], total: usize) -> String {
    what_with(not_real_time, total, fix_here())
}

fn what_with(not_real_time: &[String], total: usize, fix: &str) -> String {
    let mut names: Vec<&str> = not_real_time.iter().map(String::as_str).collect();
    names.sort_unstable();
    names.dedup();
    let more = if names.len() > 3 { " …" } else { "" };
    format!(
        "Tap audio not real-time ({} of {total} threads: {}{more}): {fix}",
        not_real_time.len(),
        names[..names.len().min(3)].join(", ")
    )
}

/// Gives the parent's process id in a line of a /proc `stat` file (the statistics of a process).
fn parent(statistics_line: &str) -> Option<&str> {
    statistics_line.rsplit_once(')')?.1.split_whitespace().nth(1)
}

/// Tells if a process name is one of a split Tap: `ward-beck-is04`, or `wb-supervisor` when the long name does not fit
/// in 15 bytes (`comm_name` in the host's racks/plan.rs).
fn is_tap(command: &str) -> bool {
    command.starts_with("ward-beck") || command.starts_with("wb-")
}

/// Gives the process id of the supervisor of a split Tap, or `None` when the Tap is one process.
fn supervisor() -> Option<String> {
    // The measurement in sampler.rs watches a Tap that this test process is not part of.
    #[cfg(test)]
    if let Ok(process_id) = std::env::var("WBS_TEST_SUPERVISOR") {
        return Some(process_id);
    }
    let statistics_line = std::fs::read_to_string("/proc/self/stat").ok()?;
    let process_id = parent(&statistics_line)?;
    let command = std::fs::read_to_string(format!("/proc/{process_id}/comm")).ok()?;
    is_tap(command.trim()).then(|| process_id.to_string())
}

/// The processes of the Tap: the supervisor and each of its children, or this one process. Why: the sampler, the
/// real-time check and the idle check (idle.rs) look at every process of a split Tap.
pub(crate) fn tap_process_ids() -> Vec<String> {
    let Some(supervisor_id) = supervisor() else { return vec![std::process::id().to_string()] };
    let mut out = vec![supervisor_id.clone()];
    let Ok(process_folder) = std::fs::read_dir("/proc") else { return out };
    for entry in process_folder.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !file_name.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let statistics_line = std::fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
        if parent(&statistics_line) == Some(supervisor_id.as_str()) {
            out.push(file_name);
        }
    }
    out
}

/// Gives (name, policy) of each audio thread of the processes `process_ids`.
fn audio_threads(process_ids: &[String]) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for process_id in process_ids {
        let Ok(tasks) = std::fs::read_dir(format!("/proc/{process_id}/task")) else { continue };
        for task in tasks.flatten() {
            let name = std::fs::read_to_string(task.path().join("comm")).unwrap_or_default().trim().to_string();
            if !is_audio(&name) {
                continue;
            }
            if let Some(thread_policy) = std::fs::read_to_string(task.path().join("stat")).ok().as_deref().and_then(policy) {
                out.push((name, thread_policy));
            }
        }
    }
    out
}

/// The answer of the last read, and its time. Why: the sampler asks each second; the scan runs each 10 seconds.
#[derive(Default)]
pub(crate) struct Check {
    at: Option<Instant>,
    line: Option<String>,
}

impl Check {
    /// Gives the bottleneck line when an audio thread of the Tap runs without real time; None when all run real
    /// time or none runs yet.
    pub(crate) fn check(&mut self, now: Instant, process_ids: &[String]) -> Option<String> {
        if self.at.is_none_or(|last_read| now.duration_since(last_read) >= EVERY) {
            self.at = Some(now);
            let audio = audio_threads(process_ids);
            let not_real_time: Vec<String> =
                audio.iter().filter(|(_, thread_policy)| !real_time(*thread_policy)).map(|(name, _)| name.clone()).collect();
            self.line = (!not_real_time.is_empty()).then(|| what(&not_real_time, audio.len()));
        }
        self.line.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_audio_threads_by_name() {
        for name in ["router", "coms", "coms-stn3", "coms-pnl8", "coms-line1", "rack-f1", "venue-arena", "aes67-tx", "microcom-mix", "faders", "stage"] {
            assert!(is_audio(name), "{name}");
        }
        for name in ["coms-wire", "coms-hw", "router-x", "http-3", "computer", "stagex", "rack-lifeline", "rack-stdout", "rack-birth-3", "coms-line2-link"] {
            assert!(!is_audio(name), "{name}");
        }
    }

    #[test]
    fn the_supervisor_is_known_by_its_short_name() {
        assert!(is_tap("wb-supervisor") && is_tap("ward-beck-audio") && is_tap("ward-beck-is04"));
        assert!(!is_tap("systemd") && !is_tap("cargo"));
    }

    #[test]
    fn the_line_names_three_and_says_the_fix() {
        let line = what_with(&["router".into(), "coms".into(), "rack-a".into(), "rack-b".into()], 9, FIX_JOIN);
        assert!(line.starts_with("Tap audio not real-time (4 of 9 threads: coms, rack-a, rack-b …)"), "{line}");
        assert!(line.ends_with("add the user to the pipewire group (or give @audio rtprio) and log in again"));
    }

    #[test]
    fn in_the_group_but_not_this_login_says_log_out_and_in() {
        let group = "audio:x:29:\npipewire:x:118:bob,anthony\nanthony:x:1000:\n";
        let old = "Uid:\t1000\t1000\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\nGroups:\t4 27 1000 \n";
        let new = "Gid:\t1000\t1000\t1000\t1000\nGroups:\t4 27 118 1000 \n";
        assert_eq!(fix(group, "anthony", old), FIX_LOG_IN_AGAIN);
        assert_eq!(fix(group, "anthony", new), FIX_JOIN);
        assert_eq!(fix(group, "carol", old), FIX_JOIN);
        assert_eq!(fix("pipewire:x:118:\n", "anthony", old), FIX_JOIN);
        // `sg pipewire` makes it the primary group.
        assert_eq!(fix(group, "anthony", "Gid:\t118\t118\t118\t118\nGroups:\t4 1000\n"), FIX_JOIN);
        assert!(what_with(&["router".into()], 1, FIX_LOG_IN_AGAIN).ends_with("router): you are in the pipewire group: log out and in once"));
    }

    #[test]
    fn a_non_audio_process_has_no_line() {
        // This test binary has no audio thread: no bottleneck.
        assert_eq!(Check::default().check(Instant::now(), &tap_process_ids()), None);
    }
}
