//! The voices of the engines that read Japanese aloud, but for speech.cpp: what an engine
//! answered when it was asked for them, the choice among them, and what a voice asks of its user.
//!
//! - The page of text to speech and the detail panel of a node choose a voice with the parts here.
//! - The credit of a voice of in-app VOICEVOX, the way to its terms and their limits stand right
//!   under the choice ([`show_terms`]; ADR-019, Decision, item 6(a)).
//! - An installed engine is asked only when the user says so. In-app VOICEVOX has no engine to
//!   reach: its list is read from the disk.

use astarot_core::config::EngineVoice;
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{EngineVoicesQuery, FromRequest};
use astarot_i18n::errors::{self, ErrorContext};
use astarot_i18n::keys::cpui::settings::tts as own_text;
use astarot_i18n::keys::node_graph;
use astarot_i18n::keys::voice_ui::{self, voicevox as voicevox_text};
use astarot_i18n::{Key, tr};
use cpui::{Font, FontWeight, Response, Ui};
use segal_cpui::{ReadoutTone, SegalTheme};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot};
use crate::tts_page::{InstalledEngine, VOICEVOX_CORE};

/// Stands for a saved voice whose id belongs to another voice now. No engine has such an id.
const SAVED_APART: &str = "saved";
const NO_VOICE_CONVERSION: &str = "no_voice_conversion";
const USE_RESTRICTIONS: [&str; 4] = [
    "personal_non_commercial",
    "company_use_needs_permission",
    "commercial_use_needs_permission",
    "no_audio_works",
];
/// Characters whose own terms add clauses beyond `TERMS.txt` (ADR-019, Issue #1747, PR #1778).
const VOICEVOX_CONDITIONS: [(&str, &str); 5] = [
    ("3474ee95-c274-47f9-aa1a-8322163d96f1", "amehare_hau"),
    ("0f56c2f2-644c-49c9-8989-94e11f7129d0", "goki"),
    ("9f3ee141-26ad-437e-97bd-d22298d02ad2", "mochiko"),
    ("882a636f-3bac-431a-966d-c5e6bba9f949", "nurse_robo"),
    ("cc7baa71-6c74-4399-803b-b60576176a08", "satoishi_yuka"),
];

/// The last question to an engine for its voices, and its answer.
#[derive(Default)]
pub struct VoiceCheck {
    slot: RequestSlot,
    answer: Option<Value>,
    /// The engine and the address that were asked: the answer belongs to them only.
    asked: Option<(String, String)>,
    sent: u64,
}

impl VoiceCheck {
    /// Asks `engine` at `url` for its voices. In-app VOICEVOX has no address.
    pub fn ask(&mut self, link: &CoreLink, engine: &str, url: &str) {
        self.sent += 1;
        let request = json!({ "engine": engine, "url": url, "request_id": format!("cpui-tts-{}", self.sent) });
        let query = Option::<EngineVoicesQuery>::from_request(&request);
        self.slot.send_command(link, CoreCommand::GetTtsEngineVoices(query));
        self.answer = None;
        self.asked = Some((engine.to_owned(), url.to_owned()));
    }

    pub fn poll(&mut self, link: &CoreLink) {
        if let Some(reply) = self.slot.poll(link) {
            self.answer = Some(reply.outcome.unwrap_or_else(|error| json!({ "connected": false, "error_code": error.error_code().unwrap_or_default() })));
        }
    }

    pub fn is_pending(&self) -> bool {
        self.slot.is_pending()
    }

    /// The last answer, whatever was asked.
    pub fn last(&self) -> Option<&Value> {
        self.answer.as_ref()
    }

    /// The answer of `engine` at `url`: after a change of the address, the voices of the address
    /// before are not offered.
    pub fn answer(&self, engine: &str, url: &str) -> Option<&Value> {
        self.asked.as_ref().filter(|(id, at)| id == engine && at == url)?;
        self.answer.as_ref().filter(|answer| match answer.get("engine") {
            None => engine != VOICEVOX_CORE,
            Some(id) => id.as_str() == Some(engine),
        })
    }

    /// Takes an answer as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, engine: &str, url: &str, answer: Value) {
        self.asked = Some((engine.to_owned(), url.to_owned()));
        self.answer = Some(answer);
    }
}

