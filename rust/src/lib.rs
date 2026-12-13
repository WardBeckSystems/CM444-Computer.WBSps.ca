// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! CM444 COMPUTER: the computer that the Tap runs on, and how the Tap's load is spread. The XTM shows it in
//! DATA → ANALYZERS, after NIELSEN.
//!
//! Why: the user asked for it (user, 2026-12-12: "a computer module that is really a computer and process
//! diagnosis. how is the dsp load spread … cpu usage … ram usage … bottle necks … could also be with the logging").
//!
//! Each second, the sampler reads the kernel's counters (Linux /proc). On other systems, the module says that it
//! cannot see. It gives:
//! - The machine: the busy share of each core, the memory used and the total, the swap, the load average.
//! - The Tap: its CPU (100 % = one core), its resident memory, its threads.
//! - The spread: the Tap's threads in groups by name, one group for each module that runs them (`venue-hockey`,
//!   `rx3-aoip`, `rack-M462` …). Numbered copies (`http-31`, `http-33`) are one group. Each group has a share of a core.
//! - The bottlenecks: one thread that holds most of a core (its work cannot spread), a pinned core, a machine short of
//!   memory, Tap memory that keeps growing. The log gets each bottleneck when it starts and when it clears (the
//!   Logging rack). Thus a bottleneck that came and went stays on record.
//!
//! The history is five minutes (the analyzers' rule), one point each second.
//!
//! This file holds the state, the API and the start. Other files:
//! - sampler.rs: the tick each second, the shares and the bottleneck rules.
//! - proc.rs: the reads of the /proc counters.
//! - plugin.rs: the plugin that connects the crate to the Tap host.

mod plugin;
mod proc;
mod sampler;
pub use plugin::plug;

use sampler::Sampler;
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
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
    /// The bottlenecks open now (logged when they start and when they clear).
    open: HashSet<String>,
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

/// Gives the group of a thread name: the number of a numbered copy is removed (`http-33` → `http`, `rack-M462.2` → `rack-M462`).
/// Only a number after a separator (`-`, `.`, `_`, `#`, `:`, space) is a copy number. A number right after a letter is part
/// of the name (`a566`, `rack-M464`, `pod-POD16`).
///
/// Why: the SPREAD shows the load of each module, not of each thread. A module can run many threads with the same name.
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
/// Why: plugin.rs calls it when the Tap plugs the module in. Without /proc, the state says that the module cannot see.
pub fn start() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        if !std::path::Path::new("/proc/self/task").exists() {
            state().lock().unwrap_or_else(|e| e.into_inner()).now =
                json!({"seen": false, "why": "this computer's counters are not readable here (Linux /proc only, for now)"});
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
    use crate::proc::ticks;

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

    #[test]
    fn a_stat_line_gives_its_ticks() {
        let l = "42 (rx3 (aoip)) S 1 1 1 0 -1 4194560 0 0 0 0 150 25 0 0 20 0 1 0";
        assert_eq!(ticks(l), Some(175));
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
    }
}
