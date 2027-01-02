//! Names assigned to the voices in one Listening session, in memory only.
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{FromRequest, SpeakerNamesRequest};
use crate::core_link::{CoreLink, RequestSlot};
use crate::io_log::{Entry, IoLog};
use crate::notices::{Notice, NoticeTone, Notices};
use crate::realtime::RealtimeController;
use astarot_i18n::{keys::cpui::conversation as t, tr};
use cpui::{IconName, Ui};
use segal_cpui::SegalTheme;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default, Clone)]
pub(crate) struct Names(BTreeMap<String, BTreeMap<String, String>>);

impl Names {
    fn name(&self, ns: &str, label: &str) -> Option<&String> {
        self.0.get(ns)?.get(label)
    }
    pub fn display_name(&self, ns: &str, label: &str) -> String {
        self.name(ns, label).cloned().unwrap_or_else(|| tr!(t::SPEAKER, label = label).to_string())
    }

    pub fn prefix(&self, ns: &str, labels: &[String], text: &str) -> String {
        if labels.is_empty() {
            return text.to_owned();
        }
        let who = labels
            .iter()
            .map(|label| self.display_name(ns, label))
            .collect::<Vec<_>>()
            .join(" · ");
        format!("{who}  {text}")
    }
    fn request(&self, ns: &str, label: &str, name: &str) -> Value {
        let mut names = self.0.get(ns).cloned().unwrap_or_default();
        names.insert(label.into(), name.into());
        json!({"namespace":ns,"names":names})
    }
    pub(crate) fn accept(&mut self, value: &Value) -> bool {
        let Some(ns) = value["namespace"].as_str() else {
            return false;
        };
        let Ok(names) = serde_json::from_value(value["names"].clone()) else {
            return false;
        };
        self.0.insert(ns.into(), names);
        true
    }
}

#[derive(Default)]
pub(crate) struct Editor {
    pub names: Names,
    draft: Option<(u64, String, String)>,
    queued: Option<Value>,
    request: RequestSlot,
}

impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Editor").finish_non_exhaustive()
    }
}

impl Editor {
    pub fn poll(
        &mut self,
        link: &CoreLink,
        rt: Option<&RealtimeController>,
        notices: &mut Notices,
        log: &IoLog,
    ) {
        if let Some(value) = self.queued.take() {
            self.request.send_command(
                link,
                CoreCommand::SetSpeakerNames(Option::<SpeakerNamesRequest>::from_request(&value)),
            );
        }
        if let Some(reply) = self.request.poll(link) {
            if reply.outcome.is_ok_and(|value| self.names.accept(&value)) {
                self.names
                    .0
                    .retain(|ns, _| log.entries().iter().any(|entry| entry.namespace == *ns));
                if let Some(rt) = rt {
                    rt.rename_speakers(self.names.clone());
                }
                self.draft = None;
            } else {
                notices.add(Notice {
                    tone: NoticeTone::Failed,
                    text: t::FAILED.to_string(),
                    key: "speaker-names".into(),
                    sticky: false,
                    replaces: None,
                });
            }
        }
    }
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, entry: &Entry, blocked: bool) {
        if entry.namespace.is_empty() {
            return;
        }
        let busy = blocked || self.request.is_pending() || self.queued.is_some();
        for label in &entry.speakers {
            ui.key((entry.id, label), |ui| {
                let name = self
                    .names
                    .name(&entry.namespace, label)
                    .cloned()
                    .unwrap_or_default();
                let speaker = tr!(t::SPEAKER, label = label).to_string();
                let button = |ui: &mut Ui<'_>, icon: IconName, words: String, off: bool| {
                    let (style, side) = crate::icon_square(ui, false);
                    let b = ui.with_theme(style, |ui| {
                        ui.button("")
                            .w(side)
                            .icon(icon)
                            .ghost()
                            .disabled(off)
                            .aria_label(&words)
                            .response()
                    });
                    segal_cpui::tooltip(ui, theme, &b, &words);
                    !off && b.clicked()
                };
                if let Some((id, who, draft)) = &mut self.draft
                    && *id == entry.id
                    && who == label
                {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{tr!(t::RENAME, label = label)}</text>
                    });
                    let cancel = ui.row().w_fill().items_center().children(|ui| {
                        ui.text_input(draft)
                            .w_fill()
                            .disabled(busy)
                            .aria_label(t::NAME)
                            .placeholder(t::NAME)
                            .response();
                        let off = busy || !ui.input().preedit.is_empty();
                        if button(ui, IconName::Check, t::SAVE.to_string(), off) {
                            self.queued = Some(self.names.request(&entry.namespace, label, draft));
                            ui.request_repaint();
                        }
                        button(ui, IconName::Close, t::CANCEL.to_string(), busy)
                    });
                    ui.text(t::REMOVE)
                        .w_fill()
                        .text_size(theme.typography.description);
                    if cancel {
                        self.draft = None;
                    }
                } else {
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full items-center">
                            {
                                segal_cpui::view!(ui, theme, {
                                    <text class="w-full">{format!("{speaker}  {name}")}</text>
                                });
                                if button(
                                    ui,
                                    IconName::Edit,
                                    tr!(t::RENAME, label = label).to_string(),
                                    busy,
                                ) {
                                    self.draft = Some((entry.id, label.clone(), name));
                                    ui.request_repaint();
                                }
                            }
                        </row>
                    });
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_request_keeps_other_voices_and_cannot_rename_another_session() {
        let mut names = Names::default();
        let labels = ["A".to_owned(), "B".to_owned()];
        assert!(names.accept(&json!({"namespace":"one","names":{"A":"Mika","B":"Sora"}})));
        assert_eq!(names.prefix("one", &labels, "x"), "Mika · Sora  x");
        assert!(!names.prefix("two", &labels, "x").contains("Mika"));
        assert_eq!(
            names.request("one", "A", "")["names"],
            json!({"A":"","B":"Sora"})
        );
        assert!(names.accept(&json!({"namespace":"one","names":{"B":"Sora"}})));
        assert!(!names.prefix("one", &labels, "x").contains("Mika"));
    }
}
