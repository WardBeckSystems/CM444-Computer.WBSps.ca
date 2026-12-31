// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The sampler: one tick each second. It calculates the shares of the machine and of the Tap, the spread by module and
//! the bottlenecks, and it writes them into the module's state.
//!
//! A split Tap has many processes (tap_real_time.rs `tap_process_ids`), and the sampler watches each one (Ward-Beck-Audio-Tap#61).
//! Its own limit is 2 % of a core. Thus each second it reads one file for each process (CPU (Central Processing Unit), memory, number of
//! threads), and the threads of a fifth of the processes only. A process that is busy enough to have a hot thread has
//! its threads read each second.
//!
//! Why a separate file: this file holds the calculation and the bottleneck rules. lib.rs holds the state, the API
//! (Application Programming Interface) and the start. linux.rs (and the other back ends) holds the reads of the counters. hold.rs holds the hold time of the bottleneck log. pipewire.rs
//! (Linux) holds the read of the sound server's real time.
//!
//! Used by: lib.rs (`start` runs the sampler thread, the tests make one tick).

use crate::{group_of, TapProcess};
use crate::hold::{Hold, Line};
use crate::os::{cores, load, memory, process, threads};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, Instant};

/// The thread ticks in one second (the kernel's `USER_HZ` on Linux: 100; windows.rs and macos.rs give their times in the
/// same 1/100 second). Why: thread ticks become a share of a core.
const TICKS_PER_SECOND: f64 = 100.0;
/// Five minutes, one point each second. Why: the analyzers hold at most five minutes ("five-minute history").
const HISTORY: usize = 300;
/// A thread at this share of a core (%) is a bottleneck. Why: the work of one thread cannot go to another core.
const THREAD_HOT: f64 = 85.0;
/// A core at this busy share (%) is pinned. Why: the "core pinned" bottleneck.
const CORE_HOT: f64 = 95.0;
/// Memory at this share used (%) is short. Why: the "memory short" bottleneck.
const MEMORY_HOT: f64 = 90.0;

/// The seconds in which the threads of each process of a split Tap are read one time. Why: the threads are most of the
/// cost (fifteen hundred files), and the spread does not need them each second.
const THREADS_EVERY: usize = 5;
/// The time between two reads of the list of processes. Why: a new process can wait, and the read looks at every
/// process of the machine.
const PROCESS_IDS_EVERY: Duration = Duration::from_secs(10);

/// Gives the process ids of the Tap. Why: only Linux has a split Tap that the module can see.
fn tap_process_ids() -> Vec<String> {
    #[cfg(target_os = "linux")]
    return crate::tap_real_time::tap_process_ids();
    #[cfg(not(target_os = "linux"))]
    vec![std::process::id().to_string()]
}

/// Rounds to one decimal. Why: the API and the log show values to 0.1 %.
fn round_to_tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// One process of the Tap: the counters of its last read, and what came of them.
struct Watched {
    last: TapProcess,
    /// Its share of a core (%) in the last second.
    cpu: f64,
    /// The last read of its threads, and its time: id → (name, ticks).
    threads: HashMap<u64, (String, u64)>,
    threads_at: Instant,
    /// The share of a core (%) of each thread at that read.
    shares: Vec<(String, f64)>,
    /// Its resident memory in kilobytes, one point each second, at most HISTORY points.
    resident_history: VecDeque<u64>,
}

impl Watched {
    /// Starts to watch a process: the first reads, to compare with.
    fn new(process_id: &str, now: &TapProcess) -> Self {
        let threads = threads(process_id);
        let shares = threads.values().map(|(name, _)| (name.clone(), 0.0)).collect();
        Self { last: now.clone(), cpu: 0.0, threads, threads_at: Instant::now(), shares, resident_history: VecDeque::new() }
    }

