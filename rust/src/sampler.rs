// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The sampler: one tick each second. It calculates the shares of the machine and of the Tap, the spread by module and
//! the bottlenecks, and it writes them into the module's state.
//!
//! A split Tap has many processes (tap_rt.rs `tap_pids`), and the sampler watches each one (Ward-Beck-Audio-Tap#61).
//! Its own limit is 2 % of a core. Thus each second it reads one file for each process (CPU, memory, number of
//! threads), and the threads of a fifth of the processes only. A process that is busy enough to have a hot thread has
//! its threads read each second.
//!
//! Why a separate file: this file holds the calculation and the bottleneck rules. lib.rs holds the state, the API and
//! the start. proc.rs holds the reads of the counters. hold.rs holds the hold time of the bottleneck log. pipewire.rs
//! (Linux) holds the read of the sound server's real time.
//!
//! Used by: lib.rs (`start` runs the sampler thread, the tests make one tick).

use crate::{group_of, Proc};
use crate::hold::{Hold, Line};
use crate::os::{cores, load, mem, process, threads};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, Instant};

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

/// The seconds in which the threads of each process of a split Tap are read one time. Why: the threads are most of the
/// cost (fifteen hundred files), and the spread does not need them each second.
const THREADS_EVERY: usize = 5;
/// The time between two reads of the list of processes. Why: a new process can wait, and the read looks at every
/// process of the machine.
const PIDS_EVERY: Duration = Duration::from_secs(10);

/// Gives the PIDs of the Tap. Why: only Linux has a split Tap that the module can see.
fn tap_pids() -> Vec<String> {
    #[cfg(target_os = "linux")]
    return crate::tap_rt::tap_pids();
    #[cfg(not(target_os = "linux"))]
    vec![std::process::id().to_string()]
}

/// Rounds to one decimal. Why: the API and the log show values to 0.1 %.
fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// One process of the Tap: the counters of its last read, and what came of them.
struct Watched {
    last: Proc,
    /// Its share of a core (%) in the last second.
    cpu: f64,
    /// The last read of its threads, and its time: id → (name, ticks).
    threads: HashMap<u64, (String, u64)>,
    threads_at: Instant,
    /// The share of a core (%) of each thread at that read.
    shares: Vec<(String, f64)>,
    /// Its resident memory in kB, one point each second, max. HISTORY points.
    rss: VecDeque<u64>,
}

impl Watched {
    /// Starts to watch a process: the first reads, to compare with.
    fn new(pid: &str, now: &Proc) -> Self {
        let threads = threads(pid);
        let shares = threads.values().map(|(n, _)| (n.clone(), 0.0)).collect();
        Self { last: now.clone(), cpu: 0.0, threads, threads_at: Instant::now(), shares, rss: VecDeque::new() }
    }

    /// Reads the threads again and calculates the share of each one since the last read.
    fn read_threads(&mut self, pid: &str) {
        let dt = self.threads_at.elapsed().as_secs_f64().max(0.2);
        self.threads_at = Instant::now();
        let th = threads(pid);
        self.shares = th
            .iter()
            .map(|(id, (name, t))| {
                let was = self.threads.get(id).filter(|(n, _)| n == name).map_or(*t, |(_, o)| *o);
                (name.clone(), 100.0 * t.saturating_sub(was) as f64 / HZ / dt)
            })
            .collect();
        self.threads = th;
    }

    /// Tells if one of its threads was hot at the last read, or can be hot now. Why: these threads are read each second.
    fn busy(&self) -> bool {
        self.cpu >= THREAD_HOT || self.shares.iter().any(|(_, s)| *s >= THREAD_HOT)
    }

    /// Adds one second of memory.
    fn remember(&mut self, rss_kb: u64) {
        self.rss.push_back(rss_kb);
        if self.rss.len() > HISTORY {
            self.rss.pop_front();
        }
    }

    /// Gives the memory (kB) of five minutes ago and now when it keeps growing: more than 1/8 up, and it does not come
    /// down.
    fn growing(&self) -> Option<(u64, u64)> {
        let (first, last) = (*self.rss.front()?, *self.rss.back()?);
        let rising = self.rss.iter().zip(self.rss.iter().skip(30)).filter(|(a, b)| b > a).count();
        (self.rss.len() == HISTORY && first > 0 && last > first + first / 8 && rising + 30 >= HISTORY - 30).then_some((first, last))
    }
}