/// Whether the engine can be read with now.
fn is_connected(answer: &Value) -> bool {
    answer.get("connected").and_then(Value::as_bool) == Some(true)
}

fn error_code(answer: &Value) -> Option<&str> {
    answer.get("error_code").and_then(Value::as_str).filter(|code| !code.is_empty())
}

/// The voices of an answer. In-app VOICEVOX lists those of its voice packs before its runtime is
/// set up.
pub fn voices(answer: Option<&Value>) -> &[Value] {
    answer.and_then(|answer| answer.get("voices")?.as_array()).map_or(&[], Vec::as_slice)
}

fn text<'a>(voice: &'a Value, field: &str) -> &'a str {
    voice.get(field).and_then(Value::as_str).unwrap_or_default()
}

/// The voice `id` among `voices`.
pub fn listed<'a>(voices: &'a [Value], id: &str) -> Option<&'a Value> {
    voices.iter().find(|voice| text(voice, "id") == id)
}

/// The voice that `engine` reads with for `saved`. In-app VOICEVOX goes by the id. An installed
/// engine may give its voices other ids, so there the names count too, as in the reader
/// (`astarot_tts::engines::find_voice`).
pub fn read_with<'a>(engine: &str, voices: &'a [Value], saved: &EngineVoice) -> Option<&'a Value> {
    let by_id = listed(voices, &saved.id);
    if engine == VOICEVOX_CORE || saved.speaker.is_empty() {
        return by_id;
    }
    let named = |voice: &&Value| text(voice, "speaker") == saved.speaker && text(voice, "style") == saved.style;
    by_id.filter(named).or_else(|| voices.iter().find(named))
}

/// The id by which the choices of [`options`] show `saved`.
pub fn shown_id(engine: &str, voices: &[Value], saved: &EngineVoice) -> String {
    match read_with(engine, voices, saved) {
        Some(voice) => text(voice, "id").to_owned(),
        // Another voice has the id now: the saved one stands apart from it.
        None if listed(voices, &saved.id).is_some() => SAVED_APART.to_owned(),
        None => saved.id.clone(),
    }
}

/// The voice `id` as it is saved. A voice that is not listed has no names.
pub fn chosen(voices: &[Value], id: &str) -> EngineVoice {
    let of = |field: &str| listed(voices, id).map(|voice| text(voice, field)).unwrap_or_default().to_owned();
    EngineVoice { id: id.to_owned(), speaker: of("speaker"), style: of("style") }
}

/// The choices of a voice: none, the saved one while its engine does not list it, and the listed
/// ones.
pub fn options(engine: &str, voices: &[Value], saved: Option<&EngineVoice>) -> Vec<(String, String)> {
    let mut options = vec![(String::new(), voice_ui::engine::VOICE_UNSET.to_string())];
    if let Some(saved) = saved.filter(|saved| !saved.id.is_empty() && read_with(engine, voices, saved).is_none()) {
        options.push((shown_id(engine, voices, saved), tr!(voice_ui::engine::VOICE_SAVED, speaker = saved.speaker.as_str(), style = saved.style.as_str()).to_string()));
    }
    options.extend(voices.iter().map(|voice| {
        (text(voice, "id").to_owned(), tr!(own_text::ENGINE_VOICE, speaker = text(voice, "speaker"), style = text(voice, "style")).to_string())
    }));
    options
}

/// What the check of an installed engine found.
pub fn installed_readout(engine: InstalledEngine, answer: Option<&Value>, checking: bool) -> (ReadoutTone, String) {
    match answer {
        _ if checking => (ReadoutTone::Info, voice_ui::engine::CHECKING.to_string()),
        None => (ReadoutTone::Info, own_text::CHECK_ON_REQUEST.to_string()),
        Some(answer) if is_connected(answer) => {
            (ReadoutTone::Active, tr!(voice_ui::engine::CONNECTED, engine = engine.name, version = text(answer, "version")).to_string())
        }
        Some(answer) if error_code(answer) == Some("tts_engine_url_invalid") => (ReadoutTone::Failed, voice_ui::errors::TTS_ENGINE_URL_INVALID.to_string()),
        Some(_) => (ReadoutTone::Warning, voice_ui::engine::NOT_CONNECTED.to_string()),
    }
}

