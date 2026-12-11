//! How much GPU memory (VRAM) each GPU and this app use now, for the flow panel (#448).
//!
//! Read only when the panel asks ([`crate::controller`]'s `/get/data/gpu_memory`), never on a
//! timer of its own. The app's share is summed over this process and the processes it
//! started, split by what they do: speech.cpp (recognition and speech), the RVC worker (voice
//! conversion) and everything else (this process with its local translation and chat reading,
//! and the WebView). Only numbers and the GPUs' names are read; no file, window or user name.
//!
//! - Windows: the adapters and their dedicated memory from DXGI, the usage from the
//!   performance counters `GPU Adapter Memory` and `GPU Process Memory` (`Dedicated Usage`).
//! - Linux: NVIDIA through `nvidia-smi`; other GPUs that report VRAM through the DRM driver
//!   (`mem_info_vram_*` in sysfs, and `drm-memory-vram` in each process's fdinfo).
//!
//! Whether a GPU is integrated is what its driver reports where it reports it ([`Gpu::integrated`]):
//! DXCore's `IsIntegrated` on Windows, amdgpu's APU sensor on Linux. An integrated GPU can hold
//! gigabytes of the main memory as its own (an AMD APU set to 2 GiB in the firmware), so its size
//! alone does not tell.

use serde::Serialize;
use std::collections::HashMap;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

pub mod parse;

/// What a process of the app does, as far as its memory is told apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// speech.cpp: speech recognition and speech synthesis.
    Speech,
    /// The RVC worker: voice conversion.
    Conversion,
    /// This process (local translation, chat reading) and the WebView.
    Other,
}

/// The app's share of one GPU's memory, in bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AppUsage {
    pub speech: u64,
    pub conversion: u64,
    pub other: u64,
}

impl AppUsage {
    pub fn add(&mut self, part: Part, bytes: u64) {
        let slot = match part {
            Part::Speech => &mut self.speech,
            Part::Conversion => &mut self.conversion,
            Part::Other => &mut self.other,
        };
        *slot = slot.saturating_add(bytes);
    }

    pub fn total(&self) -> u64 {
        self.speech.saturating_add(self.conversion).saturating_add(self.other)
    }
}

/// One GPU. `total` and `used` are the whole GPU's dedicated memory, `None` when the driver
/// does not tell; `app` is this app's part of `used`. `app_shared` is the system memory the
/// app's processes use through this GPU (Windows only, else `None`): an integrated GPU has
/// little or no memory of its own and works there instead. `integrated` says whether the GPU is
/// part of the processor, working in the main memory, as [`integrated`] decides it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gpu {
    pub name: String,
    pub total: Option<u64>,
    pub used: Option<u64>,
    pub app: AppUsage,
    pub app_shared: Option<u64>,
    pub integrated: bool,
}

/// A GPU with less memory of its own than this, or with none known, counts as integrated when
/// its driver does not say what it is. A separate GPU with less is not watched either
/// ([`largest_separate`]).
pub const INTEGRATED_BELOW: u64 = 1 << 30;

/// Whether a GPU is integrated: as its driver reports it (`reported`), else by its own memory
/// (`total`), less than [`INTEGRATED_BELOW`] or none known.
pub fn integrated(reported: Option<bool>, total: Option<u64>) -> bool {
    reported.unwrap_or_else(|| total.is_none_or(|total| total < INTEGRATED_BELOW))
}

/// The separate GPU with the most memory of its own: the GPU the resource readout shows and
/// safe mode draws its line for, as the bundled servers choose it for `auto`. `None` when every
/// GPU is integrated or of a size not known. A separate GPU with less than [`INTEGRATED_BELOW`]
/// of its own is left out, as when the size alone told GPUs apart: safe mode counts a server's
/// `auto` on the separate GPU until a start shows otherwise, and such a GPU's line is 0 after
/// what is left for VRChat, so it would hold every switch whose model is measured.
pub fn largest_separate(gpus: &[Gpu]) -> Option<&Gpu> {
    gpus.iter().filter(|gpu| !gpu.integrated && gpu.total.is_some_and(|total| total >= INTEGRATED_BELOW)).max_by_key(|gpu| gpu.total)
}

