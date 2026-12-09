//! Shows the pickers queued in [`DialogService`] with CPUI's system file dialogs.
//!
//! CPUI opens a file dialog after a frame and reports how it closed in a later one, and only the
//! window that asked sees the answer. [`DialogPump`] is that window's side of the boundary: call
//! [`DialogPump::pump`] once in every frame of the window, after the widgets that may ask.

use astarot_platform::{
    DialogKey, DialogOutcome, DialogService, MAIN_WINDOW_SCOPE, PickKind, PickRequest,
};
use cpui::{FileDialog, FileDialogOutcome, Ui};

/// One window's host for the pickers queued under its name.
#[derive(Debug)]
pub struct DialogPump {
    window: String,
    /// The picker this window has on screen. CPUI ignores a second one while it is open.
    open: Option<DialogKey>,
}

impl Default for DialogPump {
    fn default() -> Self {
        Self::for_window(MAIN_WINDOW_SCOPE)
    }
}

impl DialogPump {
    /// A pump for the window whose pickers are queued under `window` (see
    /// [`DialogKey::in_window`]).
    pub fn for_window(window: impl Into<String>) -> Self {
        Self { window: window.into(), open: None }
    }

    /// The picker on screen, if any.
    pub fn open(&self) -> Option<&DialogKey> {
        self.open.as_ref()
    }

    /// Hands a closed picker's answer to `dialogs`, then opens the next waiting one.
    pub fn pump(&mut self, ui: &mut Ui<'_>, dialogs: &dyn DialogService) {
        if let Some(key) = &self.open
            && let Some(outcome) = ui.file_dialog_outcome(cpui_key(key))
        {
            dialogs.finish(key, outcome_from_cpui(outcome));
            self.open = None;
            // The page that asked takes the answer in a frame of its own: one comes at once.
            ui.request_repaint();
        }
        if self.open.is_none()
            && let Some((key, request)) = dialogs.next_request(&self.window)
        {
            ui.show_file_dialog(cpui_key(&key), file_dialog_from_request(&request));
            self.open = Some(key);
        }
    }
}

/// What CPUI hashes into the dialog's id: the same value to open it and to read its answer.
fn cpui_key(key: &DialogKey) -> (&str, &str) {
    (key.window.as_str(), key.name.as_str())
}

/// Translates the platform's request into CPUI's file dialog.
pub fn file_dialog_from_request(request: &PickRequest) -> FileDialog {
    let mut dialog = match request.kind {
        PickKind::File => FileDialog::open_file(),
        PickKind::Files => FileDialog::open_files(),
        PickKind::Folder => FileDialog::open_folder(),
        PickKind::Save => FileDialog::save_file(),
    };
    if let Some(title) = &request.title {
        dialog = dialog.title(title.clone());
    }
    if let Some(dir) = &request.initial_dir {
        dialog = dialog.directory(dir.clone());
    }
    if let Some(name) = &request.file_name {
        dialog = dialog.file_name(name.clone());
    }
    for filter in &request.filters {
        let extensions: Vec<&str> = filter.extensions.iter().map(String::as_str).collect();
        dialog = dialog.filter(filter.name.clone(), &extensions);
    }
    dialog
}

