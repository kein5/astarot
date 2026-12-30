//! Advice only. The catalog stays in its original order for path matching and tie breaks.
use super::{CatalogModel as Model, Config, Hardware, ModelDownloads, keys, model_hardware};
use crate::{first_run::focus_of, settings_frame::usage::picked_purposes};
use astarot_i18n::{keys::recommended, tr};

#[derive(Clone, Copy)]
pub(crate) struct Pick<'a> {
    pub model: &'a Model,
    reason: astarot_i18n::Key,
}

impl Pick<'_> {
    pub fn selected_reason(self, id: &str) -> Option<String> {
        (self.model.id == id).then(|| self.reason.to_string())
    }

    pub fn label(&self) -> String {
        tr!(recommended::OPTION, name = &self.model.name).to_string()
    }
}

pub(crate) struct Picks<'a> {
    pub mic: Option<Pick<'a>>,
    pub listening: Option<Pick<'a>>,
    pub voice: Option<Pick<'a>>,
}

impl<'a> Picks<'a> {
    pub fn card_reason(&self, pick: Pick<'_>) -> String {
        use astarot_i18n::keys::main_page;
        let reason = pick.reason.to_string();
        if let Some(listening) = self.listening
            && pick.model.target == "asr"
        {
            let input = if pick.model.id == listening.model.id {
                main_page::TRANSCRIPTION_RECEIVE
            } else {
                main_page::TRANSCRIPTION_SEND
            };
            return format!("{}\n{reason}", input);
        }
        reason
    }

    /// Whether `model` is recommended for what others say, and another one for the user's own voice.
    pub fn only_for_listening(&self, model: &Model) -> bool {
        let is = |pick: Option<Pick<'_>>| pick.is_some_and(|pick| pick.model.id == model.id);
        is(self.listening) && !is(self.mic)
    }

    pub fn for_model(&self, model: &Model) -> Option<Pick<'a>> {
        [self.mic, self.listening, self.voice]
            .into_iter()
            .flatten()
            .find(|pick| pick.model.id == model.id)
    }
}

struct Catalog<'a> {
    rows: &'a [Model],
    hardware: &'a Hardware,
    both: bool,
    language: &'a str,
}

impl<'a> Catalog<'a> {
    // The first more accurate default file that needs no extra memory or fits alongside
    // the models already recommended for this device (#517, #2135).
    fn strongest(&self, base: Pick<'a>, mode: &str, beside: &[Pick<'a>]) -> Pick<'a> {
        let own = base.model.needs.required_memory();
        for name in &base.model.stronger {
            let Some(model) = self
                .rows
                .iter()
                .find(|row| row.target == base.model.target && row.default_file && row.speech_name == *name)
            else {
                continue;
            };
            let light = model.needs.required_memory().zip(own).is_some_and(|(new, old)| new <= old);
            let needs = beside.iter().map(|p| &p.model.needs).chain([&model.needs]);
            if light || model_hardware::gpu_has_room(self.hardware, mode, needs) {
                let reason = match (model.target.as_str(), light) {
                    ("asr", true) => recommended::FEWER_ERRORS,
                    ("asr", false) => recommended::GPU_ACCURACY,
                    (_, true) => recommended::CLEARER_VOICE,
                    (_, false) => recommended::GPU_VOICE,
                };
                return Pick { model, reason };
            }
        }
        base
    }

    fn recognition(&self, mode: &str) -> (Option<Pick<'a>>, Option<Pick<'a>>) {
        let rows = self.rows.iter().filter(|row| row.target == "asr");
        let by_language = |code: &str| {
            rows.clone()
                .filter(|row| row.supports_recommendation(code))
                .min_by_key(|row| !row.default_file)
        };
        let language = by_language(self.language).or_else(|| by_language("en")).map(|model| Pick {
            model,
            reason: recommended::LANGUAGE_MATCH,
        });
        let detecting = rows
            .filter(|row| row.detects && row.default_file && !row.recommended_for.is_empty())
            .min_by_key(|row| std::cmp::Reverse(row.recommended_for.len()))
            .map(|model| Pick {
                model,
                reason: recommended::AUTO_LANGUAGE,
            });
        let base = if self.both { language } else { detecting.or(language) };
        let mic = base.map(|pick| self.strongest(pick, mode, &[]));
        let listening = mic
            .filter(|pick| self.both && !pick.model.detects)
            .and_then(|pick| detecting.map(|other| self.strongest(other, mode, &[pick])));
        (mic, listening)
    }

    fn picks(&self, asr_mode: &str, voice_mode: &str) -> Picks<'a> {
        let (mic, listening) = self.recognition(asr_mode);
        let target = if self.language == "ja" { "japanese" } else { "multilingual" };
        let voice = self
            .rows
            .iter()
            .filter(|row| row.target == target && !row.recommended_for.is_empty())
            .min_by_key(|row| !row.supports_recommendation(self.language))
            .map(|model| {
                // Even when recognition runs elsewhere, budget as if it shared the voice GPU.
                let pair = if asr_mode == voice_mode {
                    (mic, listening)
                } else {
                    self.recognition(voice_mode)
                };
                let beside: Vec<_> = [pair.0, pair.1].into_iter().flatten().collect();
                self.strongest(
                    Pick {
                        model,
                        reason: recommended::LANGUAGE_MATCH,
                    },
                    voice_mode,
                    &beside,
                )
            });
        Picks { mic, listening, voice }
    }
}