    /// Reads the threads again and calculates the share of each one since the last read.
    fn read_threads(&mut self, process_id: &str) {
        let elapsed_seconds = self.threads_at.elapsed().as_secs_f64().max(0.2);
        self.threads_at = Instant::now();
        let read = threads(process_id);
        self.shares = read
            .iter()
            .map(|(id, (name, ticks))| {
                let was = self.threads.get(id).filter(|(last_name, _)| last_name == name).map_or(*ticks, |(_, last_ticks)| *last_ticks);
                (name.clone(), 100.0 * ticks.saturating_sub(was) as f64 / TICKS_PER_SECOND / elapsed_seconds)
            })
            .collect();
        self.threads = read;
    }

    /// Tells if one of its threads was hot at the last read, or can be hot now. Why: these threads are read each second.
    fn busy(&self) -> bool {
        self.cpu >= THREAD_HOT || self.shares.iter().any(|(_, share)| *share >= THREAD_HOT)
    }

    /// Adds one second of memory.
    fn remember(&mut self, resident_kilobytes: u64) {
        self.resident_history.push_back(resident_kilobytes);
        if self.resident_history.len() > HISTORY {
            self.resident_history.pop_front();
        }
    }

    /// Gives the memory (kilobytes) of five minutes ago and now when it keeps growing: more than 1/8 up, and it does not come
    /// down.
    fn growing(&self) -> Option<(u64, u64)> {
        let (first, last) = (*self.resident_history.front()?, *self.resident_history.back()?);
        let rising = self.resident_history.iter().zip(self.resident_history.iter().skip(30)).filter(|(earlier, later)| later > earlier).count();
        (self.resident_history.len() == HISTORY && first > 0 && last > first + first / 8 && rising + 30 >= HISTORY - 30).then_some((first, last))
    }
}

