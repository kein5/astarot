//! File and folder picker boundary.
//!
//! A picker never blocks the frame that asks for it. The caller files a [`PickRequest`] under a
//! [`DialogKey`] with [`DialogService::request`] and reads the [`DialogOutcome`] in a later frame
//! with [`DialogService::take_outcome`]. The window host sits on the other side: it takes the
//! request with [`DialogService::next_request`], shows the system dialog, and hands the result
//! back with [`DialogService::finish`].
//!
//! Yes/no questions are not here: the app asks them in its own window, not in a system box.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;

/// File extension filter for open/save dialogs. Extensions come without the dot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

impl FileFilter {
    pub fn new(name: impl Into<String>, extensions: &[&str]) -> Self {
        Self { name: name.into(), extensions: extensions.iter().map(|e| (*e).to_owned()).collect() }
    }
}

/// What the picker chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickKind {
    /// One file.
    File,
    /// One or more files.
    Files,
    /// One folder.
    Folder,
    /// Where to save, and under which name.
    Save,
}

/// Name of the window that owns pickers when the caller names none: the main window.
pub const MAIN_WINDOW_SCOPE: &str = "main";

/// Names one picker: the window that shows it and what it is for. The caller uses the same key
/// to ask and to read the answer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DialogKey {
    /// The window that shows the picker. Each window's host takes only its own requests, so the
    /// boundary works the same with one window or several.
    pub window: String,
    /// What the picker is for, such as `"model-folder"`.
    pub name: String,
}

impl DialogKey {
    /// A picker shown by the main window.
    pub fn new(name: impl Into<String>) -> Self {
        Self { window: MAIN_WINDOW_SCOPE.to_owned(), name: name.into() }
    }

    /// A picker shown by the window called `window`.
    pub fn in_window(window: impl Into<String>, name: impl Into<String>) -> Self {
        Self { window: window.into(), name: name.into() }
    }
}

/// What to show in the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickRequest {
    pub kind: PickKind,
    /// `None` leaves the title to the system.
    pub title: Option<String>,
    /// The folder the picker opens in. `None` leaves it to the system.
    pub initial_dir: Option<PathBuf>,
    /// The file name filled in when saving.
    pub file_name: Option<String>,
    /// Empty allows any file.
    pub filters: Vec<FileFilter>,
}

impl PickRequest {
    pub fn new(kind: PickKind) -> Self {
        Self { kind, title: None, initial_dir: None, file_name: None, filters: Vec::new() }
    }

    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    #[must_use]
    pub fn initial_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.initial_dir = Some(dir.into());
        self
    }

    #[must_use]
    pub fn file_name(mut self, name: impl Into<String>) -> Self {
        self.file_name = Some(name.into());
        self
    }

    #[must_use]
    pub fn filter(mut self, filter: FileFilter) -> Self {
        self.filters.push(filter);
        self
    }
}

/// How a picker closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogOutcome {
    /// The chosen paths: one, unless the request was [`PickKind::Files`].
    Picked(Vec<PathBuf>),
    /// Closed without choosing.
    Cancelled,
    /// The system could not show a picker.
    Unavailable,
}

/// Why a picker was not queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogRequestError {
    /// No host shows pickers here.
    Unavailable,
    /// A picker with this key is still waiting or open. Its answer comes first.
    AlreadyPending,
}

/// File and folder picker boundary. See the module documentation for the two sides.
pub trait DialogService: Send + Sync {
    /// Whether a host shows pickers. Where it does not, [`DialogService::request`] fails.
    fn is_available(&self) -> bool;

    /// Queues a picker. Returns at once; the answer comes through
    /// [`DialogService::take_outcome`] with the same key.
    fn request(&self, key: DialogKey, request: PickRequest) -> Result<(), DialogRequestError>;

    /// Whether the picker for `key` is waiting or open.
    fn is_pending(&self, key: &DialogKey) -> bool;

    /// Takes the answer for `key`, once. `None` while the picker is waiting or open, and when
    /// none was asked for.
    fn take_outcome(&self, key: &DialogKey) -> Option<DialogOutcome>;

    /// Host side: the next picker the window called `window` should show. The request stays
    /// pending until [`DialogService::finish`].
    fn next_request(&self, window: &str) -> Option<(DialogKey, PickRequest)>;

    /// Host side: records how the picker for `key` closed.
    fn finish(&self, key: &DialogKey, outcome: DialogOutcome);
}

#[derive(Debug, Default)]
struct Queue {
    waiting: VecDeque<(DialogKey, PickRequest)>,
    /// Taken by a host and on screen.
    open: Vec<DialogKey>,
    outcomes: HashMap<DialogKey, DialogOutcome>,
}

/// The picker queue between the UI and a window host. It shows nothing by itself: a host has to
/// take the requests, as `astarot_ui::dialogs::DialogPump` does with CPUI's file dialogs.
#[derive(Debug, Default)]
pub struct QueuedDialogs {
    queue: Mutex<Queue>,
}

