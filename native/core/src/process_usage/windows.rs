//! Windows: the app's processes from a process snapshot, each read through a handle that may
//! only query it.

use super::{FAILED, ProcessId, Sample, Unread, app_of, processors};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// A process handle, closed when dropped.
struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// The main memory a process holds: its private working set (Windows 10 1809 and later), else
/// its working set.
fn memory(process: &Process) -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    // SAFETY: `counters` is as large as `cb` says.
    if unsafe { K32GetProcessMemoryInfo(process.0, &mut counters as *mut _ as *mut PROCESS_MEMORY_COUNTERS, counters.cb) }.as_bool() {
        return Some(counters.PrivateWorkingSetSize as u64);
    }
    let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: as above, with the size of the older counters.
    unsafe { K32GetProcessMemoryInfo(process.0, &mut counters as *mut _ as *mut PROCESS_MEMORY_COUNTERS, counters.cb) }
        .as_bool()
        .then_some(counters.WorkingSetSize as u64)
}

/// 100-nanosecond intervals.
fn intervals(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// The processor time a process has used, in the kernel and in its own code, and when it was
/// created, in 100 ns intervals.
fn cpu_time(process: &Process) -> Option<(Duration, u64)> {
    let (mut created, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: each pointer is to a FILETIME of this frame.
    unsafe { GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    Some((Duration::from_nanos(intervals(kernel).saturating_add(intervals(user)).saturating_mul(100)), intervals(created)))
}

pub(super) fn read(root: u32) -> Result<Sample, Unread> {
    let rows = crate::gpu_memory::process_rows();
    if rows.is_empty() {
        return Err(FAILED);
    }
    let mut sample = Sample { processors: processors(), ..Sample::default() };
    for (pid, part) in app_of(&rows, root) {
        // A process that ended since the snapshot cannot be opened, and is not counted.
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { continue };
        let process = Process(handle);
        if let Some(bytes) = memory(&process) {
            sample.ram.add(part, bytes);
        }
        if let Some((time, started)) = cpu_time(&process) {
            sample.cpu.insert(ProcessId { pid, started }, (part, time));
        }
    }
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` is a MEMORYSTATUSEX with its length set, as the call requires.
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() && status.ullTotalPhys > 0 {
        sample.ram_size = Some(status.ullTotalPhys);
        sample.ram_used = Some(status.ullTotalPhys.saturating_sub(status.ullAvailPhys));
    }
    Ok(sample)
}
