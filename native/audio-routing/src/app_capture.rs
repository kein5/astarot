//! Application-scoped speaker capture types, identity matching and process tree resolution.
//!
//! Persistent workflow settings identify a target application by its canonical executable name
//! rather than an ephemeral process ID (PID). At capture time, the platform backend resolves the
//! executable to the active process tree (Windows WASAPI process loopback) or playback stream
//! (Linux PipeWire), waiting silently while the application is absent and reattaching across
//! restarts.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// Maximum characters accepted for a saved executable name or display label.
pub const MAX_APP_CHARS: usize = 256;

/// Persistent target application stored on a `core.speaker` node.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpeakerApp {
    /// Canonical executable basename (for example `"VRChat.exe"` on Windows or `"firefox"` on Linux).
    pub executable: String,
    /// Human-readable display label (for example `"VRChat"` or `"Firefox"`).
    pub label: String,
}

impl SpeakerApp {
    /// Builds a validated [`SpeakerApp`], normalizing `executable` to its basename.
    pub fn new(executable: &str, label: &str) -> Option<Self> {
        let executable = normalize_executable(executable)?;
        let label = sanitize_label(label)?;
        Some(Self { executable, label })
    }

    /// Display text for the UI: `label` when non-empty, otherwise `executable`.
    pub fn display_label(&self) -> &str {
        if self.label.is_empty() { &self.executable } else { &self.label }
    }

    /// Whether the stored fields satisfy the persistence contract.
    pub fn is_valid(&self) -> bool {
        normalize_executable(&self.executable).as_deref() == Some(self.executable.as_str())
            && sanitize_label(&self.label).as_deref() == Some(self.label.as_str())
    }
}

/// One currently discoverable audio-producing application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningAudioApp {
    pub executable: String,
    pub label: String,
    /// Number of active audio sessions or playback streams currently seen for this app.
    pub active_streams: usize,
}

impl RunningAudioApp {
    pub fn display_label(&self) -> &str {
        if self.label.is_empty() { &self.executable } else { &self.label }
    }
}

/// Explicit live state of a per-application speaker capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AppCaptureState {
    /// Target application is not running or has no active playback stream yet;
    /// silence is delivered while polling for launch or restart.
    WaitingForApp = 0,
    /// Actively capturing audio from the target application.
    Capturing = 1,
}

impl AppCaptureState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WaitingForApp => "waiting_for_app",
            Self::Capturing => "capturing",
        }
    }

    fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Capturing,
            _ => Self::WaitingForApp,
        }
    }
}

/// Lock-free state cell shared between a per-app capture worker and its caller.
#[derive(Clone, Debug)]
pub struct AppCaptureStatus(Arc<AtomicU8>);

impl AppCaptureStatus {
    pub fn new(initial: AppCaptureState) -> Self {
        Self(Arc::new(AtomicU8::new(initial as u8)))
    }

    pub fn get(&self) -> AppCaptureState {
        AppCaptureState::from_u8(self.0.load(Ordering::Acquire))
    }

    pub fn set(&self, state: AppCaptureState) {
        self.0.store(state as u8, Ordering::Release);
    }

    pub fn waiting_for_app(&self) -> bool {
        self.get() == AppCaptureState::WaitingForApp
    }
}

impl Default for AppCaptureStatus {
    fn default() -> Self {
        Self::new(AppCaptureState::WaitingForApp)
    }
}

/// Normalizes a raw executable name or path into a safe, non-empty basename.
///
/// Rejects empty strings, control characters, NUL bytes, path traversal components (`"."`, `".."`),
/// and values longer than [`MAX_APP_CHARS`].
pub fn normalize_executable(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed).trim();
    if base.is_empty()
        || base == "."
        || base == ".."
        || base.chars().count() > MAX_APP_CHARS
        || base.chars().any(char::is_control)
    {
        return None;
    }
    Some(base.to_owned())
}

