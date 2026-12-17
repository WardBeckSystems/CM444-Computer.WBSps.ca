// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The macOS back end: the cores, the memory, the Tap's memory, its threads and the load average from the Mach API.
//!
//! Why a separate file: Linux reads /proc (proc.rs). macOS has no /proc. This file gives the same functions from the
//! Mach and BSD API (issue Computer.WBSps.ca#1):
//! - Each core: `host_processor_info(PROCESSOR_CPU_LOAD_INFO)`.
//! - The memory: `hw.memsize`, `host_statistics64(HOST_VM_INFO64)`, the swap from `vm.swapusage`.
//! - The Tap's memory: `task_info(MACH_TASK_BASIC_INFO)`.
//! - The threads: `task_threads` + `thread_info(THREAD_IDENTIFIER_INFO)`, then `proc_pidinfo(PROC_PIDTHREADINFO)` for
//!   the name and the times.
//! - The load average: `getloadavg`.
//!
//! Used by: lib.rs (as `os`), sampler.rs.

use crate::{Mem, Proc};
use libc::{c_int, c_void, mach_msg_type_number_t};
use std::collections::HashMap;

/// Nanoseconds in one tick of 1/100 s. Why: the sampler uses the Linux tick (HZ 100).
const TICK_NS: u64 = 10_000_000;

/// Gives this task's Mach port. Why: the task and VM calls need it; libc marks its copy deprecated for mach2's.
fn task() -> libc::mach_port_t {
    // SAFETY: mach_task_self only reads a process global.
    unsafe { mach2::traps::mach_task_self() }
}

/// Gives the host's Mach port, got one time.
///
/// Why: each `mach_host_self` call adds a reference to the port. One port for the life of the Tap does not leak.
/// mach2 0.4 does not have this call, so it comes from libc (marked deprecated there).
fn host() -> libc::mach_port_t {
    static H: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    // SAFETY: mach_host_self has no inputs and gives a port name.
    #[allow(deprecated)]
    *H.get_or_init(|| unsafe { libc::mach_host_self() })
}

/// Reads one sysctl value by name into a value of type T. Why: `hw.memsize` and `vm.swapusage` come this way.
fn sysctl<T: Copy>(name: &str, zero: T) -> Option<T> {
    let c = std::ffi::CString::new(name).ok()?;
    let mut v = zero;
    let mut len = std::mem::size_of::<T>();
    // SAFETY: the buffer is one T and len is its size.
    let r = unsafe { libc::sysctlbyname(c.as_ptr(), (&mut v as *mut T).cast(), &mut len, std::ptr::null_mut(), 0) };
    (r == 0).then_some(v)
}

/// Tells if the counters are readable. Why: the module says that it cannot see when the core counters do not come.
pub(crate) fn readable() -> bool {
    !cores().is_empty()
}

/// Gives the (busy, total) ticks of each core. Why: the CORES bars and the "core pinned" bottleneck.
pub(crate) fn cores() -> Vec<(u64, u64)> {
    let mut n: libc::natural_t = 0;
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    let mut count: mach_msg_type_number_t = 0;
    // SAFETY: the kernel gives `count` integers at `info` (CPU_STATE_MAX for each core); they are freed after the read.
    unsafe {
        if libc::host_processor_info(host(), libc::PROCESSOR_CPU_LOAD_INFO, &mut n, &mut info, &mut count) != libc::KERN_SUCCESS
            || info.is_null()
        {
            return Vec::new();
        }
        let s = libc::CPU_STATE_MAX as usize;
        let all = std::slice::from_raw_parts(info as *const libc::integer_t, count as usize);
        let out = all
            .chunks_exact(s)
            .take(n as usize)
            .map(|c| {
                let v = |i: c_int| u64::from(c[i as usize] as u32);
                let busy = v(libc::CPU_STATE_USER) + v(libc::CPU_STATE_SYSTEM) + v(libc::CPU_STATE_NICE);
                (busy, busy + v(libc::CPU_STATE_IDLE))
            })
            .collect();
        libc::vm_deallocate(task(), info as libc::vm_address_t, count as usize * std::mem::size_of::<libc::integer_t>());
        out
    }
}

