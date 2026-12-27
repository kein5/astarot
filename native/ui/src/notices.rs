//! The notices of what the core says by itself: its refusals and failures, the few things it
//! tells that are no error, and how far its start-up has come.
//!
//! The rules are the shipping app's (`useReceiveRoutes.ts`, `backendErrorRoutes.ts`,
//! `errorText.ts`, `SnackbarController.tsx`):
//!
//! - A refusal (400) is said in the words of its code: the code's own notice where it has one,
//!   its `backend_errors` words, the core's own message, or else the general words with the
//!   code to report.
//! - A request the core does not know (404) or that met another one still running (423) has
//!   words of its own. A failure inside the core (500) is said with its endpoint, and stays.
//! - A microphone or speaker that switched, a translation that fell back to the CPU, and
//!   settings that cannot be saved or can be saved again are told as they are: a warning, a
//!   failure that stays until it is over, or a success.
//! - The same notice is not stacked: each has a key, and a new one with the same key takes the
//!   place of the one before.
//! - A newer version that the check at start found is told once, with where to get it.
//! - The start-up says its step, 1 to 4. The step is shown as progress, not as a notice.
//!
//! [`notice_of`] is the rule alone. [`Notices`] reads the core's lines through a [`CoreLink`]
//! and keeps what is to be shown until a window shows it.

use std::collections::VecDeque;

use astarot_core::errors::{Area, Category, Family, UiErrorCode, feature_of, is_output_failure};
use astarot_i18n::errors::{self, ErrorContext};
use astarot_i18n::keys::cpui::realtime as realtime_text;
use astarot_i18n::keys::cpui::settings::updater as updater_text;
use astarot_i18n::keys::node_graph::stage2 as plugin_text;
use astarot_i18n::keys::realtime::mic_wait;
use astarot_i18n::keys::{common_error, common_warning, realtime_toggle};
use astarot_i18n::keys::voice_ui::{self, unread};
use astarot_i18n::{Key, tr};
use serde_json::Value;

use crate::core_link::{CoreLink, Push};
use crate::settings_frame::PageId;

/// How many notices wait to be shown at most; older ones give way.
const WAITING_MAX: usize = 8;
/// How many steps the start-up has.
pub const STARTUP_STEPS: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeTone {
    Info,
    Warning,
    Failed,
    Success,
}

/// One notice to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub tone: NoticeTone,
    pub text: String,
    /// What it is about: a notice takes the place of an earlier one with the same key.
    pub key: String,
    /// Whether it stays until it is closed.
    pub sticky: bool,
    /// The key of an earlier notice that this one puts away (settings that can be saved again).
    pub replaces: Option<String>,
}

/// The value of `name` in a line's result as text, looked for in the result and in its
/// `details`.
fn field(result: &Value, name: &str) -> Option<String> {
    let found = result.get(name).or_else(|| result.get("details").and_then(|details| details.get(name)))?;
    Some(found.as_str().map_or_else(|| found.to_string(), str::to_owned))
}

/// The words of `key` with its variables taken from `result` by name; a variable the result
/// does not have stays empty.
fn words(key: Key, result: &Value, given: &[(&str, String)]) -> String {
    let mut message = key.message();
    for variable in key.variables() {
        let value = given
            .iter()
            .find(|(name, _)| name == variable)
            .map(|(_, value)| value.clone())
            .or_else(|| field(result, variable))
            .unwrap_or_default();
        message = message.arg(*variable, value);
    }
    message.to_string()
}

fn failed(text: String, key: String, sticky: bool) -> Notice {
    Notice { tone: NoticeTone::Failed, text, key, sticky, replaces: None }
}

/// Look up a localized message for one error code or refusal reason.
fn lookup_error_text(code: &str, result: &Value) -> Option<String> {
    match code {
        "mic_caption_permission_required" => return Some(realtime_text::CAPTION_PERMISSION_REQUIRED.to_string()),
        "mic_caption_worker_failed" => return Some(realtime_text::CAPTION_WORKER_FAILED.to_string()),
        "realtime_capture_stop_failed" => return Some(realtime_text::MIC_STOP_UNCONFIRMED.to_string()),
        "asr_capture_stream_create_failed" => return Some(realtime_text::MIC_OPEN_FAILED.to_string()),
        _ => {}
    }
    if let Some(key) = errors::key_in("realtime_toggle", code).filter(|key| key.variables().is_empty()) {
        return Some(key.to_string());
    }
    if let Some(key) = errors::notice_key(code) {
        return Some(words(key, result, &[]));
    }
    if let Some(key) = errors::error_key(code, ErrorContext::Voice, &["voice_setup_errors"]).filter(|key| key.variables().is_empty()) {
        return Some(key.to_string());
    }
    if let Some(key) = errors::key_in("voice_ui", code).filter(|key| key.variables().is_empty()) {
        return Some(key.to_string());
    }
    None
}

