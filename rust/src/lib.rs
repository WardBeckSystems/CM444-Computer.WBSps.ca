// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! CM444 COMPUTER: the computer that the Tap runs on, and how the Tap's load is spread. The XTM shows it in
//! DATA → ANALYZERS, after NIELSEN.
//!
//! Why: the user asked for it (user, 2026-12-12: "a computer module that is really a computer and process
//! diagnosis. how is the dsp load spread … cpu usage … ram usage … bottle necks … could also be with the logging").
//!
//! Each second, the sampler reads the system's counters: Linux /proc, the Windows API or the macOS Mach API. On other
//! systems, the module says that it cannot see. It gives:
//! - The machine: the busy share of each core, the memory used and the total, the swap, the load average (not on
//!   Windows: Windows has no load average).
//! - The Tap: its CPU (100 % = one core), its resident memory, its threads: the sums of all its processes.
//! - The spread: the Tap's threads in groups by name, one group for each module that runs them (`venue-hockey`,
//!   `rx3-aoip`, `rack-M462` …). Numbered copies (`http-31`, `http-33`) are one group. Each group has a share of a core.
//! - The bottlenecks: one thread that holds most of a core (its work cannot spread), a pinned core, a machine short of
//!   memory, a Tap process whose memory keeps growing, and on Linux a PipeWire whose data loop does not run in real time (with
//!   the fix: add the user to the `pipewire` group and log in again). The log gets each bottleneck when it held
//!   10 s, and its clearing when it was gone 10 s (the Logging rack). Thus a bottleneck that came and went stays on record, and a flap does not
//!   fill the log. The live list in the API does not wait.
//!
//! The history is five minutes (the analyzers' rule), one point each second.
//!
//! This file holds the state, the API and the start. Other files:
//! - sampler.rs: the tick each second, the shares and the bottleneck rules.
//! - hold.rs: the hold time of the bottleneck log (10 s in, 10 s out).
//! - proc.rs: the Linux back end (the /proc counters).
//! - pipewire.rs: Linux only, the check that PipeWire's data loop runs in real time (once a minute).
//! - tap_rt.rs: Linux only, the check that the Tap's own 1 ms audio threads run in real time (`tap-rt`, each 10 s).
//! - idle.rs: Linux only, the fault "running, nothing routed" (`idle-load`, each 10 s): the Tap over 20 % of a core
//!   while the ROUTER has no route (Ward-Beck-Audio-Tap#38).
//! - win.rs: the Windows back end.
//! - mac.rs: the macOS back end.
//! - none.rs: the back end for other systems (it cannot read).
//!
//! Each back end gives the same functions: `readable`, `cores`, `mem`, `process`, `threads`, `load`. The module `os` is
//! the back end of the system that the crate builds for.
//! - plugin.rs: the plugin that connects the crate to the Tap host.

mod hold;
#[cfg(target_os = "linux")]
mod pipewire;
#[cfg(target_os = "linux")]
mod tap_rt;
#[cfg(target_os = "linux")]
mod idle;
mod plugin;
mod sampler;
#[cfg(target_os = "linux")]
mod proc;
#[cfg(target_os = "linux")]
use proc as os;
#[cfg(windows)]
mod win;
#[cfg(windows)]
use win as os;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac as os;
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
    /// One point each second: machine CPU %, Tap CPU %, Tap memory MB.
    history: VecDeque<[f32; 3]>,
}

/// The machine's memory, in kB, as each back end gives it.
///
/// Why: the RAM line and the "memory short" and "swap" bottlenecks need these values on each system.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Mem {
    /// All the physical memory.
    pub total_kb: u64,
    /// The memory that a program can get without swap.
    pub avail_kb: u64,
    /// The swap in use. `None` when the system does not give it (Windows).
    pub swap_used_kb: Option<u64>,
}

/// The counters of one process of the Tap, as each back end gives them.
///
/// Why: a split Tap has a process for each module, and the module must watch each of them (Ward-Beck-Audio-Tap#61).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Proc {
    pub name: String,
    /// The CPU time in 1/100 s. `None`: the sampler adds the shares of the threads (Windows, macOS).
    pub ticks: Option<u64>,
    pub threads: usize,
    pub rss_kb: u64,
}

