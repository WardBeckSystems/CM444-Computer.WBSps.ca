// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The sampler: one tick each second. It calculates the shares of the machine and of the Tap, the spread by module and
//! the bottlenecks, and it writes them into the module's state.
//!
//! Why a separate file: this file holds the calculation and the bottleneck rules. lib.rs holds the state, the API and
//! the start. proc.rs holds the reads of the counters. hold.rs holds the hold time of the bottleneck log. pipewire.rs
//! (Linux) holds the read of the sound server's real time.
//!
//! Used by: lib.rs (`start` runs the sampler thread, the tests make one tick).

use crate::group_of;
use crate::hold::{Hold, Line};
use crate::os::{cores, load, mem, rss_kb, threads};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::Instant;

/// The thread ticks in one second (USER_HZ on Linux: 100; win.rs and mac.rs give their times in the same 1/100 s). Why: thread ticks become a share of a core.
const HZ: f64 = 100.0;
/// Five minutes, one point each second. Why: the analyzers hold max. five minutes ("five-minute history").
const HISTORY: usize = 300;
/// A thread at this share of a core (%) is a bottleneck. Why: the work of one thread cannot go to another core.
const THREAD_HOT: f64 = 85.0;
/// A core at this busy share (%) is pinned. Why: the "core pinned" bottleneck.
const CORE_HOT: f64 = 95.0;
/// Memory at this share used (%) is short. Why: the "memory short" bottleneck.
const MEM_HOT: f64 = 90.0;

/// Rounds to one decimal. Why: the API and the log show values to 0.1 %.
fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// One second of the sampler: the counters of the last read, to calculate the change at the next tick.
///
/// Why: a share of CPU is the change of ticks between two reads. The sampler keeps the last read, and the Tap's
/// memory for five minutes (to see memory that keeps growing).
pub(crate) struct Sampler {
    at: Instant,
    cores: Vec<(u64, u64)>,
    threads: HashMap<u64, (String, u64)>,
    /// The Tap's resident memory in kB, one point each second, max. HISTORY points.
    rss: VecDeque<u64>,
    /// The bottlenecks of the last 10 s, for the log (hold.rs).
    hold: Hold,
    /// The PipeWire real-time check, read once a minute (pipewire.rs, Linux only).
    #[cfg(target_os = "linux")]
    pipewire: crate::pipewire::Check,
    /// The Tap's own audio threads' real-time check, read each 10 s (tap_rt.rs, Linux only).
    #[cfg(target_os = "linux")]
    tap_rt: crate::tap_rt::Check,
    /// The "running, nothing routed" check, read each 10 s (idle.rs, Linux only).
    #[cfg(target_os = "linux")]
    idle: crate::idle::Check,
}

impl Sampler {
    /// Makes a sampler with a first read of the counters. Why: the first tick needs a read to compare with.
    pub(crate) fn new() -> Self {
        Self {
            at: Instant::now(),
            cores: cores(),
            threads: threads(),
            rss: VecDeque::new(),
            hold: Hold::default(),
            #[cfg(target_os = "linux")]
            pipewire: Default::default(),
            #[cfg(target_os = "linux")]
            tap_rt: Default::default(),
            #[cfg(target_os = "linux")]
            idle: Default::default(),
        }
    }

