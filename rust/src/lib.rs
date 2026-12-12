// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! CM444 COMPUTER (DATA → ANALYZERS; user, 2026-12-12: "a computer module that is really a computer and process
//! diagnosis. how is the dsp load spread … cpu usage … ram usage … bottle necks … could also be with the logging").
//!
//! Once a second it reads the kernel's own counters (Linux /proc; elsewhere it says it cannot see):
//!
//! * the machine: each core's busy share, memory used / total, swap, the load average;
//! * the Tap: its CPU (100 % = one core), its memory (resident), its threads;
//! * the spread: the Tap's threads grouped by name into the modules that run them (`venue-hockey`, `rx3-aoip`,
//!   `rack-M462` …; numbered copies `http-31`, `http-33` are one group), each group's share of a core;
//! * the bottlenecks: one thread holding most of a core (work that cannot spread), a core pinned, the machine short of
//!   memory, the Tap's memory still growing. Each is written to the log as it starts and as it clears (the Logging
//!   rack), so a bottleneck that came and went is still on record.
//!
//! Five minutes of history (the analyzers' rule), one point a second.

mod plugin;
pub use plugin::plug;

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The kernel's clock ticks a second (USER_HZ: 100 on every Linux the Tap runs on).
const HZ: f64 = 100.0;
/// Five minutes, a point a second.
const HISTORY: usize = 300;
/// A thread at this share of a core is a bottleneck: its work cannot go to another core.
const THREAD_HOT: f64 = 85.0;
/// A core this busy is pinned.
const CORE_HOT: f64 = 95.0;
/// Memory this full is short.
const MEM_HOT: f64 = 90.0;

#[derive(Default)]
struct State {
    now: Value,
    history: VecDeque<[f32; 3]>,
    /// the bottlenecks open now (logged when they start and when they clear)
    open: HashSet<String>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// GET /api/computer: the last second and five minutes of history.
pub fn status() -> Value {
    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    let mut v = s.now.clone();
    if let Some(o) = v.as_object_mut() {
        o.insert("history".into(), json!({"every_s": 1, "fields": ["machine_cpu", "tap_cpu", "tap_rss_mb"], "points": s.history}));
    }
    v
}

/// A thread's name as its group: a numbered copy's number dropped (`http-33` → `http`, `rack-M462.2` → `rack-M462`).
pub fn group_of(name: &str) -> String {
    let t = name.trim();
    let cut = t.trim_end_matches(|c: char| c.is_ascii_digit());
    let cut = if cut.len() < t.len() { cut.trim_end_matches(['-', '.', '_', ' ', ':', '#']) } else { cut };
    if cut.is_empty() { t.to_string() } else { cut.to_string() }
}

fn read(p: &str) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// utime + stime of a /proc stat line (the fields after the command's closing bracket).
fn ticks(stat: &str) -> Option<u64> {
    let rest = stat.rsplit_once(')')?.1;
    let f: Vec<&str> = rest.split_whitespace().collect();
    Some(f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)
}

/// Each core's (busy, total) ticks, `cpu0` …
fn cores() -> Vec<(u64, u64)> {
    read("/proc/stat")
        .lines()
        .filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
        .map(|l| {
            let n: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
            let idle = n.get(3).copied().unwrap_or(0) + n.get(4).copied().unwrap_or(0);
            let total: u64 = n.iter().take(8).sum();
            (total.saturating_sub(idle), total)
        })
        .collect()
}

fn meminfo() -> HashMap<String, u64> {
    read("/proc/meminfo")
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.to_string(), v.split_whitespace().next()?.parse().ok()?))
        })
        .collect()
}

fn status_kb(field: &str) -> u64 {
    read("/proc/self/status")
        .lines()
        .find_map(|l| l.strip_prefix(field)?.trim_start_matches(':').split_whitespace().next()?.parse().ok())
        .unwrap_or(0)
}

