// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The Linux back end: the reads of the kernel's counters in `/proc` (the cores, the memory, each process of the Tap,
//! its threads and the load average).
//!
//! Why a separate file: the sampler (sampler.rs) calculates the shares and the bottlenecks. This file only reads and
//! parses the counters, so that each parser can have a test without a sampler. windows.rs and macos.rs give the same
//! functions for Windows and macOS.
//!
//! Used by: sampler.rs (each read, as `os`), lib.rs (the start and the tests).

use crate::{Memory, TapProcess};
use std::collections::HashMap;

/// Tells if the counters are readable. Why: without /proc (a container without it), the module says that it cannot see.
pub(crate) fn readable() -> bool {
    std::path::Path::new("/proc/self/task").exists()
}

/// Reads a file into a string. The string is empty when the file is not there.
///
/// Why: a counter file can be missing (no Linux, or a thread that stops). An empty string gives zero values, not an error.
fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Gives utime + stime (the user and the system time) of a line of a /proc `stat` file (the statistics of a process or
/// a thread; the fields after the closing bracket of the command).
///
/// Why: the sampler gets the CPU (Central Processing Unit) time of each thread from these ticks. A thread name can hold brackets, so the parse
/// starts after the last `)`.
pub(crate) fn ticks(statistics_line: &str) -> Option<u64> {
    let mut fields = statistics_line.rsplit_once(')')?.1.split_whitespace().skip(11);
    Some(fields.next()?.parse::<u64>().ok()? + fields.next()?.parse::<u64>().ok()?)
}

/// Gives the name in a /proc statistics line: the text between the first `(` and the last `)`.
///
/// Why: the name and the ticks of a thread come from one read. Fifteen hundred threads make two reads each too much.
fn name(statistics_line: &str) -> Option<&str> {
    Some(statistics_line.rsplit_once(')')?.0.split_once('(')?.1)
}

/// Gives the name, the ticks, the threads and the resident memory in a line of /proc/<process id>/stat.
fn parse(statistics_line: &str, page_kilobytes: u64) -> Option<TapProcess> {
    let mut fields = statistics_line.rsplit_once(')')?.1.split_whitespace();
    // Field 3 (the state) is the first one after the name: field 20 is the number of threads, field 24 the pages.
    let threads = fields.nth(20 - 3)?.parse().ok()?;
    let pages: u64 = fields.nth(24 - 20 - 1)?.parse().ok()?;
    Some(TapProcess { name: name(statistics_line)?.to_string(), ticks: Some(ticks(statistics_line)?), threads, resident_kilobytes: pages * page_kilobytes })
}

/// Gives the counters of the process `process_id`, or `None` when it is gone.
///
/// Why: one read for each process gives the CPU, the memory and the threads of the whole Tap (Ward-Beck-Audio-Tap#61).
pub(crate) fn process(process_id: &str) -> Option<TapProcess> {
    // SAFETY: sysconf has no side effects.
    let page_bytes = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1024) as u64;
    parse(&read(&format!("/proc/{process_id}/stat")), page_bytes / 1024)
}

/// Gives the (busy, total) ticks of each core (`cpu0` …) from /proc/stat.
///
/// Why: the CORES bars and the "core pinned" bottleneck need the busy share of each core.
pub(crate) fn cores() -> Vec<(u64, u64)> {
    read("/proc/stat")
        .lines()
        .filter(|line| line.starts_with("cpu") && line.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
        .map(|line| {
            let counters: Vec<u64> = line.split_whitespace().skip(1).filter_map(|field| field.parse().ok()).collect();
            let idle = counters.get(3).copied().unwrap_or(0) + counters.get(4).copied().unwrap_or(0);
            let total: u64 = counters.iter().take(8).sum();
            (total.saturating_sub(idle), total)
        })
        .collect()
}

/// Gives each field of /proc/meminfo, in kilobytes.
///
/// Why: `memory` needs MemTotal, MemAvailable and the swap fields.
fn memory_information() -> HashMap<String, u64> {
    read("/proc/meminfo")
        .lines()
        .filter_map(|line| {
            let (field, value) = line.split_once(':')?;
            Some((field.to_string(), value.split_whitespace().next()?.parse().ok()?))
        })
        .collect()
}

/// Gives the machine's memory and swap from /proc/meminfo.
///
/// Why: the RAM (Random Access Memory) line, the swap line and the "memory short" bottleneck.
pub(crate) fn memory() -> Memory {
    let fields = memory_information();
    let field = |name: &str| fields.get(name).copied().unwrap_or(0);
    Memory {
        total_kilobytes: field("MemTotal"),
        available_kilobytes: field("MemAvailable"),
        swap_used_kilobytes: Some(field("SwapTotal").saturating_sub(field("SwapFree"))),
    }
}

/// Gives the load average (1, 5 and 15 minutes) from /proc/loadavg. Why: the LOAD line.
pub(crate) fn load() -> Option<[f64; 3]> {
    let averages: Vec<f64> = read("/proc/loadavg").split_whitespace().take(3).filter_map(|field| field.parse().ok()).collect();
    Some([*averages.first()?, *averages.get(1)?, *averages.get(2)?])
}

/// Gives the threads of the process `process_id`: id → (name, ticks). A tick is 1/100 second (the kernel's `USER_HZ`).
///
/// Why: the SPREAD groups the Tap's threads by name, and the sampler needs the ticks of each thread.
pub(crate) fn threads(process_id: &str) -> HashMap<u64, (String, u64)> {
    let Ok(task_folder) = std::fs::read_dir(format!("/proc/{process_id}/task")) else { return HashMap::new() };
    task_folder.filter_map(|entry| {
        let entry = entry.ok()?;
        let id: u64 = entry.file_name().to_str()?.parse().ok()?;
        let statistics_line = std::fs::read_to_string(entry.path().join("stat")).ok()?;
        Some((id, (name(&statistics_line)?.to_string(), ticks(&statistics_line)?)))
    })
    .collect()
}

/// The tests of the statistics line.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_statistics_line_gives_the_process() {
        let line = "42 (rx3 (aoip)) S 1 1 1 0 -1 4194560 0 0 0 0 150 25 0 0 20 0 7 0 900 1000000 256 0";
        assert_eq!(parse(line, 4), Some(TapProcess { name: "rx3 (aoip)".into(), ticks: Some(175), threads: 7, resident_kilobytes: 1024 }));
        assert_eq!(parse("", 4), None);
    }
}