/// Listening's own words for a failure whose general words name the microphone.
pub(crate) fn listening_words(code: &str) -> Option<String> {
    errors::key_in("realtime_toggle.listening", code).map(|key| key.to_string())
}

/// Resolves a core refusal or failure into localized user-facing text.
///
/// Checks `details.reason` first (so `TRANSCRIPTION_SEND_NOT_READY` / `TRANSCRIPTION_RECEIVE_NOT_READY`
/// / `VAD_UNAVAILABLE` surface their specific reason and next step), then `error_code`, and falls
/// back to a localized generic message rather than raw English core text.
pub fn resolve_error_text(code: Option<&str>, reason: Option<&str>, result: &Value, endpoint: &str) -> (String, bool) {
    let code = code.filter(|value| !value.is_empty());
    let reason = reason.filter(|value| !value.is_empty());
    if code == Some("TRANSCRIPTION_RECEIVE_NOT_READY")
        && let Some(text) = reason.and_then(listening_words)
    {
        return (text, false);
    }
    if let Some(reason) = reason
        && let Some(text) = lookup_error_text(reason, result)
    {
        return (text, false);
    }
    if let Some(code) = code
        && let Some(text) = lookup_error_text(code, result)
    {
        return (text, false);
    }
    if matches!(code, Some("TRANSCRIPTION_SEND_NOT_READY" | "TRANSCRIPTION_RECEIVE_NOT_READY"))
        && let Some(reason) = reason
    {
        return (tr!(realtime_toggle::GENERIC, reason = reason).to_string(), false);
    }
    let named = reason.or(code).unwrap_or(endpoint).to_owned();
    (words(errors::unexpected_error_key(), result, &[("code", named)]), true)
}

/// What the voice changer's switch says when it plays to a device and misses something: the only
/// code of this screen's own that leads to another page than its feature's.
pub(crate) const RVC_NOT_READY_DEVICE: &str = "rvc_not_ready_device";

/// The settings page where the user can resolve a refusal or a failure: the page its reason is
/// about, else the one its code is about, else `fallback`, the page of what asked for it.
pub fn refusal_page(code: Option<&str>, reason: Option<&str>, fallback: Option<PageId>) -> Option<PageId> {
    [reason, code].into_iter().flatten().find_map(|code| page_of(code, fallback)).or(fallback)
}

/// The settings page a code is about, as the tables of the codes say it: its category, or the
/// voice feature of its row or its crate. The codes named here lead somewhere else than those.
fn page_of(code: &str, asker: Option<PageId>) -> Option<PageId> {
    use UiErrorCode as C;
    if code == RVC_NOT_READY_DEVICE {
        return Some(PageId::Tts);
    }
    let known = UiErrorCode::from_wire(code);
    match known {
        // The microphone, the speaker or the app's own microphone is what to look at.
        Some(
            C::RealtimeDeviceMissing
            | C::RealtimeEndpointRequired
            | C::RealtimeEndpointFeedback
            | C::RealtimeDefaultEndpointMissing
            | C::RealtimeDefaultEndpointFeedback
            | C::RealtimeCaptureFailed
            | C::RealtimeCaptureStopFailed
            | C::AsrCaptureStreamCreateFailed
            | C::AsrCaptureAppLoopbackUnsupported
            | C::AsrCaptureStartTimeout
            | C::SourceBridgeManagedRequired,
        ) => return Some(PageId::Device),
        // The device the voice changer plays to is chosen on the page of text to speech.
        Some(C::SourceBridgeOutputRequired) => return Some(PageId::Tts),
        // A later version of the app reads the model.
        Some(C::SpeechServerModelTooNew) => return Some(PageId::Updater),
        // Something did not end, or the keys could not be kept: no page is about it.
        Some(C::AudioTrackerStopTimeout | C::CleanupTimeout | C::CredentialReentryRequired | C::SecretStoreFailed) => return None,
        _ => {}
    }
    match known.map(|known| known.metadata().family) {
        Some(Family::Reply(body)) => match body.category {
            Category::Device => Some(PageId::Device),
            Category::Transcription => Some(PageId::Transcription),
            Category::Translation | Category::Weight | Category::Auth => Some(PageId::Translation),
            Category::Ocr => Some(PageId::Ocr),
            _ => None,
        },
        // A playback that failed may be any feature's: what asked for it says the page.
        Some(Family::Failure(Area::Tts)) => None,
        _ => match feature_of(code)? {
            // Recognition and text to speech each have a server, and both fail with these codes.
            Area::SpeechServer if asker == Some(PageId::Tts) => Some(PageId::Tts),
            Area::SpeechServer | Area::Realtime => Some(PageId::Transcription),
            Area::VoiceConversion => Some(PageId::Rvc),
            Area::Tts => Some(PageId::Tts),
        },
    }
}