/// Gives the bottlenecks of the Tap's processes (key, text): a hot thread and growing memory. In a split Tap the key and
/// the text name the process.
///
/// Why: in a split Tap the fault is in one process of many, and the user must know which one.
fn process_bottlenecks(procs: &BTreeMap<String, Watched>) -> Vec<(String, String)> {
    let split = procs.len() > 1;
    let mut out = Vec::new();
    for p in procs.values() {
        let name = &p.last.name;
        // One line for each thread group: the hottest of its threads.
        let mut hot: BTreeMap<String, (&str, f64)> = BTreeMap::new();
        for (thread, share) in p.shares.iter().filter(|(_, s)| *s >= THREAD_HOT) {
            let h = hot.entry(group_of(thread)).or_insert((thread, *share));
            if *share > h.1 {
                *h = (thread, *share);
            }
        }
        for (thread, share) in hot.values() {
            let (key, of) = if split { (format!("thread:{name}/{thread}"), format!(" of {name}")) } else { (format!("thread:{thread}"), String::new()) };
            out.push((key, format!("{thread}{of} holds {share:.0} % of a core: one thread, its work cannot spread")));
        }
        if let Some((first, last)) = p.growing() {
            let (key, whose) = if split { (format!("grow:{name}"), format!("the memory of {name}")) } else { ("grow".into(), "the Tap's memory".into()) };
            out.push((key, format!("{whose} still growing: {} → {} MB in five minutes", first / 1024, last / 1024)));
        }
    }
    out
}

