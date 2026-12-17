// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! Linux only: the check that the Tap's own 1 ms audio threads run in real time (bottleneck `tap-rt`).
//!
//! Why: each audio thread asks real time as its first line (`wbs_common::rt::promote`, Ward-Beck-Audio-Tap#34). When
//! the user has no `rtprio` limit and rtkit says no, they run SCHED_OTHER and lose passes under load (COMS 35,964
//! dropouts in 73 min). The fix is one line for the user, as for PipeWire (pipewire.rs).
//!
//! Why it reads /proc and not a flag of `promote`: in a split Tap (`WBS_PROCESSES=racks`) the threads are in other
//! processes; /proc sees them all, and it sees a thread that dropped back at the runaway limit too. The processes:
//! this one, and when its parent is the Tap's supervisor, the supervisor and each sibling process.
//!
//! Used by: sampler.rs (one `check` each tick, a new read each 10 s; `tap_pids` for every process it watches).

use crate::pipewire::{policy, real_time};
use std::time::{Duration, Instant};

/// The time between two reads. Why: a thread asks once at its start; a rack module starts when it gets a source.
const EVERY: Duration = Duration::from_secs(10);

/// The bottleneck's key. Why: the face and the log key on it.
pub(crate) const KEY: &str = "tap-rt";

/// The names of the 1 ms audio threads (whole name, or a prefix ending in `-` / a kind). Why: the same threads that
/// call `promote`: router, COMS mix and its endpoints, MICROCOM, faders, STAGE, venues, rack modules, AES67 TX.
const EXACT: [&str; 6] = ["router", "coms", "faders", "stage", "microcom-mix", "aes67-tx"];
const PREFIX: [&str; 5] = ["rack-", "venue-", "coms-line", "coms-pnl", "coms-stn"];

/// The host's own threads of a split Tap (racks/*.rs), without their number. Why: their names start with `rack-`, but
/// they have no audio.
const NOT_AUDIO: [&str; 5] = ["rack-lifeline", "rack-stdout", "rack-birth", "rack-adopt", "rack-tunnel"];

/// Tells if a thread name is one of the 1 ms audio threads.
pub(crate) fn is_audio(name: &str) -> bool {
    // `coms-line2-link` waits for the network of `coms-line2`: no audio.
    !NOT_AUDIO.contains(&crate::group_of(name).as_str()) && !name.ends_with("-link") && (EXACT.contains(&name) || PREFIX.iter().any(|p| name.starts_with(p)))
}

/// Gives the line of the bottleneck: how many of the audio threads run without real time, the first names, the fix.
pub(crate) fn what(not_rt: &[String], total: usize) -> String {
    let mut names: Vec<&str> = not_rt.iter().map(String::as_str).collect();
    names.sort_unstable();
    names.dedup();
    let more = if names.len() > 3 { " …" } else { "" };
    format!(
        "Tap audio not real-time ({} of {total} threads: {}{more}): add the user to the pipewire group (or give @audio rtprio) and log in again",
        not_rt.len(),
        names[..names.len().min(3)].join(", ")
    )
}

/// Gives the parent's PID in a /proc stat line.
fn parent(stat: &str) -> Option<&str> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)
}

/// Tells if a process name is one of a split Tap: `ward-beck-is04`, or `wb-supervisor` when the long name does not fit
/// in 15 bytes (`comm_name` in the host's racks/plan.rs).
fn is_tap(comm: &str) -> bool {
    comm.starts_with("ward-beck") || comm.starts_with("wb-")
}

/// Gives the PID of the supervisor of a split Tap, or `None` when the Tap is one process.
fn supervisor() -> Option<String> {
    // The measurement in sampler.rs watches a Tap that this test process is not part of.
    #[cfg(test)]
    if let Ok(pid) = std::env::var("WBS_TEST_SUPERVISOR") {
        return Some(pid);
    }
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let pid = parent(&stat)?;
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    is_tap(comm.trim()).then(|| pid.to_string())
}

/// The processes of the Tap: the supervisor and each of its children, or this one process. Why: the sampler, the
/// real-time check and the idle check (idle.rs) look at every process of a split Tap.
pub(crate) fn tap_pids() -> Vec<String> {
    let Some(sup) = supervisor() else { return vec![std::process::id().to_string()] };
    let mut out = vec![sup.clone()];
    let Ok(dir) = std::fs::read_dir("/proc") else { return out };
    for e in dir.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if !n.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let stat = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
        if parent(&stat) == Some(sup.as_str()) {
            out.push(n);
        }
    }
    out
}

/// Gives (name, policy) of each audio thread of the processes `pids`.
fn audio_threads(pids: &[String]) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for pid in pids {
        let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else { continue };
        for t in tasks.flatten() {
            let name = std::fs::read_to_string(t.path().join("comm")).unwrap_or_default().trim().to_string();
            if !is_audio(&name) {
                continue;
            }
            if let Some(p) = std::fs::read_to_string(t.path().join("stat")).ok().as_deref().and_then(policy) {
                out.push((name, p));
            }
        }
    }
    out
}

/// The answer of the last read, and its time. Why: the sampler asks each second; the scan runs each 10 s.
#[derive(Default)]
pub(crate) struct Check {
    at: Option<Instant>,
    line: Option<String>,
}

impl Check {
    /// Gives the bottleneck line when an audio thread of the Tap runs without real time; None when all run real
    /// time or none runs yet.
    pub(crate) fn check(&mut self, now: Instant, pids: &[String]) -> Option<String> {
        if self.at.is_none_or(|a| now.duration_since(a) >= EVERY) {
            self.at = Some(now);
            let th = audio_threads(pids);
            let not_rt: Vec<String> = th.iter().filter(|(_, p)| !real_time(*p)).map(|(n, _)| n.clone()).collect();
            self.line = (!not_rt.is_empty()).then(|| what(&not_rt, th.len()));
        }
        self.line.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_audio_threads_by_name() {
        for n in ["router", "coms", "coms-stn3", "coms-pnl8", "coms-line1", "rack-f1", "venue-arena", "aes67-tx", "microcom-mix", "faders", "stage"] {
            assert!(is_audio(n), "{n}");
        }
        for n in ["coms-wire", "coms-hw", "router-x", "http-3", "computer", "stagex", "rack-lifeline", "rack-stdout", "rack-birth-3", "coms-line2-link"] {
            assert!(!is_audio(n), "{n}");
        }
    }

    #[test]
    fn the_supervisor_is_known_by_its_short_name() {
        assert!(is_tap("wb-supervisor") && is_tap("ward-beck-audio") && is_tap("ward-beck-is04"));
        assert!(!is_tap("systemd") && !is_tap("cargo"));
    }

    #[test]
    fn the_line_names_three_and_says_the_fix() {
        let l = what(&["router".into(), "coms".into(), "rack-a".into(), "rack-b".into()], 9);
        assert!(l.starts_with("Tap audio not real-time (4 of 9 threads: coms, rack-a, rack-b …)"), "{l}");
        assert!(l.ends_with("add the user to the pipewire group (or give @audio rtprio) and log in again"));
    }

    #[test]
    fn a_non_audio_process_has_no_line() {
        // This test binary has no audio thread: no bottleneck.
        assert_eq!(Check::default().check(Instant::now(), &tap_pids()), None);
    }
}
