//! A field for the path of a file or a folder, and beside it the button that picks one. Picking a path only
//! fills the field: what is done with it is another press.
use std::borrow::Cow;
use crate::tab_stops::TabStops;
use astarot_i18n::Key;
use astarot_i18n::keys::io_flow as words;
use astarot_platform::{DialogKey, DialogOutcome, DialogService, FileFilter, PickKind, PickRequest, QueuedDialogs};
use cpui::{IconName, Response, Ui};

/// Strips the Windows verbatim path prefix (`\\?\` or `\\?\UNC\`) for user-facing display without
/// changing the canonical path used for file operations.
pub(crate) fn display_path(path: &str) -> Cow<'_, str> {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        Cow::Owned(format!(r"\\{rest}"))
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        Cow::Borrowed(rest)
    } else {
        Cow::Borrowed(path)
    }
}

/// One field, in the window its pickers open over.
#[derive(Debug)]
pub(crate) struct PathPicker {
    pub path: String,
    key: DialogKey,
    pump: crate::DialogPump,
    queue: QueuedDialogs,
    waiting: bool,
    failed: bool,
}

impl PathPicker {
    /// `window` is the scope of the window's pickers ([`DialogKey::in_window`]), and `name` tells
    /// this field from the others there.
    pub fn new(window: &str, name: &str) -> Self {
        Self {
            path: String::new(),
            key: DialogKey::in_window(window, name),
            pump: crate::DialogPump::for_window(window),
            queue: QueuedDialogs::new(),
            waiting: false,
            failed: false,
        }
    }

    /// The path that can be used now: not while a part of it is still being composed.
    pub fn ready(&self, ui: &Ui<'_>) -> bool {
        !self.path.trim().is_empty() && ui.input().preedit.is_empty()
    }

    /// Opens the picker that was asked for, and takes the answer of the one that closed. CPUI tells
    /// of it in one frame alone, so call this in every frame of the window, also in those that do
    /// not show the field.
    pub fn collect(&mut self, ui: &mut Ui<'_>) {
        self.pump.pump(ui, &self.queue);
        if let Some(outcome) = self.queue.take_outcome(&self.key) {
            self.take(outcome);
        }
    }

    /// Draws the field, named `label`, and the button that picks a `kind` of path. Returns the
    /// field.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &segal_cpui::SegalTheme, stops: Option<&mut TabStops>, label: Key, pick: Key, kind: PickKind, enabled: bool) -> Response {
        let enabled = enabled && !self.waiting;
        let gap = ui.theme().spacing * 0.5;
        let (field, button) = ui.row().w_fill().gap(gap).items_center().children(|ui| {
            let field = ui.text_input(&mut self.path).w_fill().aria_label(label.to_string()).placeholder(label.to_string()).response();
            let pick_words = pick.to_string();
            let (style, side) = crate::icon_square(ui, false);
            let button = ui.with_theme(style, |ui| {
                ui.button("").w(side).icon(IconName::Folder).ghost().disabled(!enabled)
                    .aria_label(&pick_words).response()
            });
            segal_cpui::tooltip(ui, theme, &button, &pick_words);
            (field, button)
        });
        if let Some(stops) = stops {
            stops.add(&field);
            if enabled {
                stops.add(&button);
            }
        }
        if enabled && button.clicked() {
            let mut request = PickRequest::new(kind).title(pick.to_string());
            if kind != PickKind::Folder {
                request = request.filter(FileFilter::new("JSON", &["json"]));
            }
            if kind == PickKind::Save {
                request = request.file_name("workflow.json");
            }
            self.waiting = self.queue.request(self.key.clone(), request).is_ok();
            self.failed = !self.waiting;
        }
        if self.failed {
            ui.text(words::PICK_ERROR).w_fill();
        }
        field
    }

    fn take(&mut self, outcome: DialogOutcome) {
        self.waiting = false;
        let picked = match outcome {
            DialogOutcome::Cancelled => return,
            DialogOutcome::Picked(paths) => paths.into_iter().next().and_then(|path| path.into_os_string().into_string().ok()),
            DialogOutcome::Unavailable => None,
        };
        self.failed = picked.is_none();
        if let Some(path) = picked {
            self.path = path;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_path_strips_windows_verbatim_prefixes() {
        assert_eq!(display_path(r"\\?\C:\Users\demo\workflow.json"), r"C:\Users\demo\workflow.json");
        assert_eq!(display_path(r"\\?\UNC\server\share\workflow.json"), r"\\server\share\workflow.json");
        assert_eq!(display_path(r"C:\Users\demo\workflow.json"), r"C:\Users\demo\workflow.json");
        assert_eq!(display_path("/tmp/workflow.json"), "/tmp/workflow.json");
    }
}