/// Gives the bottlenecks of the Tap's processes (key, text): a hot thread and growing memory. In a split Tap the key and
/// the text name the process.
///
/// Why: in a split Tap the fault is in one process of many, and the user must know which one.
fn process_bottlenecks(processes: &BTreeMap<String, Watched>) -> Vec<(String, String)> {
    let split = processes.len() > 1;
    let mut out = Vec::new();
    for watched in processes.values() {
        let name = &watched.last.name;
        // One line for each thread group: the hottest of its threads.
        let mut hot: BTreeMap<String, (&str, f64)> = BTreeMap::new();
        for (thread, share) in watched.shares.iter().filter(|(_, thread_share)| *thread_share >= THREAD_HOT) {
            let hottest = hot.entry(group_of(thread)).or_insert((thread, *share));
            if *share > hottest.1 {
                *hottest = (thread, *share);
            }
        }
        for (thread, share) in hot.values() {
            let (key, of) = if split { (format!("thread:{name}/{thread}"), format!(" of {name}")) } else { (format!("thread:{thread}"), String::new()) };
            out.push((key, format!("{thread}{of} holds {share:.0} % of a core: one thread, its work cannot spread")));
        }
        if let Some((first, last)) = watched.growing() {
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
    /// The process ids of the Tap, read each PROCESS_IDS_EVERY, and the time of that read.
    process_ids: Vec<String>,
    process_ids_at: Instant,
    /// The processes of the Tap, by process id.
    processes: BTreeMap<String, Watched>,
    /// The bottlenecks of the last 10 seconds, for the log (hold.rs).
    hold: Hold,
    /// The PipeWire real-time check, read once a minute (pipewire.rs, Linux only).
    #[cfg(target_os = "linux")]
    pipewire: crate::pipewire::Check,
    /// The Tap's own audio threads' real-time check, read each 10 seconds (tap_real_time.rs, Linux only).
    #[cfg(target_os = "linux")]
    tap_real_time: crate::tap_real_time::Check,
    /// The "running, nothing routed" check, read each 10 seconds (idle.rs, Linux only).
    #[cfg(target_os = "linux")]
    idle: crate::idle::Check,
}

impl Sampler {
    /// Makes a sampler with a first read of the counters. Why: the first tick needs a read to compare with.
    pub(crate) fn new() -> Self {
        let process_ids = tap_process_ids();
        let processes =
            process_ids.iter().filter_map(|process_id| Some((process_id.clone(), Watched::new(process_id, &process(process_id)?)))).collect();
        Self {
            at: Instant::now(),
            cores: cores(),
            turn: 0,
            process_ids,
            process_ids_at: Instant::now(),
            processes,
            hold: Hold::default(),
            #[cfg(target_os = "linux")]
            pipewire: Default::default(),
            #[cfg(target_os = "linux")]
            tap_real_time: Default::default(),
            #[cfg(target_os = "linux")]
            idle: Default::default(),
        }
    }

    /// Reads each process of the Tap: its CPU and memory, and its threads when it is their turn.
    fn read_processes(&mut self, elapsed_seconds: f64) {
        if self.process_ids_at.elapsed() >= PROCESS_IDS_EVERY {
            self.process_ids_at = Instant::now();
            self.process_ids = tap_process_ids();
        }
        self.turn += 1;
        let alone = self.process_ids.len() == 1;
        let mut old = std::mem::take(&mut self.processes);
        for (process_index, process_id) in self.process_ids.iter().enumerate() {
            let Some(now) = process(process_id) else { continue };
            // The same process id with another name, or with less CPU time, is a new process: a restart takes its id again.
            let same = |watched: &Watched| watched.last.name == now.name && watched.last.ticks <= now.ticks;
            let mut watched = old.remove(process_id).filter(same).unwrap_or_else(|| Watched::new(process_id, &now));
            if let (Some(last_ticks), Some(ticks)) = (watched.last.ticks, now.ticks) {
                watched.cpu = 100.0 * (ticks - last_ticks) as f64 / TICKS_PER_SECOND / elapsed_seconds;
            }
            watched.remember(now.resident_kilobytes);
            watched.last = now;
            if alone || watched.busy() || (self.turn + process_index).is_multiple_of(THREADS_EVERY) {
                watched.read_threads(process_id);
            }
            if watched.last.ticks.is_none() {
                watched.cpu = watched.shares.iter().map(|share| share.1).sum();
                watched.last.threads = watched.shares.len();
            }
            self.processes.insert(process_id.clone(), watched);
        }
    }

    /// Reads the counters, calculates the shares and the bottlenecks, logs each bottleneck that held 10 seconds or cleared
    /// for 10 seconds, and writes the result into the state.
    ///
    /// Why: GET /api/computer gives the result of the last tick, and the Logging rack keeps the bottlenecks.
    pub(crate) fn tick(&mut self) {
        let elapsed_seconds = self.at.elapsed().as_secs_f64().max(0.2);
        self.at = Instant::now();
        // The machine.
        let core_ticks = cores();
        let per_core: Vec<f64> = core_ticks
            .iter()
            .zip(self.cores.iter().chain(std::iter::repeat(&(0, 0))))
            .map(|(new, old)| {
                let (busy, total) = (new.0.saturating_sub(old.0), new.1.saturating_sub(old.1));
                if total == 0 { 0.0 } else { round_to_tenth(100.0 * busy as f64 / total as f64) }
            })
            .collect();
        self.cores = core_ticks;
        let machine = if per_core.is_empty() { 0.0 } else { round_to_tenth(per_core.iter().sum::<f64>() / per_core.len() as f64) };
        let memory = memory();
        let (total, available) = (memory.total_kilobytes, memory.available_kilobytes);
        let swap_used = memory.swap_used_kilobytes.unwrap_or(0);
        let memory_percent = if total == 0 { 0.0 } else { round_to_tenth(100.0 * (total - available.min(total)) as f64 / total as f64) };
        // Windows has no load average: an empty list, and the face hides the LOAD line.
        let load: Vec<f64> = load().map(Vec::from).unwrap_or_default();
        // The Tap's threads, in groups.
        self.read_processes(elapsed_seconds);
        let mut groups: BTreeMap<String, (f64, usize, f64, String)> = BTreeMap::new(); // name → (cpu, threads, hottest, its name)
        for (name, percent) in self.processes.values().flat_map(|watched| &watched.shares) {
            let percent = *percent;
            let group = groups.entry(group_of(name)).or_insert((0.0, 0, 0.0, String::new()));
            group.0 += percent;
            group.1 += 1;
            if percent > group.2 {
                group.2 = percent;
                group.3 = name.clone();
            }
        }
        let thread_count: usize = self.processes.values().map(|watched| watched.last.threads).sum();
        let tap_cpu: f64 = self.processes.values().map(|watched| watched.cpu).sum();
        let resident_kilobytes: u64 = self.processes.values().map(|watched| watched.last.resident_kilobytes).sum();
        let mut spread: Vec<Value> = groups
            .iter()
            .map(|(name, group)| {
                json!({"name": name, "cpu": round_to_tenth(group.0), "threads": group.1, "hottest": round_to_tenth(group.2), "hottest_name": group.3})
            })
            .collect();
        spread.sort_by(|left, right| right["cpu"].as_f64().partial_cmp(&left["cpu"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
        // The bottlenecks.
        let mut now = process_bottlenecks(&self.processes);
        for (core_index, percent) in per_core.iter().enumerate().filter(|(_, percent)| **percent >= CORE_HOT) {
            now.push((format!("core:{core_index}"), format!("core {core_index} pinned at {percent:.0} %")));
        }
        if memory_percent >= MEMORY_HOT {
            now.push(("mem".into(), format!("memory {memory_percent:.0} % used: {} MB left", available / 1024)));
        }
        if swap_used > 256 * 1024 {
            now.push(("swap".into(), format!("{} MB swapped out: audio waits on the disk", swap_used / 1024)));
        }
        // The sound server without real time: its data loop waits with the load, and the user hears clicks (Tap#28).
        #[cfg(target_os = "linux")]
        if self.pipewire.check(self.at) {
            now.push((crate::pipewire::KEY.into(), crate::pipewire::WHAT.into()));
        }
        // The Tap's own 1 millisecond threads without real time: they wait with the load and lose passes (Tap#34).
        #[cfg(target_os = "linux")]
        if let Some(line) = self.tap_real_time.check(self.at, &self.process_ids) {
            now.push((crate::tap_real_time::KEY.into(), line));
        }
        // The Tap busy with nothing routed: modules, places or endpoints that work with no sound (Tap#38).
        #[cfg(target_os = "linux")]
        if let Some(line) = self.idle.check(self.at, &self.process_ids) {
            now.push((crate::idle::KEY.into(), line));
        }
        // The log waits the hold time; the live list (state.now below) does not.
        for line in self.hold.step(self.at, &now) {
            match line {
                Line::Start(message) => wbs_log::warn("computer", &format!("bottleneck: {message}")),
                Line::Clear(bottleneck_key) => wbs_log::information("computer", &format!("bottleneck cleared: {bottleneck_key}")),
            }
        }
        let mut state = crate::state().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.history.push_back([machine as f32, round_to_tenth(tap_cpu) as f32, (resident_kilobytes / 1024) as f32]);
        if state.history.len() > HISTORY {
            state.history.pop_front();
        }
        state.now = json!({
            "seen": true,
            "machine": {
                "cpu": machine, "cores": per_core, "load": load,
                "mem_total_mb": total / 1024, "mem_used_mb": total.saturating_sub(available) / 1024, "mem_pct": memory_percent,
                "swap_used_mb": memory.swap_used_kilobytes.map(|kilobytes| kilobytes / 1024),
            },
            "tap": {
                "cpu": round_to_tenth(tap_cpu), "rss_mb": resident_kilobytes / 1024, "threads": thread_count,
                "groups": groups.len(),
            },
            "spread": spread,
            "bottlenecks": now.iter().map(|(bottleneck_key, message)| json!({"key": bottleneck_key, "what": message})).collect::<Vec<_>>(),
        });
    }
}

/// The tests of the watch of many processes.
#[cfg(test)]
mod tests {
    use super::*;

    /// Makes a process with these threads (name, share) and a memory that goes up by `up` (1.2 = 20 %) in five minutes.
    fn watched(name: &str, shares: &[(&str, f64)], up: f64) -> Watched {
        let tap_process = TapProcess { name: name.into(), ticks: Some(0), threads: shares.len(), resident_kilobytes: 0 };
        let mut watched = Watched {
            last: tap_process,
            cpu: 0.0,
            threads: HashMap::new(),
            threads_at: Instant::now(),
            shares: shares.iter().map(|(thread, share)| (thread.to_string(), *share)).collect(),
            resident_history: VecDeque::new(),
        };
        for second in 0..HISTORY {
            watched.remember((102_400.0 * (1.0 + (up - 1.0) * second as f64 / (HISTORY - 1) as f64)) as u64);
        }
        watched
    }

    /// Gives the bottlenecks of these processes.
    fn of(processes: Vec<Watched>) -> Vec<(String, String)> {
        process_bottlenecks(&processes.into_iter().enumerate().map(|(index, watched)| (index.to_string(), watched)).collect())
    }

    #[test]
    fn a_split_tap_names_the_process() {
        let bottlenecks = of(vec![
            watched("wb-supervisor", &[("http-1", 3.0)], 1.0),
            watched("wb-router", &[("router", 91.0), ("http-1", 2.0)], 1.05),
            watched("wb-turret-3", &[("http-1", 88.0), ("http-2", 97.0)], 1.2),
        ]);
        let want = [
            ("thread:wb-router/router", "router of wb-router holds 91 % of a core: one thread, its work cannot spread"),
            ("thread:wb-turret-3/http-2", "http-2 of wb-turret-3 holds 97 % of a core: one thread, its work cannot spread"),
            ("grow:wb-turret-3", "the memory of wb-turret-3 still growing: 100 → 120 MB in five minutes"),
        ];
        assert_eq!(bottlenecks, want.map(|(bottleneck_key, text)| (bottleneck_key.to_string(), text.to_string())));
    }

    #[test]
    fn one_process_is_the_tap() {
        let bottlenecks = of(vec![watched("ward-beck-audio", &[("router", 90.0)], 1.2)]);
        assert_eq!(bottlenecks.iter().map(|bottleneck| bottleneck.0.as_str()).collect::<Vec<_>>(), ["thread:router", "grow"]);
        assert_eq!(bottlenecks[1].1, "the Tap's memory still growing: 100 → 120 MB in five minutes");
    }

    /// Watches a Tap that runs: WBS_TEST_SUPERVISOR is the process id of its supervisor, WBS_TEST_SECONDS the time (60). It
    /// prints the sums, the bottlenecks and the CPU of the sampler itself, and fails at 2 % of a core or more.
    ///
    /// Why: the limit of Ward-Beck-Audio-Tap#61 is on a real Tap with its fifteen hundred threads.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs a split Tap that runs"]
    fn the_sampler_stays_under_two_percent() {
        let seconds: u64 = std::env::var("WBS_TEST_SECONDS").ok().and_then(|text| text.parse().ok()).unwrap_or(60);
        assert!(std::env::var("WBS_TEST_SUPERVISOR").is_ok(), "set WBS_TEST_SUPERVISOR");
        let mut sampler = Sampler::new();
        // This thread's CPU time in nanoseconds: the first field of schedstat (the scheduler statistics).
        let cpu = || std::fs::read_to_string("/proc/thread-self/schedstat").unwrap().split_whitespace().next().unwrap().parse::<u64>().unwrap();
        let (start_time, start_cpu) = (Instant::now(), cpu());
        for _ in 0..seconds {
            std::thread::sleep(Duration::from_secs(1));
            sampler.tick();
        }
        let own = 100.0 * (cpu() - start_cpu) as f64 / start_time.elapsed().as_nanos() as f64;
        let status = crate::status();
        let history = crate::state().lock().unwrap().history.clone();
        let mean = history.iter().map(|point| point[1]).sum::<f32>() / history.len() as f32;
        println!("tap {} in {} processes, mean CPU {mean:.1} %; bottlenecks {}", status["tap"], sampler.processes.len(), status["bottlenecks"]);
        println!("the sampler itself: {own:.2} % of a core");
        assert!(own < 2.0, "{own:.2} %");
    }
}