/// Validates and trims an optional human-readable display label.
pub fn sanitize_label(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_APP_CHARS || trimmed.chars().any(char::is_control) {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Friendly fallback label derived from an executable basename (strips trailing `.exe` on Windows-like names).
pub fn label_from_executable(executable: &str) -> String {
    let base = normalize_executable(executable).unwrap_or_else(|| executable.trim().to_owned());
    if let Some(stem) = base.strip_suffix(".exe").or_else(|| base.strip_suffix(".EXE"))
        && !stem.is_empty()
    {
        return stem.to_owned();
    }
    base
}

/// Whether `candidate` matches a saved `target` executable name.
///
/// When `case_insensitive` is true (Windows), comparison is ASCII case-insensitive and also
/// matches when one side omits a `.exe` suffix (for example `"VRChat"` matching `"VRChat.exe"`).
pub fn matches_executable(target: &str, candidate: &str, case_insensitive: bool) -> bool {
    let Some(target) = normalize_executable(target) else {
        return false;
    };
    let Some(candidate) = normalize_executable(candidate) else {
        return false;
    };
    if !case_insensitive {
        return target == candidate;
    }
    let t = target.to_ascii_lowercase();
    let c = candidate.to_ascii_lowercase();
    if t == c {
        return true;
    }
    let t_stem = t.strip_suffix(".exe").unwrap_or(&t);
    let c_stem = c.strip_suffix(".exe").unwrap_or(&c);
    !t_stem.is_empty() && t_stem == c_stem && (t.ends_with(".exe") != c.ends_with(".exe"))
}

/// Deduplicates discovered audio applications by executable name and sorts them deterministically.
pub fn deduplicate_apps(raw: Vec<RunningAudioApp>, case_insensitive: bool) -> Vec<RunningAudioApp> {
    let mut by_key: BTreeMap<String, RunningAudioApp> = BTreeMap::new();
    for entry in raw {
        let Some(executable) = normalize_executable(&entry.executable) else {
            continue;
        };
        let label = sanitize_label(&entry.label).unwrap_or_default();
        let key = if case_insensitive { executable.to_ascii_lowercase() } else { executable.clone() };
        match by_key.get_mut(&key) {
            Some(existing) => {
                existing.active_streams = existing.active_streams.saturating_add(entry.active_streams.max(1));
                let fallback = label_from_executable(&existing.executable);
                let is_fallback = existing.label.is_empty()
                    || existing.label.eq_ignore_ascii_case(&existing.executable)
                    || existing.label.eq_ignore_ascii_case(&fallback);
                if is_fallback && !label.is_empty() {
                    existing.label = label;
                }
            }
            None => {
                let label = if label.is_empty() { label_from_executable(&executable) } else { label };
                by_key.insert(
                    key,
                    RunningAudioApp {
                        executable,
                        label,
                        active_streams: entry.active_streams.max(1),
                    },
                );
            }
        }
    }
    let mut list: Vec<RunningAudioApp> = by_key.into_values().collect();
    list.sort_by(|a, b| {
        a.display_label()
            .to_ascii_lowercase()
            .cmp(&b.display_label().to_ascii_lowercase())
            .then_with(|| a.executable.to_ascii_lowercase().cmp(&b.executable.to_ascii_lowercase()))
    });
    list
}

/// One OS process entry used for pure process-tree root resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub parent_pid: u32,
    pub executable: String,
}

/// Resolves the best process-tree root PID for `target_executable` on a Windows-style process table.
///
/// Windows `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE` captures the target PID and all of
/// its descendant processes. For multi-process applications (such as browsers or Electron apps
/// where audio plays from a child utility process), walking up to the topmost ancestor sharing the
/// same executable name ensures the whole application tree is captured even if a child process
/// restarts.
///
/// Selection rules:
/// 1. Excludes `own_pid` and PID 0 so ASTAROT never captures itself or the idle process.
/// 2. Matches processes by `matches_executable(..., true)`.
/// 3. Maps each matching process to its topmost same-executable ancestor (guarding against cycles).
/// 4. Prefers a root tree that currently owns an active audio session in `audio_session_pids`.
/// 5. Breaks ties by lowest root PID for determinism.
pub fn resolve_target_pid(
    processes: &[ProcessEntry],
    audio_session_pids: &[u32],
    target_executable: &str,
    own_pid: u32,
) -> Option<u32> {
    let mut matching: HashMap<u32, u32> = HashMap::new();
    for proc in processes {
        if proc.pid == 0 || proc.pid == own_pid {
            continue;
        }
        if matches_executable(target_executable, &proc.executable, true) {
            matching.insert(proc.pid, proc.parent_pid);
        }
    }
    if matching.is_empty() {
        return None;
    }

    let root_of = |start: u32| -> u32 {
        let mut current = start;
        let mut visited = HashSet::new();
        visited.insert(current);
        while let Some(&parent) = matching.get(&current) {
            if parent == 0 || !matching.contains_key(&parent) || !visited.insert(parent) {
                break;
            }
            current = parent;
        }
        current
    };

    let audio_set: HashSet<u32> = audio_session_pids.iter().copied().collect();
    let mut roots_with_audio: Vec<u32> = Vec::new();
    let mut all_roots: Vec<u32> = Vec::new();

    for &pid in matching.keys() {
        let root = root_of(pid);
        all_roots.push(root);
        if audio_set.contains(&pid) {
            roots_with_audio.push(root);
        }
    }

    roots_with_audio.into_iter().min().or_else(|| all_roots.into_iter().min())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_executable_extracts_basename_and_rejects_invalid_values() {
        assert_eq!(normalize_executable("VRChat.exe").as_deref(), Some("VRChat.exe"));
        assert_eq!(normalize_executable(r"C:\Program Files\VRChat\VRChat.exe").as_deref(), Some("VRChat.exe"));
        assert_eq!(normalize_executable("/usr/lib/firefox/firefox").as_deref(), Some("firefox"));
        assert_eq!(normalize_executable("  Discord.exe  ").as_deref(), Some("Discord.exe"));
        for bad in ["", "   ", ".", "..", "a\nb.exe", "a\0b.exe", &"x".repeat(MAX_APP_CHARS + 1)] {
            assert_eq!(normalize_executable(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn matches_executable_handles_case_and_exe_suffix() {
        assert!(matches_executable("VRChat.exe", "vrchat.exe", true));
        assert!(matches_executable("VRChat", "VRChat.exe", true));
        assert!(matches_executable("VRChat.exe", "vrchat", true));
        assert!(!matches_executable("VRChat.exe", "VRChatHelper.exe", true));
        assert!(!matches_executable("Firefox", "firefox", false));
        assert!(matches_executable("firefox", "firefox", false));
    }

    #[test]
    fn deduplicate_apps_merges_streams_and_sorts_by_label() {
        let apps = deduplicate_apps(
            vec![
                RunningAudioApp { executable: "chrome.exe".into(), label: "".into(), active_streams: 1 },
                RunningAudioApp { executable: "Chrome.exe".into(), label: "Google Chrome".into(), active_streams: 2 },
                RunningAudioApp { executable: "VRChat.exe".into(), label: "VRChat".into(), active_streams: 1 },
                RunningAudioApp { executable: "Discord.exe".into(), label: "Discord".into(), active_streams: 1 },
            ],
            true,
        );
        assert_eq!(
            apps,
            vec![
                RunningAudioApp { executable: "Discord.exe".into(), label: "Discord".into(), active_streams: 1 },
                RunningAudioApp { executable: "chrome.exe".into(), label: "Google Chrome".into(), active_streams: 3 },
                RunningAudioApp { executable: "VRChat.exe".into(), label: "VRChat".into(), active_streams: 1 },
            ]
        );
    }

    #[test]
    fn resolve_target_pid_walks_up_to_same_executable_root_and_prefers_audio_session() {
        let processes = vec![
            ProcessEntry { pid: 10, parent_pid: 1, executable: "explorer.exe".into() },
            // First Chrome tree (no active audio)
            ProcessEntry { pid: 100, parent_pid: 10, executable: "chrome.exe".into() },
            ProcessEntry { pid: 101, parent_pid: 100, executable: "chrome.exe".into() },
            // Second Chrome tree (child 202 has active audio session)
            ProcessEntry { pid: 200, parent_pid: 10, executable: "chrome.exe".into() },
            ProcessEntry { pid: 201, parent_pid: 200, executable: "chrome.exe".into() },
            ProcessEntry { pid: 202, parent_pid: 201, executable: "chrome.exe".into() },
            // Own process must be ignored even if matching
            ProcessEntry { pid: 50, parent_pid: 10, executable: "chrome.exe".into() },
        ];
        assert_eq!(resolve_target_pid(&processes, &[202], "Chrome.exe", 50), Some(200));
        // Without audio sessions, picks lowest non-self root PID
        assert_eq!(resolve_target_pid(&processes, &[], "Chrome.exe", 50), Some(100));
        // Absent app returns None
        assert_eq!(resolve_target_pid(&processes, &[202], "VRChat.exe", 50), None);
    }

    #[test]
    fn resolve_target_pid_handles_parent_pid_cycles_without_hanging() {
        let processes = vec![
            ProcessEntry { pid: 10, parent_pid: 20, executable: "app.exe".into() },
            ProcessEntry { pid: 20, parent_pid: 10, executable: "app.exe".into() },
        ];
        let resolved = resolve_target_pid(&processes, &[20], "app.exe", 999);
        assert!(matches!(resolved, Some(10 | 20)));
    }

    #[test]
    fn app_capture_status_tracks_transitions() {
        let status = AppCaptureStatus::default();
        assert_eq!(status.get(), AppCaptureState::WaitingForApp);
        assert!(status.waiting_for_app());
        status.set(AppCaptureState::Capturing);
        assert_eq!(status.get(), AppCaptureState::Capturing);
        assert!(!status.waiting_for_app());
    }
}