impl Model {
    fn supports_recommendation(&self, code: &str) -> bool {
        self.recommended_for.iter().any(|lang| lang == code)
    }
}

impl ModelDownloads {
    pub(crate) fn recommendations(&self, config: Option<&Config>) -> Picks<'_> {
        let language = astarot_i18n::language().split(['-', '_']).next().unwrap_or_default();
        let purposes = config.and_then(|c| picked_purposes(&c.read(keys::USAGE_PRESETS)));
        let focus = focus_of(purposes.as_deref());
        // Translation shows both recognition switches. With neither visible, assume both.
        let both = focus.translation || !focus.recognition();
        let settings = config.map(|c| c.get("SPEECH_SERVER_SETTINGS")).unwrap_or_default();
        let device = |target: &str| {
            settings["profiles"][target]["device"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("auto")
        };
        Catalog {
            rows: &self.models,
            hardware: &self.hardware,
            both,
            language,
        }
        .picks(
            device("asr"),
            device(if language == "ja" { "japanese" } else { "multilingual" }),
        )
    }

    pub(crate) fn model_options(&self, target: &str, pick: Option<Pick<'_>>) -> Vec<(String, String)> {
        let mut rows = self.downloaded_models(target);
        rows.sort_by_key(|row| !pick.is_some_and(|p| p.model.id == row.id));
        rows.into_iter()
            .map(|row| {
                let label = pick
                    .filter(|p| p.model.id == row.id && self.warning_of(row).is_none())
                    .map_or_else(|| row.name.clone(), |p| p.label());
                (row.id.clone(), label)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // The Japanese catalog's default files and measured peaks. The candidate's card alone
    // makes v5 look smaller than v4.1. Only its passed validation gives the correct threshold.
    fn models() -> Vec<Model> {
        let rows = json!([
            {"id":"v4","target":"japanese","profile":{"recommended_for":["ja"],"stronger":["mf"],"memory_bytes":2040000000}},
            {"id":"v5","target":"japanese","profile":{"name":"mf","memory_bytes":1803886264},
             "guidance":{"validation":{"state":"passed","sampled_peak_bytes":3334471680u64}}},
            {"id":"reazon","target":"asr","profile":{"recommended_for":["ja"],"stronger":["dialogue"],"memory_bytes":869730877}},
            {"id":"other","target":"asr","speech":{"name":"dialogue","default":false},"profile":{"memory_bytes":500000000}},
            {"id":"dialogue","target":"asr","speech":{"name":"dialogue"},"profile":{"memory_bytes":816043786}},
            {"id":"small","target":"asr","speech":{"detects":true},"profile":{"recommended_for":["en","de"],"stronger":["large"],"memory_bytes":1000000000}},
            {"id":"large","target":"asr","speech":{"name":"large","detects":true},"profile":{"memory_bytes":2340000000u64}}
        ]);
        rows.as_array()
            .unwrap()
            .iter()
            .map(|row| Model::parse(row).unwrap())
            .collect()
    }

    fn gpu(total: u64) -> Hardware {
        Hardware::parse(&json!({"phase":"ready","devices":[{"kind":"gpu","name":"Vulkan0","memory_total":total}]}))
    }

    fn ids(picks: Picks<'_>) -> [&str; 3] {
        [picks.mic, picks.listening, picks.voice].map(|p| p.map_or("", |p| p.model.id.as_str()))
    }

    #[test]
    fn the_first_whole_byte_that_fits_includes_vrchat_and_every_concurrent_model() {
        let rows = models();
        for (both, first, below, fits) in [
            (true, 8_240_022_029, ["dialogue", "small", "v4"], ["dialogue", "large", "v4"]),
            (true, 12_408_111_629, ["dialogue", "large", "v4"], ["dialogue", "large", "v5"]),
            (false, 7_219_967_296, ["small", "", "v4"], ["large", "", "v4"]),
            (false, 11_388_056_896, ["large", "", "v4"], ["large", "", "v5"]),
        ] {
            for total in [first - 1, first, first + 1] {
                let hardware = gpu(total);
                let catalog = Catalog {
                    rows: &rows,
                    hardware: &hardware,
                    both,
                    language: "ja",
                };
                assert_eq!(
                    ids(catalog.picks("auto", "auto")),
                    if total < first { below } else { fits },
                    "{total}"
                );
            }
        }
    }

    #[test]
    fn the_installed_choices_follow_each_input_without_changing_path_lookup() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut downloads = ModelDownloads::new();
        downloads.models = models();
        downloads.hardware = gpu(16 << 30);
        downloads.apply_state(&json!({"downloaded":{
            "reazon":{"model":"original"}, "dialogue":{"model":"mic"}, "large":{"model":"ears"},
            "v4":{"model":"saved"}
        }}));
        let picks = downloads.recommendations(None);
        assert_eq!(downloads.model_options("asr", picks.mic)[0].0, "dialogue");
        assert_eq!(downloads.model_options("asr", picks.listening)[0].0, "large");
        let for_listening = |id: &str| picks.only_for_listening(downloads.models.iter().find(|model| model.id == id).unwrap());
        assert_eq!(["dialogue", "large", "small"].map(for_listening), [false, true, false]);
        // One model recommended for both inputs is offered for the user's own voice first.
        let both = Picks { mic: picks.listening, ..picks };
        assert!(!both.only_for_listening(both.listening.unwrap().model));
        assert_eq!(downloads.model_options("japanese", picks.voice).len(), 1);
        assert_eq!(downloads.find_by_path("japanese", "saved").unwrap().id, "v4");
        downloads.apply_state(&json!({"downloaded":{"v4":{"model":"saved"}, "v5":{"model":"new"}}}));
        let choices = downloads.model_options("japanese", downloads.recommendations(None).voice);
        assert_eq!(choices[0].0, "v5");
        assert_eq!(choices[1].0, "v4");
        assert_eq!(downloads.find_by_path("japanese", "saved").unwrap().id, "v4");
    }

    #[test]
    fn a_warning_keeps_the_installed_language_match_first_but_removes_the_badge() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut downloads = ModelDownloads::new();
        downloads.models = models();
        downloads.hardware = gpu(1 << 30);
        downloads.apply_state(&json!({"downloaded":{"reazon":{"model":"one"}, "small":{"model":"two"}}}));
        let pick = downloads.recommendations(None).mic.unwrap();
        assert!(downloads.warning_of(pick.model).is_some());
        let options = downloads.model_options("asr", Some(pick));
        assert_eq!(options[0].0, "small");
        assert_eq!(options[0].1, pick.model.name);
    }

    #[test]
    fn only_lighter_upgrades_survive_missing_gpu_information() {
        let rows = models();
        let mut probing = gpu(16 << 30);
        probing.phase = "probing".into();
        for hardware in [
            Hardware::default(),
            probing,
            gpu(0),
            Hardware::parse(&json!({"phase":"ready","devices":[{"kind":"cpu","memory_total":17179869184u64}]})),
            Hardware::parse(&json!({"phase":"ready","devices":[{"name":"Vulkan0","kind":"igpu","memory_total":17179869184u64}]})),
            Hardware::parse(&json!({"phase":"ready","devices":[{"name":"Vulkan0","kind":"gpu"}]})),
        ] {
            let catalog = Catalog {
                rows: &rows,
                hardware: &hardware,
                both: true,
                language: "ja",
            };
            assert_eq!(ids(catalog.picks("auto", "auto")), ["dialogue", "small", "v4"]);
        }
        let hardware = gpu(12_408_111_629);
        let catalog = Catalog {
            rows: &rows,
            hardware: &hardware,
            both: true,
            language: "ja",
        };
        assert_eq!(ids(catalog.picks("cpu", "auto")), ["dialogue", "small", "v5"]);
        assert_eq!(ids(catalog.picks("auto", "cpu")), ["dialogue", "large", "v4"]);
        let hardware = gpu(12_408_111_628);
        let catalog = Catalog {
            hardware: &hardware,
            ..catalog
        };
        assert_eq!(ids(catalog.picks("cpu", "auto")), ["dialogue", "small", "v4"]);
    }
}
