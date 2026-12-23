// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! CM444 COMPUTER: the computer that the Tap runs on, and how the Tap's load is spread. The XTM (Ward-Beck XTM console) shows it in
//! DATA → ANALYZERS, after NIELSEN.
//!
//! Why: the user asked for it (user, 2026-12-12: "a computer module that is really a computer and process
//! diagnosis. how is the dsp load spread … cpu usage … ram usage … bottle necks … could also be with the logging").
//!
//! Each second, the sampler reads the system's counters: Linux /proc, the Windows API (Application Programming
//! Interface) or the macOS Mach API. On other
//! systems, the module says that it cannot see. It gives:
//! - The machine: the busy share of each core, the memory used and the total, the swap, the load average (not on
//!   Windows: Windows has no load average).
//! - The Tap: its CPU (Central Processing Unit) time (100 % = one core), its resident memory, its threads: the sums of all its processes.
//! - The spread: the Tap's threads in groups by name, one group for each module that runs them (`venue-hockey`,
//!   `rx3-aoip`, `rack-M462` …). Numbered copies (`http-31`, `http-33`) are one group. Each group has a share of a core.
//! - The bottlenecks: one thread that holds most of a core (its work cannot spread), a pinned core, a machine short of
//!   memory, a Tap process whose memory keeps growing, and on Linux a PipeWire whose data loop does not run in real time (with
//!   the fix: add the user to the `pipewire` group and log in again). The log gets each bottleneck when it held
//!   10 seconds, and its clearing when it was gone 10 seconds (the Logging rack). Thus a bottleneck that came and went stays on record, and a flap does not
//!   fill the log. The live list in the API does not wait.
//!
//! The history is five minutes (the analyzers' rule), one point each second.
//!
//! This file holds the state, the API and the start. Other files:
//! - sampler.rs: the tick each second, the shares and the bottleneck rules.
//! - hold.rs: the hold time of the bottleneck log (10 seconds in, 10 seconds out).
//! - linux.rs: the Linux back end (the /proc counters).
//! - pipewire.rs: Linux only, the check that PipeWire's data loop runs in real time (once a minute).
//! - tap_real_time.rs: Linux only, the check that the Tap's own 1 millisecond audio threads run in real time (`tap-rt`,
//!   each 10 seconds).
//! - idle.rs: Linux only, the fault "running, nothing routed" (`idle-load`, each 10 seconds): the Tap over 20 % of a core
//!   while the ROUTER has no route (Ward-Beck-Audio-Tap#38).
//! - windows.rs: the Windows back end.
//! - macos.rs: the macOS back end.
//! - none.rs: the back end for other systems (it cannot read).
//!
//! Each back end gives the same functions: `readable`, `cores`, `memory`, `process`, `threads`, `load`. The module `os` is
//! the back end of the system that the crate builds for.
//! - plugin.rs: the plugin that connects the crate to the Tap host.

mod hold;
#[cfg(target_os = "linux")]
mod pipewire;
#[cfg(target_os = "linux")]
mod tap_real_time;
#[cfg(target_os = "linux")]
mod idle;
mod plugin;
mod sampler;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as os;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;
#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod none;
#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
use none as os;
pub use plugin::plug;

use sampler::Sampler;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// The result of the last tick and the history.
///
/// Why: the sampler thread writes it, and GET /api/computer reads it, through one mutex.
#[derive(Default)]
struct State {
    now: Value,
    /// One point each second: machine CPU percent, Tap CPU percent, Tap memory in megabytes.
    history: VecDeque<[f32; 3]>,
}

/// The machine's memory, in kilobytes, as each back end gives it.
///
/// Why: the RAM (Random Access Memory) line and the "memory short" and "swap" bottlenecks need these values on each system.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Memory {
    /// All the physical memory.
    pub total_kilobytes: u64,
    /// The memory that a program can get without swap.
    pub available_kilobytes: u64,
    /// The swap in use. `None` when the system does not give it (Windows).
    pub swap_used_kilobytes: Option<u64>,
}