/// The settings page that `why` text to speech could not start sends the user to.
pub fn tts_start_page(why: Key) -> PageId {
    if why == voice_ui::errors::VOICE_ROUTE_MUTED {
        PageId::Device
    } else if why == voice_ui::errors::SPEECH_SERVER_MODEL_TOO_NEW {
        PageId::Updater
    } else {
        PageId::Tts
    }
}

/// The notice of a line the core sent by itself, or none for a line that is no notice.
pub fn notice_of(push: &Push) -> Option<Notice> {
    let result = &push.result;
    match push.status {
        200 => told(push),
        400 => {
            let reason = field(result, "reason");
            // A start that a newer press replaced is no failure.
            if reason.as_deref() == Some("realtime_stale_start") {
                return None;
            }
            let code = field(result, "error_code").or_else(|| field(result, "code"));
            let (text, sticky) = resolve_error_text(code.as_deref(), reason.as_deref(), result, &push.endpoint);
            let key = code.filter(|value| !value.is_empty()).unwrap_or_else(|| push.endpoint.clone());
            Some(failed(text, key, sticky))
        }
        404 => Some(failed(common_error::REQUEST_404.to_string(), "request_404".to_owned(), false)),
        423 => Some(failed(common_error::REQUEST_423.to_string(), "request_423".to_owned(), false)),
        500 => {
            let text = words(errors::unexpected_error_key(), result, &[("code", push.endpoint.clone())]);
            Some(failed(text, push.endpoint.clone(), true))
        }
        // 409 is the feature's own to say, 403 and the rest are not for the user.
        _ => None,
    }
}