/// The Tap's threads: id → (name, ticks).
fn threads() -> HashMap<u32, (String, u64)> {
    let Ok(dir) = std::fs::read_dir("/proc/self/task") else { return HashMap::new() };
    dir.filter_map(|e| {
        let e = e.ok()?;
        let id: u32 = e.file_name().to_str()?.parse().ok()?;
        let p = e.path();
        let t = ticks(&std::fs::read_to_string(p.join("stat")).ok()?)?;
        Some((id, (std::fs::read_to_string(p.join("comm")).ok()?.trim().to_string(), t)))
    })
    .collect()
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// One second of the sampler: what it read, what changed, the bottlenecks opened and cleared.
struct Sampler {
    at: Instant,
    cores: Vec<(u64, u64)>,
    threads: HashMap<u32, (String, u64)>,
    rss: VecDeque<u64>,
}

impl Sampler {
    fn new() -> Self {
        Self { at: Instant::now(), cores: cores(), threads: threads(), rss: VecDeque::new() }
    }

    fn tick(&mut self) {
        let dt = self.at.elapsed().as_secs_f64().max(0.2);
        self.at = Instant::now();
        // the machine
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
        let m = meminfo();
        let total = m.get("MemTotal").copied().unwrap_or(0);
        let avail = m.get("MemAvailable").copied().unwrap_or(0);
        let swap_used = m.get("SwapTotal").copied().unwrap_or(0).saturating_sub(m.get("SwapFree").copied().unwrap_or(0));
        let mem_pct = if total == 0 { 0.0 } else { round1(100.0 * (total - avail.min(total)) as f64 / total as f64) };
        let load: Vec<f64> = read("/proc/loadavg").split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect();
        // the Tap's threads, grouped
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
        self.threads = th;
        let tap_cpu: f64 = groups.values().map(|g| g.0).sum();
        let mut spread: Vec<Value> = groups
            .iter()
            .map(|(n, g)| json!({"name": n, "cpu": round1(g.0), "threads": g.1, "hottest": round1(g.2), "hottest_name": g.3}))
            .collect();
        spread.sort_by(|a, b| b["cpu"].as_f64().partial_cmp(&a["cpu"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
        let rss_kb = status_kb("VmRSS");
        self.rss.push_back(rss_kb);
        if self.rss.len() > HISTORY {
            self.rss.pop_front();
        }
        // the bottlenecks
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
        // still growing: up over the five minutes by more than an eighth, and never back
        if self.rss.len() == HISTORY {
            let first = *self.rss.front().unwrap_or(&0);
            let rising = self.rss.iter().zip(self.rss.iter().skip(30)).filter(|(a, b)| b > a).count();
            if first > 0 && rss_kb > first + first / 8 && rising + 30 >= HISTORY - 30 {
                now.push(("grow".into(), format!("the Tap's memory still growing: {} → {} MB in five minutes", first / 1024, rss_kb / 1024)));
            }
        }
        let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
        let keys: HashSet<String> = now.iter().map(|(k, _)| k.clone()).collect();
        for (k, msg) in &now {
            if !s.open.contains(k) {
                wbs_log::warn("computer", &format!("bottleneck: {msg}"));
            }
        }
        for k in s.open.difference(&keys) {
            wbs_log::info("computer", &format!("bottleneck cleared: {k}"));
        }
        s.open = keys;
        s.history.push_back([machine as f32, round1(tap_cpu) as f32, (rss_kb / 1024) as f32]);
        if s.history.len() > HISTORY {
            s.history.pop_front();
        }
        s.now = json!({
            "seen": true,
            "machine": {
                "cpu": machine, "cores": per_core, "load": load,
                "mem_total_mb": total / 1024, "mem_used_mb": total.saturating_sub(avail) / 1024, "mem_pct": mem_pct,
                "swap_used_mb": swap_used / 1024,
            },
            "tap": {
                "cpu": round1(tap_cpu), "rss_mb": rss_kb / 1024, "threads": status_kb("Threads"),
                "groups": groups.len(),
            },
            "spread": spread,
            "bottlenecks": now.iter().map(|(k, m)| json!({"key": k, "what": m})).collect::<Vec<_>>(),
        });
    }
}

/// Start the sampler (once).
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