/// Gives the name of a thread that has no name: the program's name, cut to 15 bytes.
///
/// Why: on Linux, a thread without a name has the program's name (`ward-beck-audio`). Windows and macOS give an empty
/// name. The same name on each system gives the same SPREAD group.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn unnamed() -> String {
    let n = std::env::current_exe().ok().and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).unwrap_or_else(|| "main".into());
    let mut end = n.len().min(15);
    while !n.is_char_boundary(end) {
        end -= 1;
    }
    n[..end].to_string()
}

/// Gives the module's one state. Why: the sampler thread and the API share it.
fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// GET /api/computer: the last second and five minutes of history.
///
/// Why: the CM444 face polls this route each second while it shows.
pub fn status() -> Value {
    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    let mut v = s.now.clone();
    if let Some(o) = v.as_object_mut() {
        o.insert("history".into(), json!({"every_s": 1, "fields": ["machine_cpu", "tap_cpu", "tap_rss_mb"], "points": s.history}));
    }
    v
}

/// Tells if the last tick could read the counters. Why: the device of the plugin is on only then.
pub(crate) fn seen() -> bool {
    state().lock().unwrap_or_else(|e| e.into_inner()).now["seen"] == true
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
    let t = name.trim();
    let cut = t.trim_end_matches(|c: char| c.is_ascii_digit());
    let sep = ['-', '.', '_', ' ', ':', '#'];
    if cut.len() < t.len() && cut.ends_with(sep) {
        let base = cut.trim_end_matches(sep);
        if !base.is_empty() {
            return base.to_string();
        }
    }
    t.to_string()
}

/// Starts the sampler thread (only one time).
///
/// Why: plugin.rs calls it when the Tap plugs the module in. When the back end cannot read the counters, the state
/// says that the module cannot see, and why.
pub fn start() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        if !os::readable() {
            state().lock().unwrap_or_else(|e| e.into_inner()).now =
                json!({"seen": false, "why": format!("this computer's counters are not readable here ({})", std::env::consts::OS)});
            return;
        }
        std::thread::Builder::new()
            .name("computer".into())
            .spawn(|| {
                let mut s = Sampler::new();
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    s.tick();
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
    fn a_stat_line_gives_its_ticks() {
        let l = "42 (rx3 (aoip)) S 1 1 1 0 -1 4194560 0 0 0 0 150 25 0 0 20 0 1 0";
        assert_eq!(crate::proc::ticks(l), Some(175));
    }

    #[test]
    fn the_back_end_reads_this_computer() {
        assert!(os::readable());
        assert!(!os::cores().is_empty());
        let m = os::mem();
        assert!(m.total_kb > 0 && m.avail_kb <= m.total_kb);
        let me = std::process::id().to_string();
        assert!(os::process(&me).is_some_and(|p| p.rss_kb > 0));
        // This thread has a name: the test harness names each test thread by its test.
        let th = os::threads(&me);
        assert!(th.values().any(|(n, _)| !n.is_empty()));
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            assert!(os::load().is_some());
        }
    }

    #[test]
    fn a_named_thread_shows_by_its_name() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let (up_tx, up_rx) = std::sync::mpsc::channel::<()>();
        let h = std::thread::Builder::new()
            .name("cm444-probe".into())
            .spawn(move || {
                up_tx.send(()).ok();
                rx.recv().ok()
            })
            .unwrap();
        // The new thread sets its own name when it starts: wait until it runs.
        up_rx.recv().ok();
        let found = os::threads(&std::process::id().to_string()).values().any(|(n, _)| n == "cm444-probe");
        tx.send(()).ok();
        h.join().ok();
        assert!(found);
    }

    #[test]
    fn a_second_is_read() {
        let mut s = Sampler::new();
        std::thread::sleep(Duration::from_millis(250));
        s.tick();
        let v = status();
        assert_eq!(v["seen"], true);
        assert!(v["machine"]["cores"].as_array().is_some_and(|c| !c.is_empty()));
        assert!(v["tap"]["rss_mb"].as_u64().is_some());
        assert_eq!(v["history"]["points"].as_array().map(Vec::len), Some(1));
        // A PipeWire without real time is a bottleneck (Ward-Beck-Audio-Tap#28). In this test, not its own: the one
        // state holds one tick. What this machine's PipeWire runs decides it: SCHED_OTHER → listed, FIFO / RR (or no
        // PipeWire) → not.
        #[cfg(target_os = "linux")]
        {
            let expect = pipewire::Check::default().check(std::time::Instant::now());
            let listed = v["bottlenecks"].as_array().is_some_and(|b| b.iter().any(|x| x["key"] == pipewire::KEY));
            assert_eq!(listed, expect);
        }
    }
}