/// One second of the sampler: the counters of the last read, to calculate the change at the next tick.
///
/// Why: a share of CPU is the change of ticks between two reads. The sampler keeps the last read, and the memory of
/// each process for five minutes (to see memory that keeps growing).
pub(crate) struct Sampler {
    at: Instant,
    cores: Vec<(u64, u64)>,
    /// The number of ticks. Why: it gives the processes whose threads are read in this second.
    turn: usize,
    /// The PIDs of the Tap, read each PIDS_EVERY, and the time of that read.
    pids: Vec<String>,
    pids_at: Instant,
    /// The processes of the Tap, by PID.
    procs: BTreeMap<String, Watched>,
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
        let pids = tap_pids();
        let procs = pids.iter().filter_map(|p| Some((p.clone(), Watched::new(p, &process(p)?)))).collect();
        Self {
            at: Instant::now(),
            cores: cores(),
            turn: 0,
            pids,
            pids_at: Instant::now(),
            procs,
            hold: Hold::default(),
            #[cfg(target_os = "linux")]
            pipewire: Default::default(),
            #[cfg(target_os = "linux")]
            tap_rt: Default::default(),
            #[cfg(target_os = "linux")]
            idle: Default::default(),
        }
    }

    /// Reads each process of the Tap: its CPU and memory, and its threads when it is their turn.
    fn read_processes(&mut self, dt: f64) {
        if self.pids_at.elapsed() >= PIDS_EVERY {
            self.pids_at = Instant::now();
            self.pids = tap_pids();
        }
        self.turn += 1;
        let alone = self.pids.len() == 1;
        let mut old = std::mem::take(&mut self.procs);
        for (i, pid) in self.pids.iter().enumerate() {
            let Some(now) = process(pid) else { continue };
            // The same PID with another name, or with less CPU time, is a new process: a restart takes its PID again.
            let same = |w: &Watched| w.last.name == now.name && w.last.ticks <= now.ticks;
            let mut w = old.remove(pid).filter(same).unwrap_or_else(|| Watched::new(pid, &now));
            if let (Some(a), Some(b)) = (w.last.ticks, now.ticks) {
                w.cpu = 100.0 * (b - a) as f64 / HZ / dt;
            }
            w.remember(now.rss_kb);
            w.last = now;
            if alone || w.busy() || (self.turn + i).is_multiple_of(THREADS_EVERY) {
                w.read_threads(pid);
            }
            if w.last.ticks.is_none() {
                w.cpu = w.shares.iter().map(|s| s.1).sum();
                w.last.threads = w.shares.len();
            }
            self.procs.insert(pid.clone(), w);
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
        self.read_processes(dt);
        let mut groups: BTreeMap<String, (f64, usize, f64, String)> = BTreeMap::new(); // name → (cpu, threads, hottest, its name)
        for (name, pct) in self.procs.values().flat_map(|p| &p.shares) {
            let pct = *pct;
            let g = groups.entry(group_of(name)).or_insert((0.0, 0, 0.0, String::new()));
            g.0 += pct;
            g.1 += 1;
            if pct > g.2 {
                g.2 = pct;
                g.3 = name.clone();
            }
        }
        let thread_count: usize = self.procs.values().map(|p| p.last.threads).sum();
        let tap_cpu: f64 = self.procs.values().map(|p| p.cpu).sum();
        let rss_kb: u64 = self.procs.values().map(|p| p.last.rss_kb).sum();
        let mut spread: Vec<Value> = groups
            .iter()
            .map(|(n, g)| json!({"name": n, "cpu": round1(g.0), "threads": g.1, "hottest": round1(g.2), "hottest_name": g.3}))
            .collect();
        spread.sort_by(|a, b| b["cpu"].as_f64().partial_cmp(&a["cpu"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
        // The bottlenecks.
        let mut now = process_bottlenecks(&self.procs);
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
        if let Some(line) = self.tap_rt.check(self.at, &self.pids) {
            now.push((crate::tap_rt::KEY.into(), line));
        }
        // The Tap busy with nothing routed: modules, places or endpoints that work with no sound (Tap#38).
        #[cfg(target_os = "linux")]
        if let Some(line) = self.idle.check(self.at, &self.pids) {
            now.push((crate::idle::KEY.into(), line));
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

/// The tests of the watch of many processes.
#[cfg(test)]
mod tests {
    use super::*;

    /// Makes a process with these threads (name, share) and a memory that goes up by `up` (1.2 = 20 %) in five minutes.
    fn watched(name: &str, shares: &[(&str, f64)], up: f64) -> Watched {
        let p = Proc { name: name.into(), ticks: Some(0), threads: shares.len(), rss_kb: 0 };
        let mut w = Watched {
            last: p,
            cpu: 0.0,
            threads: HashMap::new(),
            threads_at: Instant::now(),
            shares: shares.iter().map(|(n, s)| (n.to_string(), *s)).collect(),
            rss: VecDeque::new(),
        };
        for s in 0..HISTORY {
            w.remember((102_400.0 * (1.0 + (up - 1.0) * s as f64 / (HISTORY - 1) as f64)) as u64);
        }
        w
    }

    /// Gives the bottlenecks of these processes.
    fn of(procs: Vec<Watched>) -> Vec<(String, String)> {
        process_bottlenecks(&procs.into_iter().enumerate().map(|(i, p)| (i.to_string(), p)).collect())
    }

    #[test]
    fn a_split_tap_names_the_process() {
        let b = of(vec![
            watched("wb-supervisor", &[("http-1", 3.0)], 1.0),
            watched("wb-router", &[("router", 91.0), ("http-1", 2.0)], 1.05),
            watched("wb-turret-3", &[("http-1", 88.0), ("http-2", 97.0)], 1.2),
        ]);
        let want = [
            ("thread:wb-router/router", "router of wb-router holds 91 % of a core: one thread, its work cannot spread"),
            ("thread:wb-turret-3/http-2", "http-2 of wb-turret-3 holds 97 % of a core: one thread, its work cannot spread"),
            ("grow:wb-turret-3", "the memory of wb-turret-3 still growing: 100 → 120 MB in five minutes"),
        ];
        assert_eq!(b, want.map(|(k, t)| (k.to_string(), t.to_string())));
    }

    #[test]
    fn one_process_is_the_tap() {
        let b = of(vec![watched("ward-beck-audio", &[("router", 90.0)], 1.2)]);
        assert_eq!(b.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["thread:router", "grow"]);
        assert_eq!(b[1].1, "the Tap's memory still growing: 100 → 120 MB in five minutes");
    }

    /// Watches a Tap that runs: WBS_TEST_SUPERVISOR is the PID of its supervisor, WBS_TEST_SECONDS the time (60). It
    /// prints the sums, the bottlenecks and the CPU of the sampler itself, and fails at 2 % of a core or more.
    ///
    /// Why: the limit of Ward-Beck-Audio-Tap#61 is on a real Tap with its fifteen hundred threads.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs a split Tap that runs"]
    fn the_sampler_stays_under_two_percent() {
        let seconds: u64 = std::env::var("WBS_TEST_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        assert!(std::env::var("WBS_TEST_SUPERVISOR").is_ok(), "set WBS_TEST_SUPERVISOR");
        let mut s = Sampler::new();
        // This thread's CPU time in ns: the first field of schedstat.
        let cpu = || std::fs::read_to_string("/proc/thread-self/schedstat").unwrap().split_whitespace().next().unwrap().parse::<u64>().unwrap();
        let (t0, c0) = (Instant::now(), cpu());
        for _ in 0..seconds {
            std::thread::sleep(Duration::from_secs(1));
            s.tick();
        }
        let own = 100.0 * (cpu() - c0) as f64 / t0.elapsed().as_nanos() as f64;
        let v = crate::status();
        let h = crate::state().lock().unwrap().history.clone();
        let mean = h.iter().map(|p| p[1]).sum::<f32>() / h.len() as f32;
        println!("tap {} in {} processes, mean CPU {mean:.1} %; bottlenecks {}", v["tap"], s.procs.len(), v["bottlenecks"]);
        println!("the sampler itself: {own:.2} % of a core");
        assert!(own < 2.0, "{own:.2} %");
    }
}
