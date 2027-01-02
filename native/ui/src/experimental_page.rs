//! The Experimental features page of the settings: the features that are still being tried out,
//! each off until it is turned on here, and the avatar link's parts and names.
//!
//! The rules are the shipping app's (`ExperimentalFeatures.tsx`, `AvatarParameters.tsx`,
//! `experimentalFeatures.ts`, `avatarParameters.ts`):
//!
//! - One switch for each feature shown in CPUI, saved one at a time
//!   with `/set/data/experimental_features` (`{id: on}`). What turning a feature on changes beyond
//!   it is said in a sentence under the feature's name, where it is read before the switch is
//!   pressed, and what the feature does is the hint after that sentence.
//! - With Saved phrases on, a row leads to the page it adds.
//! - With the avatar link on, its three parts follow, each with its switch, saved with
//!   `/set/data/avatar_parameters` (`{part: on}`). While a part is on, the names of its
//!   parameters follow, each saved by itself (`{names: {part: name}}`) on Enter or when the
//!   keyboard leaves it. A name the core would refuse is not sent, and why is said under it.
//!   An empty name is a value that is not sent or heard.
//!
//! The page changes nothing by being shown.

use std::sync::{Arc, atomic::{AtomicU32, Ordering}};
use astarot_core::controller::VoiceEnrollment;
use astarot_core::config::{Config, keys};
use astarot_i18n::keys::config_page::experimental_features as text;
use astarot_i18n::keys::config_page::experimental_features::items::avatar_parameters as avatar_text;
use astarot_i18n::keys::cpui::settings::experimental_features as own_text;
use astarot_i18n::keys::cpui::settings::placeholders as placeholder_text;
use astarot_i18n::{Key, tr};
use cpui::Ui;
use segal_cpui::{
    ReadoutTone, SegalTheme, SwitchOptions, lead_description, scaled_switch, setting_toggle_row,
    setting_toggle_row_with_lead,
};
use serde_json::{Value, json};

use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{AvatarParametersChange, ExperimentalFeaturesChange, FromRequest};
use crate::core_link::CoreLink;
use crate::setting_rows::{TextRow, Texts, Writes, land, page_pointer, said_under, text_row};
use crate::settings_frame::{PageId, PageUi, sections};

/// The proxy and Codex switches are available only after opting in to Talk AI.
pub const FEATURES: &[(&str, Key, Key, Key)] = &[
    ("saved_phrases", text::items::saved_phrases::LABEL, own_text::SAVED_PHRASES_DESC, text::items::saved_phrases::LEAD),
    ("talk_ai_conversation", text::items::talk_ai_conversation::LABEL, text::items::talk_ai_conversation::DESC, text::items::talk_ai_conversation::LEAD),
    ("talk_ai_proxy", text::items::talk_ai_proxy::LABEL, text::items::talk_ai_proxy::DESC, text::items::talk_ai_proxy::LEAD),
    ("avatar_parameters", avatar_text::LABEL, avatar_text::DESC, avatar_text::LEAD),
    ("own_voice", text::items::own_voice::LABEL, text::items::own_voice::DESC, text::items::own_voice::LEAD),
    (
        "external_cli_translation",
        text::items::external_cli_translation::LABEL,
        text::items::external_cli_translation::DESC,
        text::items::external_cli_translation::LEAD,
    ),
    (
        "sound_events",
        text::items::sound_events::LABEL,
        text::items::sound_events::DESC,
        text::items::sound_events::LEAD,
    ),
    ("talk_ai_codex", text::items::talk_ai_codex::LABEL, text::items::talk_ai_codex::DESC, text::items::talk_ai_codex::LEAD),
];

/// The avatar link's parts, with their words, and the parameters each part names.
pub const AVATAR_SWITCHES: [(&str, Key, Key, &[&str]); 3] = [
    ("state", avatar_text::state::LABEL, avatar_text::state::DESC, &["speaking", "translating", "rvc"]),
    (
        "controls",
        avatar_text::controls::LABEL,
        avatar_text::controls::DESC,
        &["toggle_translation", "toggle_tts", "toggle_captions", "your_language", "target_language"],
    ),
    ("proxy", avatar_text::proxy::LABEL, avatar_text::proxy::DESC, &["proxy"]),
];

