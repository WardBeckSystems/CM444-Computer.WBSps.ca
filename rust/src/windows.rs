// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The Windows back end: the cores, the memory, the Tap's memory and its threads from the Windows API (Application
//! Programming Interface).
//!
//! Why a separate file: Linux reads /proc (linux.rs). Windows has no /proc. This file gives the same functions from
//! the Windows API (issue Computer.WBSps.ca#1):
//! - Each core: `NtQuerySystemInformation(SystemProcessorPerformanceInformation)`.
//! - The memory: `GlobalMemoryStatusEx`. The Tap's memory: `K32GetProcessMemoryInfo` (the working set).
//! - The threads: `CreateToolhelp32Snapshot` + `OpenThread` + `GetThreadTimes`, the names by `GetThreadDescription`
//!   (Rust's `std::thread::Builder::name` sets it).
//!
//! Windows has no load average and no direct swap value: `load` and the swap are `None`.
//!
//! Used by: lib.rs (as `os`), sampler.rs.

use crate::{Memory, TapProcess};
use std::collections::HashMap;
use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessorPerformanceInformation};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetThreadDescription, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION;

/// Windows times are in units of 100 nanoseconds. This many make one tick of 1/100 second. Why: the sampler uses the
/// Linux tick (100 each second).
const HUNDRED_NANOSECONDS_PER_TICK: u64 = 100_000;

/// Gives a FILETIME as one number (units of 100 nanoseconds). Why: GetThreadTimes gives its times in two 32-bit halves.
fn file_time(time: &FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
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
    // SAFETY: GetSystemInfo fills the struct; NtQuerySystemInformation writes at most `length` bytes into the buffer.
    unsafe {
        let mut system_information: SYSTEM_INFO = std::mem::zeroed();
        GetSystemInfo(&mut system_information);
        let core_count = (system_information.dwNumberOfProcessors as usize).max(1);
        let mut buffer = vec![SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION::default(); core_count];
        let length = (core_count * std::mem::size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>()) as u32;
        let mut got = 0u32;
        if NtQuerySystemInformation(SystemProcessorPerformanceInformation, buffer.as_mut_ptr().cast(), length, &mut got) < 0 {
            return Vec::new();
        }
        buffer.truncate(got as usize / std::mem::size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>());
        buffer
            .iter()
            .map(|core| {
                let total = (core.KernelTime.max(0) + core.UserTime.max(0)) as u64;
                (total.saturating_sub(core.IdleTime.max(0) as u64), total)
            })
            .collect()
    }
}

/// Gives the machine's memory. Why: the RAM (Random Access Memory) line and the "memory short" bottleneck. The swap is `None` (no direct value).
pub(crate) fn memory() -> Memory {
    // SAFETY: dwLength is set before the call, as the API needs.
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut status) == 0 {
            return Memory::default();
        }
        Memory { total_kilobytes: status.ullTotalPhys / 1024, available_kilobytes: status.ullAvailPhys / 1024, swap_used_kilobytes: None }
    }
}

/// Gives the Tap's working set in kilobytes. Why: the TAP RAM line and the "memory still growing" bottleneck.
fn resident_kilobytes() -> u64 {
    // SAFETY: the pseudo handle of this process needs no close; the field `cb` is the size of the struct.
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) == 0 {
            return 0;
        }
        counters.WorkingSetSize as u64 / 1024
    }
}

/// Gives the name of a thread from its description. Why: the SPREAD groups the threads by name.
///
/// # Safety
/// `thread` is an open thread handle.
unsafe fn name_of(thread: HANDLE) -> String {
    let mut description: *mut u16 = std::ptr::null_mut();
    if GetThreadDescription(thread, &mut description) < 0 || description.is_null() {
        return String::new();
    }
    let mut length = 0;
    while *description.add(length) != 0 {
        length += 1;
    }
    let name = String::from_utf16_lossy(std::slice::from_raw_parts(description, length));
    LocalFree(description.cast());
    name
}

/// Gives the counters of the Tap's one process. Why: the same function as the Linux back end. The sampler gets the CPU
/// (Central Processing Unit) time and the number of threads from `threads`.
pub(crate) fn process(_process_id: &str) -> Option<TapProcess> {
    Some(TapProcess { name: crate::unnamed(), ticks: None, threads: 0, resident_kilobytes: resident_kilobytes() })
}

/// Gives the Tap's threads: id → (name, ticks of 1/100 second).
///
/// Why: the SPREAD groups the Tap's threads by name, and the sampler needs the ticks of each thread.
pub(crate) fn threads(_process_id: &str) -> HashMap<u64, (String, u64)> {
    let mut out = HashMap::new();
    // SAFETY: each handle that opens is closed; dwSize is set before Thread32First, as the API needs.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return out;
        }
        let me = GetCurrentProcessId();
        let mut entry: THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut ok = Thread32First(snapshot, &mut entry) != 0;
        while ok {
            if entry.th32OwnerProcessID == me {
                let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, entry.th32ThreadID);
                if !thread.is_null() {
                    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
                    if GetThreadTimes(thread, &mut creation, &mut exit, &mut kernel, &mut user) != 0 {
                        let mut name = name_of(thread);
                        if name.is_empty() {
                            name = crate::unnamed();
                        }
                        out.insert(u64::from(entry.th32ThreadID), (name, (file_time(&kernel) + file_time(&user)) / HUNDRED_NANOSECONDS_PER_TICK));
                    }
                    CloseHandle(thread);
                }
            }
            ok = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    out
}

/// Windows has no load average. Why: the face hides the LOAD line when the list is empty.
pub(crate) fn load() -> Option<[f64; 3]> {
    None
}
