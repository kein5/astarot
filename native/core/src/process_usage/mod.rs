//! How much main memory (RAM) and processor time (CPU) this app uses now, for the resource
//! readout (#1924).
//!
//! Read only when a window asks ([`crate::controller`]'s `/get/data/resource_usage`), never on
//! a timer of its own. The app is this process and the processes it started, split by what they
//! do as the GPU memory is ([`crate::gpu_memory::Part`]): speech.cpp, the RVC worker and
//! everything else (this process with its local translation and chat reading, and the WebView).
//! Only numbers are read; no file, window or user name.
//!
//! - **RAM** is the memory each process holds in the main memory now. Linux: the proportional
//!   set size (`Pss` of `/proc/<pid>/smaps_rollup`), so that a library or a model file two
//!   processes map counts once, and the resident size (`VmRSS`) where that cannot be read.
//!   Windows: the private working set, which the Task Manager shows, and the working set before
//!   Windows 10 1809.
//! - **CPU** is the processor time each process has used since it started. Its share of the
//!   time that passed between two readings is worked out by [`cpu_percent`]; a process that
//!   started or ended between them is left out of that share, and a process is told by its id
//!   and when it started ([`ProcessId`]), so a later process given the same id is not taken for
//!   it. The share is of every logical processor the OS has online, whichever of them the app
//!   may run on ([`processors`]).
//! - **The main memory** in all: its size and how much of it every process uses now
//!   (`MemTotal` less `MemAvailable` on Linux, the physical memory less what is available on
//!   Windows).

use crate::gpu_memory::{AppUsage, Part, ProcessRow, app_processes};
use serde::Serialize;
use std::collections::HashMap;
use std::time::Duration;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

pub mod parse;

/// One of the app's processes across readings: its id and when it started, in the OS's own
/// units (clock ticks since the start of Linux, 100 ns since 1601 on Windows). An id the OS gives
/// again to a later process comes with another start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcessId {
    pub pid: u32,
    pub started: u64,
}

/// What one reading found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    /// The main memory each part of the app holds, in bytes.
    pub ram: AppUsage,
    /// The processor time each of the app's processes has used so far.
    pub cpu: HashMap<ProcessId, (Part, Duration)>,
    /// The number of logical processors the share of CPU is taken of.
    pub processors: u32,
    /// The main memory's size, in bytes; `None` when the OS does not tell.
    pub ram_size: Option<u64>,
    /// How much of the main memory every process uses now, in bytes.
    pub ram_used: Option<u64>,
}

/// Why the app's processes could not be read; the answer's `state` says it (#1796).
pub use crate::gpu_memory::{FAILED, UNSUPPORTED, Unread};

/// Reads the app's processes once.
pub type Reader = std::sync::Arc<dyn Fn() -> Result<Sample, Unread> + Send + Sync>;

/// The reader for this OS.
pub fn native_reader() -> Reader {
    std::sync::Arc::new(|| read_from(std::process::id()))
}

#[cfg(target_os = "linux")]
fn read_from(root: u32) -> Result<Sample, Unread> {
    linux::read(root)
}