/// Each parameter's default name, as the core has it (`AVATAR_PARAMETER_NAMES`).
pub const AVATAR_DEFAULT_NAMES: [(&str, &str); 9] = [
    ("speaking", "ASTAROT/Speaking"),
    ("translating", "ASTAROT/Translating"),
    ("rvc", "ASTAROT/RVC"),
    ("toggle_translation", "ASTAROT/Toggle/Translation"),
    ("toggle_tts", "ASTAROT/Toggle/TTS"),
    ("toggle_captions", "ASTAROT/Toggle/Captions"),
    ("your_language", "ASTAROT/Lang/Mine"),
    ("target_language", "ASTAROT/Lang/Theirs"),
    ("proxy", "ASTAROT/Proxy"),
];

/// `{key: value}`.
fn one(key: &str, value: Value) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(key.to_owned(), value);
    Value::Object(map)
}

/// The longest name the core keeps (`AVATAR_PARAMETER_MAX_CHARS`).
pub const AVATAR_NAME_MAX_CHARS: usize = 64;

/// The row of a feature's switch, by its id among the settings the search finds.
pub fn feature_row_id(feature: &str) -> &'static str {
    match feature {
        "saved_phrases" => "experimental_features.saved_phrases",
        "talk_ai_conversation" => "experimental_features.talk_ai_conversation",
        "talk_ai_codex" => "experimental_features.talk_ai_codex",
        "talk_ai_proxy" => "experimental_features.talk_ai_proxy",
        "own_voice" => "experimental_features.own_voice",
        "avatar_parameters" => "experimental_features.avatar_parameters",
        "external_cli_translation" => "experimental_features.external_cli_translation",
        "sound_events" => "experimental_features.sound_events",
        _ => "experimental_features.other",
    }
}

/// The row of a part's switch of the avatar link.
pub fn avatar_switch_row_id(part: &str) -> &'static str {
    match part {
        "state" => "experimental_features.avatar_parameters.state",
        "controls" => "experimental_features.avatar_parameters.controls",
        "proxy" => "experimental_features.avatar_parameters.proxy",
        _ => "experimental_features.avatar_parameters.other",
    }
}

/// The row of a parameter's name.
pub fn avatar_name_row_id(part: &str) -> &'static str {
    match part {
        "speaking" => "avatar_parameter_speaking",
        "translating" => "avatar_parameter_translating",
        "rvc" => "avatar_parameter_rvc",
        "toggle_translation" => "avatar_parameter_toggle_translation",
        "toggle_tts" => "avatar_parameter_toggle_tts",
        "toggle_captions" => "avatar_parameter_toggle_captions",
        "your_language" => "avatar_parameter_your_language",
        "target_language" => "avatar_parameter_target_language",
        "proxy" => "avatar_parameter_proxy",
        _ => "avatar_parameter_other",
    }
}

/// The name and the description of a parameter's row.
pub fn avatar_name_words(part: &str) -> (Key, Key) {
    use avatar_text::names;
    match part {
        "speaking" => (names::speaking::LABEL, names::speaking::DESC),
        "translating" => (names::translating::LABEL, names::translating::DESC),
        "rvc" => (names::rvc::LABEL, names::rvc::DESC),
        "toggle_translation" => (names::toggle_translation::LABEL, names::toggle_translation::DESC),
        "toggle_tts" => (names::toggle_tts::LABEL, names::toggle_tts::DESC),
        "toggle_captions" => (names::toggle_captions::LABEL, names::toggle_captions::DESC),
        "your_language" => (names::your_language::LABEL, names::your_language::DESC),
        "target_language" => (names::target_language::LABEL, names::target_language::DESC),
        _ => (names::proxy::LABEL, names::proxy::DESC),
    }
}

