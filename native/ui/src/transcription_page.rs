//! The Speech recognition page of the settings, after the start and the microphone of the voice
//! route: the engine, the models that recognize on this PC, the APIs that recognize elsewhere,
//! the filter of Whisper's results, and under "More settings" how the microphone's and the
//! speaker's speech is cut into messages.
//!
//! The rules are the shipping app's (`Transcription.tsx`, `AuthKey.tsx`, `WordFilter.tsx`), as
//! far as this screen goes:
//!
//! - The engine is chosen among the ones the core can use now. An API engine is usable once its
//!   key is saved (and, for one's own Whisper server, its address); the ones that are not are
//!   listed under the choice with what they need.
//! - A model of speech.cpp is downloaded only from its review, after the consent
//!   ([`ModelDownloads`]).
//! - An API key is typed into a field that hides it. The saved key is never shown, nor read by
//!   this page ([`key_row`]). A model of the service is chosen once a key is saved.
//! - The filter of Whisper's results is shown while a Whisper engine is chosen. A slider is
//!   saved when it is let go.
//! - The word filter: Enter or "Add" adds the words typed, split at commas; typing alone saves
//!   nothing. A word is removed with its button.
//! - The timeouts are whole seconds. A record timeout longer than the phrase timeout is refused
//!   by the core, so it is not sent.
//!
//! Showing the page asks no service, turns no microphone on and downloads nothing: it reads the
//! settings and the download catalog the core keeps.

use astarot_i18n::keys::cpui::settings::translation as feedback;
use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_core::controller::audio_devices::Source;
use astarot_core::dispatch::{
    CoreCommand, ProviderModelTarget, ProviderUrlTarget, TranscriptionCountField,
    WhisperThresholdField,
};
use astarot_core::protocol::input::{
    ApiUrlInput, FromRequest, Int, Measure, ModelsSource, RealtimeSettingsChange,
    SpeechServerSettingsChange, Text, WordFilterList,
};
use astarot_i18n::keys::config_page::common as common_text;
use astarot_i18n::keys::config_page::transcription as text;
use astarot_i18n::keys::cpui::settings::placeholders as placeholder_text;
use astarot_i18n::keys::cpui::settings::transcription as own_text;
use astarot_i18n::keys::{config_page, model_downloads as download_text, realtime as realtime_text, source_models, speech_servers, transcription_consent};
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::{IconName, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, TrailingControl, setting_group_with_hint, setting_row_trailing, setting_row_with_focus};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot};
use crate::model_downloads::{ModelDownloads, RowAction};
use crate::recognition_language;
use crate::setting_rows::{
    ChoiceRow, Destination, KeyRow, LeadSwitchRow, RemoteSecret, RemoteSecretRow, SliderRow, Sliders, SwitchRow, TextSpec, Texts, Writes,
    choice_row, example_placeholder, language_choice, service_key_row, land, remote_secret_row, said_under,
    show_plaintext_lan_warning, show_remote_command_hint, slider_row, switch_row, switch_row_with_lead, text_field, working_choice_row,
};
use crate::settings_frame::{PageUi, sections};

/// The rows of the page, by their ids among the settings the search finds.
pub mod rows {
    pub const ENGINE: &str = "transcription.engine";
    pub const CAPTION_ADDRESS: &str = "transcription.caption_address";
    pub const CAPTION_MODEL: &str = "transcription.caption_model";
    pub const ASR_AUTH_KEY: &str = "transcription.realtime_asr_auth_key";
    pub const ASR_CHECK: &str = "transcription.realtime_asr_check";
    pub const SERVER: &str = "transcription.server";
    pub const MIC_MODEL: &str = "transcription.mic_model";
    pub const MIC_FALLBACK: &str = "transcription.mic_fallback";
    pub const LISTENING_FALLBACK: &str = "transcription.listening_fallback";
    pub const MIC_LANGUAGE: &str = "transcription.mic_language";
    pub const LISTENING_MODEL: &str = "transcription.listening_model";
    pub const LISTENING_LANGUAGE: &str = "transcription.listening_language";
    pub const DOWNLOADS: &str = "transcription.downloads";
    pub const GROQ_KEY: &str = "transcription.groq_whisper_auth_key";
    pub const GROQ_MODEL: &str = "transcription.select_groq_whisper_model";
    pub const OPENAI_KEY: &str = "transcription.openai_whisper_auth_key";
    pub const OPENAI_MODEL: &str = "transcription.select_openai_whisper_model";
    pub const DEEPGRAM_KEY: &str = "transcription.deepgram_auth_key";
    pub const DEEPGRAM_MODEL: &str = "transcription.select_deepgram_model";
    pub const CUSTOM_URL: &str = "transcription.custom_whisper_url";
    pub const CUSTOM_KEY: &str = "transcription.custom_whisper_auth_key";
    pub const CUSTOM_MODEL: &str = "transcription.select_custom_whisper_model";
    pub const MIC_AVG_LOGPROB: &str = "transcription.mic_avg_logprob";
    pub const MIC_NO_SPEECH_PROB: &str = "transcription.mic_no_speech_prob";
    pub const SPEAKER_AVG_LOGPROB: &str = "transcription.speaker_avg_logprob";
    pub const SPEAKER_NO_SPEECH_PROB: &str = "transcription.speaker_no_speech_prob";
    pub const MIC_CONFIRM_BEFORE_SEND: &str = "transcription.mic_confirm_before_send";
    pub const MIC_FAST_TRANSLATION: &str = "transcription.mic_fast_translation";
    pub const MIC_WORD_FILTER: &str = "transcription.mic_word_filter";
    pub const MIC_RECORD_TIMEOUT: &str = "transcription.mic_record_timeout";
    pub const MIC_PHRASE_TIMEOUT: &str = "transcription.mic_phrase_timeout";
    pub const MIC_MAX_PHRASES: &str = "transcription.mic_max_phrases";
    pub const SPEAKER_RECORD_TIMEOUT: &str = "transcription.speaker_record_timeout";
    pub const SPEAKER_PHRASE_TIMEOUT: &str = "transcription.speaker_phrase_timeout";
    pub const SPEAKER_MAX_PHRASES: &str = "transcription.speaker_max_phrases";
}

/// The engine that recognizes on this PC.
pub const LOCAL_ENGINE: &str = "SpeechCpp";
/// The engines whose results the Whisper filter applies to (`cloudTranscription.ts`).
pub const WHISPER_ENGINES: [&str; 3] = ["Groq_Whisper", "OpenAI_Whisper", "Custom_Whisper"];

