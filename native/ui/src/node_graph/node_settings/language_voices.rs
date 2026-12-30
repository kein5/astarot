//! Language assignments share the model profiles of the speech server.
use super::{Config, CoreLink, InspectorRowLayout, ReadoutTone, SegalTheme, Ui, Value, tts_page, tts_text, voice_text as text};
use crate::core_link::voice_settings::TtsPatch;
use crate::setting_rows::{SliderSpec, Sliders, Writes, slider_control};
use crate::tts_page::ReadingControl;
use astarot_core::voice_settings::SPEECH_LANGUAGES;
use serde_json::json;

#[derive(Default)]
pub(super) struct Editor {
    language: String,
    model: String,
    voice: String,
    loaded: Option<(String, Value)>,
    pending: Option<TtsPatch>,
    writes: Writes,
    sliders: Sliders,
    slider_engine: Option<&'static str>,
    profiles: Value,
}

impl Editor {
    pub(super) fn clear_sliders(&mut self) {
        self.sliders.clear();
    }

    pub(super) fn frame(&mut self, config: &Config, link: Option<&CoreLink>) {
        self.profiles = config.get("SPEECH_SERVER_SETTINGS");
        let Some(link) = link else {
            self.pending = None;
            self.writes = self.writes.disconnected();
            return;
        };
        self.writes.poll(link);
        if let Some(patch) = self.pending.take() {
            patch.write(link, &mut self.writes);
        }
    }

    fn load(&mut self, saved: &Value) {
        let choice = &saved["language_voices"][&self.language];
        let key = (self.language.clone(), choice.clone());
        if self.loaded.as_ref() != Some(&key) {
            self.model = choice["model"].as_str().unwrap_or_default().into();
            self.voice = choice["voice"].as_str().unwrap_or_default().into();
            self.loaded = Some(key);
        }
    }

    fn patch(&self, saved: &Value) -> Option<TtsPatch> {
        let mut choices = saved["language_voices"].as_object().cloned().unwrap_or_default();
        if self.model.is_empty() {
            choices.remove(&self.language);
        } else {
            choices.insert(self.language.clone(), json!({"model": self.model, "voice": self.voice.trim()}));
        }
        TtsPatch::new(json!({"language_voices":choices}))
    }

    fn profile(&self, role: &str, label: String) -> String {
        let path = self.profiles["profiles"][role]["model"].as_str().unwrap_or_default();
        match path.rsplit(['/', '\\']).next() {
            Some(name) if !name.is_empty() => format!("{label} ({name})"),
            _ => label,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, layout: &InspectorRowLayout<'_>, voice: &Value, kind: &str, disabled: bool) -> bool {
        let mut saved = voice.clone();
        self.writes.apply_patch("tts.voice", &mut saved);
        let off = disabled || self.writes.is_pending("tts.voice") || self.pending.is_some();
        let engine = super::voices_of(kind);
        if engine != self.slider_engine {
            self.sliders.clear();
            self.slider_engine = engine;
        }
        if let Some(engine) = engine {
            let title = astarot_i18n::tr!(astarot_i18n::keys::voice_ui::engine::audio_query::SHARED, engine = tts_page::engine_words(engine)).to_string();
            layout.section(ui, &title, |ui| {
                for control in tts_page::reading_controls(engine, &saved) {
                    let label = control.label.to_string();
                    layout.stacked_row(ui, &label, None, |ui| {
                        ui.row().w_fill().items_center().pr(theme.spacing.small).gap(theme.spacing.small).children(|ui| {
                            let slid = slider_control(ui, None, &mut self.sliders, SliderSpec {
                                blocked: None, id: control.id, name: &label, description: None,
                                value: control.value, min: control.min, max: control.max, step: 1,
                                said: &ReadingControl::decimal, disabled: off,
                            });
                            ui.text(ReadingControl::decimal(slid.shown)).text_color(theme.palette.secondary_text);
                            if let Some(ticks) = slid.save {
                                self.pending = TtsPatch::new(control.patch(ticks));
                                ui.request_repaint();
                            }
                        });
                    });
                }
            });
        }
        let mut typing = false;
        layout.section(ui, &text::BY_LANGUAGE.to_string(), |ui| {
            let mut languages = Vec::new();
            for &(name, tag) in SPEECH_LANGUAGES {
                if !languages.iter().any(|(value, _)| value == tag) {
                    languages.push((tag.to_owned(), name.to_owned()));
                }
            }
            if self.language.is_empty() {
                self.language = "ja".into();
            }
            let label = text::ROUTING_LANGUAGE.to_string();
            layout.stacked_row(ui, &label, Some(&text::ROUTING_HELP.to_string()), |ui| {
                ui.select(&mut self.language, &languages).small().w_fill().disabled(off).aria_label(&label).response();
            });
            self.load(&saved);
            let mut models = vec![(String::new(), text::ROUTING_DEFAULT.to_string())];
            if self.language == "ja" || kind == "core.tts.speechcpp" || self.model == "japanese" {
                models.push(("japanese".into(), self.profile("japanese", text::ROUTING_JAPANESE.to_string())));
            }
            models.push(("multilingual".into(), self.profile("multilingual", text::ROUTING_MULTILINGUAL.to_string())));
            let label = text::ROUTING_MODEL.to_string();
            layout.stacked_row(ui, &label, None, |ui| {
                ui.select(&mut self.model, &models).small().w_fill().disabled(off).aria_label(&label).response();
            });
            let engine = self.model == "japanese" && super::voices_of(kind).is_some();
            let label = text::ROUTING_VOICE.to_string();
            if engine {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Warning} message={&text::ROUTING_ENGINE.to_string()} />
                });
            } else if !self.model.is_empty() {
                layout.stacked_row(ui, &label, None, |ui| {
                    typing = ui.text_input(&mut self.voice).small().w_fill().disabled(off).aria_label(&label).response().focused();
                });
            }
            let invalid = !self.model.is_empty() && tts_page::voice_to_save(&self.voice).is_none();
            if invalid {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Warning} message={&tts_text::VOICE_INVALID.to_string()} />
                });
            }
            if ui.button(text::ROUTING_SAVE.to_string()).small().outline().disabled(off || invalid).clicked() {
                if engine {
                    self.voice.clear();
                }
                self.pending = self.patch(&saved);
            }
            if let Some(message) = self.writes.refusal("tts.voice") {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Warning} message={message} />
                });
            }
            if self.pending.is_some() || self.writes.has_pending() {
                ui.request_repaint_after(std::time::Duration::from_millis(50));
            }
        });
        typing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_follow_the_language_and_default_clears_an_assignment() {
        let saved = json!({"language_voices":{"en":{"model":"multilingual","voice":"amy"}}});
        let mut editor = Editor { language: "en".into(), ..Default::default() };
        editor.load(&saved);
        assert_eq!(editor.voice, "amy");
        editor.voice = "draft".into();
        editor.load(&saved);
        assert_eq!(editor.voice, "draft");
        editor.model.clear();
        assert!(editor.patch(&saved).is_some());
        editor.language = "ja".into();
        editor.load(&saved);
        assert!(editor.voice.is_empty());
        editor.model = "multilingual".into();
        assert!(editor.patch(&saved).is_some());
    }
}
