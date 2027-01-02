//! Edit the effective vocabulary. Only explicit saves change the core settings.
use crate::core_link::{CoreLink, RequestSlot};
use crate::notices::{Notice, NoticeTone, Notices};
use crate::settings_frame::{PageUi, sections};
use astarot_core::config::{Config, keys};
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{FromRequest, RealtimeSettingsChange, VocabularyFetchRequest};
use astarot_core::voice_settings::{Vocabulary, normalize_vocabulary, parse_term};
use astarot_i18n::{keys::cpui::glossary as t, tr};
use astarot_transcription::speechcpp::{terms_in, vrchat_terms, written_form};
use cpui::{IconName, Ui};
use segal_cpui::{SegalTheme, setting_group};
use serde_json::{Value, json};

const SIZE: usize = 8;

fn change(mut v: Vocabulary, old: Option<&str>, new: Option<&str>) -> Option<Value> {
    if let Some(old) = old {
        if !v.merged_terms().iter().any(|term| term == old) {
            return None;
        }
        let written = written_form(old);
        v.terms.retain(|s| s != old);
        if v.builtin
            && vrchat_terms()
                .iter()
                .any(|s| written_form(s).eq_ignore_ascii_case(written))
        {
            v.removed.push(written.to_owned());
        }
    }
    if let Some(new) = new {
        let term = parse_term(&json!(new)).ok()?;
        if v.merged_terms()
            .iter()
            .any(|s| written_form(s).to_lowercase() == written_form(&term).to_lowercase())
        {
            return None;
        }
        v.terms.insert(0, term);
    }
    let saved = normalize_vocabulary(Some(&v.to_value())).ok()?;
    (saved["terms"].as_array()?.len() == v.terms.len()).then_some(saved)
}

fn imported(text: &str) -> Option<Value> {
    let terms = terms_in(text);
    let saved = normalize_vocabulary(Some(&json!({"builtin":false,"terms":terms}))).ok()?;
    (!terms.is_empty() && saved["terms"].as_array()?.len() == terms.len()).then_some(saved)
}

#[derive(Default)]
pub(crate) struct Editor {
    query: String,
    draft: String,
    editing: Option<String>,
    url: String,
    start: usize,
    fetch: RequestSlot,
    save: RequestSlot,
    preview: Option<Value>,
    invalid: bool,
}

fn button(
    ui: &mut Ui<'_>,
    page: &mut PageUi<'_>,
    icon: IconName,
    name: String,
    enabled: bool,
) -> bool {
    let (style, side) = crate::icon_square(ui, false);
    let response = ui.with_theme(style, |ui| {
        ui.button("")
            .w(side)
            .icon(icon)
            .ghost()
            .aria_label(&name)
            .disabled(!enabled)
            .response()
    });
    segal_cpui::tooltip(ui, page.theme(), &response, &name);
    if enabled {
        page.tab_stop(&response)
    }
    enabled && response.clicked()
}