/// The notices among the things the core tells that are no error.
fn told(push: &Push) -> Option<Notice> {
    let result = &push.result;
    const SAVE_FAILED: &str = "config_save_failed";
    match push.endpoint.as_str() {
        "/run/audio_device_switched" => {
            let name = |device: &str| result.get(device).and_then(|device| device.get("name")).and_then(Value::as_str).unwrap_or_default().to_owned();
            let key = match result.get("source").and_then(Value::as_str) {
                Some("mic") => common_warning::audio_device_switched::MIC,
                Some("speaker") => common_warning::audio_device_switched::SPEAKER,
                _ => return None,
            };
            let text = words(key, result, &[("old", name("old_device")), ("new", name("new_device"))]);
            // The microphone's and the speaker's are two notices: one does not take the other's place.
            let source = result.get("source").and_then(Value::as_str).unwrap_or_default();
            Some(Notice { tone: NoticeTone::Warning, text, key: [push.endpoint.as_str(), source].join(":"), sticky: false, replaces: None })
        }
        "/run/translation_compute_device_fallback" => {
            let device = field(result, "requested").unwrap_or_default();
            let text = words(common_warning::TRANSLATION_DEVICE_FALLBACK, result, &[("device", device)]);
            Some(Notice { tone: NoticeTone::Warning, text, key: push.endpoint.clone(), sticky: false, replaces: None })
        }
        "/run/config_save_failed" => {
            let reason = field(result, "reason").unwrap_or_default();
            let key = errors::key_in("common_error.config_save_failed", &reason).unwrap_or(common_error::config_save_failed::WRITE_FAILED);
            let text = words(key, result, &[("file", field(result, "path").unwrap_or_default())]);
            Some(failed(text, SAVE_FAILED.to_owned(), true))
        }
        "/run/config_save_recovered" => Some(Notice {
            tone: NoticeTone::Success,
            text: common_error::config_save_failed::RECOVERED.to_string(),
            key: "config_save_recovered".to_owned(),
            sticky: false,
            replaces: Some(SAVE_FAILED.to_owned()),
        }),
        // The check at start found a newer version: said once, with where it is fetched.
        "/run/software_update_info" => {
            let version = result.get("new_version").and_then(Value::as_str).filter(|version| !version.is_empty())?;
            if result.get("is_update_available").and_then(Value::as_bool) != Some(true) {
                return None;
            }
            let text = words(updater_text::UPDATE_READY, result, &[("version", version.to_owned())]);
            Some(Notice { tone: NoticeTone::Success, text, key: push.endpoint.clone(), sticky: false, replaces: None })
        }
        "/run/config_file_unreadable" => {
            let text = words(common_warning::CONFIG_FILE_UNREADABLE, result, &[("file", field(result, "backup").unwrap_or_default())]);
            Some(Notice { tone: NoticeTone::Warning, text, key: push.endpoint.clone(), sticky: true, replaces: None })
        }
        "/run/plugin_notice" => {
            let message = result.get("message").and_then(Value::as_str).map(str::trim).filter(|m| !m.is_empty())?;
            let plugin = field(result, "plugin_id").or_else(|| field(result, "node")).unwrap_or_default();
            let node = field(result, "node").unwrap_or_default();
            let level = result.get("level").and_then(Value::as_str).unwrap_or("info");
            let (tone, sticky) = match level {
                "error" => (NoticeTone::Failed, true),
                "warning" => (NoticeTone::Warning, false),
                _ => (NoticeTone::Info, false),
            };
            let text = tr!(plugin_text::PLUGIN_NOTICE_PREFIX, plugin = plugin.as_str(), message = message).to_string();
            Some(Notice {
                tone,
                text,
                key: format!("plugin_notice:{plugin}:{node}"),
                sticky,
                replaces: None,
            })
        }
        "/run/plugin_fault" => {
            let plugin = field(result, "plugin_id").or_else(|| field(result, "node")).unwrap_or_default();
            let node = field(result, "node").unwrap_or_default();
            let reason = match result.get("reason").and_then(Value::as_str).unwrap_or_default() {
                "Permission" => plugin_text::PLUGIN_INVALID_GRANT,
                "Rewired" => plugin_text::PLUGIN_REWIRED,
                "Size" => plugin_text::PLUGIN_SIZE,
                "Timeout" => plugin_text::PLUGIN_TIMEOUT,
                "Exit" => plugin_text::PLUGIN_EXIT,
                "Output" => plugin_text::PLUGIN_OUTPUT,
                "Busy" => plugin_text::PLUGIN_BUSY,
                _ => plugin_text::PLUGIN_STOPPED,
            }
            .to_string();
            let text = tr!(plugin_text::PLUGIN_FAULT_NOTICE, plugin = plugin.as_str(), reason = reason).to_string();
            Some(failed(text, format!("plugin_fault:{plugin}:{node}"), true))
        }
        _ => None,
    }
}

/// The notice that the core ended after it had started: nothing answers any more.
pub fn stopped_notice(exit_code: i32) -> Notice {
    let text = common_error::BACKEND_STOPPED.message().arg("code", exit_code).to_string();
    failed(text, "backend_stopped".to_owned(), true)
}

/// The key of [`mic_wait_notice`], to put it away by.
pub(crate) const MIC_WAIT: &str = "mic_wait";

/// The notice that Mic input's microphone has not opened yet. Only Windows asks for permission on
/// the desktop; on Linux the device, or another app that holds it, keeps it closed (#1314).
pub(crate) fn mic_wait_notice() -> Notice {
    let text = if cfg!(windows) { mic_wait::WINDOWS } else { mic_wait::LINUX }.to_string();
    Notice { tone: NoticeTone::Warning, text, key: MIC_WAIT.to_owned(), sticky: true, replaces: None }
}

pub(crate) const CAPTION_WINDOW: &str = "caption_window";

/// The notice that something is wrong with the desktop captions' window.
pub(crate) fn caption_window_notice(words: Key) -> Notice {
    failed(words.to_string(), CAPTION_WINDOW.to_owned(), true)
}

/// A saved shortcut conflicts with another binding.
pub(crate) fn unbound_hotkey_notice(failed: &crate::hotkeys_page::UnboundHotkey) -> Notice {
    let action = &failed.action;
    let text = failed.words();
    Notice { tone: NoticeTone::Warning, text, key: ["hotkey", action].join(":"), sticky: false, replaces: None }
}

