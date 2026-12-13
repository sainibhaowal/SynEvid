//! Process resource counters for Phase 10 sample records (P10-10).
//!
//! - Windows: `GetProcessTimes` (kernel+user CPU) and `GetProcessMemoryInfo`
//!   (`PeakWorkingSetSize`, the OS-reported high-water mark) via psapi/kernel32.
//! - Linux: `/proc/self/stat` utime+stime ticks and `/proc/self/status` VmHWM.
//! - Everything else: explicit `None` → recorded as `not measured`, never faked.
//!
//! Std-only FFI (no new dependencies). All counters are process-wide peaks or
//! cumulative totals; callers compute deltas around the measured operation.

/// Ratified memory ceilings (spec section 4.4, 2026-12-13). Basis: measured
/// debug-profile peaks on the prep host (Intel i5-12450H, Windows) were
/// ~23 MiB (XS fixtures) and ~28 MiB (S fixtures). Ceilings carry >10x headroom
/// for CI-host and release-profile variance; they guard against order-of-
/// magnitude regressions (unbounded caches), not fine-grained tuning.
pub const CEILING_HWM_XS_BYTES: u64 = 256 * 1024 * 1024;
pub const CEILING_HWM_S_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResourceSnapshot {
    /// Cumulative process CPU time (user+kernel) in milliseconds.
    pub cpu_ms: Option<f64>,
    /// Peak working-set / RSS high-water mark in bytes.
    pub memory_high_water_bytes: Option<u64>,
}

impl ResourceSnapshot {
    pub fn cpu_delta_ms(&self, earlier: &ResourceSnapshot) -> Option<f64> {
        match (self.cpu_ms, earlier.cpu_ms) {
            (Some(now), Some(before)) => Some((now - before).max(0.0)),
            _ => None,
        }
    }
}

pub fn sample_resources() -> ResourceSnapshot {
    #[cfg(target_os = "windows")]
    {
        return windows::sample();
    }
    #[cfg(target_os = "linux")]
    {
        return linux::sample();
    }
    #[allow(unreachable_code)]
    ResourceSnapshot {
        cpu_ms: None,
        memory_high_water_bytes: None,
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use super::ResourceSnapshot;

    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(
            process: isize,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }

    #[link(name = "psapi")]
    extern "system" {
        fn GetProcessMemoryInfo(
            process: isize,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    fn filetime_ms(ft: &FileTime) -> f64 {
        // FILETIME ticks are 100ns units.
        (((ft.high as u64) << 32) | ft.low as u64) as f64 / 10_000.0
    }

    pub(super) fn sample() -> ResourceSnapshot {
        let process = unsafe { GetCurrentProcess() };
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        let cpu_ms = match unsafe {
            GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user)
        } {
            0 => None,
            _ => Some(filetime_ms(&kernel) + filetime_ms(&user)),
        };
        let mut counters = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        let hwm = match unsafe {
            GetProcessMemoryInfo(
                process,
                &mut counters,
                std::mem::size_of::<ProcessMemoryCounters>() as u32,
            )
        } {
            0 => None,
            _ => Some(counters.peak_working_set_size as u64),
        };
        ResourceSnapshot {
            cpu_ms,
            memory_high_water_bytes: hwm,
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::ResourceSnapshot;
    use std::fs;

    extern "C" {
        fn sysconf(name: i32) -> std::ffi::c_long;
    }

    pub(super) fn sample() -> ResourceSnapshot {
        let cpu_ms = fs::read_to_string("/proc/self/stat").ok().and_then(|stat| {
            // comm may contain spaces/parens; fields after the last ')' start at field 3.
            let after_comm = stat.rsplit(')').next()?;
            let fields: Vec<&str> = after_comm.split_whitespace().collect();
            // utime/stime are fields 14/15 overall = indices 11/12 after comm.
            let utime: u64 = fields.get(11)?.parse().ok()?;
            let stime: u64 = fields.get(12)?.parse().ok()?;
            // _SC_CLK_TCK == 2 on Linux/glibc.
            let ticks = unsafe { sysconf(2) };
            if ticks <= 0 {
                return None;
            }
            Some((utime + stime) as f64 * 1000.0 / ticks as f64)
        });
        let hwm = fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status.lines().find_map(|line| {
                    line.strip_prefix("VmHWM:")?
                        .trim()
                        .strip_suffix(" kB")?
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .map(|kb| kb * 1024)
                })
            });
        ResourceSnapshot {
            cpu_ms,
            memory_high_water_bytes: hwm,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_shape_is_honest_on_this_platform() {
        let snap = sample_resources();
        // Windows CI/dev and Linux CI must produce real counters; other OSes
        // legitimately report None (recorded as not measured, never faked).
        if cfg!(any(target_os = "windows", target_os = "linux")) {
            assert!(snap.cpu_ms.is_some(), "cpu counter must exist: {snap:?}");
            assert!(
                snap.memory_high_water_bytes.is_some(),
                "hwm counter must exist: {snap:?}"
            );
            assert!(snap.cpu_ms.expect("cpu") >= 0.0);
            assert!(snap.memory_high_water_bytes.expect("hwm") > 0);
        }
        let later = sample_resources();
        if let (Some(a), Some(b)) = (snap.cpu_ms, later.cpu_ms) {
            assert!(b >= a, "cumulative cpu must not go backwards");
        }
        if let (Some(a), Some(b)) = (snap.memory_high_water_bytes, later.memory_high_water_bytes) {
            assert!(b >= a, "high-water mark must not go backwards");
        }
    }
}