    /// Reads the counters, calculates the shares and the bottlenecks, logs each bottleneck that held 10 s or cleared
    /// for 10 s, and writes the result into the state.
    ///
    /// Why: GET /api/computer gives the result of the last tick, and the Logging rack keeps the bottlenecks.
    pub(crate) fn tick(&mut self) {
        let dt = self.at.elapsed().as_secs_f64().max(0.2);
        self.at = Instant::now();
        // The machine.
        let c = cores();
        let per_core: Vec<f64> = c
            .iter()
            .zip(self.cores.iter().chain(std::iter::repeat(&(0, 0))))
            .map(|(n, o)| {
                let (b, t) = (n.0.saturating_sub(o.0), n.1.saturating_sub(o.1));
                if t == 0 { 0.0 } else { round1(100.0 * b as f64 / t as f64) }
            })
            .collect();
        self.cores = c;
        let machine = if per_core.is_empty() { 0.0 } else { round1(per_core.iter().sum::<f64>() / per_core.len() as f64) };
        let m = mem();
        let (total, avail) = (m.total_kb, m.avail_kb);
        let swap_used = m.swap_used_kb.unwrap_or(0);
        let mem_pct = if total == 0 { 0.0 } else { round1(100.0 * (total - avail.min(total)) as f64 / total as f64) };
        // Windows has no load average: an empty list, and the face hides the LOAD line.
        let load: Vec<f64> = load().map(Vec::from).unwrap_or_default();
        // The Tap's threads, in groups.
        let th = threads();
        let mut groups: BTreeMap<String, (f64, usize, f64, String)> = BTreeMap::new(); // name → (cpu, threads, hottest, its name)
        for (id, (name, t)) in &th {
            let was = self.threads.get(id).filter(|(n, _)| n == name).map_or(*t, |(_, o)| *o);
            let pct = 100.0 * t.saturating_sub(was) as f64 / HZ / dt;
            let g = groups.entry(group_of(name)).or_insert((0.0, 0, 0.0, String::new()));
            g.0 += pct;
            g.1 += 1;
            if pct > g.2 {
                g.2 = pct;
                g.3 = name.clone();
            }
        }
        let thread_count = th.len();
        self.threads = th;
        let tap_cpu: f64 = groups.values().map(|g| g.0).sum();
        let mut spread: Vec<Value> = groups
            .iter()
            .map(|(n, g)| json!({"name": n, "cpu": round1(g.0), "threads": g.1, "hottest": round1(g.2), "hottest_name": g.3}))
            .collect();
        spread.sort_by(|a, b| b["cpu"].as_f64().partial_cmp(&a["cpu"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
        let rss_kb = rss_kb();
        self.rss.push_back(rss_kb);
        if self.rss.len() > HISTORY {
            self.rss.pop_front();
        }
        // The bottlenecks.
        let mut now: Vec<(String, String)> = Vec::new();
        for g in groups.iter().filter(|g| g.1 .2 >= THREAD_HOT) {
            now.push((format!("thread:{}", g.1 .3), format!("{} holds {:.0} % of a core: one thread, its work cannot spread", g.1 .3, g.1 .2)));
        }
        for (i, p) in per_core.iter().enumerate().filter(|(_, p)| **p >= CORE_HOT) {
            now.push((format!("core:{i}"), format!("core {i} pinned at {p:.0} %")));
        }
        if mem_pct >= MEM_HOT {
            now.push(("mem".into(), format!("memory {mem_pct:.0} % used: {} MB left", avail / 1024)));
        }
        if swap_used > 256 * 1024 {
            now.push(("swap".into(), format!("{} MB swapped out: audio waits on the disk", swap_used / 1024)));
        }
        // The sound server without real time: its data loop waits with the load, and the user hears clicks (Tap#28).
        #[cfg(target_os = "linux")]
        if self.pipewire.check(self.at) {
            now.push((crate::pipewire::KEY.into(), crate::pipewire::WHAT.into()));
        }
        // The Tap's own 1 ms threads without real time: they wait with the load and lose passes (Tap#34).
        #[cfg(target_os = "linux")]
        if let Some(line) = self.tap_rt.check(self.at) {
            now.push((crate::tap_rt::KEY.into(), line));
        }
        // The Tap busy with nothing routed: modules, places or endpoints that work with no sound (Tap#38).
        #[cfg(target_os = "linux")]
        if let Some(line) = self.idle.check(self.at) {
            now.push((crate::idle::KEY.into(), line));
        }
        // Memory that keeps growing: more than 1/8 up over the five minutes, and it does not come down.
        if self.rss.len() == HISTORY {
            let first = *self.rss.front().unwrap_or(&0);
            let rising = self.rss.iter().zip(self.rss.iter().skip(30)).filter(|(a, b)| b > a).count();
            if first > 0 && rss_kb > first + first / 8 && rising + 30 >= HISTORY - 30 {
                now.push(("grow".into(), format!("the Tap's memory still growing: {} → {} MB in five minutes", first / 1024, rss_kb / 1024)));
            }
        }
        // The log waits the hold time; the live list (s.now below) does not.
        for line in self.hold.step(self.at, &now) {
            match line {
                Line::Start(msg) => wbs_log::warn("computer", &format!("bottleneck: {msg}")),
                Line::Clear(k) => wbs_log::info("computer", &format!("bottleneck cleared: {k}")),
            }
        }
        let mut s = crate::state().lock().unwrap_or_else(|e| e.into_inner());
        s.history.push_back([machine as f32, round1(tap_cpu) as f32, (rss_kb / 1024) as f32]);
        if s.history.len() > HISTORY {
            s.history.pop_front();
        }
        s.now = json!({
            "seen": true,
            "machine": {
                "cpu": machine, "cores": per_core, "load": load,
                "mem_total_mb": total / 1024, "mem_used_mb": total.saturating_sub(avail) / 1024, "mem_pct": mem_pct,
                "swap_used_mb": m.swap_used_kb.map(|k| k / 1024),
            },
            "tap": {
                "cpu": round1(tap_cpu), "rss_mb": rss_kb / 1024, "threads": thread_count,
                "groups": groups.len(),
            },
            "spread": spread,
            "bottlenecks": now.iter().map(|(k, m)| json!({"key": k, "what": m})).collect::<Vec<_>>(),
        });
    }
}
