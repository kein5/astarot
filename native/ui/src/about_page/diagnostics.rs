//! The preview is the export. Only an explicit refresh replaces it.
use std::fmt::Write;
use std::thread::JoinHandle;

use astarot_core::log::Log;
use astarot_i18n::{Key, keys::cpui::settings::about as text, tr};
use astarot_platform::{DialogKey, DialogOutcome, DialogService, PickKind, PickRequest};
use cpui::Ui;
use segal_cpui::SegalTheme;

use crate::settings_frame::PageUi;

fn preview(log: &Log, version: &str) -> String {
    // i18n-exempt: product name and OS identifier in the exported text
    let mut report = format!("ASTAROT {version}\nOS {}\n", std::env::consts::OS);
    let rows = log.diagnostic_counts();
    let total = rows.iter().fold(0u64, |sum, (_, count)| sum.saturating_add(*count));
    report.push_str(&tr!(text::DIAGNOSTIC_TOTAL, count = total).to_string());
    if !rows.is_empty() {
        let _ = write!(report, "\n{}", text::DIAGNOSTIC_COLUMNS);
        for ((stage, code, reason), count) in rows {
            let _ = write!(report, "\n{stage} / {code} / {reason} / {count}");
        }
    }
    report
}

#[derive(Debug, Default)]
pub(super) struct Diagnostics {
    report: Option<String>,
    saving: Option<JoinHandle<std::io::Result<()>>>,
    notice: Option<Key>,
}

fn picker() -> DialogKey {
    DialogKey::new("diagnostic-summary")
}

impl Diagnostics {
    fn poll(&mut self, dialogs: &dyn DialogService) {
        if let Some(outcome) = dialogs.take_outcome(&picker()) {
            match outcome {
                DialogOutcome::Cancelled => return,
                DialogOutcome::Picked(paths) if paths.len() == 1 => {
                    let path = paths[0].clone();
                    let Some(report) = self.report.clone() else { return };
                    self.saving = std::thread::Builder::new().spawn(move || std::fs::write(path, report)).ok();
                    if self.saving.is_none() {
                        self.notice = Some(text::DIAGNOSTIC_FAILED);
                    }
                }
                _ => self.notice = Some(text::DIAGNOSTIC_FAILED),
            }
        }
        if self.saving.as_ref().is_some_and(JoinHandle::is_finished) {
            self.finish();
        }
    }

    fn finish(&mut self) {
        if let Some(task) = self.saving.take() {
            self.notice = Some(match task.join() {
                Ok(Ok(())) => text::DIAGNOSTIC_SAVED,
                _ => text::DIAGNOSTIC_FAILED,
            });
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, version: &str, dialogs: &dyn DialogService) {
        let Some(link) = page.core() else { return };
        self.poll(dialogs);
        let busy = self.saving.is_some() || dialogs.is_pending(&picker());
        if self.saving.is_some() {
            ui.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let desc = tr!(text::DIAGNOSTIC_DESC).to_string();
        segal_cpui::setting_group_with_hint(ui, theme, &text::DIAGNOSTIC_TITLE.to_string(), Some(&desc), |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-sm">
                    {
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full items-center justify-between gap-sm">
                                <text class="w-full text-description text-secondary">{tr!(text::DIAGNOSTIC_LOCAL_NOTE)}</text>
                                {
                                    if !busy {
                                        let label = if self.report.is_some() { text::DIAGNOSTIC_REFRESH } else { text::DIAGNOSTIC_SHOW };
                                        let button = ui.button(label.to_string()).small().outline().response();
                                        page.tab_stop(&button);
                                        if button.clicked() {
                                            self.report = Some(preview(link.backend().core().log(), version));
                                            self.notice = None;
                                        }
                                    }
                                }
                            </row>
                        });
                        if let Some(report) = &self.report {
                            ui.text(report.as_str()).w_fill().mono().selectable();
                            if !busy {
                                segal_cpui::view!(ui, theme, {
                                    <row class="w-full flex-wrap gap-sm">
                                        {
                                            let copy = ui.button(tr!(text::DIAGNOSTIC_COPY)).small().outline().response();
                                            page.tab_stop(&copy);
                                            if copy.clicked() {
                                                ui.copy_text(report);
                                                self.notice = Some(text::COPIED);
                                            }
                                            let save = ui.button(tr!(text::DIAGNOSTIC_SAVE)).small().outline().response();
                                            page.tab_stop(&save);
                                            if save.clicked() {
                                                let request = PickRequest::new(PickKind::Save).file_name("astarot-diagnostics.txt");
                                                self.notice = dialogs.request(picker(), request).err().map(|_| text::DIAGNOSTIC_FAILED);
                                            }
                                        }
                                    </row>
                                });
                            }
                        }
                        if let Some(notice) = self.notice {
                            ui.text(notice.to_string()).w_fill();
                        }
                    }
                </col>
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::errors::{DiagnosticCause, UiErrorCode};
    use astarot_platform::{MAIN_WINDOW_SCOPE, QueuedDialogs};

    #[test]
    fn diagnostic_file_matches_preview_even_after_another_error() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        log.error("fake-secret-771 /private/keys https://example.invalid Headset-123");
        log.response(200, Some("/chat"), &serde_json::json!({"text":"fictional conversation"}));
        let cause = DiagnosticCause::io("translation.load", "missing", &std::io::Error::other("private-message"));
        log.diagnostic("fake-secret-771", &cause);
        log.diagnostic(UiErrorCode::TranslationModelLoadFailed, &cause);
        let report = preview(&log, "1.2.3");
        let mut view = Diagnostics { report: Some(report.clone()), ..Default::default() };
        let dialogs = QueuedDialogs::new();
        dialogs.request(picker(), PickRequest::new(PickKind::Save)).unwrap();
        let (key, _) = dialogs.next_request(MAIN_WINDOW_SCOPE).unwrap();
        log.diagnostic(UiErrorCode::TranslationModelLoadFailed, &cause);
        let path = dir.path().join("summary.txt");
        dialogs.finish(&key, DialogOutcome::Picked(vec![path.clone()]));
        view.poll(&dialogs);
        view.finish();
        let saved = std::fs::read_to_string(path).unwrap();
        assert_eq!(saved, report);
        assert!(saved.starts_with(&format!("ASTAROT 1.2.3\nOS {}\n", std::env::consts::OS)));
        assert!(saved.ends_with("translation.load / TRANSLATION_MODEL_LOAD_FAILED / missing / 1"));
        for private in ["fake-secret-771", "fictional conversation", "Headset-123", "https://", "/private", "private-message", "Other"] {
            assert!(!saved.contains(private));
        }
    }
}