/// The engines, in the order the shipping page lists them, with their names.
fn engines() -> [(&'static str, Key); 5] {
    use text::select_transcription_engine::engines::*;
    [(LOCAL_ENGINE, SPEECHCPP), ("Groq_Whisper", GROQ_WHISPER), ("OpenAI_Whisper", OPENAI_WHISPER), ("Deepgram", DEEPGRAM), ("Custom_Whisper", CUSTOM_WHISPER)]
}

/// The name of an engine, as the page shows it; an engine it does not know shows its id.
pub fn engine_name(id: &str) -> String {
    engines().into_iter().find(|(engine, _)| *engine == id).map_or_else(|| id.to_owned(), |(_, name)| name.to_string())
}

/// The words that are added from what was typed into the word filter: split at commas, trimmed,
/// without empty ones and without the ones the list has or that came before
/// (`WordFilter.tsx`).
pub fn words_to_add(typed: &str, listed: &[String]) -> Vec<String> {
    // One look per word, also for a long paste: the words met so far are kept in a set.
    let mut met: std::collections::HashSet<&str> = listed.iter().map(String::as_str).collect();
    let mut added: Vec<String> = Vec::new();
    for word in typed.split(',').map(str::trim).filter(|word| !word.is_empty()) {
        if met.insert(word) {
            added.push(word.to_owned());
        }
    }
    added
}

/// A recognition service that takes an API key, and its model.
struct Service {
    engine: &'static str,
    key_row: &'static str,
    /// The key's name in its endpoints.
    key_name: &'static str,
    key_label: Key,
    key_description: Option<Key>,
    /// Where the user gets a key.
    page: Option<&'static str>,
    model_row: &'static str,
    model_target: ProviderModelTarget,
    model_label: Key,
    saved: fn(&Config) -> Option<String>,
    offered: fn(&Config) -> Vec<Value>,
}

fn services() -> [Service; 4] {
    [
        Service {
            engine: "Groq_Whisper",
            key_row: rows::GROQ_KEY,
            key_name: "groq_whisper_auth_key",
            key_label: text::groq_whisper_auth_key::LABEL,
            key_description: None,
            page: Some("https://console.groq.com/keys"),
            model_row: rows::GROQ_MODEL,
            model_target: ProviderModelTarget::GroqWhisper,
            model_label: text::select_groq_whisper_model::LABEL,
            saved: |config| config.transcription().groq_whisper_model,
            offered: |config| config.offered().groq_whisper_models,
        },
        Service {
            engine: "OpenAI_Whisper",
            key_row: rows::OPENAI_KEY,
            key_name: "openai_whisper_auth_key",
            key_label: text::openai_whisper_auth_key::LABEL,
            key_description: None,
            page: Some("https://platform.openai.com/api-keys"),
            model_row: rows::OPENAI_MODEL,
            model_target: ProviderModelTarget::OpenAiWhisper,
            model_label: text::select_openai_whisper_model::LABEL,
            saved: |config| config.transcription().openai_whisper_model,
            offered: |config| config.offered().openai_whisper_models,
        },
        Service {
            engine: "Deepgram",
            key_row: rows::DEEPGRAM_KEY,
            key_name: "deepgram_auth_key",
            key_label: text::deepgram_auth_key::LABEL,
            key_description: None,
            page: Some("https://console.deepgram.com/"),
            model_row: rows::DEEPGRAM_MODEL,
            model_target: ProviderModelTarget::Deepgram,
            model_label: text::select_deepgram_model::LABEL,
            saved: |config| config.transcription().deepgram_model,
            offered: |config| config.offered().deepgram_models,
        },
        Service {
            engine: "Custom_Whisper",
            key_row: rows::CUSTOM_KEY,
            key_name: "custom_whisper_auth_key",
            key_label: text::custom_whisper_auth_key::LABEL,
            key_description: Some(text::custom_whisper_auth_key::DESC),
            page: None,
            model_row: rows::CUSTOM_MODEL,
            model_target: ProviderModelTarget::CustomWhisper,
            model_label: text::select_custom_whisper_model::LABEL,
            saved: |config| config.transcription().custom_whisper_model,
            offered: |config| config.offered().custom_whisper_models,
        },
    ]
}

/// One of the four thresholds of the Whisper filter: a number the slider holds in hundredths.
struct Threshold {
    row: &'static str,
    field: WhisperThresholdField,
    label: Key,
    description: Key,
    saved: fn(&Config) -> f64,
    min: i64,
    max: i64,
}

fn thresholds() -> [Threshold; 4] {
    use text::whisper_filter::*;
    [
        Threshold { row: rows::MIC_AVG_LOGPROB, field: WhisperThresholdField::MicAvgLogprob, label: mic_avg_logprob::LABEL, description: mic_avg_logprob::DESC, saved: |config| config.transcription().mic_avg_logprob, min: -200, max: 0 },
        Threshold { row: rows::MIC_NO_SPEECH_PROB, field: WhisperThresholdField::MicNoSpeechProb, label: mic_no_speech_prob::LABEL, description: mic_no_speech_prob::DESC, saved: |config| config.transcription().mic_no_speech_prob, min: 0, max: 100 },
        Threshold {
            row: rows::SPEAKER_AVG_LOGPROB,
            field: WhisperThresholdField::SpeakerAvgLogprob,
            label: speaker_avg_logprob::LABEL,
            description: speaker_avg_logprob::DESC,
            saved: |config| config.transcription().speaker_avg_logprob,
            min: -200,
            max: 0,
        },
        Threshold {
            row: rows::SPEAKER_NO_SPEECH_PROB,
            field: WhisperThresholdField::SpeakerNoSpeechProb,
            label: speaker_no_speech_prob::LABEL,
            description: speaker_no_speech_prob::DESC,
            saved: |config| config.transcription().speaker_no_speech_prob,
            min: 0,
            max: 100,
        },
    ]
}

/// A threshold in the slider's hundredths, and back.
pub fn hundredths(value: f64) -> i64 {
    (value * 100.0).round() as i64
}

/// A value in hundredths as the page says it: two decimals.
pub fn said_hundredths(value: i64) -> String {
    // i18n-exempt: a number
    format!("{:.2}", value as f64 / 100.0)
}

/// One of the six timeouts and counts, chosen in whole numbers.
struct Count {
    row: &'static str,
    field: TranscriptionCountField,
    label: Key,
    description: Key,
    saved: fn(&Config) -> i64,
    max: i64,
}

fn mic_counts() -> [Count; 3] {
    [
        Count { row: rows::MIC_RECORD_TIMEOUT, field: TranscriptionCountField::MicRecordTimeout, label: text::mic_record_timeout::LABEL, description: text::mic_record_timeout::DESC, saved: |config| config.transcription().mic_record_timeout, max: 30 },
        Count { row: rows::MIC_PHRASE_TIMEOUT, field: TranscriptionCountField::MicPhraseTimeout, label: text::mic_phrase_timeout::LABEL, description: text::mic_phrase_timeout::DESC, saved: |config| config.transcription().mic_phrase_timeout, max: 30 },
        Count { row: rows::MIC_MAX_PHRASES, field: TranscriptionCountField::MicMaxPhrases, label: text::mic_max_phrase::LABEL, description: text::mic_max_phrase::DESC, saved: |config| config.transcription().mic_max_phrases, max: 30 },
    ]
}

fn speaker_counts() -> [Count; 3] {
    [
        Count {
            row: rows::SPEAKER_RECORD_TIMEOUT,
            field: TranscriptionCountField::SpeakerRecordTimeout,
            label: text::speaker_record_timeout::LABEL,
            description: text::speaker_record_timeout::DESC,
            saved: |config| config.transcription().speaker_record_timeout,
            max: 30,
        },
        Count {
            row: rows::SPEAKER_PHRASE_TIMEOUT,
            field: TranscriptionCountField::SpeakerPhraseTimeout,
            label: text::speaker_phrase_timeout::LABEL,
            description: text::speaker_phrase_timeout::DESC,
            saved: |config| config.transcription().speaker_phrase_timeout,
            max: 30,
        },
        Count {
            row: rows::SPEAKER_MAX_PHRASES,
            field: TranscriptionCountField::SpeakerMaxPhrases,
            label: text::speaker_max_phrase::LABEL,
            description: text::speaker_max_phrase::DESC,
            saved: |config| config.transcription().speaker_max_phrases,
            max: 60,
        },
    ]
}

/// Whether a record timeout and a phrase timeout go together: the record timeout is not longer
/// than the phrase timeout (the core's check, `routes.rs`).
pub fn timeouts_hold(record: i64, phrase: i64) -> bool {
    record <= phrase
}

/// The page over a [`CoreLink`].
pub struct TranscriptionPage {
    destination: Destination,
    asr_destination: Destination,
    asr_secret: RemoteSecret,
    asr_check: RequestSlot,
    asr_check_models: Option<Vec<String>>,
    asr_check_error: Option<String>,
    /// Whether the page was shown since it was last left: shown again, it reads its downloads
    /// again, as one may have been downloaded from another page meanwhile.
    shown: bool,
    writes: Writes,
    texts: Texts,
    sliders: Sliders,
    downloads: ModelDownloads,
    /// Whether a download started from the list of a node brings Silero VAD.
    pub(crate) vad_comes_from_node: bool,
    /// Which catalog groups under "On your PC (speech.cpp)" are unfolded.
    vad_open: bool,
    vad_in_use: Option<bool>,
    asr_open: bool,
    diarization_open: bool,
    /// Whether a download of a recognition model ran or had failed in the last frame.
    asr_job: bool,
    /// The engine that was asked for, until the core has answered.
    engine_asked: Option<String>,
    /// The engine the core kept instead of the one asked for.
    engine_not_chosen: bool,
    /// Why a count was not sent, by its row.
    count_problem: Option<(&'static str, String)>,
    /// What the rows of the download list answered in this frame, for the review/apply after them.
    pressed: RowAction,
    /// A link that could not be opened, said with its address.
    link_failed: Option<String>,
    permission_failed: bool,
    was_ready: bool,
}

impl Default for TranscriptionPage {
    fn default() -> Self {
        Self {
            destination: Destination::default(),
            asr_destination: Destination::default(),
            asr_secret: RemoteSecret::default(),
            asr_check: RequestSlot::default(),
            asr_check_models: None,
            asr_check_error: None,
            shown: false,
            writes: Writes::default(),
            texts: Texts::default(),
            sliders: Sliders::default(),
            downloads: ModelDownloads::default().with_proposal_key(crate::bundled_asr_proposal::TRANSCRIPTION_DIALOG_KEY),
            vad_comes_from_node: false,
            // The one VAD model needs no fold to be looked over. The recognition models are many:
            // the page would be long, and Tab would stop at each of them.
            vad_open: true,
            vad_in_use: None,
            asr_open: false,
            diarization_open: false,
            asr_job: false,
            engine_asked: None,
            engine_not_chosen: false,
            count_problem: None,
            pressed: RowAction::default(),
            link_failed: None,
            permission_failed: false,
            was_ready: false,
        }
    }
}

impl TranscriptionPage {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn downloads(&self) -> &ModelDownloads {
        &self.downloads
    }

    /// The downloads of the page's models.
    pub fn downloads_mut(&mut self) -> &mut ModelDownloads {
        &mut self.downloads
    }

    /// Whether the core kept the engine from before when another one was asked for.
    pub fn engine_not_chosen(&self) -> bool {
        self.engine_not_chosen
    }

    /// Continues driving an in-flight download, apply or companion Silero VAD step even while the
    /// user is viewing another page.
    pub fn poll_background(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        if !self.downloads.has_workflow() {
            return None;
        }
        self.downloads.poll_with(link, Some(config), now)
    }

    /// Once a frame while the page is shown: takes the answers, and the download catalog's.
    /// Returns how long until the next look.
    pub fn poll(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            self.downloads.reset_for_link();
            *self = Self { was_ready: ready, writes: self.writes.disconnected(), downloads: std::mem::take(&mut self.downloads), ..Self::default() };
        }
        if !ready {
            return None;
        }
        self.writes.poll(link);
        self.asr_secret.poll(link);
        if let Some(reply) = self.asr_check.poll(link) {
            match reply.outcome {
                Ok(value) => {
                    if let Some(code) = value["error_code"].as_str() {
                        self.asr_check_models = None;
                        self.asr_check_error = Some(code.to_owned());
                    } else {
                        let models = value["models"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|m| m["id"].as_str().map(str::to_owned))
                            .collect();
                        self.asr_check_models = Some(models);
                        self.asr_check_error = None;
                    }
                }
                Err(error) => {
                    self.asr_check_models = None;
                    self.asr_check_error = Some(crate::setting_rows::refusal_words(&error, &reply.endpoint));
                }
            }
        }
        if !self.shown {
            self.shown = true;
            self.downloads.read_state_again();
            self.asr_secret.read(link, "realtime_asr_auth_key");
        }
        self.destination.poll(&mut self.writes, rows::CUSTOM_URL, rows::CUSTOM_KEY);
        if self.writes.take_ended(rows::CAPTION_ADDRESS) {
            let sent = self.asr_destination.sent.take();
            self.asr_destination.candidate = sent.filter(|_| {
                self.writes.refusal_code(rows::CAPTION_ADDRESS) == Some(crate::setting_rows::CREDENTIAL_REENTRY_REQUIRED)
            });
        }
        if self.writes.take_ended(rows::ASR_AUTH_KEY) {
            let pair = self.asr_destination.paired.take();
            if self.writes.refusal(rows::ASR_AUTH_KEY).is_none() && self.asr_destination.candidate == pair {
                self.asr_destination.candidate = None;
            }
            self.asr_secret.read(link, "realtime_asr_auth_key");
        }
        // The core answers a choice with the engine it kept: one that cannot be used now is not
        // chosen, and the engine from before stays.
        if self.writes.take_ended(rows::ENGINE)
            && let Some(asked) = self.engine_asked.take()
        {
            self.engine_not_chosen = self.writes.refusal(rows::ENGINE).is_none() && config.transcription().engine.as_deref() != Some(asked.as_str());
        }
        let wait = self.downloads.poll_with(link, Some(config), now);
        let waiting = [rows::ENGINE, rows::MIC_FAST_TRANSLATION, rows::MIC_WORD_FILTER, rows::MIC_LANGUAGE, rows::MIC_FALLBACK, rows::LISTENING_FALLBACK, rows::LISTENING_MODEL, rows::LISTENING_LANGUAGE, rows::SERVER, rows::ASR_AUTH_KEY, rows::CAPTION_ADDRESS].iter().any(|row| self.writes.is_pending(row))
            || self.asr_check.is_pending()
            || self.asr_secret.is_pending();
        match (wait, waiting) {
            (Some(wait), _) => Some(wait),
            (None, true) => Some(Duration::from_millis(100)),
            (None, false) => None,
        }
    }

    /// The page is no longer shown: what was typed into the address and not saved is
    /// saved now, as when the keyboard leaves its field. The word filter saves nothing that was
    /// only typed. Its host calls this for every frame that draws another page.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        self.destination = Destination::default();
        self.asr_destination = Destination::default();
        for (id, typed) in self.texts.take_left() {
            if id != rows::MIC_WORD_FILTER {
                self.save_text(id, &typed, config, link);
            }
        }
        self.sliders.clear();
        self.shown = false;
    }

    /// Whether a change sent from the page still waits for the core's answer: the app waits
    /// for it before it stops the core.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// Sends what was typed into a key's field or into the address of one's own server.
    fn save_text(&mut self, id: &'static str, typed: &str, config: &Config, link: Option<&CoreLink>) {
        let Some(link) = link else { return };
        if id == rows::CAPTION_ADDRESS {
            let typed = typed.trim();
            let saved = config.get("REALTIME_ASR_SETTINGS")["base_url"].as_str().unwrap_or_default().trim().to_owned();
            if typed == saved && !self.writes.is_pending(id) {
                self.asr_destination.candidate = None;
                self.texts.sent(id);
                return;
            }
            self.texts.forget(rows::ASR_AUTH_KEY);
            self.asr_destination.candidate = None;
            self.asr_destination.sent = Some(typed.to_owned());
            self.asr_check_models = None;
            self.asr_check_error = None;
            let change = Option::<RealtimeSettingsChange>::from_request(&json!({ "base_url": typed }));
            if self.writes.send_command(link, id, CoreCommand::SetRealtimeAsrSettings(change)) {
                self.texts.sent(id);
            }
            return;
        }
        if id == rows::CAPTION_MODEL {
            let change = Option::<RealtimeSettingsChange>::from_request(&json!({ "model": typed.trim() }));
            if self.writes.send_command(link, id, CoreCommand::SetRealtimeAsrSettings(change)) {
                self.texts.sent(id);
            }
            return;
        }
        if id == rows::CUSTOM_URL {
            let typed = typed.trim();
            if typed == config.transcription().custom_url && !self.writes.is_pending(id) {
                // The saved address again: an address the core did not save alone is given up,
                // and a key typed next goes to the saved address alone.
                self.destination.candidate = None;
                self.texts.sent(id);
                return;
            }
            self.texts.forget(rows::CUSTOM_KEY);
            self.destination.candidate = None;
            self.destination.sent = Some(typed.to_owned());
            let url = Option::<ApiUrlInput>::from_request(&json!(typed));
            if self.writes.send_command(
                link,
                id,
                CoreCommand::SetProviderUrl { target: ProviderUrlTarget::CustomWhisper, url },
            ) {
                self.texts.sent(id);
            }
            return;
        }

    }

    /// Draws the page's rows after the voice route, then the reviews over the page.
    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let engine = config.transcription().engine;
        let mut open: Option<&'static str> = None;

        page.section(ui, sections::TRANSCRIPTION_ENGINE, |ui, page| {
            let usable = config.offered().transcription_engines;
            let custom_url = config.transcription().custom_url;
            let unavailable: Vec<String> = engines()
                .into_iter()
                .filter(|(id, _)| !usable.is_available(id) && *id != LOCAL_ENGINE)
                .map(|(id, name)| {
                    let reason = if id == "Custom_Whisper" && custom_url.trim().is_empty() {
                        text::select_transcription_engine::NEEDS_URL
                    } else {
                        text::select_transcription_engine::NEEDS_KEY
                    };
                    tr!(own_text::ENGINE_UNAVAILABLE, engine = name.to_string(), reason = reason.to_string()).to_string()
                })
                .collect();
            let engine_hint = (!unavailable.is_empty()).then(|| unavailable.join("\n"));
            setting_group_with_hint(ui, theme, &tr!(text::SECTION_LABEL_TRANSCRIPTION_ENGINES).to_string(), engine_hint.as_deref(), |ui| {
                self.show_engine(ui, theme, page, config, link, ready, engine.as_deref());
            });
        });

        // Whoever is led to the models finds them listed.
        self.asr_open |= page.arrives_at(rows::DOWNLOADS);
        let local = engine.as_deref().is_none_or(|id| id == LOCAL_ENGINE);
        let label = if local { text::speechcpp_section::LABEL.to_string() } else {
            format!("{} · {}", text::speechcpp_section::LABEL, astarot_i18n::keys::cpui::settings::translation::USING_API)
        };
        page.disclose(ui, &[sections::TRANSCRIPTION_LOCAL, sections::TRANSCRIPTION_DOWNLOADS], &label, local || self.downloads.has_news_of("asr") || self.downloads.has_news_of("vad") || self.downloads.has_news_of("diarization"), |ui, page| {
            page.section(ui, sections::TRANSCRIPTION_LOCAL, |ui, page| {
                let local_hint = format!("{}\n\n{}", own_text::LOCAL_DESC, download_text::HELP);
                setting_group_with_hint(ui, theme, &tr!(text::speechcpp_section::LABEL).to_string(), Some(&local_hint), |ui| {
                    self.server_choice(ui, theme, page, config, link, ready);
                    let bundled = config.read(keys::REALTIME_ASR_SETTINGS).bundled();
                    page.disclose(ui, &[sections::TRANSCRIPTION_DOWNLOADS, sections::TRANSCRIPTION_LOCAL], &speech_servers::BUNDLED.to_string(),
                        bundled || self.downloads.has_news_of("asr") || self.downloads.has_news_of("vad") || self.downloads.has_news_of("diarization"), |ui, page| {
                        self.show_local_models(ui, theme, page, config, link, ready, now);
                        page.section(ui, sections::TRANSCRIPTION_DOWNLOADS, |ui, page| {
                            self.downloads.wait_for_list(ui, page, rows::DOWNLOADS, ready);
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full gap-xs">
                                    {
                                        if let Some(refusal) = self.downloads.refusal() {
                                            segal_cpui::view!(ui, theme, {
                                                <status_readout tone={ReadoutTone::Failed} message={&refusal} />
                                            });
                                        }
                                        self.downloads.bundled_proposal().show_outcome(ui, theme);
                                        self.downloads.use_devices(config);
                                        let mut action = RowAction::default();
                                        if self.downloads.models().is_empty() {
                                            action.merge(self.downloads.show_rows(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), None));
                                        } else {
                                            // A download that starts, also one started elsewhere, shows its row with Cancel.
                                            let before = std::mem::replace(&mut self.asr_job, self.downloads.has_news_of("asr"));
                                            self.asr_open |= self.asr_job && !before;
                                            let in_use = self.downloads.models().iter().any(|m| m.target == "vad" && self.downloads.status_of(m, Some(config)).is_in_use());
                                            // Choose a default once. Applying VAD must not move the card
                                            // under the pointer, or undo a manual expansion.
                                            if self.vad_in_use.is_none() || (self.vad_in_use == Some(true) && !in_use) {
                                                self.vad_open = !in_use;
                                            }
                                            self.vad_in_use = Some(in_use);
                                            self.vad_open |= self.downloads.has_news_of("vad");
                                            action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "vad", &mut self.vad_open));
                                            action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "asr", &mut self.asr_open));
                                            action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "diarization", &mut self.diarization_open));
                                        }
                                        self.downloads.register_scroll_anchors(page);
                                        self.pressed = action;
                                    }
                                </col>
                            });
                        });
                    });
                });
            });
        });

        let saved_keys = config.transcription().auth_keys;
        let configured = services().iter().filter(|s| saved_keys.has(s.engine)).count();
        let api = crate::setting_rows::api_heading(text::cloud_section::LABEL, configured, services().len());
        let api = if engine.as_deref() == Some(LOCAL_ENGINE) {
            format!("{api} · {}", astarot_i18n::keys::cpui::settings::translation::USING_LOCAL)
        } else { api };
        page.disclose(ui, &[sections::TRANSCRIPTION_API], &api, engine.as_deref().is_some_and(|id| id != LOCAL_ENGINE), |ui, page| {
            page.section(ui, sections::TRANSCRIPTION_API, |ui, page| {
                let cloud_hint = text::cloud_section::DESC.to_string();
                setting_group_with_hint(ui, theme, &tr!(text::cloud_section::LABEL).to_string(), Some(&cloud_hint), |ui| {
                    crate::setting_rows::save_keys_hint(ui, theme, page);
                    for service in services() {
                        let has_key = saved_keys.has(service.engine);
                        if service.engine == "Custom_Whisper" {
                            self.show_custom_url(ui, theme, page, config, link, ready);
                        }
                        let description = service.key_description.map(|key| key.to_string());
                        let pair = if service.key_row == rows::CUSTOM_KEY { self.destination.candidate.clone() } else { None };
                        // One's own server needs something in the key field even when it checks no
                        // key, so that field asks for any text and not for an API key.
                        let key_words = (service.key_row == rows::CUSTOM_KEY).then_some(placeholder_text::CUSTOM_WHISPER_KEY);
                        let row = KeyRow { id: service.key_row, name: service.key_name, label: service.key_label, description: description.as_deref(), has_key, page_url: service.page, pair_url: pair.as_deref(), placeholder: key_words };
                        // The key of one's own server waits for a change of its address on its way.
                        let url_saving = service.key_row == rows::CUSTOM_KEY && self.writes.is_pending(rows::CUSTOM_URL);
                        let key_waited = self.writes.is_pending(service.key_row);
                        let action = service_key_row(ui, theme, page, &mut self.texts, &mut self.writes, link, ready && !url_saving, row, true);
                        self.destination.cancel_escape(&mut self.texts, &mut self.writes, rows::CUSTOM_URL, rows::CUSTOM_KEY);
                        if action.get_key {
                            open = service.page;
                        }
                        // A request of one's own server sent now: a key sent with an address notes
                        // that address for its answer; a key sent alone, or a deletion, notes none.
                        if service.key_row == rows::CUSTOM_KEY && !key_waited && self.writes.is_pending(service.key_row) {
                            self.destination.paired = action.sent_with;
                        }
                        self.show_model(ui, theme, page, config, link, ready, &service, has_key);
                    }
                });
            });
        });

        // The thresholds apply only to the Whisper engines' results.
        if engine.as_deref().is_some_and(|engine| WHISPER_ENGINES.contains(&engine)) {
            page.section(ui, sections::TRANSCRIPTION_FILTER, |ui, page| {
                segal_cpui::setting_group_with_hint(ui, theme, &tr!(text::whisper_filter::TITLE).to_string(), Some(&text::whisper_filter::DESC.to_string()), |ui| {
                    for threshold in thresholds() {
                        self.show_threshold(ui, theme, page, config, link, ready, &threshold);
                    }
                });
            });
        }

        page.advanced(ui, |ui, page| {
            page.section(ui, sections::TRANSCRIPTION_MIC, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(text::SECTION_LABEL_MIC).to_string()}>
                        {
                            let on = config.transcription().mic_confirm_before_send;
                            let row = SwitchRow { id: rows::MIC_CONFIRM_BEFORE_SEND, label: text::mic_confirm_before_send::LABEL, description: Some(text::mic_confirm_before_send::DESC), on, name: "mic_confirm_before_send", blocked: None };
                            switch_row(ui, theme, page, &mut self.writes, link, row);
                            self.show_word_filter(ui, theme, page, config, link, ready);
                            let counts = mic_counts();
                            for count in &counts {
                                self.show_count(ui, theme, page, config, link, ready, count, &counts);
                            }
                        }
                    </setting_group>
                });
            });
            page.section(ui, sections::TRANSCRIPTION_SPEAKER, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(text::SECTION_LABEL_SPEAKER).to_string()}>
                        {
                            let counts = speaker_counts();
                            for count in &counts {
                                self.show_count(ui, theme, page, config, link, ready, count, &counts);
                            }
                        }
                    </setting_group>
                });
            });
        });

        if let Some(url) = &self.link_failed {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Failed} message={&tr!(download_text::LINK_ERROR).to_string()} />
            });
            // i18n-exempt: a URL to copy
            segal_cpui::view!(ui, theme, {
                <text class="font-mono w-full text-description select-text">{url}</text>
            });
        }
        if let Some(url) = open {
            self.link_failed = urls.open(url).is_err().then(|| url.to_owned());
            ui.request_repaint();
        }
        let mut pressed = std::mem::take(&mut self.pressed);
        if let Some((id, _)) = pressed.apply.take_if(|(_, speaker)| *speaker)
            && let Some(link) = link
        {
            self.choose_listening_model(link, &id, config, now);
        }
        self.downloads.after_rows(ui, theme, Some(config), link, urls, now, pressed);
    }

    fn caption_access(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: &CoreLink) {
        let core = link.backend().core();
        let grant = core.caption_permission();
        let show_revoke = grant.selected || grant.needs_repair;
        let mut pending = self.writes.is_pending(rows::SERVER);
        if config.get("REALTIME_ASR_SETTINGS")["server"] == "external" {
            let display_address = self.asr_destination.candidate.clone().unwrap_or_else(|| grant.address.clone());
            // External ASR server URL (this PC or LAN)
            {
                let name = own_text::CAPTION_ADDRESS.to_string();
                let placeholder = example_placeholder("http://192.168.1.10:8080");
                let (mut focused, mut submitted) = (false, false);
                page.row(ui, rows::CAPTION_ADDRESS, 0.0, |ui, page| {
                    setting_row_with_focus(ui, theme, &name, None, |ui| {
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full gap-xs">
                                {
                                    let spec = TextSpec { blocked: None, range: None, id: rows::CAPTION_ADDRESS, name: &name, description: None, saved: &display_address, placeholder: Some(&placeholder), width: None, disabled: false, pending: self.writes.is_pending(rows::CAPTION_ADDRESS) };
                                    (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                                    said_under(ui, theme, None, self.writes.refusal(rows::CAPTION_ADDRESS));
                                }
                            </col>
                        });
                        focused
                    });
                });
                self.asr_destination.cancel_escape(&mut self.texts, &mut self.writes, rows::CAPTION_ADDRESS, rows::ASR_AUTH_KEY);
                if submitted && self.texts.text(rows::CAPTION_ADDRESS).unwrap_or(&display_address).trim() == grant.address.trim() {
                    self.asr_destination.candidate = None;
                }
                if let Some(typed) = self.texts.settle(rows::CAPTION_ADDRESS, &display_address, focused, submitted) {
                    self.save_text(rows::CAPTION_ADDRESS, &typed, config, Some(link));
                }
                show_plaintext_lan_warning(ui, theme, &display_address);
                pending |= self.writes.is_pending(rows::CAPTION_ADDRESS) || self.texts.is_changed(rows::CAPTION_ADDRESS);
            }
            // Optional Bearer API key for the external ASR server (ADR-013, ADR-030)
            {
                let pair = self.asr_destination.candidate.clone();
                let url_saving = self.writes.is_pending(rows::CAPTION_ADDRESS);
                let key_waited = self.writes.is_pending(rows::ASR_AUTH_KEY);
                let sent_with = remote_secret_row(
                    ui,
                    theme,
                    page,
                    &mut self.texts,
                    &mut self.writes,
                    &self.asr_secret,
                    Some(link),
                    !url_saving,
                    RemoteSecretRow { id: rows::ASR_AUTH_KEY, name: "realtime_asr_auth_key", label: own_text::EXTERNAL_ASR_AUTH_KEY, pair_url: pair.as_deref() },
                );
                self.asr_destination.cancel_escape(&mut self.texts, &mut self.writes, rows::CAPTION_ADDRESS, rows::ASR_AUTH_KEY);
                if !key_waited && self.writes.is_pending(rows::ASR_AUTH_KEY) {
                    self.asr_destination.paired = sent_with;
                }
            }
            // Explicit connection check and model discovery (never queried on page open)
            {
                let check_label = own_text::EXTERNAL_ASR_CHECK.to_string();
                let checking = self.asr_check.is_pending();
                let off = checking || self.writes.is_pending(rows::CAPTION_ADDRESS) || self.writes.is_pending(rows::ASR_AUTH_KEY);
                let mut check_clicked = false;
                page.row(ui, rows::ASR_CHECK, 0.0, |ui, page| {
                    setting_row_trailing(ui, theme, &check_label, None, TrailingControl::Button, |ui| {
                        let mut style = ui.theme();
                        let side = style.control_height_sm;
                        style.spacing = 0.0;
                        let button = ui.with_theme(style, |ui| {
                            ui.button("")
                                .w(side)
                                .icon(IconName::Refresh)
                                .icon_only()
                                .small()
                                .outline()
                                .disabled(off)
                                .aria_label(&check_label)
                                .tooltip(&check_label)
                                .response()
                        });
                        land(ui, page, rows::ASR_CHECK, &button, off);
                        check_clicked = button.clicked() && !off;
                        button.focused()
                    }, |_| {});
                    if checking {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&common_text::connection_check::CHECKING.to_string()} />
                        });
                    } else if let Some(models) = &self.asr_check_models {
                        let words = tr!(own_text::EXTERNAL_ASR_CONNECTED, count = models.len()).to_string();
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Active} message={&words} />
                        });
                    } else if let Some(err) = &self.asr_check_error {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Warning} message={err} />
                        });
                    }
                });
                if check_clicked {
                    self.asr_check.send_command(link, CoreCommand::GetRealtimeAsrModels(Some(ModelsSource::MIC)));
                    ui.request_repaint();
                }
            }
            // Discovered models selector (when connection check returned models)
            if let Some(models) = self.asr_check_models.clone().filter(|m| !m.is_empty()) {
                let options: Vec<(String, String)> = models.into_iter().map(|id| (id.clone(), id)).collect();
                let row = ChoiceRow {
                    blocked: None,
                    id: rows::CAPTION_MODEL,
                    label: own_text::EXTERNAL_ASR_MODELS_FOUND,
                    description: None,
                    value: grant.model.as_str(),
                    options: &options,
                    disabled: self.writes.is_pending(rows::CAPTION_MODEL),
                    refusal: None,
                };
                if let Some(chosen) = choice_row(ui, theme, page, row) {
                    let change = Option::<RealtimeSettingsChange>::from_request(&json!({ "model": chosen }));
                    self.writes.send_command(link, rows::CAPTION_MODEL, CoreCommand::SetRealtimeAsrSettings(change));
                    ui.request_repaint();
                }
            }
            // ASR model ID (manual entry)
            {
                let name = own_text::CAPTION_MODEL.to_string();
                let hint = (!grant.available).then(|| own_text::CAPTION_UNAVAILABLE.to_string());
                let placeholder = placeholder_text::CAPTION_MODEL.to_string();
                let (mut focused, mut submitted) = (false, false);
                page.row(ui, rows::CAPTION_MODEL, 0.0, |ui, page| {
                    setting_row_with_focus(ui, theme, &name, hint.as_deref(), |ui| {
                        let spec = TextSpec { blocked: None, range: None, id: rows::CAPTION_MODEL, name: &name, description: hint.as_deref(), saved: grant.model.as_str(), placeholder: Some(&placeholder), width: None, disabled: false, pending: self.writes.is_pending(rows::CAPTION_MODEL) };
                        (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                        focused
                    });
                });
                said_under(ui, theme, None, self.writes.refusal(rows::CAPTION_MODEL));
                if let Some(typed) = self.texts.settle(rows::CAPTION_MODEL, grant.model.as_str(), focused, submitted) {
                    self.save_text(rows::CAPTION_MODEL, &typed, config, Some(link));
                }
                pending |= self.writes.is_pending(rows::CAPTION_MODEL) || self.texts.is_changed(rows::CAPTION_MODEL);
            }
            show_remote_command_hint(ui, theme, page, "speech serve --host 0.0.0.0 --port 8080 --model <asr.gguf> --vad-model <silero-vad.gguf>");
        } else if !show_revoke {
            return;
        }
        let description = if grant.available {
            tr!(own_text::CAPTION_SCOPE, address = &grant.address, model = &grant.model).to_string()
        } else {
            own_text::CAPTION_UNAVAILABLE.to_string()
        };
        if grant.available {
            describe(ui, theme, &description);
        }
        if show_revoke && !grant.approved {
            note(ui, theme, &astarot_i18n::keys::cpui::realtime::CAPTION_PERMISSION_REQUIRED.to_string(), true);
        }
        for (allow, label) in [(true, own_text::CAPTION_ALLOW), (false, own_text::CAPTION_REVOKE)] {
            if (allow && (!grant.available || grant.approved)) || (!allow && !show_revoke) {
                continue;
            }
            let off = pending && allow;
            let button = ui.button(&label.to_string()).small().outline().disabled(off).aria_description(&description).response();
            if !off {
                page.tab_stop(&button);
                if button.clicked() {
                    self.permission_failed = !core.set_caption_permission(&grant, allow);
                    ui.request_repaint();
                }
            }
        }
        if self.permission_failed {
            note(ui, theme, &own_text::CAPTION_SAVE_FAILED.to_string(), true);
        }
    }

    fn server_choice(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool) {
        let realtime = config.get("REALTIME_ASR_SETTINGS");
        let server = realtime["server"].as_str().unwrap_or("external");
        let options = [("bundled", speech_servers::BUNDLED), ("external", speech_servers::EXTERNAL)]
            .map(|(id, label)| (id.to_owned(), label.to_string()));
        let row = ChoiceRow {
            blocked: None,
            id: rows::SERVER,
            label: own_text::SERVER,
            description: Some(own_text::SERVER_HELP),
            value: server,
            options: &options,
            disabled: !ready,
            refusal: self.writes.refusal(rows::SERVER),
        };
        let chosen = if !ready || ui.available_width() < 320. * theme.ui_scaling_percent as f32 / 100. {
            choice_row(ui, theme, page, row)
        } else {
            page.row(ui, rows::SERVER, theme.spacing.xsmall, |ui, page| {
                let hint = crate::resources_page::quiet_line_with_hint(ui, theme, &own_text::SERVER.to_string(), &own_text::SERVER_HELP.to_string());
                page.tab_stop(&hint);
                let mut picked = server;
                let buttons = crate::selection::tabs(ui, theme, &mut picked, own_text::SERVER, Some(own_text::SERVER_HELP),
                    [("bundled", speech_servers::BUNDLED), ("external", speech_servers::EXTERNAL)]);
                let selected = &buttons[usize::from(server == "external")];
                page.reveal_target(ui, rows::SERVER, selected);
                crate::setting_rows::said_under(ui, theme, None, row.refusal);
                (picked != server).then(|| picked.to_owned())
            })
        };
        if let Some(chosen) = chosen && let Some(link) = link {
            let change = Option::<RealtimeSettingsChange>::from_request(&json!({ "server": chosen }));
            self.writes.send_command(link, rows::SERVER, CoreCommand::SetRealtimeAsrSettings(change));
        }
        if let Some(link) = link.filter(|_| ready) {
            self.caption_access(ui, theme, page, config, link);
        }
    }

    fn source_heading(ui: &mut Ui<'_>, theme: &SegalTheme, icon: cpui::IconName, words: Key) {
        ui.row().items_center().gap(theme.spacing.xsmall).children(|ui| {
            let side = theme.typography.description;
            ui.canvas(side, side).paint(|p| p.icon(icon, cpui::Rect::new(0., 0., side, side), theme.palette.secondary_text));
            ui.text(words.to_string()).text_size(side).text_color(theme.palette.secondary_text);
        });
    }

    /// The downloaded speech.cpp models chosen for Mic input and Listening, and a note while
    /// Silero VAD is still unset.
    #[allow(clippy::too_many_arguments)]
    fn show_local_models(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, now: Instant) {
        let speech = config.get("SPEECH_SERVER_SETTINGS");
        let asr = &speech["profiles"]["asr"];
        let mic_path = asr.get("model").and_then(Value::as_str).unwrap_or_default().to_owned();
        let saved_listening = asr.get("listening_model").and_then(Value::as_str).unwrap_or_default();
        let listening_path = saved_listening.to_owned();
        let vad_path = asr.get("vad_model").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
        let picks = self.downloads.recommendations(Some(config));
        let downloaded = self.downloads.model_options("asr", picks.mic);
        let listening_pick = picks.listening.or(picks.mic);
        let listening_models = self.downloads.model_options("asr", listening_pick);
        let mic_match = self.downloads.find_by_path("asr", &mic_path).map(|model| (model.id.clone(), model.name.clone()));
        let listening_match = self.downloads.find_by_path("asr", &listening_path).map(|model| (model.id.clone(), model.name.clone()));
        let effective = if listening_path.is_empty() { &mic_match } else { &listening_match };
        let listening_reason = effective.as_ref().and_then(|(id, _)| listening_pick?.selected_reason(id));
        let (mic_work, listening_work) = (self.downloads.field_work("asr"), self.downloads.field_work("asr_listening"));
        let waiting = mic_work.is_some();
        let servers_busy = link.is_some_and(|link| link.backend().core().recognition_models_busy());

        // Mic input's model: unset, own file (if saved outside catalog), and downloaded catalog models.
        let mut mic_options: Vec<(String, String)> = Vec::new();
        let mic_value = if let Some((id, _)) = &mic_match {
            id.clone()
        } else if mic_path.trim().is_empty() {
            mic_options.push((String::new(), source_models::UNSET.to_string()));
            String::new()
        } else {
            mic_options.push((mic_path.clone(), realtime_text::LISTENING_OWN_FILE.to_string()));
            mic_path.clone()
        };
        mic_options.extend(downloaded.iter().cloned());
        let mic_disabled = !ready || waiting || servers_busy || downloaded.is_empty();
        Self::source_heading(ui, theme, cpui::IconName::Mic, astarot_i18n::keys::cpui::settings::translation::MIC_INPUT);
        let mic_row = ChoiceRow {
            blocked: if waiting { None } else if servers_busy { Some(feedback::STOP_AUDIO) } else if downloaded.is_empty() {
                Some(if self.downloads.models().is_empty() { feedback::NO_MODELS } else { source_models::NONE_ON_PC })
            } else { None },
            id: rows::MIC_MODEL,
            label: source_models::MIC,
            description: Some(source_models::HELP),
            value: &mic_value,
            options: &mic_options,
            disabled: mic_disabled,
            refusal: None,
        };
        let chosen = working_choice_row(ui, theme, page, mic_row, mic_work.as_ref());
        if let Some(reason) = picks.mic.and_then(|pick| pick.selected_reason(&mic_value)) {
            crate::setting_rows::recommendation(ui, theme, page, &reason);
        }
        if let Some(chosen) = chosen
            && downloaded.iter().any(|(id, _)| *id == chosen)
            && let Some(link) = link
        {
            self.downloads.use_model(link, &chosen, false, config, now);
            ui.request_repaint();
        }
        self.show_language(ui, theme, page, config, link, ready, false, &mic_path);
        switch_row_with_lead(ui, theme, page, &mut self.writes, link, LeadSwitchRow {
            id: rows::MIC_FAST_TRANSLATION,
            label: text::mic_fast_translation::LABEL,
            lead: text::mic_fast_translation::LEAD,
            details: text::mic_fast_translation::DESC,
            on: config.read(keys::MIC_FAST_TRANSLATION),
            name: "mic_fast_translation",
            blocked: None,
        });

        // Listening's model: same as Mic input, own file, and downloaded catalog models.
        let same_label = match &mic_match {
            Some((id, name)) => {
                let label = listening_models.iter().find(|(option, _)| option == id).map_or(name, |(_, label)| label);
                tr!(realtime_text::LISTENING_SAME_NAMED, model = label).to_string()
            }
            None => realtime_text::LISTENING_SAME.to_string(),
        };
        let listening_apart = !listening_path.is_empty();
        let missing_mic = listening_apart && mic_path.trim().is_empty();
        let mut listening_options = Vec::new();
        if !missing_mic {
            listening_options.push((String::new(), same_label));
        }
        let listening_value = if !listening_apart {
            String::new()
        } else if let Some((id, _)) = &listening_match {
            id.clone()
        } else {
            listening_options.push((listening_path.clone(), realtime_text::LISTENING_OWN_FILE.to_string()));
            listening_path.clone()
        };
        for (id, name) in &listening_models {
            if mic_match.as_ref().is_none_or(|(mic_id, _)| mic_id != id) || listening_apart {
                listening_options.push((id.clone(), name.clone()));
            }
        }
        let listening_pending = self.writes.is_pending(rows::LISTENING_MODEL);
        let listening_refusal = match self.writes.refusal_code(rows::LISTENING_MODEL) {
            Some("realtime_asr_model_missing") => Some(source_models::MIC_REQUIRED.to_string()),
            Some(code @ ("settings_changed" | "model_target_busy")) => Some(crate::model_downloads::error_words(code)),
            _ => self.writes.refusal(rows::LISTENING_MODEL).map(str::to_owned),
        };
        // A running mic prevents a new apply, but does not use Listening's override.
        if servers_busy {
            listening_options.retain(|(id, _)| id.is_empty() || id == &listening_value);
        }
        let listening_busy = link.is_some_and(|link| link.backend().core().listening_model_busy());
        let listening_disabled = !ready || waiting || listening_pending || listening_busy
            || listening_options.len() < 2;
        Self::source_heading(ui, theme, cpui::IconName::Headphones, astarot_i18n::keys::cpui::settings::translation::LISTENING);
        let listening_row = ChoiceRow {
            blocked: if waiting { None } else if listening_busy || servers_busy { Some(feedback::STOP_AUDIO) } else { None },
            id: rows::LISTENING_MODEL,
            label: realtime_text::LISTENING_MODEL,
            description: Some(realtime_text::LISTENING_MODEL_HELP),
            value: &listening_value,
            options: &listening_options,
            disabled: listening_disabled,
            refusal: listening_refusal.as_deref(),
        };
        let chosen = page.row(ui, rows::LISTENING_MODEL, theme.spacing.xsmall, |ui, page| {
            let chosen = working_choice_row(ui, theme, page, listening_row, listening_work.as_ref());
            if let Some(reason) = listening_reason.filter(|_| !listening_path.is_empty()) {
                crate::setting_rows::recommendation(ui, theme, page, &reason);
            }
            chosen
        });
        if let Some(chosen) = chosen
            && let Some(link) = link
        {
            if chosen.is_empty() {
                let change = Option::<SpeechServerSettingsChange>::from_request(&json!({
                    "profiles": { "asr": { "listening_model": "" } },
                    "expected_listening_model": saved_listening,
                }));
                self.writes.send_command(link, rows::LISTENING_MODEL, CoreCommand::SetSpeechServerSettings(change));
            } else if !servers_busy && downloaded.iter().any(|(id, _)| *id == chosen) {
                self.choose_listening_model(link, &chosen, config, now);
            }
            ui.request_repaint();
        }
        let in_use = if listening_path.is_empty() { &mic_path } else { &listening_path };
        self.show_language(ui, theme, page, config, link, ready, true, in_use);

        if missing_mic && listening_refusal.is_none() {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&source_models::MIC_REQUIRED.to_string()} />
            });
        }
        if vad_path.is_empty() {
            let (tone, note) = if self.vad_comes_from_node || self.downloads.coming("vad") {
                (ReadoutTone::Info, own_text::VAD_COMING_NOTE)
            } else {
                (ReadoutTone::Warning, own_text::VAD_MISSING_NOTE)
            };
            segal_cpui::view!(ui, theme, {
                <status_readout tone={tone} message={&note.to_string()} />
            });
        }
    }

    /// The language an input listens for: that of its preset, unless another is chosen here.
    /// `model_path` is the file it uses on the bundled server: an external one says what it takes
    /// only when an input starts.
    #[allow(clippy::too_many_arguments)]
    fn show_language(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, listening: bool, model_path: &str) {
        let realtime = config.read(keys::REALTIME_ASR_SETTINGS);
        let (id, input, source, saved, label, description) = if listening {
            (rows::LISTENING_LANGUAGE, "speaker", Source::Speaker, &realtime.speaker.language, realtime_text::SPEAKER_LANGUAGE, own_text::LISTENING_LANGUAGE_DESC)
        } else {
            (rows::MIC_LANGUAGE, "mic", Source::Mic, &realtime.mic.language, realtime_text::MIC_LANGUAGE, own_text::MIC_LANGUAGE_DESC)
        };
        // Until the core runs, no workflow is applied and the settings' own preset counts.
        let preset = link.map_or_else(|| recognition_language::settings_preset(config, source), |link| link.backend().core().preset_languages(source));
        let model = self.downloads.find_by_path("asr", model_path).filter(|model| realtime.bundled() && !model.languages.is_empty());
        let catalog = self.downloads.models();
        let fallback_id = if listening { &realtime.speaker } else { &realtime.mic }.fallback_model.as_deref().unwrap_or_default();
        let downloaded = self.downloads.downloaded_models("asr");
        let fallback = downloaded.iter().copied().find(|m| realtime.bundled() && m.id == fallback_id && !m.languages.is_empty());
        let mut options = recognition_language::options(model, catalog, &preset, saved);
        if let Some(other) = fallback.filter(|_| model.is_some()) {
            for option in recognition_language::options(Some(other), catalog, &preset, saved) {
                if !options.iter().any(|existing| existing.value == option.value) {
                    options.push(option);
                }
            }
        }
        let unusable = model.and_then(|model| recognition_language::refusal(model, catalog, &preset, saved));
        let only = model.and_then(recognition_language::only_language);
        let value = recognition_language::option_of(saved);
        let row = ChoiceRow { blocked: None, id, label, description: Some(description), value, options: &options, disabled: !ready, refusal: self.writes.refusal(id) };
        let chosen = language_choice(ui, theme, page, row, only.as_deref().filter(|_| fallback.is_none()));
        let covered = fallback.is_some_and(|other| recognition_language::refusal(other, catalog, &preset, saved).is_none());
        let needs_model = unusable.is_some() && !covered;
        if let Some(unusable) = unusable.filter(|_| !covered) {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&unusable} />
            });
        }
        if let Some(chosen) = chosen
            && let Some(link) = link
        {
            let change = if chosen == recognition_language::PRESET { json!({ "follow_preset": true }) } else { json!({ "language": chosen, "follow_preset": false }) };
            let parsed = Option::<RealtimeSettingsChange>::from_request(&json!({ (input): change }));
            self.writes.send_command(link, id, CoreCommand::SetRealtimeAsrSettings(parsed));
            ui.request_repaint();
        }
        if !realtime.bundled() { return; }
        let (id, label) = if listening {
            (rows::LISTENING_FALLBACK, realtime_text::LISTENING_FALLBACK)
        } else {
            (rows::MIC_FALLBACK, realtime_text::MIC_FALLBACK)
        };
        let mut choices = vec![(String::new(), realtime_text::NO_FALLBACK.to_string())];
        let mut candidates = downloaded.into_iter().filter(|m| !m.languages.is_empty()).collect::<Vec<_>>();
        candidates.sort_by_key(|m| (!m.id.starts_with("qwen3-asr"), !m.detects));
        choices.extend(candidates.iter().map(|m| (m.id.clone(), m.name.clone())));
        if !fallback_id.is_empty() && fallback.is_none() {
            choices.push((fallback_id.into(), tr!(realtime_text::MISSING_FALLBACK, model = fallback_id).to_string()));
        }
        let row = ChoiceRow {
            blocked: None, id, label, description: Some(realtime_text::FALLBACK_HELP), value: fallback_id, options: &choices,
            disabled: !ready || choices.len() < 2 || self.writes.is_pending(id), refusal: self.writes.refusal(id),
        };
        if let Some(chosen) = choice_row(ui, theme, page, row)
            && let Some(link) = link
        {
            let parsed = Option::<RealtimeSettingsChange>::from_request(&json!({ (input): { "fallback_model": chosen } }));
            self.writes.send_command(link, id, CoreCommand::SetRealtimeAsrSettings(parsed));
            ui.request_repaint();
        }
        if needs_model && !candidates.iter().any(|m| recognition_language::refusal(m, catalog, &preset, saved).is_none())
            && let Some(pick) = catalog.iter().find(|m| {
                m.target == "asr" && m.id.starts_with("qwen3-asr") && m.detects && !self.downloads.is_downloaded(&m.id)
                    && recognition_language::refusal(m, catalog, &preset, saved).is_none()
            })
        {
            let pick_id = pick.id.clone();
            describe(ui, theme, &realtime_text::FALLBACK_NEEDED.to_string());
            let name = crate::model_downloads::choices::review_name(&pick.name);
            let button = ui.button(&name).small().outline().disabled(!ready).response();
            if ready {
                page.tab_stop(&button);
                if button.clicked() {
                    self.downloads.open_review(ui, &pick_id);
                }
            }
        }
    }

    fn choose_listening_model(&mut self, link: &CoreLink, id: &str, config: &Config, now: Instant) {
        if self.downloads.use_model(link, id, true, config, now) {
            self.writes.clear_refusal(rows::LISTENING_MODEL);
        }
    }

    /// The engine: one of the ones the core can use now, and the ones it cannot with what they
    /// need.
    #[allow(clippy::too_many_arguments)]
    fn show_engine(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, engine: Option<&str>) {
        let usable = config.offered().transcription_engines;
        let can_use = |id: &str| usable.is_available(id);
        let saved = engine.unwrap_or_default().to_owned();
        let mut options: Vec<(String, String)> = Vec::new();
        if saved.is_empty() {
            options.push((String::new(), transcription_consent::UNSELECTED.to_string()));
        }
        for (id, name) in engines() {
            if can_use(id) || id == saved {
                options.push((id.to_owned(), name.to_string()));
            }
        }
        let refusal = self.writes.refusal(rows::ENGINE).map(str::to_owned);
        let row = ChoiceRow {
            blocked: None,
            id: rows::ENGINE,
            label: text::select_transcription_engine::LABEL,
            // Only what this screen offers: its server and each input's model are not here.
            description: Some(own_text::ENGINE_DESC),
            value: &saved,
            options: &options,
            disabled: !ready,
            refusal: refusal.as_deref(),
        };
        let chosen = choice_row(ui, theme, page, row);
        if self.engine_not_chosen {
            note(ui, theme, &own_text::ENGINE_NOT_CHOSEN.to_string(), true);
        }
        // Show an inline warning only when the currently selected engine is unavailable (for
        // example, after deleting its key); the other API engines' setup notes live in the row's
        // info hint and the API section below instead of forming a 4-line wall.
        let custom_url = config.transcription().custom_url;
        for (id, name) in engines() {
            if can_use(id) || id == LOCAL_ENGINE || id != saved {
                continue;
            }
            let reason = if id == "Custom_Whisper" && custom_url.trim().is_empty() { text::select_transcription_engine::NEEDS_URL } else { text::select_transcription_engine::NEEDS_KEY };
            note(ui, theme, &tr!(own_text::ENGINE_UNAVAILABLE, engine = name.to_string(), reason = reason.to_string()).to_string(), true);
        }
        if let Some(chosen) = chosen.filter(|chosen| !chosen.is_empty())
            && let Some(link) = link
            && self.writes.send_command(link, rows::ENGINE, CoreCommand::SetSelectedTranscriptionEngine(Text(chosen.clone())))
        {
            self.engine_asked = Some(chosen);
            self.engine_not_chosen = false;
            ui.request_repaint();
        }
    }

    /// The address of one's own Whisper server: the field fills its row, so that a narrow window
    /// keeps the whole row in view. Saved on Enter and when the keyboard leaves it.
    fn show_custom_url(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool) {
        let saved = self.destination.candidate.clone().unwrap_or_else(|| config.transcription().custom_url);
        let pending = self.writes.is_pending(rows::CUSTOM_URL);
        let refusal = self.writes.refusal(rows::CUSTOM_URL).map(str::to_owned);
        let name = text::custom_whisper_url::LABEL.to_string();
        let description = text::custom_whisper_url::DESC.to_string();
        // The default really is empty. The sample is the one the description already gives.
        let placeholder = example_placeholder("http://192.168.0.10:8000/v1");
        let (mut focused, mut submitted) = (false, false);
        setting_row_with_focus(ui, theme, &name, Some(&description), |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let spec = TextSpec { blocked: None, range: None, id: rows::CUSTOM_URL, name: &name, description: Some(&description), saved: &saved, placeholder: Some(&placeholder), width: None, disabled: !ready, pending };
                        (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                        said_under(ui, theme, None, self.texts.problem(rows::CUSTOM_URL).or(refusal.as_deref()));
                    }
                </col>
            });
            focused
        });
        show_plaintext_lan_warning(ui, theme, &saved);
        self.destination.cancel_escape(&mut self.texts, &mut self.writes, rows::CUSTOM_URL, rows::CUSTOM_KEY);
        // Enter on the saved address gives up an address that waits for a key, also when
        // nothing was typed (the field shows the saved one).
        if submitted && self.texts.text(rows::CUSTOM_URL).unwrap_or(&saved).trim() == config.transcription().custom_url.trim() {
            self.destination.candidate = None;
        }
        if let Some(typed) = self.texts.settle(rows::CUSTOM_URL, &saved, focused, submitted) {
            self.save_text(rows::CUSTOM_URL, &typed, config, link);
        }
    }

    /// The model of a service, among the ones it lists.
    #[allow(clippy::too_many_arguments)]
    fn show_model(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, service: &Service, has_key: bool) {
        let saved = (service.saved)(config).unwrap_or_default();
        let mut options: Vec<(String, String)> = (service.offered)(config).iter().filter_map(Value::as_str).map(|name| (name.to_owned(), name.to_owned())).collect();
        if !saved.is_empty() && !options.iter().any(|(name, _)| *name == saved) {
            options.insert(0, (saved.clone(), saved.clone()));
        }
        if options.is_empty() {
            let state = self.writes.list_state(service.key_row, false, link.is_some_and(|link| link.exit_code().is_some()));
            options.push((String::new(), state.to_string()));
        }
        let refusal = self.writes.refusal(service.model_row).map(str::to_owned);
        let disabled = !ready || self.writes.is_pending(service.key_row) || !has_key || options.iter().all(|(name, _)| name.is_empty());
        let row = ChoiceRow { blocked: None, id: service.model_row, label: service.model_label, description: (!has_key).then_some(common_text::CORRECT_AUTH_KEY_REQUIRED), value: &saved, options: &options, disabled, refusal: refusal.as_deref() };
        let chosen = choice_row(ui, theme, page, row);
        if let Some(chosen) = chosen.filter(|chosen| !chosen.is_empty())
            && let Some(link) = link
        {
            self.writes.send_command(
                link,
                service.model_row,
                CoreCommand::SetProviderModel { target: service.model_target, model: Text(chosen) },
            );
            ui.request_repaint();
        }
    }

    /// One threshold of the Whisper filter, saved when its slider is let go.
    #[allow(clippy::too_many_arguments)]
    fn show_threshold(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, threshold: &Threshold) {
        let refusal = self.writes.refusal(threshold.row).map(str::to_owned);
        let said = |value: i64| said_hundredths(value);
        let row = SliderRow {
            blocked: None,
            id: threshold.row,
            label: threshold.label,
            description: Some(threshold.description),
            value: hundredths((threshold.saved)(config)),
            min: threshold.min,
            max: threshold.max,
            step: 5,
            said: &said,
            disabled: !ready,
            refusal: refusal.as_deref(),
        };
        if let Some(value) = slider_row(ui, theme, page, &mut self.sliders, row)
            && let Some(link) = link
        {
            self.writes.send_command(
                link,
                threshold.row,
                CoreCommand::SetWhisperThreshold { field: threshold.field, value: Measure(Some(value as f64 / 100.0)) },
            );
            ui.request_repaint();
        }
    }

    /// The word filter: the words listed, each with its button, and the field that adds more.
    fn show_word_filter(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool) {
        let listed = config.transcription().mic_word_filter;
        let pending = self.writes.is_pending(rows::MIC_WORD_FILTER);
        let refusal = self.writes.refusal(rows::MIC_WORD_FILTER).map(str::to_owned);
        let label = text::mic_word_filter::LABEL.to_string();
        let description = text::mic_word_filter::DESC.to_string();
        // The field only adds, so it is empty whenever it is drawn: what it takes is all the
        // empty field can say.
        let placeholder = placeholder_text::WORD_FILTER.to_string();
        let off = !ready || pending;
        let (mut focused, mut submitted, mut add, mut remove) = (false, false, false, None);
        setting_row_with_focus(ui, theme, &label, Some(&description), |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let heading = if listed.is_empty() { text::mic_word_filter::LIST_EMPTY.to_string() } else { tr!(text::mic_word_filter::LIST, count = listed.len()).to_string() };
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full text-description text-secondary">{heading}</text>
                        });
                        for word in &listed {
                            // The button says which word it removes; a long word wraps.
                            let words = tr!(text::mic_word_filter::REMOVE_WORD, word = word).to_string();
                            let button = ui.button(&words).small().outline().disabled(off).aria_description(&description).response();
                            if !off {
                                page.tab_stop(&button);
                            }
                            if button.clicked() && !off {
                                remove = Some(word.clone());
                                // The next word takes the place of the button, and the keyboard with it.
                                if listed.last() == Some(word) {
                                    self.texts.focus(ui, rows::MIC_WORD_FILTER);
                                }
                            }
                            focused |= button.focused();
                        }
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full gap-sm items-center">
                                {
                                    let spec = TextSpec { blocked: None, range: None, id: rows::MIC_WORD_FILTER, name: &label, description: Some(&description), saved: "", placeholder: Some(&placeholder), width: None, disabled: !ready, pending };
                                    let (field_focused, field_submitted) = text_field(ui, page, &mut self.texts, spec);
                                    focused |= field_focused;
                                    submitted = field_submitted;
                                    let words = text::mic_word_filter::ADD_BUTTON_LABEL.to_string();
                                    let said = [label.as_str(), words.as_str()].join(": ");
                                    let button = ui.button(&words).small().outline().disabled(off).aria_label(&said).aria_description(&description).response();
                                    if !off {
                                        page.tab_stop(&button);
                                    }
                                    add = button.clicked() && !off;
                                    focused |= button.focused();
                                }
                            </row>
                        });
                        said_under(ui, theme, None, refusal.as_deref());
                        if refusal.is_some() {
                            note(ui, theme, &config_page::auto_save::LIST_SAVE_FAILED.to_string(), true);
                        }
                    }
                </col>
            });
            focused
        });
        // Typing alone saves nothing: only Enter and "Add" do. Leaving the field keeps the text.
        let _ = self.texts.settle(rows::MIC_WORD_FILTER, "", focused, false);
        let Some(link) = link else { return };
        if (submitted || add) && !off {
            let typed = self.texts.text(rows::MIC_WORD_FILTER).unwrap_or_default().to_owned();
            let added = words_to_add(&typed, &listed);
            if added.is_empty() {
                // Nothing new: the field empties, as the shipping page does.
                self.texts.put(rows::MIC_WORD_FILTER, "");
            } else {
                let mut whole = listed.clone();
                whole.extend(added);
                if self.writes.send_command(link, rows::MIC_WORD_FILTER, CoreCommand::SetMicWordFilter(Some(WordFilterList(whole)))) {
                    self.texts.sent(rows::MIC_WORD_FILTER);
                }
            }
            ui.request_repaint();
        } else if let Some(word) = remove {
            let whole: Vec<String> = listed.into_iter().filter(|listed| *listed != word).collect();
            self.writes.send_command(link, rows::MIC_WORD_FILTER, CoreCommand::SetMicWordFilter(Some(WordFilterList(whole))));
            ui.request_repaint();
        }
    }

    /// One timeout or count, chosen in whole numbers from 0. A record timeout longer than its
    /// phrase timeout is not sent.
    #[allow(clippy::too_many_arguments)]
    fn show_count(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, count: &Count, together: &[Count; 3]) {
        let saved = (count.saved)(config);
        let options: Vec<(String, String)> = (0..=count.max.max(saved)).map(|value| (value.to_string(), value.to_string())).collect();
        // The record timeout and the phrase timeout are checked against each other's saved
        // value: while one of the pair is on its way, the other takes no change.
        let partner = match count.row {
            row if row == together[0].row => Some(together[1].row),
            row if row == together[1].row => Some(together[0].row),
            _ => None,
        };
        let pending = self.writes.is_pending(count.row) || partner.is_some_and(|partner| self.writes.is_pending(partner));
        let refusal = self.writes.refusal(count.row).map(str::to_owned);
        let problem = self.count_problem.as_ref().filter(|(row, _)| *row == count.row).map(|(_, words)| words.clone());
        let shown = saved.to_string();
        let row = ChoiceRow { blocked: None, id: count.row, label: count.label, description: Some(count.description), value: &shown, options: &options, disabled: !ready || pending, refusal: problem.as_deref().or(refusal.as_deref()) };
        let Some(chosen) = choice_row(ui, theme, page, row).and_then(|chosen| chosen.parse::<i64>().ok()) else { return };
        // The record timeout and the phrase timeout of the same input are checked together.
        let (record, phrase) = ((together[0].saved)(config), (together[1].saved)(config));
        let holds = match count.row {
            row if row == together[0].row => timeouts_hold(chosen, phrase),
            row if row == together[1].row => timeouts_hold(record, chosen),
            _ => true,
        };
        if !holds {
            self.count_problem = Some((count.row, own_text::RECORD_AFTER_PHRASE.to_string()));
            ui.request_repaint();
            return;
        }
        self.count_problem = None;
        if let Some(link) = link {
            self.writes.send_command(
                link,
                count.row,
                CoreCommand::SetTranscriptionCount { field: count.field, value: Int(Some(chosen)) },
            );
            ui.request_repaint();
        }
    }
}