#[cfg(windows)]
fn read_from(root: u32) -> Result<Sample, Unread> {
    windows::read(root)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn read_from(_root: u32) -> Result<Sample, Unread> {
    Err(UNSUPPORTED)
}

/// The app's processes in `rows`, below `root`: what [`Sample`] counts.
pub fn app_of(rows: &[ProcessRow], root: u32) -> HashMap<u32, Part> {
    app_processes(rows, root)
}

/// The number of logical processors the OS has online, at least 1. Not the ones this process may
/// run on (`std::thread::available_parallelism` counts those on Linux): the share is of the PC's
/// processors.
#[cfg(target_os = "linux")]
pub fn processors() -> u32 {
    // SAFETY: sysconf only reads a value of the system.
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    u32::try_from(online).ok().filter(|count| *count > 0).unwrap_or(1)
}

/// The number of logical processors the OS has online in every processor group, at least 1.
#[cfg(windows)]
pub fn processors() -> u32 {
    use ::windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
    // SAFETY: the call only reads a value of the system.
    unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn processors() -> u32 {
    std::thread::available_parallelism().map_or(1, |count| u32::try_from(count.get()).unwrap_or(u32::MAX))
}

/// The app's share of the processors for each part, in percent of all of them: 100 is every
/// processor busy for the whole time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct CpuShare {
    pub speech: f64,
    pub conversion: f64,
    pub other: f64,
}

impl CpuShare {
    pub fn total(&self) -> f64 {
        self.speech + self.conversion + self.other
    }
}

/// The share between two readings, `elapsed` apart; `None` when no time passed. A process counts
/// only when both readings have it: one that started or ended between them would count the time
/// before the first reading or lose its last part. Each process is read at its own moment within
/// a reading, so the time between two readings of one process can differ a little from
/// `elapsed`; no part, and not all of them together, comes to more than every processor.
pub fn cpu_percent(before: &Sample, after: &Sample, elapsed: Duration) -> Option<CpuShare> {
    let processors = after.processors.max(1);
    let whole = elapsed.as_secs_f64() * f64::from(processors);
    if whole <= 0.0 {
        return None;
    }
    let mut share = CpuShare::default();
    for (process, (part, used)) in &after.cpu {
        // A process id taken again by another process between the readings has another start,
        // and its time is not the time between them.
        let Some((earlier_part, earlier)) = before.cpu.get(process) else { continue };
        // A process that ran another program in its place may be another part now.
        if earlier_part != part || used < earlier {
            continue;
        }
        // A process cannot use more than every processor for the whole time; a clock that
        // moved in steps is held to that.
        let percent = ((*used - *earlier).as_secs_f64() / whole * 100.0).min(100.0);
        let slot = match part {
            Part::Speech => &mut share.speech,
            Part::Conversion => &mut share.conversion,
            Part::Other => &mut share.other,
        };
        *slot = (*slot + percent).min(100.0);
    }
    let total = share.total();
    if total > 100.0 {
        let scale = 100.0 / total;
        share = CpuShare { speech: share.speech * scale, conversion: share.conversion * scale, other: share.other * scale };
    }
    Some(share)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(processors: u32, cpu: &[(u32, Part, u64)]) -> Sample {
        started(processors, &cpu.iter().map(|(pid, part, ms)| (*pid, 0, *part, *ms)).collect::<Vec<_>>())
    }

    /// As [`sample`], each process with when it started.
    fn started(processors: u32, cpu: &[(u32, u64, Part, u64)]) -> Sample {
        Sample {
            cpu: cpu.iter().map(|(pid, started, part, ms)| (ProcessId { pid: *pid, started: *started }, (*part, Duration::from_millis(*ms)))).collect(),
            processors,
            ..Sample::default()
        }
    }

    #[test]
    fn the_share_is_of_every_processor_over_the_time_between_readings() {
        // Four processors, two seconds: 8 s of processor time in all.
        let before = sample(4, &[(1, Part::Other, 1000), (2, Part::Speech, 5000)]);
        let after = sample(4, &[(1, Part::Other, 1400), (2, Part::Speech, 7000)]);
        let share = cpu_percent(&before, &after, Duration::from_secs(2)).unwrap();
        assert_eq!(share, CpuShare { speech: 25.0, conversion: 0.0, other: 5.0 });
        assert_eq!(share.total(), 30.0);
    }

    #[test]
    fn a_process_that_started_or_ended_between_the_readings_is_left_out() {
        let before = sample(2, &[(1, Part::Other, 100), (3, Part::Conversion, 900)]);
        // 3 ended; 4 started with a second of its own already.
        let after = sample(2, &[(1, Part::Other, 300), (4, Part::Conversion, 1000)]);
        let share = cpu_percent(&before, &after, Duration::from_secs(1)).unwrap();
        assert_eq!(share, CpuShare { speech: 0.0, conversion: 0.0, other: 10.0 });
    }

    #[test]
    fn a_process_id_taken_again_is_not_the_same_process() {
        // Id 5 was speech.cpp, and is now another of the app's processes with less time.
        let before = sample(1, &[(5, Part::Speech, 4000)]);
        let after = sample(1, &[(5, Part::Speech, 10)]);
        assert_eq!(cpu_percent(&before, &after, Duration::from_secs(1)).unwrap(), CpuShare::default());
        let changed = sample(1, &[(5, Part::Other, 4500)]);
        assert_eq!(cpu_percent(&before, &changed, Duration::from_secs(1)).unwrap(), CpuShare::default());
        // A later speech.cpp with the same id and more time than the first had: its start tells.
        let first = started(4, &[(5, 100, Part::Speech, 4000)]);
        let later = started(4, &[(5, 900, Part::Speech, 5000)]);
        assert_eq!(cpu_percent(&first, &later, Duration::from_secs(2)).unwrap(), CpuShare::default());
        let same = started(4, &[(5, 100, Part::Speech, 5000)]);
        assert_eq!(cpu_percent(&first, &same, Duration::from_secs(2)).unwrap().speech, 12.5);
    }

    #[test]
    fn processes_read_at_their_own_moments_come_to_no_more_than_every_processor() {
        // One processor, two seconds; each process was read a little apart from the other, so
        // their times add up to more than the two seconds. The share keeps their ratio.
        let before = sample(1, &[(1, Part::Speech, 0), (2, Part::Other, 1000)]);
        let after = sample(1, &[(1, Part::Speech, 1000), (2, Part::Other, 2500)]);
        let share = cpu_percent(&before, &after, Duration::from_secs(2)).unwrap();
        assert_eq!(share.total(), 100.0);
        assert!((share.speech / share.other - 1000.0 / 1500.0).abs() < 1e-9, "{share:?}");
    }

    #[test]
    fn the_processors_are_those_online() {
        assert!(processors() >= 1);
    }

    #[test]
    fn no_time_between_the_readings_gives_no_share_and_a_part_stays_within_all_processors() {
        let before = sample(1, &[(1, Part::Other, 0)]);
        let after = sample(1, &[(1, Part::Other, 3000)]);
        assert_eq!(cpu_percent(&before, &after, Duration::ZERO), None);
        assert_eq!(cpu_percent(&before, &after, Duration::from_secs(1)).unwrap().other, 100.0);
        // No processor count read: taken as one.
        assert_eq!(cpu_percent(&sample(0, &[(1, Part::Other, 0)]), &sample(0, &[(1, Part::Other, 500)]), Duration::from_secs(1)).unwrap().other, 50.0);
    }

    /// Reads this computer's process tree and prints it with the time it took:
    /// `cargo test --lib process_usage -- --ignored --nocapture`. `PROCESS_USAGE_ROOT=<pid>`
    /// counts another process tree as the app.
    #[test]
    #[ignore = "reads the real processes"]
    fn reads_this_computer() {
        let root = std::env::var("PROCESS_USAGE_ROOT").ok().and_then(|pid| pid.parse().ok()).unwrap_or_else(std::process::id);
        let mut last: Option<(std::time::Instant, Sample)> = None;
        for _ in 0..3 {
            let started = std::time::Instant::now();
            let reading = read_from(root);
            let took = started.elapsed();
            if let Ok(sample) = &reading {
                println!("ram {:?} size {:?} used {:?} processes {} in {took:?}", sample.ram, sample.ram_size, sample.ram_used, sample.cpu.len());
                if let Some((at, before)) = &last {
                    println!("cpu {:?}", cpu_percent(before, sample, at.elapsed()));
                }
                last = Some((std::time::Instant::now(), sample.clone()));
            } else {
                println!("{reading:?} in {took:?}");
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}
