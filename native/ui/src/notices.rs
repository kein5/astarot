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

use astarot_i18n::keys::cpui::settings::updater as updater_text;
use astarot_i18n::keys::{common_error, common_warning};
use astarot_i18n::{Key, errors};
use serde_json::Value;

use crate::core_link::{CoreLink, Push};

/// How many notices wait to be shown at most; older ones give way.
const WAITING_MAX: usize = 8;
/// How many steps the start-up has.
pub const STARTUP_STEPS: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeTone {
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

/// The notice of a line the core sent by itself, or none for a line that is no notice.
pub fn notice_of(push: &Push) -> Option<Notice> {
    let result = &push.result;
    match push.status {
        200 => told(push),
        400 => {
            // A start that a newer press replaced is no failure.
            if field(result, "reason").as_deref() == Some("realtime_stale_start") {
                return None;
            }
            let code = field(result, "error_code").or_else(|| field(result, "code")).unwrap_or_default();
            let text = match errors::notice_key(&code) {
                Some(key) => words(key, result, &[]),
                None => match field(result, "message").filter(|message| !message.is_empty()) {
                    // The core's own words, where this screen has none.
                    Some(message) => message,
                    None => {
                        let named = if code.is_empty() { push.endpoint.clone() } else { code.clone() };
                        return Some(failed(words(errors::unexpected_error_key(), result, &[("code", named.clone())]), named, true));
                    }
                },
            };
            let key = if code.is_empty() { push.endpoint.clone() } else { code };
            Some(failed(text, key, false))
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
        _ => None,
    }
}

/// The notice that the core ended after it had started: nothing answers any more.
pub fn stopped_notice(exit_code: i32) -> Notice {
    let text = common_error::BACKEND_STOPPED.message().arg("code", exit_code).to_string();
    failed(text, "backend_stopped".to_owned(), true)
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

/// The notices over a [`CoreLink`].
#[derive(Debug, Default)]
pub struct Notices {
    /// The number of the last line read.
    seq: u64,
    waiting: VecDeque<Notice>,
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
        self.waiting.retain(|waiting| waiting.key != notice.key && Some(&waiting.key) != notice.replaces.as_ref());
        if self.waiting.len() == WAITING_MAX {
            self.waiting.pop_front();
        }
        self.waiting.push_back(notice);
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
    fn a_code_without_words_says_the_cores_message_or_else_the_code_to_report() {
        let _language = astarot_i18n::testing::use_language("en");
        let message = notice_of(&push(400, "/run/x", json!({ "error_code": "MADE_UP", "message": "The core's own words." }))).unwrap();
        assert_eq!(message.text, "The core's own words.");
        let bare = notice_of(&push(400, "/run/x", json!({ "error_code": "MADE_UP" }))).unwrap();
        assert!(bare.text.contains("MADE_UP") && bare.sticky, "{bare:?}");
        let nameless = notice_of(&push(400, "/run/x", json!(null))).unwrap();
        assert!(nameless.text.contains("/run/x"), "{nameless:?}");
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
    }

    #[test]
    fn a_start_up_that_failed_says_how_it_ended() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(startup_failure_reason(101), common_error::BACKEND_STARTUP_REASON_INTERNAL.to_string());
        assert_eq!(startup_failure_reason(124), common_error::BACKEND_STARTUP_REASON_TIMEOUT.to_string());
        assert!(startup_failure_reason(3).contains("code 3"));
        assert!(stopped_notice(1).sticky);
    }
}