/// The counters of one process of the Tap, as each back end gives them.
///
/// Why: a split Tap has a process for each module, and the module must watch each of them (Ward-Beck-Audio-Tap#61).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TapProcess {
    pub name: String,
    /// The CPU time in 1/100 second. `None`: the sampler adds the shares of the threads (Windows, macOS).
    pub ticks: Option<u64>,
    pub threads: usize,
    /// The resident memory in kilobytes.
    pub resident_kilobytes: u64,
}

/// Gives the name of a thread that has no name: the program's name, cut to 15 bytes.
///
/// Why: on Linux, a thread without a name has the program's name (`ward-beck-audio`). Windows and macOS give an empty
/// name. The same name on each system gives the same SPREAD group.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn unnamed() -> String {
    let program = std::env::current_exe().ok().and_then(|path| Some(path.file_stem()?.to_string_lossy().into_owned())).unwrap_or_else(|| "main".into());
    let mut end = program.len().min(15);
    while !program.is_char_boundary(end) {
        end -= 1;
    }
    program[..end].to_string()
}

/// Gives the module's one state. Why: the sampler thread and the API share it.
fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

/// GET /api/computer: the last second and five minutes of history.
///
/// Why: the CM444 face polls this route each second while it shows.
pub fn status() -> Value {
    let state = state().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut reply = state.now.clone();
    if let Some(object) = reply.as_object_mut() {
        object.insert("history".into(), json!({"every_s": 1, "fields": ["machine_cpu", "tap_cpu", "tap_rss_mb"], "points": state.history}));
    }
    reply
}

/// Tells if the last tick could read the counters. Why: the device of the plugin is on only then.
pub(crate) fn seen() -> bool {
    state().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).now["seen"] == true
}

/// Gives the group of a thread name: the number of a numbered copy is removed (`http-33` → `http`, `rack-M462.2` → `rack-M462`).
/// Only a number after a separator (`-`, `.`, `_`, `#`, `:`, space) is a copy number. A number right after a letter is part
/// of the name (`a566`, `rack-M464`, `pod-POD16`).
///
/// Why: the SPREAD shows the load of each module, not of each thread. A module can run many threads with the same name.
///
/// ```
/// use wbs_computer::group_of;
/// // Share of a core of each thread, added up by module.
/// let threads = [("http-31", 2.0), ("http-33", 1.5), ("rack-M464", 4.0)];
/// let mut load = std::collections::BTreeMap::new();
/// for (name, cpu) in threads {
///     *load.entry(group_of(name)).or_insert(0.0) += cpu;
/// }
/// assert_eq!(load["http"], 3.5);
/// assert_eq!(load["rack-M464"], 4.0); // 464 is the model, not a copy number
/// ```
pub fn group_of(name: &str) -> String {
    let trimmed = name.trim();
    let cut = trimmed.trim_end_matches(|character: char| character.is_ascii_digit());
    let separators = ['-', '.', '_', ' ', ':', '#'];
    if cut.len() < trimmed.len() && cut.ends_with(separators) {
        let base = cut.trim_end_matches(separators);
        if !base.is_empty() {
            return base.to_string();
        }
    }
    trimmed.to_string()
}

