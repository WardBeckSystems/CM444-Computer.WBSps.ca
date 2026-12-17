// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The Linux back end: the reads of the kernel's counters in `/proc` (the cores, the memory, each process of the Tap,
//! its threads and the load average).
//!
//! Why a separate file: the sampler (sampler.rs) calculates the shares and the bottlenecks. This file only reads and
//! parses the counters, so that each parser can have a test without a sampler. win.rs and mac.rs give the same
//! functions for Windows and macOS.
//!
//! Used by: sampler.rs (each read, as `os`), lib.rs (the start and the tests).

use crate::{Mem, Proc};
use std::collections::HashMap;

/// Tells if the counters are readable. Why: without /proc (a container without it), the module says that it cannot see.
pub(crate) fn readable() -> bool {
    std::path::Path::new("/proc/self/task").exists()
}

/// Reads a file into a string. The string is empty when the file is not there.
///
/// Why: a counter file can be missing (no Linux, or a thread that stops). An empty string gives zero values, not an error.
fn read(p: &str) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// Gives utime + stime of a /proc stat line (the fields after the closing bracket of the command).
///
/// Why: the sampler gets the CPU of each thread from these ticks. A thread name can hold brackets, so the parse
/// starts after the last `)`.
pub(crate) fn ticks(stat: &str) -> Option<u64> {
    let mut f = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    Some(f.next()?.parse::<u64>().ok()? + f.next()?.parse::<u64>().ok()?)
}

/// Gives the name in a /proc stat line: the text between the first `(` and the last `)`.
///
/// Why: the name and the ticks of a thread come from one read. Fifteen hundred threads make two reads each too much.
fn name(stat: &str) -> Option<&str> {
    Some(stat.rsplit_once(')')?.0.split_once('(')?.1)
}

/// Gives the name, the ticks, the threads and the resident memory in a /proc/<pid>/stat line.
fn parse(stat: &str, page_kb: u64) -> Option<Proc> {
    let mut f = stat.rsplit_once(')')?.1.split_whitespace();
    // Field 3 (the state) is the first one after the name: field 20 is the number of threads, field 24 the pages.
    let threads = f.nth(20 - 3)?.parse().ok()?;
    let pages: u64 = f.nth(24 - 20 - 1)?.parse().ok()?;
    Some(Proc { name: name(stat)?.to_string(), ticks: Some(ticks(stat)?), threads, rss_kb: pages * page_kb })
}

/// Gives the counters of the process `pid`, or `None` when it is gone.
///
/// Why: one read for each process gives the CPU, the memory and the threads of the whole Tap (Ward-Beck-Audio-Tap#61).
pub(crate) fn process(pid: &str) -> Option<Proc> {
    // SAFETY: sysconf has no side effects.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1024) as u64;
    parse(&read(&format!("/proc/{pid}/stat")), page / 1024)
}

/// Gives the (busy, total) ticks of each core (`cpu0` …) from /proc/stat.
///
/// Why: the CORES bars and the "core pinned" bottleneck need the busy share of each core.
pub(crate) fn cores() -> Vec<(u64, u64)> {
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

/// Gives each field of /proc/meminfo, in kB.
///
/// Why: `mem` needs MemTotal, MemAvailable and the swap fields.
fn meminfo() -> HashMap<String, u64> {
    read("/proc/meminfo")
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.to_string(), v.split_whitespace().next()?.parse().ok()?))
        })
        .collect()
}

/// Gives the machine's memory and swap from /proc/meminfo.
///
/// Why: the RAM line, the swap line and the "memory short" bottleneck.
pub(crate) fn mem() -> Mem {
    let m = meminfo();
    let g = |k: &str| m.get(k).copied().unwrap_or(0);
    Mem { total_kb: g("MemTotal"), avail_kb: g("MemAvailable"), swap_used_kb: Some(g("SwapTotal").saturating_sub(g("SwapFree"))) }
}

/// Gives the load average (1, 5 and 15 minutes) from /proc/loadavg. Why: the LOAD line.
pub(crate) fn load() -> Option<[f64; 3]> {
    let v: Vec<f64> = read("/proc/loadavg").split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect();
    Some([*v.first()?, *v.get(1)?, *v.get(2)?])
}

/// Gives the threads of the process `pid`: id → (name, ticks). A tick is 1/100 s (USER_HZ).
///
/// Why: the SPREAD groups the Tap's threads by name, and the sampler needs the ticks of each thread.
pub(crate) fn threads(pid: &str) -> HashMap<u64, (String, u64)> {
    let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return HashMap::new() };
    dir.filter_map(|e| {
        let e = e.ok()?;
        let id: u64 = e.file_name().to_str()?.parse().ok()?;
        let stat = std::fs::read_to_string(e.path().join("stat")).ok()?;
        Some((id, (name(&stat)?.to_string(), ticks(&stat)?)))
    })
    .collect()
}

/// The tests of the stat line.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stat_line_gives_the_process() {
        let l = "42 (rx3 (aoip)) S 1 1 1 0 -1 4194560 0 0 0 0 150 25 0 0 20 0 7 0 900 1000000 256 0";
        assert_eq!(parse(l, 4), Some(Proc { name: "rx3 (aoip)".into(), ticks: Some(175), threads: 7, rss_kb: 1024 }));
        assert_eq!(parse("", 4), None);
    }
}
