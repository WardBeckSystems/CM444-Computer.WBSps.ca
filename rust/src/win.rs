// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The Windows back end: the cores, the memory, the Tap's memory and its threads from the Windows API.
//!
//! Why a separate file: Linux reads /proc (proc.rs). Windows has no /proc. This file gives the same functions from
//! the Windows API (issue Computer.WBSps.ca#1):
//! - Each core: `NtQuerySystemInformation(SystemProcessorPerformanceInformation)`.
//! - The memory: `GlobalMemoryStatusEx`. The Tap's memory: `K32GetProcessMemoryInfo` (the working set).
//! - The threads: `CreateToolhelp32Snapshot` + `OpenThread` + `GetThreadTimes`, the names by `GetThreadDescription`
//!   (Rust's `std::thread::Builder::name` sets it).
//!
//! Windows has no load average and no direct swap value: `load` and the swap are `None`.
//!
//! Used by: lib.rs (as `os`), sampler.rs.

use crate::{Mem, Proc};
use std::collections::HashMap;
use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessorPerformanceInformation};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetThreadDescription, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION;

/// Windows times are in 100 ns. This many make one tick of 1/100 s. Why: the sampler uses the Linux tick (HZ 100).
const TICK_100NS: u64 = 100_000;

/// Gives a FILETIME as one number (100 ns). Why: GetThreadTimes gives its times in two 32-bit halves.
fn ft(t: &FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

/// Tells if the counters are readable. Why: the module says that it cannot see when the core counters do not come.
pub(crate) fn readable() -> bool {
    !cores().is_empty()
}

/// Gives the (busy, total) times of each core.
///
/// Why: the CORES bars and the "core pinned" bottleneck. The kernel time includes the idle time, so
/// total = kernel + user and busy = total − idle.
pub(crate) fn cores() -> Vec<(u64, u64)> {
    // SAFETY: GetSystemInfo fills the struct; NtQuerySystemInformation writes at most `len` bytes into the buffer.
    unsafe {
        let mut si: SYSTEM_INFO = std::mem::zeroed();
        GetSystemInfo(&mut si);
        let n = (si.dwNumberOfProcessors as usize).max(1);
        let mut buf = vec![SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION::default(); n];
        let len = (n * std::mem::size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>()) as u32;
        let mut got = 0u32;
        if NtQuerySystemInformation(SystemProcessorPerformanceInformation, buf.as_mut_ptr().cast(), len, &mut got) < 0 {
            return Vec::new();
        }
        buf.truncate(got as usize / std::mem::size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>());
        buf.iter()
            .map(|c| {
                let total = (c.KernelTime.max(0) + c.UserTime.max(0)) as u64;
                (total.saturating_sub(c.IdleTime.max(0) as u64), total)
            })
            .collect()
    }
}

/// Gives the machine's memory. Why: the RAM line and the "memory short" bottleneck. The swap is `None` (no direct value).
pub(crate) fn mem() -> Mem {
    // SAFETY: dwLength is set before the call, as the API needs.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return Mem::default();
        }
        Mem { total_kb: m.ullTotalPhys / 1024, avail_kb: m.ullAvailPhys / 1024, swap_used_kb: None }
    }
}

/// Gives the Tap's working set in kB. Why: the TAP RAM line and the "memory still growing" bottleneck.
fn rss_kb() -> u64 {
    // SAFETY: the pseudo handle of this process needs no close; cb is the size of the struct.
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) == 0 {
            return 0;
        }
        c.WorkingSetSize as u64 / 1024
    }
}

/// Gives the name of a thread from its description. Why: the SPREAD groups the threads by name.
///
/// # Safety
/// `h` is an open thread handle.
unsafe fn name_of(h: HANDLE) -> String {
    let mut p: *mut u16 = std::ptr::null_mut();
    if GetThreadDescription(h, &mut p) < 0 || p.is_null() {
        return String::new();
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
    LocalFree(p.cast());
    s
}

/// Gives the counters of the Tap's one process. Why: the same function as the Linux back end. The sampler gets the CPU
/// and the number of threads from `threads`.
pub(crate) fn process(_pid: &str) -> Option<Proc> {
    Some(Proc { name: crate::unnamed(), ticks: None, threads: 0, rss_kb: rss_kb() })
}

/// Gives the Tap's threads: id → (name, ticks of 1/100 s).
///
/// Why: the SPREAD groups the Tap's threads by name, and the sampler needs the ticks of each thread.
pub(crate) fn threads(_pid: &str) -> HashMap<u64, (String, u64)> {
    let mut out = HashMap::new();
    // SAFETY: each handle that opens is closed; dwSize is set before Thread32First, as the API needs.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return out;
        }
        let me = GetCurrentProcessId();
        let mut e: THREADENTRY32 = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut ok = Thread32First(snap, &mut e) != 0;
        while ok {
            if e.th32OwnerProcessID == me {
                let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, e.th32ThreadID);
                if !h.is_null() {
                    let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                    let (mut c, mut x, mut k, mut u) = (z, z, z, z);
                    if GetThreadTimes(h, &mut c, &mut x, &mut k, &mut u) != 0 {
                        let mut name = name_of(h);
                        if name.is_empty() {
                            name = crate::unnamed();
                        }
                        out.insert(u64::from(e.th32ThreadID), (name, (ft(&k) + ft(&u)) / TICK_100NS));
                    }
                    CloseHandle(h);
                }
            }
            ok = Thread32Next(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// Windows has no load average. Why: the face hides the LOAD line when the list is empty.
pub(crate) fn load() -> Option<[f64; 3]> {
    None
}