/// Whether the feature `id` is on in the saved `EXPERIMENTAL_FEATURES`.
pub fn is_feature_on(features: &Value, id: &str) -> bool {
    features.get(id).and_then(Value::as_bool).unwrap_or(false)
}

/// The avatar link's setting as the core keeps it, with the defaults where it says nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarParameters {
    pub state: bool,
    pub controls: bool,
    pub proxy: bool,
    /// Each part's name, in the order of [`AVATAR_DEFAULT_NAMES`].
    pub names: Vec<(&'static str, String)>,
}

impl AvatarParameters {
    pub fn of(value: &Value) -> Self {
        let flag = |part: &str| value.get(part).and_then(Value::as_bool).unwrap_or(true);
        let names = AVATAR_DEFAULT_NAMES
            .iter()
            .map(|(part, default)| {
                let name = value.get("names").and_then(|names| names.get(part)).and_then(Value::as_str).unwrap_or(default);
                (*part, name.to_owned())
            })
            .collect();
        Self { state: flag("state"), controls: flag("controls"), proxy: flag("proxy"), names }
    }

    pub fn switch(&self, part: &str) -> bool {
        match part {
            "state" => self.state,
            "controls" => self.controls,
            _ => self.proxy,
        }
    }

    pub fn name(&self, part: &str) -> &str {
        self.names.iter().find(|(name, _)| *name == part).map_or("", |(_, name)| name.as_str())
    }
}

/// Why the core would refuse `name` for a parameter whose other parts are named `others`, as a
/// key of the page's words; none when it takes it. An empty name is always taken: that value is
/// not sent or heard.
pub fn avatar_name_problem(name: &str, others: &[&str]) -> Option<Key> {
    if name.is_empty() {
        return None;
    }
    if name.chars().count() > AVATAR_NAME_MAX_CHARS {
        return Some(avatar_text::errors::TOO_LONG);
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/')) {
        return Some(avatar_text::errors::CHARACTERS);
    }
    if name.starts_with('/') || name.ends_with('/') || name.contains("//") {
        return Some(avatar_text::errors::SLASH);
    }
    if others.contains(&name) {
        return Some(avatar_text::errors::TAKEN);
    }
    None
}

struct Recording {
    enrollment: Arc<VoiceEnrollment>,
    seconds: Arc<AtomicU32>,
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.enrollment.cancel();
    }
}

/// The page over a [`CoreLink`].
#[derive(Default)]
pub struct ExperimentalPage {
    writes: Writes,
    texts: Texts,
    voice_task: Option<std::thread::JoinHandle<bool>>,
    recording: Option<Recording>,
    voice_error: bool,
}