fn outcome_from_cpui(outcome: FileDialogOutcome<'_>) -> DialogOutcome {
    match outcome {
        FileDialogOutcome::Chosen(paths) => DialogOutcome::Picked(paths.to_vec()),
        FileDialogOutcome::Cancelled => DialogOutcome::Cancelled,
        // `FileDialogOutcome` may grow: an outcome this code does not know chose nothing.
        _ => DialogOutcome::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use astarot_platform::{FileFilter, QueuedDialogs};
    use cpui::{App, Context, FileDialogKind, Offscreen, Theme};

    use super::*;

    /// A window that does nothing but host pickers.
    struct Host {
        pump: DialogPump,
        dialogs: Arc<QueuedDialogs>,
    }

    impl App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.pump.pump(ui, self.dialogs.as_ref());
        }
    }

    fn frame(ctx: &mut Context, target: &mut Offscreen, host: &mut Host) -> cpui::FrameOutput {
        ctx.frame(target, host)
    }

    #[test]
    fn a_queued_picker_opens_after_the_frame_and_its_answer_comes_back_once() {
        let dialogs = Arc::new(QueuedDialogs::new());
        let mut host = Host { pump: DialogPump::default(), dialogs: Arc::clone(&dialogs) };
        let mut target = Offscreen::new(200.0, 100.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(Theme::dark());

        assert!(frame(&mut ctx, &mut target, &mut host).file_dialog.is_none(), "nothing asked yet");

        let key = DialogKey::new("weights");
        let request = PickRequest::new(PickKind::File)
            .title("Choose a model")
            .initial_dir("models")
            .filter(FileFilter::new("ONNX", &["onnx"]));
        dialogs.request(key.clone(), request).unwrap();

        let (id, shown) = frame(&mut ctx, &mut target, &mut host).file_dialog.expect("the frame asks for the dialog");
        assert_eq!(shown.kind, FileDialogKind::OpenFile);
        assert_eq!(shown.title.as_deref(), Some("Choose a model"));
        assert_eq!(shown.directory, Some(PathBuf::from("models")));
        assert_eq!(shown.filters[0].extensions, ["onnx"]);
        assert_eq!(host.pump.open(), Some(&key));

        // While it is open nothing is answered and nothing new is shown.
        assert!(frame(&mut ctx, &mut target, &mut host).file_dialog.is_none());
        assert_eq!(dialogs.take_outcome(&key), None);

        ctx.input.file_dialog = Some((id, vec![PathBuf::from("models/a.onnx")]));
        frame(&mut ctx, &mut target, &mut host);
        assert_eq!(host.pump.open(), None);
        assert_eq!(
            dialogs.take_outcome(&key),
            Some(DialogOutcome::Picked(vec![PathBuf::from("models/a.onnx")]))
        );
        assert_eq!(dialogs.take_outcome(&key), None);
    }

    #[test]
    fn pickers_show_one_at_a_time_and_report_cancel_and_unavailable() {
        let dialogs = Arc::new(QueuedDialogs::new());
        let mut host = Host { pump: DialogPump::default(), dialogs: Arc::clone(&dialogs) };
        let mut target = Offscreen::new(200.0, 100.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(Theme::dark());

        let folder = DialogKey::new("folder");
        let save = DialogKey::new("save");
        dialogs.request(folder.clone(), PickRequest::new(PickKind::Folder)).unwrap();
        dialogs.request(save.clone(), PickRequest::new(PickKind::Save).file_name("log.txt")).unwrap();

        let (folder_id, shown) = frame(&mut ctx, &mut target, &mut host).file_dialog.expect("first picker");
        assert_eq!(shown.kind, FileDialogKind::OpenFolder);
        assert!(dialogs.is_pending(&save), "the second waits for the first to close");

        // Cancelled: CPUI reports no paths. The same frame opens the one that waited.
        ctx.input.file_dialog = Some((folder_id, Vec::new()));
        let (save_id, shown) = frame(&mut ctx, &mut target, &mut host).file_dialog.expect("second picker");
        assert_eq!(shown.kind, FileDialogKind::SaveFile);
        assert_eq!(shown.file_name.as_deref(), Some("log.txt"));
        assert_eq!(dialogs.take_outcome(&folder), Some(DialogOutcome::Cancelled));

        ctx.input.file_dialog_unavailable = Some(save_id);
        frame(&mut ctx, &mut target, &mut host);
        assert_eq!(dialogs.take_outcome(&save), Some(DialogOutcome::Unavailable));
    }

    #[test]
    fn a_window_leaves_another_windows_pickers_alone() {
        let dialogs = Arc::new(QueuedDialogs::new());
        let mut main = Host { pump: DialogPump::default(), dialogs: Arc::clone(&dialogs) };
        let mut target = Offscreen::new(200.0, 100.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(Theme::dark());

        let key = DialogKey::in_window("settings", "folder");
        dialogs.request(key.clone(), PickRequest::new(PickKind::Folder)).unwrap();
        assert!(frame(&mut ctx, &mut target, &mut main).file_dialog.is_none());
        assert!(dialogs.is_pending(&key));

        let mut settings = Host { pump: DialogPump::for_window("settings"), dialogs: Arc::clone(&dialogs) };
        let mut settings_ctx = Context::new(Theme::dark());
        assert!(frame(&mut settings_ctx, &mut target, &mut settings).file_dialog.is_some());
    }
}