/// The search and the page must agree on which external speech-server rows are drawn.
pub(crate) fn row_visible(id: &str, asr: &Value) -> bool {
    match id {
        rows::CAPTION_ADDRESS | rows::ASR_AUTH_KEY | rows::ASR_CHECK | rows::CAPTION_MODEL => asr["server"] == "external",
        _ => true,
    }
}

/// A line under a group's heading that says what the group is for.
fn describe(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str) {
    segal_cpui::view!(ui, theme, {
        <text class="w-full text-description text-muted">{words}</text>
    });
}

/// A line under a row that wraps in a narrow window: what a choice means, or why it waits.
fn note(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str, warning: bool) {
    let color = if warning { theme.palette.state_failed } else { theme.palette.secondary_text };
    ui.text(words).w_fill().text_size(theme.typography.description).text_color(color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_typed_are_split_at_commas_without_empty_or_listed_ones() {
        let listed = vec!["foo".to_owned()];
        assert_eq!(words_to_add(" bar , foo,, baz ,bar", &listed), ["bar", "baz"]);
        assert!(words_to_add(" , ,", &listed).is_empty());
        assert!(words_to_add("foo", &listed).is_empty());
    }

    #[test]
    fn a_record_timeout_is_not_longer_than_the_phrase_timeout() {
        assert!(timeouts_hold(3, 3));
        assert!(timeouts_hold(0, 30));
        assert!(!timeouts_hold(4, 3));
    }

    #[test]
    fn a_threshold_goes_to_the_slider_in_hundredths_and_back() {
        assert_eq!(hundredths(-0.8), -80);
        assert_eq!(hundredths(0.6), 60);
        assert_eq!(hundredths(-2.0), -200);
        assert_eq!(said_hundredths(-80), "-0.80");
        assert_eq!(said_hundredths(5), "0.05");
    }

    #[test]
    fn every_engine_has_its_name_and_every_service_is_an_engine() {
        assert_eq!(engine_name("Nope"), "Nope");
        for service in services() {
            assert!(engines().iter().any(|(id, _)| *id == service.engine), "{}", service.engine);
            assert!(service.key_name.ends_with("_auth_key"));
        }
    }
}