/// Why an installed engine that was reached lists no voice: the list could not be read, or it has
/// none.
pub fn no_voices(answer: &Value) -> Option<(ReadoutTone, Key)> {
    (is_connected(answer) && voices(Some(answer)).is_empty()).then(|| match error_code(answer) {
        Some(_) => (ReadoutTone::Warning, own_text::VOICES_FAILED),
        None => (ReadoutTone::Info, voice_ui::engine::NO_VOICES),
    })
}

/// The reminder of the credit and the terms of an installed engine's voices (ADR-008, #614).
pub fn engine_credit(engine: &str) -> Option<String> {
    Key::find(&format!("voice_ui.engine.credit.{engine}")).filter(|key| key.variables().is_empty()).map(|key| key.to_string())
}

/// What in-app VOICEVOX lacks to read, for a screen that leads to the page that sets it up.
pub fn in_app_missing(answer: Option<&Value>) -> Option<Key> {
    Some(match error_code(answer?)? {
        "voicevox_worker_missing" => voicevox_text::VOICEVOX_WORKER_MISSING,
        "voicevox_model_missing" => node_graph::settings::VOICEVOX_PACK_MISSING,
        _ => node_graph::settings::VOICEVOX_RUNTIME_MISSING,
    })
}

/// What in-app VOICEVOX can do now, on the page that sets it up.
pub fn in_app_readout(answer: Option<&Value>, checking: bool) -> (ReadoutTone, String) {
    let Some(answer) = answer.filter(|_| !checking) else {
        return (ReadoutTone::Info, voicevox_text::CHECKING.to_string());
    };
    if let Some(code) = error_code(answer) {
        // What in-app VOICEVOX misses has words of its own here.
        let words = Key::find(&format!("voice_ui.voicevox.{code}"))
            .filter(|key| key.variables().is_empty())
            .map_or_else(|| code_words(code), |key| key.to_string());
        return (ReadoutTone::Warning, words);
    }
    if let Some(worker) = answer.get("voicevox").and_then(Value::as_object) {
        let state = worker.get("state").and_then(Value::as_str).unwrap_or_default();
        if state == "starting" {
            return (ReadoutTone::Info, voicevox_text::STARTING.to_string());
        }
        if state == "failed"
            && let Some(code) = worker.get("error_code").and_then(Value::as_str).filter(|c| !c.is_empty())
        {
            return (ReadoutTone::Failed, code_words(code));
        }
        if state == "ready"
            && let Some(synthesis) = worker.get("synthesis").and_then(Value::as_str).filter(|s| !s.is_empty())
        {
            let gpu = worker.get("gpu").and_then(Value::as_bool) == Some(true);
            let speed = worker.get("speed").map(|v| v.to_string()).unwrap_or_default();
            return match (synthesis, gpu) {
                ("whole", true) => (ReadoutTone::Warning, tr!(voicevox_text::WHOLE_GPU, speed = speed).to_string()),
                ("whole", false) => (ReadoutTone::Warning, tr!(voicevox_text::WHOLE_CPU, speed = speed).to_string()),
                (_, true) => (ReadoutTone::Active, tr!(voicevox_text::PARTS_GPU, speed = speed).to_string()),
                (_, false) => (ReadoutTone::Active, tr!(voicevox_text::PARTS_CPU, speed = speed).to_string()),
            };
        }
    }
    (ReadoutTone::Active, tr!(voicevox_text::READY, version = text(answer, "version")).to_string())
}

/// The words of a code the core gave in an answer, not as a refusal.
pub(crate) fn code_words(code: &str) -> String {
    match errors::error_key(code, ErrorContext::Voice, &[]).filter(|key| key.variables().is_empty()) {
        Some(key) => key.to_string(),
        None => code.to_owned(),
    }
}

/// Where the button to a character's terms stands.
#[derive(Clone, Copy)]
pub enum TermsButton {
    /// After the credit, as the buttons of a page start at its left.
    AfterCredit,
    /// At the right edge, as the buttons of a node's details are. `under` puts it on a line of its
    /// own, which the long name of a copy of the terms always has. The credit decides neither. The
    /// date of a copy moves to the tooltip where the line has no room for it.
    RowEnd { under: bool },
}