impl ExperimentalPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Once a frame while the page is shown: takes the core's answers.
    pub fn poll(&mut self, link: &CoreLink) {
        self.writes.poll(link);
    }

    /// Whether a change still waits for the core's answer.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// The page is no longer shown: a name typed and not saved yet is saved now, as when the
    /// keyboard leaves its field.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        if let Some(recording) = &self.recording {
            recording.enrollment.cancel();
        }
        let left = self.texts.take_left();
        if left.is_empty() {
            return;
        }
        let saved = AvatarParameters::of(&config.read_json(keys::AVATAR_PARAMETERS));
        for (id, typed) in left {
            if let Some((part, _)) = AVATAR_DEFAULT_NAMES.iter().find(|(part, _)| avatar_name_row_id(part) == id) {
                self.save_name(part, id, &typed, &saved, link);
            }
        }
    }

    /// The changes of the rows on their way, for a test that refuses one.
    #[doc(hidden)]
    pub fn writes_mut(&mut self) -> &mut Writes {
        &mut self.writes
    }

    /// Sends a name typed for `part`, or says why it is not sent.
    fn save_name(&mut self, part: &str, id: &'static str, typed: &str, saved: &AvatarParameters, link: Option<&CoreLink>) {
        let others: Vec<&str> = saved.names.iter().filter(|(other, _)| *other != part).map(|(_, name)| name.as_str()).collect();
        if let Some(problem) = avatar_name_problem(typed, &others) {
            self.texts.set_problem(id, Some(problem.message().arg("max", AVATAR_NAME_MAX_CHARS.to_string()).to_string()));
            return;
        }
        let Some(link) = link else { return };
        let payload = json!({ "names": one(part, json!(typed)) });
        if self.writes.send_command(
            link,
            id,
            CoreCommand::SetAvatarParameters(Option::<AvatarParametersChange>::from_request(&payload)),
        ) {
            self.texts.sent(id);
        }
    }

    /// Draws the page. Returns the page of the settings its pointer was pressed for.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) -> Option<PageId> {
        let mut open = None;
        let ready = link.is_some_and(CoreLink::is_ready);
        let features = config.read_json(keys::EXPERIMENTAL_FEATURES);
        let avatar = AvatarParameters::of(&config.read_json(keys::AVATAR_PARAMETERS));
        page.section(ui, sections::EXPERIMENTAL_FEATURES, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&text::SECTION_LABEL.to_string()}>
                    {
                        // The heading's note: these features are tried out, and off until turned on.
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&text::NOTICE.to_string()} />
                        });
                        for &(id, label, description, lead) in FEATURES {
                            if matches!(id, "talk_ai_proxy" | "talk_ai_codex") && !is_feature_on(&features, "talk_ai_conversation") {
                                continue;
                            }
                            let on = is_feature_on(&features, id);
                            let row = feature_row_id(id);
                            if let Some(on) = self.switch(ui, theme, page, row, label, description, Some(lead), on, ready) {
                                if let Some(link) = link {
                                    let payload = one(id, json!(on));
                                    self.writes.send_command(
                                        link,
                                        row,
                                        CoreCommand::SetExperimentalFeatures(
                                            Option::<ExperimentalFeaturesChange>::from_request(&payload),
                                        ),
                                    );
                                }
                                ui.request_repaint();
                            }
                            if id == "own_voice" && let Some(link) = link {
                                self.voice(ui, theme, link, on);
                            }
                            if !on {
                                continue;
                            }
                            if id == "saved_phrases" {
                                let label = text::items::saved_phrases::page::LABEL.to_string();
                                let description = text::items::saved_phrases::page::DESC.to_string();
                                let action = astarot_i18n::keys::config_page::side_menu_labels::SAVED_PHRASES.to_string();
                                if page_pointer(ui, theme, page, &label, Some(&description), &action) {
                                    open = Some(PageId::SavedPhrases);
                                }
                            }
                            if id == "avatar_parameters" {
                                self.avatar(ui, theme, page, &avatar, link, ready);
                            }
                        }
                    }
                </setting_group>
            });
        });
        open
    }

    fn voice(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: &CoreLink, on: bool) {
        use text::items::own_voice as words;
        let core = link.backend().core();
        if let Some(task) = self.voice_task.take() {
            if !task.is_finished() {
                self.voice_task = Some(task);
                let mut message = words::WORKING.to_string();
                if let Some(recording) = &self.recording {
                    if !on || ui.button(&words::CANCEL.to_string()).outline().response().clicked() {
                        recording.enrollment.cancel();
                    }
                    let seconds = recording.seconds.load(Ordering::Acquire);
                    if seconds < 10 {
                        message = tr!(words::RECORDING, seconds = seconds).to_string();
                    } else if seconds == u32::MAX {
                        message = words::STARTING.to_string();
                    }
                }
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Info} message={&message} />
                });
                ui.request_repaint();
                return;
            }
            let cancelled = self.recording.take().is_some_and(|recording| recording.enrollment.is_cancelled());
            self.voice_error = !task.join().unwrap_or(false) && !cancelled;
        }
        let registered = core.has_own_voice_data();
        if on && !registered && cfg!(any(windows, target_os = "linux")) {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&words::CONSENT.to_string()} />
            });
            if ui.button(&words::ENROLL.to_string()).outline().disabled(!core.recognition_stopped()).response().clicked() {
                let recording = Recording { enrollment: Arc::default(), seconds: Arc::new(AtomicU32::new(u32::MAX)) };
                self.voice_task = core.start_voice_enrollment(recording.enrollment.clone(), recording.seconds.clone());
                self.voice_error = self.voice_task.is_none();
                self.recording = self.voice_task.as_ref().map(|_| recording);
                ui.request_repaint();
            }
        }
        if registered {
            if core.own_voice_registered() {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Info} message={&words::REGISTERED.to_string()} />
                });
            }
            if ui.button(&words::DELETE.to_string()).outline().response().clicked() {
                let core = core.clone();
                self.voice_task = std::thread::Builder::new().spawn(move || core.delete_own_voice()).ok();
                self.voice_error = self.voice_task.is_none();
                ui.request_repaint();
            }
        }
        if self.voice_error {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&words::FAILED.to_string()} />
            });
        }
    }

    /// The avatar link's parts and, under each part that is on, its parameters' names.
    fn avatar(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, avatar: &AvatarParameters, link: Option<&CoreLink>, ready: bool) {
        for (part, label, description, names) in AVATAR_SWITCHES {
            let on = avatar.switch(part);
            let row = avatar_switch_row_id(part);
            if let Some(on) = self.switch(ui, theme, page, row, label, description, None, on, ready) {
                if let Some(link) = link {
                    let payload = one(part, json!(on));
                    self.writes.send_command(
                        link,
                        row,
                        CoreCommand::SetAvatarParameters(Option::<AvatarParametersChange>::from_request(&payload)),
                    );
                }
                ui.request_repaint();
            }
            if !on {
                for name in names {
                    self.texts.forget(avatar_name_row_id(name));
                }
                continue;
            }
            for name in names {
                let id = avatar_name_row_id(name);
                let (label, description) = avatar_name_words(name);
                // Empty is a real state here: the value is neither sent nor heard. The default
                // name follows it, said to be the default, so that turning one back on does
                // not need the manual.
                let placeholder = AVATAR_DEFAULT_NAMES.iter().find(|(part, _)| *part == *name).map(|(_, default)| tr!(placeholder_text::AVATAR_PARAMETER_OFF, name = *default).to_string());
                let typed = text_row(
                    ui,
                    theme,
                    page,
                    &mut self.texts,
                    TextRow {
                        blocked: None,
                        range: None,
                        id,
                        label,
                        description: Some(description),
                        saved: avatar.name(name),
                        placeholder,
                        width: 320.0,
                        disabled: !ready,
                        pending: self.writes.is_pending(id),
                        refusal: self.writes.refusal(id),
                    },
                );
                if let Some(typed) = typed {
                    self.save_name(name, id, &typed, avatar, link);
                }
            }
        }
    }

    /// A row with one switch. With a `lead`, the sentence stays on screen under the row's name and
    /// `description` is the hint after it ([`setting_toggle_row_with_lead`]); else `description` is
    /// the hint of the name ([`setting_toggle_row`]). Answers the value a press asks for.
    #[allow(clippy::too_many_arguments)]
    fn switch(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        id: &'static str,
        label: Key,
        description: Key,
        lead: Option<Key>,
        on: bool,
        ready: bool,
    ) -> Option<bool> {
        let label = label.to_string();
        let description = description.to_string();
        let mut lead = lead.map(|lead| lead.to_string());
        let description = if ["saved_phrases", "sound_events", "avatar_parameters"].iter().any(|feature| feature_row_id(feature) == id)
            && let Some(summary) = lead.take()
        {
            format!("{summary}\n\n{description}")
        } else {
            description
        };
        // Local features put both sentences in the hint. The switch always exposes both.
        let described = match &lead {
            Some(lead) => lead_description(lead, &description),
            None => description.clone(),
        };
        let disabled = !ready || self.writes.is_pending(id);
        let mut switch_resp = None;
        let control = |ui: &mut Ui<'_>| {
            let mut shown = on;
            let response = scaled_switch(ui, theme, &mut shown, "", SwitchOptions { disabled, name: Some(&label), description: Some(&described), at_row_end: true, ..SwitchOptions::default() });
            land(ui, page, id, &response, disabled);
            let focused = response.focused();
            switch_resp = Some(response);
            focused
        };
        let interaction = match &lead {
            Some(lead) => setting_toggle_row_with_lead(ui, theme, &label, lead, &description, control),
            None => setting_toggle_row(ui, theme, &label, Some(&description), control),
        };
        let pressed = switch_resp.as_ref().is_some_and(|switch| interaction.toggle_switch(ui, switch, disabled));
        said_under(ui, theme, None, self.writes.refusal(id));
        pressed.then_some(!on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_the_page_cancels_pending_enrollment() {
        let cancel = Arc::new(VoiceEnrollment::default());
        let page = ExperimentalPage {
            recording: Some(Recording { enrollment: cancel.clone(), seconds: Arc::default() }),
            ..Default::default()
        };
        assert!(!cancel.is_cancelled());
        drop(page);
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn switches_match_the_core() {
        let ids: Vec<&str> = FEATURES.iter().map(|(id, ..)| *id).collect();
        assert_eq!(ids, astarot_core::config::schema::EXPERIMENTAL_FEATURE_IDS);
        let parts: Vec<&str> = AVATAR_DEFAULT_NAMES.iter().map(|(part, _)| *part).collect();
        let core: Vec<&str> = astarot_core::config::schema::AVATAR_PARAMETER_NAMES.iter().map(|(part, _)| *part).collect();
        assert_eq!(parts, core);
        assert_eq!(AVATAR_DEFAULT_NAMES.to_vec(), astarot_core::config::schema::AVATAR_PARAMETER_NAMES.to_vec());
        // Every part is under one switch.
        let mut grouped: Vec<&str> = AVATAR_SWITCHES.iter().flat_map(|(_, _, _, names)| names.iter().copied()).collect();
        grouped.sort_unstable();
        let mut all = parts.clone();
        all.sort_unstable();
        assert_eq!(grouped, all);
    }

    #[test]
    fn a_name_is_checked_as_the_core_checks_it() {
        assert_eq!(avatar_name_problem("", &["", ""]), None, "empty turns the value off, and may repeat");
        assert_eq!(avatar_name_problem("ASTAROT/Speaking", &[]), None);
        assert_eq!(avatar_name_problem(&"a".repeat(65), &[]), Some(avatar_text::errors::TOO_LONG));
        assert_eq!(avatar_name_problem("日本語", &[]), Some(avatar_text::errors::CHARACTERS));
        assert_eq!(avatar_name_problem("a b", &[]), Some(avatar_text::errors::CHARACTERS));
        for slash in ["/a", "a/", "a//b"] {
            assert_eq!(avatar_name_problem(slash, &[]), Some(avatar_text::errors::SLASH), "{slash}");
        }
        assert_eq!(avatar_name_problem("ASTAROT/RVC", &["ASTAROT/RVC"]), Some(avatar_text::errors::TAKEN));
        // The same rule as the core's.
        for name in ["", "ASTAROT/Speaking", "a.b-c_d/e", "/a", "a//b", "日本語"] {
            assert_eq!(avatar_name_problem(name, &[]).is_none(), astarot_core::config::schema::is_valid_avatar_parameter_name(name), "{name}");
        }
    }

    #[test]
    fn the_saved_link_is_read_with_the_defaults_where_it_says_nothing() {
        let read = AvatarParameters::of(&json!({ "controls": false, "names": { "rvc": "Mine/RVC", "speaking": 3 } }));
        assert!(read.state && !read.controls && read.proxy);
        assert_eq!(read.name("rvc"), "Mine/RVC");
        assert_eq!(read.name("speaking"), "ASTAROT/Speaking", "a name that is not text is the default");
        assert!(is_feature_on(&json!({ "avatar_parameters": true }), "avatar_parameters"));
        assert!(!is_feature_on(&json!({ "avatar_parameters": "true" }), "avatar_parameters"));
    }
}
