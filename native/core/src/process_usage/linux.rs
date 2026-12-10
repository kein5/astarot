//! Linux: the app's processes from `/proc`.

use super::{FAILED, ProcessId, Sample, Unread, app_of, parse, processors};
use std::fs;
use std::time::Duration;

/// The length of a clock tick, which `/proc/<pid>/stat` counts processor time in, in nanoseconds.
fn tick_nanos() -> u64 {
    // SAFETY: sysconf only reads a value of the system.
    let per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    let per_second = u64::try_from(per_second).ok().filter(|ticks| *ticks > 0).unwrap_or(100);
    1_000_000_000 / per_second
}

/// The main memory a process holds: its proportional set size, else its resident size. `None`
/// when it ended meanwhile.
fn memory(pid: u32) -> Option<u64> {
    fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
        .ok()
        .and_then(|text| parse::pss(&text))
        .or_else(|| fs::read_to_string(format!("/proc/{pid}/status")).ok().and_then(|text| parse::rss(&text)))
}

pub(super) fn read(root: u32) -> Result<Sample, Unread> {
    let rows = crate::gpu_memory::process_rows();
    if rows.is_empty() {
        return Err(FAILED);
    }
    let tick = tick_nanos();
    let mut sample = Sample { processors: processors(), ..Sample::default() };
    for (pid, part) in app_of(&rows, root) {
        if let Some(bytes) = memory(pid) {
            sample.ram.add(part, bytes);
        }
        let times = fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|text| parse::proc_stat_times(&text));
        if let Some((ticks, started)) = times {
            sample.cpu.insert(ProcessId { pid, started }, (part, Duration::from_nanos(ticks.saturating_mul(tick))));
        }
    }
    (sample.ram_size, sample.ram_used) = fs::read_to_string("/proc/meminfo").map_or((None, None), |text| parse::meminfo(&text));
    Ok(sample)
}