/// Starts the sampler thread (only one time).
///
/// Why: plugin.rs calls it when the Tap plugs the module in. When the back end cannot read the counters, the state
/// says that the module cannot see, and why.
pub fn start() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        if !os::readable() {
            state().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).now =
                json!({"seen": false, "why": format!("this computer's counters are not readable here ({})", std::env::consts::OS)});
            return;
        }
        std::thread::Builder::new()
            .name("computer".into())
            .spawn(|| {
                let mut sampler = Sampler::new();
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    sampler.tick();
                }
            })
            .ok();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_copies_are_one_group() {
        assert_eq!(group_of("http-33"), "http");
        assert_eq!(group_of("rack-M462.2"), "rack-M462");
        assert_eq!(group_of("rx3-aoip"), "rx3-aoip");
        assert_eq!(group_of("venue-hockey"), "venue-hockey");
        assert_eq!(group_of("ward-beck-audio"), "ward-beck-audio");
        assert_eq!(group_of("1234"), "1234");
    }

    #[test]
    fn a_number_after_a_letter_is_part_of_the_name() {
        assert_eq!(group_of("a566"), "a566");
        assert_eq!(group_of("rack-M464"), "rack-M464");
        assert_eq!(group_of("rack-M462B.43"), "rack-M462B");
        assert_eq!(group_of("pod-POD16"), "pod-POD16");
        assert_eq!(group_of("pod-POD16.2"), "pod-POD16");
        assert_eq!(group_of("ltc-reader-2"), "ltc-reader");
        assert_eq!(group_of("ndi-rx-4"), "ndi-rx");
        assert_eq!(group_of("panel-12"), "panel");
        assert_eq!(group_of("-12"), "-12");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_statistics_line_gives_its_ticks() {
        let line = "42 (rx3 (aoip)) S 1 1 1 0 -1 4194560 0 0 0 0 150 25 0 0 20 0 1 0";
        assert_eq!(crate::linux::ticks(line), Some(175));
    }

    #[test]
    fn the_back_end_reads_this_computer() {
        assert!(os::readable());
        assert!(!os::cores().is_empty());
        let memory = os::memory();
        assert!(memory.total_kilobytes > 0 && memory.available_kilobytes <= memory.total_kilobytes);
        let me = std::process::id().to_string();
        assert!(os::process(&me).is_some_and(|tap_process| tap_process.resident_kilobytes > 0));
        // This thread has a name: the test harness names each test thread by its test.
        let threads = os::threads(&me);
        assert!(threads.values().any(|(name, _)| !name.is_empty()));
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            assert!(os::load().is_some());
        }
    }

    #[test]
    fn a_named_thread_shows_by_its_name() {
        let (stop_sender, stop_receiver) = std::sync::mpsc::channel::<()>();
        let (running_sender, running_receiver) = std::sync::mpsc::channel::<()>();
        let probe = std::thread::Builder::new()
            .name("cm444-probe".into())
            .spawn(move || {
                running_sender.send(()).ok();
                stop_receiver.recv().ok()
            })
            .unwrap();
        // The new thread sets its own name when it starts: wait until it runs.
        running_receiver.recv().ok();
        // More than one scan: the other tests of this process start and end threads at the same time, and a listing of
        // the threads taken then can leave one out.
        let found = (0..20).any(|_| os::threads(&std::process::id().to_string()).values().any(|(name, _)| name == "cm444-probe"));
        stop_sender.send(()).ok();
        probe.join().ok();
        assert!(found);
    }

    #[test]
    fn a_second_is_read() {
        let mut sampler = Sampler::new();
        std::thread::sleep(Duration::from_millis(250));
        sampler.tick();
        let reply = status();
        assert_eq!(reply["seen"], true);
        assert!(reply["machine"]["cores"].as_array().is_some_and(|cores| !cores.is_empty()));
        assert!(reply["tap"]["rss_mb"].as_u64().is_some());
        assert_eq!(reply["history"]["points"].as_array().map(Vec::len), Some(1));
        // A PipeWire without real time is a bottleneck (Ward-Beck-Audio-Tap#28). In this test, not its own: the one
        // state holds one tick. What this machine's PipeWire runs decides it: SCHED_OTHER → listed, FIFO (First In, First
        // Out) or round robin (or no PipeWire) → not.
        #[cfg(target_os = "linux")]
        {
            let expect = pipewire::Check::default().check(std::time::Instant::now());
            let listed = reply["bottlenecks"].as_array().is_some_and(|bottlenecks| bottlenecks.iter().any(|bottleneck| bottleneck["key"] == pipewire::KEY));
            assert_eq!(listed, expect);
        }
    }
}