/// Gives the machine's memory and swap.
///
/// Why: the RAM line, the swap line and the "memory short" bottleneck. Available = free + inactive pages (the pages
/// that macOS gives to a program without swap).
pub(crate) fn mem() -> Mem {
    let total = sysctl::<u64>("hw.memsize", 0).unwrap_or(0);
    // SAFETY: vm_statistics64 is plain data; count is its size in integers, as the call needs.
    let avail = unsafe {
        let mut vm: libc::vm_statistics64 = std::mem::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        let page = libc::sysconf(libc::_SC_PAGESIZE).max(0) as u64;
        if libc::host_statistics64(host(), libc::HOST_VM_INFO64, (&mut vm as *mut libc::vm_statistics64).cast(), &mut count)
            == libc::KERN_SUCCESS
        {
            (u64::from(vm.free_count) + u64::from(vm.inactive_count)) * page
        } else {
            0
        }
    };
    // SAFETY: xsw_usage is plain data.
    let swap = sysctl::<libc::xsw_usage>("vm.swapusage", unsafe { std::mem::zeroed() }).map(|x| x.xsu_used / 1024);
    Mem { total_kb: total / 1024, avail_kb: (avail / 1024).min(total / 1024), swap_used_kb: swap }
}

/// Gives the Tap's resident memory in kB. Why: the TAP RAM line and the "memory still growing" bottleneck.
fn rss_kb() -> u64 {
    // SAFETY: mach_task_basic_info is plain data; count is its size in integers, as the call needs.
    unsafe {
        let mut i: libc::mach_task_basic_info = std::mem::zeroed();
        let mut count = libc::MACH_TASK_BASIC_INFO_COUNT;
        if libc::task_info(task(), libc::MACH_TASK_BASIC_INFO, (&mut i as *mut libc::mach_task_basic_info).cast(), &mut count) != libc::KERN_SUCCESS {
            return 0;
        }
        i.resident_size / 1024
    }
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
    let mut list: libc::thread_act_array_t = std::ptr::null_mut();
    let mut n: mach_msg_type_number_t = 0;
    // SAFETY: each thread port from task_threads is released, and the list is freed after the read.
    unsafe {
        if libc::task_threads(task(), &mut list, &mut n) != libc::KERN_SUCCESS || list.is_null() {
            return out;
        }
        let pid = libc::getpid();
        for &port in std::slice::from_raw_parts(list, n as usize) {
            let mut id: libc::thread_identifier_info = std::mem::zeroed();
            let mut count = libc::THREAD_IDENTIFIER_INFO_COUNT;
            if libc::thread_info(port, libc::THREAD_IDENTIFIER_INFO as u32, (&mut id as *mut libc::thread_identifier_info).cast(), &mut count) == libc::KERN_SUCCESS {
                let mut ti: libc::proc_threadinfo = std::mem::zeroed();
                let size = std::mem::size_of::<libc::proc_threadinfo>() as c_int;
                if libc::proc_pidinfo(pid, libc::PROC_PIDTHREADINFO, id.thread_handle, (&mut ti as *mut libc::proc_threadinfo).cast::<c_void>(), size) == size {
                    let mut name = std::ffi::CStr::from_ptr(ti.pth_name.as_ptr()).to_string_lossy().into_owned();
                    if name.is_empty() {
                        name = crate::unnamed();
                    }
                    out.insert(id.thread_id, (name, (ti.pth_user_time + ti.pth_system_time) / TICK_NS));
                }
            }
            mach2::mach_port::mach_port_deallocate(task(), port);
        }
        libc::vm_deallocate(task(), list as libc::vm_address_t, n as usize * std::mem::size_of::<libc::thread_act_t>());
    }
    out
}

/// Gives the load average (1, 5 and 15 minutes). Why: the LOAD line.
pub(crate) fn load() -> Option<[f64; 3]> {
    let mut l = [0f64; 3];
    // SAFETY: the buffer holds three values.
    (unsafe { libc::getloadavg(l.as_mut_ptr(), 3) } == 3).then_some(l)
}