/// Why the core did not start, by how its start-up ended (`STARTUP_FAILED_EXIT`,
/// `STARTUP_TIMEOUT_EXIT` of the core).
pub fn startup_failure_reason(exit_code: i32) -> String {
    match exit_code {
        101 => common_error::BACKEND_STARTUP_REASON_INTERNAL.to_string(),
        124 => common_error::BACKEND_STARTUP_REASON_TIMEOUT.to_string(),
        code => common_error::BACKEND_STARTUP_REASON_EXIT.message().arg("code", code).to_string(),
    }
}

/// The notice that a message was not read aloud, by the core's code for why (`last_error` of
/// `/get/data/voice_status`), or none when the core no longer has it.
pub(crate) fn unread_notice(code: Option<&str>) -> Notice {
    if code == Some("speech_expired") {
        let text = voice_ui::SPEECH_EXPIRED.to_string();
        return Notice { tone: NoticeTone::Warning, text, key: "speech_expired".to_owned(), sticky: false, replaces: None };
    }
    let key = match code.unwrap_or_default() {
        "" => Some(unread::UNKNOWN),
        "transport_error" | "server_unavailable" => Some(unread::CONNECTION),
        "first_audio_timeout" | "request_timeout" => Some(unread::TOO_SLOW),
        "language_or_text_unavailable" => Some(unread::NO_TEXT),
        code if code == "audio_output_error" || is_output_failure(code) => Some(unread::OUTPUT),
        code => errors::error_key(code, ErrorContext::Voice, &[]).filter(|key| key.variables().is_empty()),
    };
    let text = key.map_or_else(|| tr!(unread::OTHER, code = code.unwrap_or_default()).to_string(), |key| key.to_string());
    failed(text, "speech_failed".to_owned(), false)
}

/// The notices over a [`CoreLink`].
#[derive(Debug, Default)]
pub struct Notices {
    /// The number of the last line read.
    seq: u64,
    waiting: VecDeque<Notice>,
    /// Each with the number of the core's line it came after.
    history: VecDeque<(u64, Notice)>,
    /// The start-up's step, 1 to [`STARTUP_STEPS`]; none before its first report.
    startup_step: Option<u8>,
    /// The endpoints of the lines read in the last [`Self::poll`], for a screen that has more
    /// to do with one of them.
    heard: Vec<String>,
    /// Whether the core was seen ready in this run, and whether its end was told.
    was_ready: bool,
    end_told: bool,
}

impl Notices {
    pub fn new() -> Self {
        Self::default()
    }

    /// Once a frame, or once a turn of the app: reads the lines the core sent since, and keeps
    /// their notices until a window takes them. Asks the core for nothing.
    pub fn poll(&mut self, link: &CoreLink) {
        self.heard.clear();
        for push in link.pushes_since(self.seq) {
            self.seq = push.seq;
            self.heard.push(push.endpoint.clone());
            if push.endpoint == "/run/initialization_progress" && push.status == 200 {
                self.startup_step = push.result.as_u64().and_then(|step| u8::try_from(step).ok()).filter(|step| (1..=STARTUP_STEPS).contains(step));
                continue;
            }
            if let Some(notice) = notice_of(&push) {
                self.add(notice);
            }
        }
        // The link keeps that the core had started, also when it ended before this was polled.
        self.was_ready |= link.was_ready();
        // A core that ended after it had started is said once, and stays said.
        if let Some(code) = link.exit_code().filter(|_| self.was_ready && !self.end_told) {
            self.end_told = true;
            self.add(stopped_notice(code));
        }
    }

    /// Keeps a notice of the app's own until a window takes it.
    pub fn add(&mut self, notice: Notice) {
        // The same notice is not stacked, and one that says an earlier one is over puts it away.
        // Record failures before a recovery coalesces the live toast, even
        // when the separate control panel takes the toast first.
        if self.history.len() == WAITING_MAX { self.history.pop_front(); }
        self.history.push_back((self.seq, notice.clone()));
        self.waiting.retain(|waiting| waiting.key != notice.key && Some(&waiting.key) != notice.replaces.as_ref());
        if self.waiting.len() == WAITING_MAX {
            self.waiting.pop_front();
        }
        self.waiting.push_back(notice);
    }

