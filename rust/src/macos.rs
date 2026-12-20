// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The macOS back end: the cores, the memory, the Tap's memory, its threads and the load average from the Mach API
//! (Application Programming Interface).
//!
//! Why a separate file: Linux reads /proc (linux.rs). macOS has no /proc. This file gives the same functions from the
//! Mach and BSD (Berkeley Software Distribution) API (issue Computer.WBSps.ca#1):
//! - Each core: `host_processor_info(PROCESSOR_CPU_LOAD_INFO)`.
//! - The memory: `hw.memsize`, `host_statistics64(HOST_VM_INFO64)`, the swap from `vm.swapusage`.
//! - The Tap's memory: `task_info(MACH_TASK_BASIC_INFO)`.
//! - The threads: `task_threads` + `thread_info(THREAD_IDENTIFIER_INFO)`, then `proc_pidinfo(PROC_PIDTHREADINFO)` for
//!   the name and the times.
//! - The load average: `getloadavg`.
//!
//! Used by: lib.rs (as `os`), sampler.rs.

use crate::{Memory, TapProcess};
use libc::{c_int, c_void, mach_msg_type_number_t};
use std::collections::HashMap;

/// Nanoseconds in one tick of 1/100 second. Why: the sampler uses the Linux tick (100 each second).
const TICK_NANOSECONDS: u64 = 10_000_000;

/// Gives this task's Mach port. Why: the task and virtual memory calls need it; libc marks its copy deprecated for mach2's.
fn task() -> libc::mach_port_t {
    // SAFETY: mach_task_self only reads a process global.
    unsafe { mach2::traps::mach_task_self() }
}

/// Gives the host's Mach port, got one time.
///
/// Why: each `mach_host_self` call adds a reference to the port. One port for the life of the Tap does not leak.
/// mach2 0.4 does not have this call, so it comes from libc (marked deprecated there).
fn host() -> libc::mach_port_t {
    static HOST_PORT: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    // SAFETY: mach_host_self has no inputs and gives a port name.
    #[allow(deprecated)]
    *HOST_PORT.get_or_init(|| unsafe { libc::mach_host_self() })
}

/// Reads one system control value by name into a value of type Value. Why: `hw.memsize` and `vm.swapusage` come this way.
fn sysctl<Value: Copy>(name: &str, zero: Value) -> Option<Value> {
    let name_text = std::ffi::CString::new(name).ok()?;
    let mut value = zero;
    let mut length = std::mem::size_of::<Value>();
    // SAFETY: the buffer is one Value and length is its size.
    let result = unsafe { libc::sysctlbyname(name_text.as_ptr(), (&mut value as *mut Value).cast(), &mut length, std::ptr::null_mut(), 0) };
    (result == 0).then_some(value)
}

/// Tells if the counters are readable. Why: the module says that it cannot see when the core counters do not come.
pub(crate) fn readable() -> bool {
    !cores().is_empty()
}

/// Gives the (busy, total) ticks of each core. Why: the CORES bars and the "core pinned" bottleneck.
pub(crate) fn cores() -> Vec<(u64, u64)> {
    let mut core_count: libc::natural_t = 0;
    let mut information: libc::processor_info_array_t = std::ptr::null_mut();
    let mut count: mach_msg_type_number_t = 0;
    // SAFETY: the kernel gives `count` integers at `information` (CPU_STATE_MAX for each core); they are freed after the read.
    unsafe {
        if libc::host_processor_info(host(), libc::PROCESSOR_CPU_LOAD_INFO, &mut core_count, &mut information, &mut count)
            != libc::KERN_SUCCESS
            || information.is_null()
        {
            return Vec::new();
        }
        let states = libc::CPU_STATE_MAX as usize;
        let all = std::slice::from_raw_parts(information as *const libc::integer_t, count as usize);
        let out = all
            .chunks_exact(states)
            .take(core_count as usize)
            .map(|core| {
                let ticks = |state: c_int| u64::from(core[state as usize] as u32);
                let busy = ticks(libc::CPU_STATE_USER) + ticks(libc::CPU_STATE_SYSTEM) + ticks(libc::CPU_STATE_NICE);
                (busy, busy + ticks(libc::CPU_STATE_IDLE))
            })
            .collect();
        libc::vm_deallocate(task(), information as libc::vm_address_t, count as usize * std::mem::size_of::<libc::integer_t>());
        out
    }
}

