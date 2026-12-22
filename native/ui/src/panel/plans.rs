//! Controls shared by the plan editor and its export preview.
use super::*;
use astarot_core::controller::messages::plan::files::{SRT, TRANSLATED, TXT, WAV};
use astarot_i18n::Key as Label;
use astarot_platform::{DialogKey, DialogOutcome, DialogService, FileFilter, PickKind, PickRequest, QueuedDialogs};
use flow_text as words;

pub(super) const ROUTES: [(&str, Label); 4] = [
    ("mic_chatbox", words::MIC_EDGE),
    ("chat_chatbox", words::CHAT_EDGE),
    ("speaker_caption", words::SPEAKER_EDGE),
    ("ocr_caption", words::OCR_EDGE),
];
pub(super) const SOURCES: [Label; 4] = [words::FILE_MIC, words::FILE_CHAT, words::FILE_SPEAKER, words::FILE_OCR];
pub(super) const FORMATS: [(u8, Label); 4] =
    [(TXT, words::FILE_TXT), (SRT, words::FILE_SRT), (TRANSLATED, words::FILE_TRANSLATION), (WAV, words::FILE_WAV)];

pub(super) fn plan_switch(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    stops: &mut TabStops,
    on: &mut bool,
    label: &str,
    name: &str,
    enabled: bool,
) {
    ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
        ui.text(label).w_fill();
        let field = scaled_switch(
            ui,
            theme,
            on,
            "",
            SwitchOptions { name: Some(name), disabled: !enabled, at_row_end: true, ..Default::default() },
        );
        if enabled {
            stops.add(&field);
        }
    });
}

pub(super) fn preview(ui: &mut Ui<'_>, theme: &SegalTheme, item: &Project, reveal: bool) {
    let preset = tr!(preset_text::PRESET_NUMBER, n = item.tab.as_str()).to_string();
    let (_, heading) = ui.column().w_fill().children_with_response(|ui| {
        ui.text(tr!(words::SHARE_SUMMARY, preset = preset)).w_fill().text_color(theme.palette.state_active);
        ui.text(words::SHARE_SCOPE).w_fill();
        if item.has_node_presets() {
            ui.text(words::SHARE_NODE_PRESETS).w_fill();
        }
    });
    if reveal {
        ui.scroll_into_view(&heading);
    }
    for tab in astarot_core::config::TABS {
        let (own, targets, engine) = item.shared_preset(tab);
        let language = |v: &astarot_core::config::LanguageChoice| {
            let label = format!("{} ({})", v.language, v.country);
            if v.enable { label } else { tr!(words::SHARE_OFF, language = label).to_string() }
        };
        let from = own.iter().map(|(_, v)| language(v)).collect::<Vec<_>>().join(", ");
        let to = targets.iter().map(|(_, v)| language(v)).collect::<Vec<_>>().join(", ");
        ui.text(format!("{} · {engine}", tr!(preset_text::PRESET_NUMBER, n = tab))).w_fill();
        ui.text(format!("{from} → {to}")).w_fill().text_color(theme.palette.secondary_text);
    }
    for (id, label) in ROUTES {
        let edge = item.routes.get(id);
        let state = if edge.on { words::EDGE_ON } else { words::EDGE_OFF };
        let translation = if edge.translate { words::EDGE_ON } else { words::EDGE_OFF };
        ui.text(format!("{label} · {state}")).w_fill();
        ui.text(format!("{} · {translation}", words::WITH_TRANSLATION)).w_fill().text_color(theme.palette.secondary_text);
    }
    ui.text(words::FILE_OPTIONS).w_fill();
    if !item.has_files() {
        ui.text(words::SHARE_FILES_NONE).w_fill();
    }
    for (source, flags) in SOURCES.into_iter().zip(item.files) {
        for (flag, label) in FORMATS {
            if flags & flag != 0 {
                ui.text(tr!(words::FILE_LABEL, source = source.to_string(), format = label.to_string())).w_fill();
            }
        }
    }
}

// The panel has its own window. Picking a path never starts a file operation.
#[derive(Debug)]
pub(super) struct PlanPicker {
    pump: crate::DialogPump,
    queue: QueuedDialogs,
    pending: Option<PickKind>,
    error: Option<PickKind>,
}

impl Default for PlanPicker {
    fn default() -> Self {
        Self { pump: crate::DialogPump::for_window("panel"), queue: QueuedDialogs::new(), pending: None, error: None }
    }
}

fn key() -> DialogKey {
    DialogKey::in_window("panel", "plan-path")
}

impl PlanPicker {
    pub(super) fn button(&mut self, ui: &mut Ui<'_>, stops: &mut TabStops, kind: PickKind, unlocked: bool) {
        let label = match kind {
            PickKind::Folder => words::PICK_FOLDER,
            PickKind::Save => words::PICK_EXPORT,
            _ => words::PICK_IMPORT,
        };
        let enabled = unlocked && self.pending.is_none();
        let button = ui.button(label).small().outline().self_stretch().disabled(!enabled).response();
        if enabled {
            stops.add(&button);
        }
        if enabled && button.clicked() {
            let mut request = PickRequest::new(kind).title(label.to_string());
            if kind != PickKind::Folder {
                request = request.filter(FileFilter::new("JSON", &["json"]));
            }
            if kind == PickKind::Save {
                request = request.file_name("plan.json");
            }
            self.error = None;
            if self.queue.request(key(), request).is_ok() {
                self.pending = Some(kind);
            } else {
                self.error = Some(kind);
            }
        }
        if self.error == Some(kind) {
            ui.text(words::PICK_ERROR).w_fill();
        }
    }

    pub(super) fn pump(&mut self, ui: &mut Ui<'_>, folder: &mut String, import: &mut String, share: &mut String) {
        self.pump.pump(ui, &self.queue);
        let Some(outcome) = self.queue.take_outcome(&key()) else { return };
        let Some(kind) = self.pending.take() else { return };
        let path = match outcome {
            DialogOutcome::Cancelled => return,
            DialogOutcome::Picked(paths) => paths.into_iter().next().and_then(|p| p.into_os_string().into_string().ok()),
            DialogOutcome::Unavailable => None,
        };
        if let Some(path) = path {
            match kind {
                PickKind::Folder => *folder = path,
                PickKind::Save => *share = path,
                _ => *import = path,
            }
        } else {
            self.error = Some(kind);
        }
    }
}