    /// The notices since the last call, each with the number of the core's line it came after.
    pub(crate) fn take_history(&mut self) -> impl Iterator<Item = (u64, Notice)> + '_ {
        self.history.drain(..)
    }

    /// The number of the last line read.
    pub(crate) fn seq(&self) -> u64 {
        self.seq
    }

    /// The notices to show now, oldest first. Taken once: the window that takes them shows them.
    pub fn take(&mut self) -> Vec<Notice> {
        self.waiting.drain(..).collect()
    }

    /// The start-up's step while the core starts; none before its first report.
    pub fn startup_step(&self) -> Option<u8> {
        self.startup_step
    }

    /// Whether the core was ever ready in this run: an end before that is a start-up that failed.
    pub fn was_ready(&self) -> bool {
        self.was_ready
    }

    /// Whether a line of `endpoint` was read in the last [`Self::poll`].
    pub fn heard(&self, endpoint: &str) -> bool {
        self.heard.iter().any(|heard| heard == endpoint)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn push(status: u16, endpoint: &str, result: Value) -> Push {
        Push { seq: 1, endpoint: endpoint.to_owned(), status, result }
    }

    #[test]
    fn a_refusal_is_said_in_its_codes_words() {
        let _language = astarot_i18n::testing::use_language("en");
        let no_mic = notice_of(&push(400, "/run/error_device", json!({ "error_code": "DEVICE_NO_MIC", "message": "no mic" }))).unwrap();
        assert_eq!((no_mic.tone, no_mic.text.as_str(), no_mic.sticky), (NoticeTone::Failed, "No mic device detected.", false));
        assert_eq!(no_mic.key, "DEVICE_NO_MIC");
        // Chat reading that could not start says why, by the code of its own line.
        let ocr = notice_of(&push(400, "/run/enable_ocr_capture", json!({ "error_code": "OCR_DISABLED_MODEL_MISSING" }))).unwrap();
        assert_eq!(ocr.text, common_error::OCR_MODEL_MISSING.to_string());
    }

    #[test]
    fn a_refusal_leads_to_the_page_its_code_is_about() {
        use PageId as P;
        for (code, page) in [
            // The category of a reply.
            ("DEVICE_NO_MIC", Some(P::Device)),
            ("VAD_UNAVAILABLE", Some(P::Transcription)),
            ("TRANSLATION_MODEL_MISSING", Some(P::Translation)),
            ("AUTH_DEEPL_FAILED", Some(P::Translation)),
            ("OCR_DISABLED_MODEL_MISSING", Some(P::Ocr)),
            ("SECRET_STORE_FAILED", None),
            // The feature of a failure, a refusal, a state and a crate's code.
            ("realtime_asr_timeout", Some(P::Transcription)),
            ("realtime_audio_late", Some(P::Transcription)),
            ("realtime_model_required", Some(P::Transcription)),
            ("speech_server_exited", Some(P::Transcription)),
            ("tts_output_missing", Some(P::Tts)),
            ("voice_route_not_ready", Some(P::Tts)),
            ("tts_engine_voice_unset", Some(P::Tts)),
            ("vc_worker_failed", Some(P::Rvc)),
            ("source_bridge_launch_failed", Some(P::Rvc)),
            // The codes that lead somewhere else than their feature's page.
            ("realtime_device_missing", Some(P::Device)),
            ("realtime_default_endpoint_feedback", Some(P::Device)),
            ("asr_capture_start_timeout", Some(P::Device)),
            ("source_bridge_managed_required", Some(P::Device)),
            ("source_bridge_output_required", Some(P::Tts)),
            ("rvc_not_ready_device", Some(P::Tts)),
            ("speech_server_model_too_new", Some(P::Updater)),
            // A code no table holds is not told by how it begins.
            ("realtime_made_up", None),
            ("vc_", None),
            ("output_missing", None),
            ("", None),
        ] {
            assert_eq!(refusal_page(Some(code), None, None), page, "{code}");
            // What asked for it says the page of a code that says none.
            assert_eq!(refusal_page(Some(code), None, Some(P::Vrchat)), page.or(Some(P::Vrchat)), "{code}");
        }
        // The reason comes before the code, unless it says no page.
        assert_eq!(refusal_page(Some("TRANSCRIPTION_SEND_NOT_READY"), Some("realtime_device_missing"), None), Some(P::Device));
        assert_eq!(refusal_page(Some("TRANSCRIPTION_SEND_NOT_READY"), Some("made_up"), None), Some(P::Transcription));
    }

    /// Recognition and text to speech each run a server, and its failures have the same codes.
    #[test]
    fn a_failed_server_leads_to_the_page_of_the_feature_that_asked_for_it() {
        for code in ["speech_server_exited", "speech_server_out_of_memory", "speech_server_start_failed", "speech_server_not_ready"] {
            assert_eq!(refusal_page(Some(code), None, Some(PageId::Tts)), Some(PageId::Tts), "{code}");
            assert_eq!(refusal_page(Some(code), None, Some(PageId::Transcription)), Some(PageId::Transcription), "{code}");
        }
        assert_eq!(refusal_page(Some("speech_server_or_settings_not_ready"), None, Some(PageId::Tts)), Some(PageId::Tts));
        assert_eq!(refusal_page(Some("speech_server_model_too_new"), None, Some(PageId::Tts)), Some(PageId::Updater));
    }

    #[test]
    fn a_code_without_words_never_leaks_raw_english_and_resolves_realtime_reason() {
        let _language = astarot_i18n::testing::use_language("ja");
        let unavailable = notice_of(&push(
            400,
            "/set/enable/transcription_send",
            json!({
                "error_code": "TRANSCRIPTION_SEND_NOT_READY",
                "message": "Realtime microphone recognition is not ready",
                "details": { "reason": "realtime_models_unavailable" }
            }),
        ))
        .unwrap();
        assert_eq!(unavailable.text, realtime_toggle::REALTIME_MODELS_UNAVAILABLE.to_string());
        assert!(!unavailable.sticky);

        let message = notice_of(&push(400, "/run/x", json!({ "error_code": "MADE_UP", "message": "The core's own words." }))).unwrap();
        assert!(message.text.contains("MADE_UP") && !message.text.contains("The core's own words.") && message.sticky, "{message:?}");
        let bare = notice_of(&push(400, "/run/x", json!({ "error_code": "MADE_UP" }))).unwrap();
        assert!(bare.text.contains("MADE_UP") && bare.sticky, "{bare:?}");
        let nameless = notice_of(&push(400, "/run/x", json!(null))).unwrap();
        assert!(nameless.text.contains("/run/x"), "{nameless:?}");
    }

    #[test]
    fn a_message_not_read_aloud_says_why_or_gives_the_code_to_look_up() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            let skipped = unread_notice(Some("speech_expired"));
            assert_eq!((skipped.tone, skipped.text), (NoticeTone::Warning, voice_ui::SPEECH_EXPIRED.to_string()));
            for (code, words) in [
                (None, unread::UNKNOWN),
                (Some("transport_error"), unread::CONNECTION),
                (Some("server_unavailable"), unread::CONNECTION),
                (Some("first_audio_timeout"), unread::TOO_SLOW),
                (Some("request_timeout"), unread::TOO_SLOW),
                (Some("language_or_text_unavailable"), unread::NO_TEXT),
                (Some("audio_output_error"), unread::OUTPUT),
                (Some("output_disconnected"), unread::OUTPUT),
                (Some("tts_text_refused"), voice_ui::errors::TTS_TEXT_REFUSED),
            ] {
                assert_eq!(unread_notice(code).text, words.to_string(), "{language} {code:?}");
            }
            let other = unread_notice(Some("http_404"));
            assert_eq!(other.tone, NoticeTone::Failed);
            assert!(other.text.contains("http_404"), "{language}: {other:?}");
        }
    }

    #[test]
    fn a_start_replaced_by_a_newer_press_is_no_notice() {
        let stale = push(400, "/set/enable/transcription_send", json!({ "error_code": "TRANSCRIPTION_SEND_NOT_READY", "details": { "reason": "realtime_stale_start" } }));
        assert_eq!(notice_of(&stale), None);
    }

    #[test]
    fn unknown_busy_and_broken_requests_have_their_own_words() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(notice_of(&push(404, "/run/x", json!(null))).unwrap().text, common_error::REQUEST_404.to_string());
        assert_eq!(notice_of(&push(423, "/run/x", json!(null))).unwrap().text, common_error::REQUEST_423.to_string());
        let broken = notice_of(&push(500, "/run/send_message_box", json!(null))).unwrap();
        assert!(broken.sticky && broken.text.contains("/run/send_message_box"), "{broken:?}");
        assert_eq!(notice_of(&push(409, "/run/x", json!({ "error_code": "talk_microphone_in_use" }))), None);
        assert_eq!(notice_of(&push(403, "/run/x", json!(null))), None);
    }

    #[test]
    fn what_the_core_tells_that_is_no_error_is_told_as_it_is() {
        let _language = astarot_i18n::testing::use_language("en");
        let switched = notice_of(&push(
            200,
            "/run/audio_device_switched",
            json!({ "source": "mic", "old_device": { "id": "a", "name": "Old Mic" }, "new_device": { "id": "b", "name": "New Mic" } }),
        ))
        .unwrap();
        assert_eq!(switched.tone, NoticeTone::Warning);
        assert_eq!(switched.text, "Microphone switched from “Old Mic” to “New Mic”. Capture is continuing.");

        let fallback = notice_of(&push(200, "/run/translation_compute_device_fallback", json!({ "requested": "GPU 0", "used": "cpu" }))).unwrap();
        assert!(fallback.text.contains("GPU 0 could not be used"), "{fallback:?}");

        let failed = notice_of(&push(200, "/run/config_save_failed", json!({ "reason": "disk_full", "path": "config.json" }))).unwrap();
        assert!(failed.sticky && failed.tone == NoticeTone::Failed && failed.text.contains("the disk is full"), "{failed:?}");
        let recovered = notice_of(&push(200, "/run/config_save_recovered", json!(true))).unwrap();
        assert_eq!(recovered.tone, NoticeTone::Success);
        assert_eq!(recovered.replaces.as_deref(), Some(failed.key.as_str()), "it puts the failure's notice away");

        assert_eq!(notice_of(&push(200, "/run/realtime_caption", json!({ "text": "…" }))), None, "other lines are no notice");
    }

    #[test]
    fn the_same_notice_is_not_stacked_and_a_recovery_puts_the_failure_away() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut notices = Notices::new();
        let failure = |reason: &str| notice_of(&push(200, "/run/config_save_failed", json!({ "reason": reason, "path": "c" }))).unwrap();
        notices.add(failure("disk_full"));
        notices.add(failure("read_only"));
        assert_eq!(notices.waiting.len(), 1, "one notice about saving");
        notices.add(notice_of(&push(200, "/run/config_save_recovered", json!(true))).unwrap());
        let shown = notices.take();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].tone, NoticeTone::Success);
        assert!(notices.take().is_empty(), "taken once");
        let history: Vec<_> = notices.take_history().map(|(_, notice)| notice).collect();
        assert_eq!(history, [failure("disk_full"), failure("read_only"), shown[0].clone()]);
        assert_eq!(notices.take_history().count(), 0);
    }

    #[test]
    fn a_start_up_that_failed_says_how_it_ended() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(startup_failure_reason(101), common_error::BACKEND_STARTUP_REASON_INTERNAL.to_string());
        assert_eq!(startup_failure_reason(124), common_error::BACKEND_STARTUP_REASON_TIMEOUT.to_string());
        assert!(startup_failure_reason(3).contains("code 3"));
        assert!(stopped_notice(1).sticky);
    }

    #[test]
    fn plugin_notice_and_fault_pushes_become_notices() {
        let _language = astarot_i18n::testing::use_language("en");
        let info = notice_of(&push(
            200,
            "/run/plugin_notice",
            json!({ "plan": 1, "node": "p1", "plugin_id": "org.example.res", "level": "info", "message": "Connected" }),
        ))
        .unwrap();
        assert_eq!(info.tone, NoticeTone::Info);
        assert!(!info.sticky);
        assert_eq!(info.key, "plugin_notice:org.example.res:p1");
        assert!(info.text.contains("org.example.res") && info.text.contains("Connected"), "{info:?}");

        let err = notice_of(&push(
            200,
            "/run/plugin_notice",
            json!({ "plan": 1, "node": "p1", "plugin_id": "org.example.res", "level": "error", "message": "Auth expired" }),
        ))
        .unwrap();
        assert_eq!(err.tone, NoticeTone::Failed);
        assert!(err.sticky);

        let fault = notice_of(&push(
            200,
            "/run/plugin_fault",
            json!({ "plan": 1, "node": "p1", "plugin_id": "org.example.res", "reason": "Exit" }),
        ))
        .unwrap();
        assert_eq!(fault.tone, NoticeTone::Failed);
        assert!(fault.sticky);
        assert_eq!(fault.key, "plugin_fault:org.example.res:p1");
        assert!(fault.text.contains("org.example.res") && fault.text.contains("Program failed"), "{fault:?}");
    }
}