/// Gives the machine's memory and swap.
///
/// Why: the RAM (Random Access Memory) line, the swap line and the "memory short" bottleneck. Available = free + inactive pages (the pages
/// that macOS gives to a program without swap).
pub(crate) fn memory() -> Memory {
    let total = sysctl::<u64>("hw.memsize", 0).unwrap_or(0);
    // SAFETY: vm_statistics64 is plain data; count is its size in integers, as the call needs.
    let available = unsafe {
        let mut statistics: libc::vm_statistics64 = std::mem::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        let page_bytes = libc::sysconf(libc::_SC_PAGESIZE).max(0) as u64;
        if libc::host_statistics64(host(), libc::HOST_VM_INFO64, (&mut statistics as *mut libc::vm_statistics64).cast(), &mut count)
            == libc::KERN_SUCCESS
        {
            (u64::from(statistics.free_count) + u64::from(statistics.inactive_count)) * page_bytes
        } else {
            0
        }
    };
    // SAFETY: xsw_usage is plain data.
    let swap = sysctl::<libc::xsw_usage>("vm.swapusage", unsafe { std::mem::zeroed() }).map(|usage| usage.xsu_used / 1024);
    Memory { total_kilobytes: total / 1024, available_kilobytes: (available / 1024).min(total / 1024), swap_used_kilobytes: swap }
}

/// Gives the Tap's resident memory in kilobytes. Why: the TAP RAM line and the "memory still growing" bottleneck.
fn resident_kilobytes() -> u64 {
    // SAFETY: mach_task_basic_info is plain data; count is its size in integers, as the call needs.
    unsafe {
        let mut information: libc::mach_task_basic_info = std::mem::zeroed();
        let mut count = libc::MACH_TASK_BASIC_INFO_COUNT;
        if libc::task_info(task(), libc::MACH_TASK_BASIC_INFO, (&mut information as *mut libc::mach_task_basic_info).cast(), &mut count) != libc::KERN_SUCCESS {
            return 0;
        }
        information.resident_size / 1024
    }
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
    let mut list: libc::thread_act_array_t = std::ptr::null_mut();
    let mut thread_count: mach_msg_type_number_t = 0;
    // SAFETY: each thread port from task_threads is released, and the list is freed after the read.
    unsafe {
        if libc::task_threads(task(), &mut list, &mut thread_count) != libc::KERN_SUCCESS || list.is_null() {
            return out;
        }
        let process_id = libc::getpid();
        for &port in std::slice::from_raw_parts(list, thread_count as usize) {
            let mut identifier: libc::thread_identifier_info = std::mem::zeroed();
            let mut count = libc::THREAD_IDENTIFIER_INFO_COUNT;
            if libc::thread_info(port, libc::THREAD_IDENTIFIER_INFO as u32, (&mut identifier as *mut libc::thread_identifier_info).cast(), &mut count) == libc::KERN_SUCCESS {
                let mut thread_information: libc::proc_threadinfo = std::mem::zeroed();
                let size = std::mem::size_of::<libc::proc_threadinfo>() as c_int;
                if libc::proc_pidinfo(process_id, libc::PROC_PIDTHREADINFO, identifier.thread_handle, (&mut thread_information as *mut libc::proc_threadinfo).cast::<c_void>(), size) == size {
                    let mut name = std::ffi::CStr::from_ptr(thread_information.pth_name.as_ptr()).to_string_lossy().into_owned();
                    if name.is_empty() {
                        name = crate::unnamed();
                    }
                    out.insert(identifier.thread_id, (name, (thread_information.pth_user_time + thread_information.pth_system_time) / TICK_NANOSECONDS));
                }
            }
            mach2::mach_port::mach_port_deallocate(task(), port);
        }
        libc::vm_deallocate(task(), list as libc::vm_address_t, thread_count as usize * std::mem::size_of::<libc::thread_act_t>());
    }
    out
}

/// Gives the load average (1, 5 and 15 minutes). Why: the LOAD line.
pub(crate) fn load() -> Option<[f64; 3]> {
    let mut averages = [0f64; 3];
    // SAFETY: the buffer holds three values.
    (unsafe { libc::getloadavg(averages.as_mut_ptr(), 3) } == 3).then_some(averages)
}