impl QueuedDialogs {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        // The queue holds plain data, so a panic elsewhere leaves it usable.
        self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl DialogService for QueuedDialogs {
    fn is_available(&self) -> bool {
        true
    }

    fn request(&self, key: DialogKey, request: PickRequest) -> Result<(), DialogRequestError> {
        let mut queue = self.lock();
        if queue.open.contains(&key) || queue.waiting.iter().any(|(waiting, _)| *waiting == key) {
            return Err(DialogRequestError::AlreadyPending);
        }
        // An answer nobody read belongs to the earlier question, not to this one.
        queue.outcomes.remove(&key);
        queue.waiting.push_back((key, request));
        Ok(())
    }

    fn is_pending(&self, key: &DialogKey) -> bool {
        let queue = self.lock();
        queue.open.contains(key) || queue.waiting.iter().any(|(waiting, _)| waiting == key)
    }

    fn take_outcome(&self, key: &DialogKey) -> Option<DialogOutcome> {
        self.lock().outcomes.remove(key)
    }

    fn next_request(&self, window: &str) -> Option<(DialogKey, PickRequest)> {
        let mut queue = self.lock();
        let index = queue.waiting.iter().position(|(key, _)| key.window == window)?;
        let (key, request) = queue.waiting.remove(index)?;
        queue.open.push(key.clone());
        Some((key, request))
    }

    fn finish(&self, key: &DialogKey, outcome: DialogOutcome) {
        let mut queue = self.lock();
        let Some(index) = queue.open.iter().position(|open| open == key) else {
            // Not on screen: nothing asked for this answer.
            return;
        };
        queue.open.swap_remove(index);
        queue.outcomes.insert(key.clone(), outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_answered_in_a_later_step_and_only_once() {
        let dialogs = QueuedDialogs::new();
        let key = DialogKey::new("model-folder");
        dialogs.request(key.clone(), PickRequest::new(PickKind::Folder).title("Models")).unwrap();
        assert!(dialogs.is_pending(&key));
        assert_eq!(dialogs.take_outcome(&key), None, "no answer before the host shows it");

        let (taken, request) = dialogs.next_request(MAIN_WINDOW_SCOPE).unwrap();
        assert_eq!(taken, key);
        assert_eq!(request.kind, PickKind::Folder);
        assert_eq!(request.title.as_deref(), Some("Models"));
        assert!(dialogs.is_pending(&key), "still pending while it is on screen");
        assert_eq!(dialogs.next_request(MAIN_WINDOW_SCOPE), None, "handed out once");

        dialogs.finish(&key, DialogOutcome::Picked(vec![PathBuf::from("models")]));
        assert!(!dialogs.is_pending(&key));
        assert_eq!(dialogs.take_outcome(&key), Some(DialogOutcome::Picked(vec![PathBuf::from("models")])));
        assert_eq!(dialogs.take_outcome(&key), None, "the answer is read once");
    }

    #[test]
    fn the_same_key_cannot_be_asked_twice_until_it_is_answered() {
        let dialogs = QueuedDialogs::new();
        let key = DialogKey::new("import");
        dialogs.request(key.clone(), PickRequest::new(PickKind::File)).unwrap();
        assert_eq!(
            dialogs.request(key.clone(), PickRequest::new(PickKind::File)),
            Err(DialogRequestError::AlreadyPending)
        );
        dialogs.next_request(MAIN_WINDOW_SCOPE).unwrap();
        assert_eq!(
            dialogs.request(key.clone(), PickRequest::new(PickKind::File)),
            Err(DialogRequestError::AlreadyPending),
            "also while it is on screen"
        );
        dialogs.finish(&key, DialogOutcome::Cancelled);
        // Asking again drops the answer nobody read.
        dialogs.request(key.clone(), PickRequest::new(PickKind::File)).unwrap();
        assert_eq!(dialogs.take_outcome(&key), None);
    }

    #[test]
    fn each_window_takes_only_its_own_requests_in_order() {
        let dialogs = QueuedDialogs::new();
        let settings_a = DialogKey::in_window("settings", "a");
        let main = DialogKey::new("main-pick");
        let settings_b = DialogKey::in_window("settings", "b");
        for key in [&settings_a, &main, &settings_b] {
            dialogs.request(key.clone(), PickRequest::new(PickKind::File)).unwrap();
        }
        assert_eq!(dialogs.next_request(MAIN_WINDOW_SCOPE).unwrap().0, main);
        assert_eq!(dialogs.next_request("settings").unwrap().0, settings_a);
        assert_eq!(dialogs.next_request("settings").unwrap().0, settings_b);
        assert_eq!(dialogs.next_request("settings"), None);
    }

    #[test]
    fn an_answer_for_a_picker_that_is_not_open_is_dropped() {
        let dialogs = QueuedDialogs::new();
        let key = DialogKey::new("stray");
        dialogs.finish(&key, DialogOutcome::Cancelled);
        assert_eq!(dialogs.take_outcome(&key), None);

        dialogs.request(key.clone(), PickRequest::new(PickKind::Save).file_name("a.txt")).unwrap();
        dialogs.finish(&key, DialogOutcome::Cancelled);
        assert_eq!(dialogs.take_outcome(&key), None, "waiting, not open: the host has not shown it");
        assert!(dialogs.is_pending(&key));
    }
}