/// What the voice chosen of in-app VOICEVOX asks of its user: the exact credit, the way to the
/// character's terms, their conditions and what they limit. `after_credit` draws beside the
/// credit, `converted` is whether speech goes through the voice conversion, and `stop` sees each
/// button. Answers the page to open.
pub fn show_terms(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    voice: &Value,
    converted: bool,
    place: TermsButton,
    after_credit: impl FnOnce(&mut Ui<'_>, &str),
    stop: &mut dyn FnMut(&Response),
) -> Option<String> {
    let credit = Some(text(voice, "credit")).filter(|credit| !credit.is_empty())?;
    let speaker = text(voice, "speaker");
    let restrictions: Vec<&str> = voice.get("restrictions").and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut open = None;
    segal_cpui::view!(ui, theme, {
        <col class="w-full gap-xs">
            {
                let small = theme.spacing.small;
                let words = |ui: &mut Ui<'_>| {
                    ui.text(tr!(voicevox_text::CREDIT, credit = credit).to_string())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(theme.typography.description);
                    after_credit(ui, credit);
                };
                let url = text(voice, "terms");
                let copied = archived_on(url);
                let mut button = |ui: &mut Ui<'_>| {
                    if url.is_empty() {
                        return;
                    }
                    let mut label = tr!(voicevox_text::TERMS, name = speaker).to_string();
                    let mut copy = None;
                    if let Some(date) = &copied {
                        let whole = tr!(voicevox_text::TERMS_ARCHIVED, name = speaker, date = date).to_string();
                        if matches!(place, TermsButton::RowEnd { .. }) && small_button_width(ui, &whole) > ui.available_width() {
                            copy = Some(whole);
                        } else {
                            label = whole;
                        }
                    }
                    let button = ui.button(&label).small().outline().icon_end(cpui::IconName::ExternalLink);
                    let button = match &copy {
                        Some(whole) => {
                            let response = button.aria_label(whole).response();
                            segal_cpui::tooltip(ui, theme, &response, whole);
                            response
                        }
                        None => button.response(),
                    };
                    stop(&button);
                    if button.clicked() {
                        open = Some(url.to_owned());
                    }
                };
                match place {
                    TermsButton::AfterCredit => {
                        ui.flow().w_fill().gap(small).items_center().children(|ui| {
                            words(ui);
                            button(ui);
                        });
                    }
                    TermsButton::RowEnd { under } => {
                        let around = if under || copied.is_some() { segal_cpui::style!(theme, "items-end") } else { segal_cpui::style!(theme, "flex-row items-center") };
                        ui.container(around.w_fill().gap(small)).children(|ui| {
                            ui.row().w_fill().gap(small).items_center().children(words);
                            button(ui);
                        });
                    }
                }
                if let Some((_, condition)) = VOICEVOX_CONDITIONS.iter().find(|(uuid, _)| *uuid == text(voice, "speaker_uuid"))
                    && let Some(words) = Key::find(&format!("voice_ui.voicevox.conditions.{condition}")).filter(|key| key.variables().is_empty())
                {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full text-description">{words.to_string()}</text>
                    });
                }
                for kind in restrictions.iter().filter(|kind| USE_RESTRICTIONS.contains(*kind)) {
                    if let Some(note) = Key::find(&format!("model_downloads.restriction.{kind}.note")) {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Warning} message={&note.message().arg("names", speaker).to_string()} />
                        });
                    }
                }
                if restrictions.contains(&NO_VOICE_CONVERSION) {
                    let (tone, words) = if converted { (ReadoutTone::Warning, voicevox_text::NO_CONVERSION_ACTIVE) } else { (ReadoutTone::Info, voicevox_text::NO_CONVERSION) };
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={tone} message={&words.to_string()} />
                    });
                }
            }
        </col>
    });
    open
}

/// The width of CPUI's small button without an icon: the words, a padding and a line on each side.
fn small_button_width(ui: &Ui<'_>, words: &str) -> f32 {
    let theme = ui.theme();
    ui.font_system().measure(Font::ui(theme.font_size_sm).weight(FontWeight::MEDIUM), words).ceil() + theme.control_height_sm + 2.0 * (1.25 * theme.spacing + 1.0)
}

/// Extracts `YYYY-MM-DD` from an Internet Archive Wayback Machine URL (for example WhiteCUL's terms copy).
fn archived_on(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://web.archive.org/web/")?;
    let digits = rest.as_bytes().get(0..8)?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let date = std::str::from_utf8(digits).ok()?;
    Some(format!("{}-{}-{}", &date[0..4], &date[4..6], &date[6..8]))
}