/// Reads every GPU once. `Err` says why it could not: [`UNSUPPORTED`] where nothing can be read
/// on this OS, [`FAILED`] when the reading failed.
pub type Reader = std::sync::Arc<dyn Fn() -> Result<Vec<Gpu>, Unread> + Send + Sync>;

/// Why the GPUs could not be read. Neither reaches the UI as a code: the answer's `state` says
/// `unsupported` or `failed` (#1796).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    Unsupported,
    Failed,
}

pub const UNSUPPORTED: Unread = Unread::Unsupported;
pub const FAILED: Unread = Unread::Failed;

/// Every running process with its parent and executable, read from the OS: `/proc` on Linux,
/// a process snapshot on Windows; none elsewhere. The resource readout counts the app's
/// processes from the same list ([`crate::process_usage`], #1924).
pub fn process_rows() -> Vec<ProcessRow> {
    #[cfg(target_os = "linux")]
    return linux::processes();
    #[cfg(windows)]
    return windows::processes();
    #[cfg(not(any(windows, target_os = "linux")))]
    Vec::new()
}

/// The reader for this OS.
pub fn native_reader() -> Reader {
    std::sync::Arc::new(|| read_from(std::process::id()))
}

/// Reads the GPUs, counting `root` and the processes below it as the app.
#[cfg(windows)]
fn read_from(root: u32) -> Result<Vec<Gpu>, Unread> {
    windows::read(root)
}

