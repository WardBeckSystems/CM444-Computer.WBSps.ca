// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! Linux only: the check that the PipeWire sound server runs its data loop in real time.
//!
//! Why: when the user is not in the `pipewire` group, the distribution's `/etc/security/limits.d/25-pw-rlimits.conf` file
//! (`@pipewire rtprio 95`) does not apply. Then the `pw-data-loop` thread of the `pipewire` daemon runs SCHED_OTHER,
//! and on a loaded machine the user hears clicks (`pw-top` showed 5,430 errors on the bridge, Ward-Beck-Audio-Tap#28).
//! Nothing else in the product sees this, and the fix is one line for the user.
//!
//! Why a separate file: sampler.rs holds the bottleneck rules; this file reads another process (`pipewire`), not the
//! Tap, and it reads it once a minute, not each second. Windows and macOS have no such check (Ward-Beck-Audio-Tap#28:
//! "Linux only").
//!
//! Used by: sampler.rs (one `check` each tick, a new read each minute).

use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};

/// The time between two reads. Why: the scheduling of the daemon changes only when it starts again (the issue: "once
/// a minute").
const EVERY: Duration = Duration::from_secs(60);

/// The thread names of the PipeWire data loop. Why: PipeWire 0.3.4x and later name it `pw-data-loop`; older
/// versions name it `data-loop.0`.
const DATA_LOOPS: [&str; 2] = ["pw-data-loop", "data-loop.0"];

/// The bottleneck's key and text. Why: the user can fix it with the line itself (Elena's memo: "say the fix in plain
/// words").
pub(crate) const KEY: &str = "pipewire-rt";
pub(crate) const WHAT: &str = "PipeWire not real-time: add the user to the pipewire group and log in again";

/// Gives the scheduling policy of a line of a /proc `stat` file (the statistics of a thread): field 41 (0 = SCHED_OTHER,
/// 1 = FIFO (First In, First Out), 2 = round robin, 3 = BATCH, 5 = IDLE, 6 = DEADLINE).
///
/// Why: the policy is in the statistics file of each thread; a thread name can hold brackets, so the parse starts after the
/// last `)` (field 3 is the first field after it).
pub(crate) fn policy(statistics_line: &str) -> Option<u32> {
    statistics_line.rsplit_once(')')?.1.split_whitespace().nth(41 - 3)?.parse().ok()
}

/// Tells if a policy is real time. Why: FIFO, round robin and DEADLINE come before every SCHED_OTHER thread; the others wait
/// their turn with the load.
pub(crate) fn real_time(policy: u32) -> bool {
    matches!(policy, 1 | 2 | 6)
}

/// Gives the policies of the data-loop threads of each `pipewire` process of this user. The list is empty when no
/// PipeWire runs (or another user runs it).
///
/// Why: the user's own PipeWire is the one that the Tap and the bridge play through; `pipewire -c filter-chain.conf`
/// is a `pipewire` process too, and it runs a data loop of its own.
fn data_loop_policies() -> Vec<u32> {
    let Ok(me) = std::fs::metadata("/proc/self").map(|metadata| metadata.uid()) else { return Vec::new() };
    let Ok(process_folder) = std::fs::read_dir("/proc") else { return Vec::new() };
    let mut out = Vec::new();
    for entry in process_folder.flatten() {
        let process_path = entry.path();
        if entry.file_name().to_str().is_none_or(|file_name| !file_name.bytes().all(|byte| byte.is_ascii_digit())) {
            continue;
        }
        if std::fs::metadata(&process_path).map(|metadata| metadata.uid()).ok() != Some(me) {
            continue;
        }
        if std::fs::read_to_string(process_path.join("comm")).map(|command| command.trim() == "pipewire").ok() != Some(true) {
            continue;
        }
        let Ok(tasks) = std::fs::read_dir(process_path.join("task")) else { continue };
        for task in tasks.flatten() {
            let task_path = task.path();
            let name = std::fs::read_to_string(task_path.join("comm")).unwrap_or_default();
            if !DATA_LOOPS.contains(&name.trim()) {
                continue;
            }
            if let Some(thread_policy) = std::fs::read_to_string(task_path.join("stat")).ok().as_deref().and_then(policy) {
                out.push(thread_policy);
            }
        }
    }
    out
}

/// The answer of the last read, and its time.
///
/// Why: the sampler asks each second; the /proc scan runs once a minute.
#[derive(Default)]
pub(crate) struct Check {
    at: Option<Instant>,
    not_real_time: bool,
}

impl Check {
    /// Tells if a PipeWire data loop of this user runs without real time. A new read when the last one is a minute old.
    ///
    /// Why: the sampler adds the bottleneck while this is true. No PipeWire (or no data loop) gives false: there is no
    /// fix to say.
    pub(crate) fn check(&mut self, now: Instant) -> bool {
        if self.at.is_none_or(|last_read| now.duration_since(last_read) >= EVERY) {
            self.at = Some(now);
            self.not_real_time = data_loop_policies().into_iter().any(|thread_policy| !real_time(thread_policy));
        }
        self.not_real_time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A statistics line of a thread `pw-data-loop` with the given policy and real-time priority (fields 41 and 40).
    fn statistics_line(policy: u32, priority: u32) -> String {
        // Fields 3..=39 (37 fields), then 40 = rt_priority, 41 = policy, then the rest.
        let middle: Vec<String> = (3..=39).map(|field| if field == 3 { "S".to_string() } else { "0".to_string() }).collect();
        format!("2928 (pw-data-loop) {} {priority} {policy} 0 0 0", middle.join(" "))
    }

    #[test]
    fn the_policy_is_field_41() {
        assert_eq!(policy(&statistics_line(0, 0)), Some(0));
        assert_eq!(policy(&statistics_line(1, 88)), Some(1));
        assert_eq!(policy(&statistics_line(2, 20)), Some(2));
        assert_eq!(policy("42 (short) S 1"), None);
    }

    #[test]
    fn a_name_with_brackets_does_not_move_the_fields() {
        let line = statistics_line(1, 88).replace("(pw-data-loop)", "(a) (b))");
        assert_eq!(policy(&line), Some(1));
    }

    #[test]
    fn only_fifo_round_robin_and_deadline_are_real_time() {
        assert!(!real_time(0));
        assert!(real_time(1));
        assert!(real_time(2));
        assert!(!real_time(3));
        assert!(!real_time(5));
        assert!(real_time(6));
    }

    #[test]
    fn the_check_reads_once_a_minute() {
        let (mut check, start) = (Check::default(), Instant::now());
        let first = check.check(start);
        // Forced to the other answer: a read within the minute must keep it, so it did not read again.
        check.not_real_time = !first;
        assert_eq!(check.check(start + Duration::from_secs(59)), !first);
        assert_eq!(check.check(start + Duration::from_secs(60)), first);
    }

    #[test]
    fn this_machine_agrees_with_the_kernel() {
        // The same rule as the check, against what this machine's own PipeWire runs (empty when it runs none).
        let policies = data_loop_policies();
        assert_eq!(Check::default().check(Instant::now()), policies.iter().any(|thread_policy| !real_time(*thread_policy)));
    }
}