impl Editor {
    pub fn poll(&mut self, link: &CoreLink, notices: &mut Notices) {
        let mut fail = |text: String| {
            notices.add(Notice {
                tone: NoticeTone::Failed,
                text,
                key: "glossary".into(),
                sticky: false,
                replaces: None,
            })
        };
        if let Some(reply) = self.fetch.poll(link) {
            self.preview = reply
                .outcome
                .ok()
                .and_then(|v| imported(v["text"].as_str()?));
            self.start = 0;
            self.query.clear();
            if self.preview.is_none() {
                fail(t::FAILED.to_string())
            }
        }
        if let Some(reply) = self.save.poll(link) {
            if reply.outcome.is_err() {
                fail(t::UNSAVED.to_string())
            } else {
                self.reset();
                self.preview = None;
                self.start = 0;
            }
        }
    }
    fn reset(&mut self) {
        self.draft.clear();
        self.editing = None;
        self.invalid = false;
    }
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
    ) {
        page.section(ui, sections::GLOSSARY, |ui, page| {
            setting_group(ui, theme, &t::TITLE.to_string(), |ui| {
                let v = config.read(keys::REALTIME_ASR_SETTINGS).vocabulary;
                let busy = self.fetch.is_pending() || self.save.is_pending();
                let ready = link.is_some_and(CoreLink::is_ready);
                let enabled = ready && !busy && ui.input().preedit.is_empty();
                let mut write = None;
                if !ready {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{t::OFFLINE}</text>
                    });
                }
                if let Some(preview) = &self.preview {
                    let count = preview["terms"].as_array().unwrap().len();
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{tr!(t::REPLACE, count = count)}</text>
                        <row>
                            {
                                if button(ui, page, IconName::Check, t::APPLY.to_string(), enabled) {
                                    write = self.preview.clone();
                                }
                                if button(ui, page, IconName::Close, t::CANCEL.to_string(), !busy) {
                                    self.preview = None;
                                    self.start = 0;
                                }
                            }
                        </row>
                    });
                } else {
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full items-center">
                            {
                                let field = ui
                                    .text_input(&mut self.draft)
                                    .disabled(busy)
                                    .w_fill()
                                    .placeholder(t::DRAFT)
                                    .aria_label(t::DRAFT)
                                    .response();
                                page.tab_stop(&field);
                                let (icon, label) = if self.editing.is_some() {
                                    (IconName::Save, t::SAVE)
                                } else {
                                    (IconName::Plus, t::ADD)
                                };
                                if button(
                                    ui,
                                    page,
                                    icon,
                                    label.to_string(),
                                    enabled && !self.draft.trim().is_empty(),
                                ) {
                                    write = change(v.clone(), self.editing.as_deref(), Some(&self.draft));
                                    self.invalid = write.is_none();
                                }
                                if self.editing.is_some() || !self.draft.is_empty() {
                                    if button(ui, page, IconName::Close, t::CANCEL.to_string(), !busy) {
                                        self.reset();
                                    }
                                }
                            }
                        </row>
                    });
                    if self.invalid {
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full">{t::INVALID}</text>
                        });
                    }
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full items-center">
                            {
                                let field = ui
                                    .text_input(&mut self.url)
                                    .disabled(busy)
                                    .w_fill()
                                    .placeholder(t::URL)
                                    .aria_label(t::URL)
                                    .response();
                                page.tab_stop(&field);
                                if button(
                                    ui,
                                    page,
                                    IconName::Link,
                                    t::FETCH.to_string(),
                                    enabled && !self.url.trim().is_empty(),
                                ) && let Some(link) = link
                                {
                                    self.fetch.send_command(
                                        link,
                                        CoreCommand::FetchVocabulary(VocabularyFetchRequest {
                                            url: self.url.trim().to_owned(),
                                        }),
                                    );
                                }
                                if (!v.builtin || !v.removed.is_empty())
                                    && button(
                                        ui,
                                        page,
                                        IconName::RotateCcw,
                                        t::RESTORE.to_string(),
                                        enabled,
                                    )
                                {
                                    write = Some(json!({"builtin":true,"terms":v.terms}));
                                }
                            }
                        </row>
                    });
                }
                let before = self.query.clone();
                page.tab_stop(
                    &ui.text_input(&mut self.query)
                        .w_fill()
                        .placeholder(t::SEARCH)
                        .aria_label(t::SEARCH)
                        .response(),
                );
                if before != self.query {
                    self.start = 0;
                }
                let query = self.query.trim().to_lowercase();
                let mut terms = self.preview.as_ref().map_or_else(
                    || v.merged_terms(),
                    astarot_transcription::speechcpp::merged_terms,
                );
                if !query.is_empty() {
                    terms.retain(|s| s.to_lowercase().contains(&query));
                }
                let total = terms.len();
                if total == 0 {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{t::EMPTY}</text>
                    });
                } else {
                    self.start = self.start.min((total - 1) / SIZE * SIZE);
                    segal_cpui::view!(ui, theme, {
                        <row class="items-center">
                            {
                                if button(
                                    ui,
                                    page,
                                    IconName::ChevronUp,
                                    t::PREVIOUS.to_string(),
                                    self.start > 0,
                                ) {
                                    self.start -= SIZE;
                                }
                                ui.text(tr!(
                                    t::COUNT,
                                    first = self.start + 1,
                                    last = (self.start + SIZE).min(total),
                                    total = total
                                ));
                                if button(
                                    ui,
                                    page,
                                    IconName::ChevronDown,
                                    t::NEXT.to_string(),
                                    self.start + SIZE < total,
                                ) {
                                    self.start += SIZE;
                                }
                            }
                        </row>
                    });
                }
                for term in terms.iter().skip(self.start).take(SIZE) {
                    ui.key(term, |ui| {
                        ui.row().w_fill().items_center().children(|ui| {
                            segal_cpui::view!(ui, theme, {
                                <text class="w-full">{term}</text>
                            });
                            if self.preview.is_none() {
                                if button(
                                    ui,
                                    page,
                                    IconName::Edit,
                                    tr!(t::EDIT, term = term).to_string(),
                                    enabled,
                                ) {
                                    self.editing = Some(term.clone());
                                    self.draft = term.clone();
                                    self.invalid = false;
                                }
                                if button(
                                    ui,
                                    page,
                                    IconName::Minus,
                                    tr!(t::REMOVE, term = term).to_string(),
                                    enabled,
                                ) {
                                    write = change(v.clone(), Some(term), None);
                                }
                            }
                        })
                    });
                }
                if let (Some(value), Some(link)) = (write, link) {
                    let change = Option::<RealtimeSettingsChange>::from_request(&json!({"vocabulary": value}));
                    self.save.send_command(link, CoreCommand::SetRealtimeAsrSettings(change));
                }
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_and_removals_keep_a_builtin_from_reappearing() {
        let v = Vocabulary::default();
        let old = &vrchat_terms()[0];
        let new = format!("{}=よみ", written_form(old));
        let saved = change(v.clone(), Some(old), Some(&new)).unwrap();
        assert_eq!(saved["terms"][0], new);
        assert_eq!(saved["removed"][0], written_form(old));
        assert!(change(v.clone(), None, Some(&new)).is_none());
        assert!(
            change(v, Some(old), None).unwrap()["terms"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn imports_require_a_nonempty_valid_dictionary() {
        assert_eq!(
            imported("# note\n\\#tag\n猫=ねこ").unwrap(),
            json!({"builtin":false,"terms":["#tag","猫=ねこ"]})
        );
        for text in ["# note", "x\nX", "=bad"] {
            assert!(imported(text).is_none());
        }
    }
}