#[cfg(target_os = "linux")]
fn read_from(root: u32) -> Result<Vec<Gpu>, Unread> {
    linux::read(root)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn read_from(_root: u32) -> Result<Vec<Gpu>, Unread> {
    Err(UNSUPPORTED)
}

/// What a process does, from its executable's name (`speech.exe`, `astarot-rvc-worker`).
pub fn part_of(executable: &str) -> Part {
    let name = executable.rsplit(['/', '\\']).next().unwrap_or(executable).to_ascii_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    match stem {
        "speech" => Part::Speech,
        // Linux cuts a process's name in `/proc/<pid>/stat` to 15 bytes: the worker is
        // `astarot-rvc-wor` there.
        "astarot-rvc-worker" | "astarot-rvc-wor" => Part::Conversion,
        _ => Part::Other,
    }
}

/// One running process: its id, its parent's and its executable's name.
#[derive(Clone, Debug)]
pub struct ProcessRow {
    pub pid: u32,
    pub parent: u32,
    pub executable: String,
}

/// The app's processes: `root` and every process below it, each with its [`Part`]. The root
/// is always [`Part::Other`] (it is this process).
pub fn app_processes(rows: &[ProcessRow], root: u32) -> HashMap<u32, Part> {
    let mut children: HashMap<u32, Vec<&ProcessRow>> = HashMap::new();
    for row in rows {
        // A process whose parent id is its own (the idle process) would loop.
        if row.pid != row.parent {
            children.entry(row.parent).or_default().push(row);
        }
    }
    let mut found = HashMap::from([(root, Part::Other)]);
    let mut stack = vec![root];
    while let Some(pid) = stack.pop() {
        for child in children.get(&pid).map(Vec::as_slice).unwrap_or_default() {
            if found.contains_key(&child.pid) {
                continue;
            }
            found.insert(child.pid, part_of(&child.executable));
            stack.push(child.pid);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pid: u32, parent: u32, executable: &str) -> ProcessRow {
        ProcessRow { pid, parent, executable: executable.into() }
    }

    #[test]
    fn processes_are_told_apart_by_their_executable() {
        assert_eq!(part_of("speech.exe"), Part::Speech);
        assert_eq!(part_of("SPEECH.EXE"), Part::Speech);
        assert_eq!(part_of("/opt/astarot/build/speechcpp/speech"), Part::Speech);
        assert_eq!(part_of(r"C:\app\build\astarot-rvc-worker.exe"), Part::Conversion);
        assert_eq!(part_of("astarot-rvc-worker"), Part::Conversion);
        // As Linux names it in /proc/<pid>/stat, cut to 15 bytes.
        assert_eq!(part_of("astarot-rvc-wor"), Part::Conversion);
        assert_eq!(part_of("msedgewebview2.exe"), Part::Other);
        assert_eq!(part_of("speech-helper"), Part::Other);
    }

    #[test]
    fn the_app_is_its_process_and_everything_it_started() {
        let rows = [
            row(0, 0, "System Idle Process"),
            row(10, 1, "explorer.exe"),
            row(100, 10, "astarot.exe"),
            row(101, 100, "speech.exe"),
            row(102, 100, "astarot-rvc-worker.exe"),
            row(103, 100, "msedgewebview2.exe"),
            row(104, 103, "msedgewebview2.exe"),
            row(200, 10, "speech.exe"),
        ];
        let app = app_processes(&rows, 100);
        assert_eq!(app.len(), 5);
        assert_eq!(app[&100], Part::Other);
        assert_eq!(app[&101], Part::Speech);
        assert_eq!(app[&102], Part::Conversion);
        assert_eq!(app[&104], Part::Other);
        assert!(!app.contains_key(&200), "another app's speech.cpp is not ours");
        assert!(!app.contains_key(&10));
    }

    #[test]
    fn a_parent_loop_ends() {
        let rows = [row(100, 102, "astarot.exe"), row(101, 100, "speech.exe"), row(102, 101, "x")];
        let app = app_processes(&rows, 100);
        assert_eq!(app.len(), 3);
    }

    /// Reads the GPUs of the computer the test runs on and prints them, with the time it
    /// took: `cargo test --lib gpu_memory -- --ignored --nocapture`. `GPU_MEMORY_ROOT=<pid>`
    /// counts another process tree as the app, to see the per-process numbers.
    #[test]
    #[ignore = "reads the real GPUs"]
    fn reads_this_computer() {
        let root = std::env::var("GPU_MEMORY_ROOT").ok().and_then(|pid| pid.parse().ok()).unwrap_or_else(std::process::id);
        for _ in 0..3 {
            let started = std::time::Instant::now();
            let reading = read_from(root);
            println!("{:?} in {:?}", reading, started.elapsed());
        }
    }

    fn gpu(name: &str, total: Option<u64>, integrated: bool) -> Gpu {
        Gpu { name: name.into(), total, used: None, app: AppUsage::default(), app_shared: None, integrated }
    }

    #[test]
    fn a_gpu_is_integrated_as_its_driver_says_else_by_its_memory() {
        const GIB: u64 = 1 << 30;
        // What the driver reports wins over the size, either way.
        assert!(integrated(Some(true), Some(2 * GIB)), "an APU given 2 GiB in the firmware");
        assert!(!integrated(Some(false), Some(512 << 20)), "a small separate GPU");
        assert!(!integrated(Some(false), None));
        // Without a report, less than 1 GiB of its own, or none known, is integrated.
        assert!(integrated(None, Some(128 << 20)));
        assert!(integrated(None, Some(GIB - 1)));
        assert!(!integrated(None, Some(GIB)));
        assert!(integrated(None, None));
    }

    #[test]
    fn the_largest_separate_gpu_leaves_out_integrated_ones_whatever_their_size() {
        const GIB: u64 = 1 << 30;
        let gpus = [gpu("apu", Some(16 * GIB), true), gpu("small", Some(6 * GIB), false), gpu("big", Some(12 * GIB), false), gpu("unknown", None, false)];
        assert_eq!(largest_separate(&gpus).map(|gpu| gpu.name.as_str()), Some("big"));
        assert_eq!(largest_separate(&gpus[..1]), None, "an integrated GPU, however large, is never the one");
        assert_eq!(largest_separate(&gpus[3..]), None, "nor is one whose size is not known");
        // A separate GPU with less than 1 GiB of its own is left out, as when the size decided.
        let tiny = [gpu("tiny", Some(512 << 20), false), gpu("edge", Some(GIB), false)];
        assert_eq!(largest_separate(&tiny[..1]), None, "a separate GPU under 1 GiB is never the one");
        assert_eq!(largest_separate(&tiny).map(|gpu| gpu.name.as_str()), Some("edge"), "1 GiB is enough");
    }

    #[test]
    fn usage_adds_up_by_part() {
        let mut usage = AppUsage::default();
        usage.add(Part::Speech, 3);
        usage.add(Part::Speech, 4);
        usage.add(Part::Other, u64::MAX);
        usage.add(Part::Other, 1);
        assert_eq!((usage.speech, usage.conversion, usage.other), (7, 0, u64::MAX));
        assert_eq!(usage.total(), u64::MAX);
    }
}
