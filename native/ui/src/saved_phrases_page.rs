//! Saved phrases: eight slots of text written once and sent again with one press, from the
//! slot's hotkey or from the control panel. The page of the settings that writes them, and what
//! sends them.
//!
//! The rules are the shipping app's (`SavedPhrases.tsx`, `savedPhrases.ts`,
//! `useSavedPhraseRecording.ts`, `SavedPhrasesController.tsx`):
//!
//! - The page and the sending exist only while the experimental feature `saved_phrases` is on.
//! - Each slot has its phrase, saved by itself (`/set/data/saved_phrases`, `{slot: {text}}`) on
//!   Enter or when the keyboard leaves it: one line of at most [`MAX_CHARS`] characters.
//! - Each slot may have audio that plays in place of reading the phrase aloud: a WAV file chosen
//!   with the system's picker (`/run/import_saved_phrases_audio`, the core keeps a copy), or the
//!   phrase read aloud and recorded (`/run/record_saved_phrases_audio`, asked again every half
//!   second while it runs and stopped with `/run/stop_saved_phrases_recording`). Remove takes it
//!   away (`/run/remove_saved_phrases_audio`). Nothing records by itself.
//! - Each slot has a hotkey (the slot's id in `HOTKEYS`). The hotkeys are paused while the
//!   window holds focus on this page, as on the Hotkeys page. Leaving focus saves any edited
//!   phrase, and a slot whose phrase edit is still saving, unsaved or failed to save is held back
//!   with a notice instead of silently sending its previous text.
//! - A phrase is sent as typed text is (`/run/send_message_box`), naming its slot when it has
//!   audio. A slot with audio and no words plays its audio alone (`/run/play_saved_phrases_audio`),
//!   and a refusal of that is told. A slot with neither is told to be empty.
//!
//! The page changes nothing by being shown.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{
    FromRequest, ImportSavedPhraseAudioRequest, PlaySavedPhraseAudioRequest, SavedPhraseSlotRequest,
    SavedPhrasesChange, SendMessageBoxRequest,
};
use astarot_i18n::keys::config_page::{hotkeys as hotkeys_text, saved_phrases as text};
use astarot_i18n::keys::cpui::settings::{hotkeys, placeholders as placeholder_text, saved_phrases as own_text};
use astarot_i18n::keys::path_picker;
use astarot_i18n::{Key, tr};
use astarot_platform::{DialogKey, DialogOutcome, DialogService, FileFilter, HotkeyService, PickKind, PickRequest};
use cpui::{Color, IconName, Response, Theme, Ui, accesskit::Role};
use segal_cpui::{ReadoutTone, SegalTheme, tint_over};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot};
use crate::hotkeys_page::HotkeysPage;
use crate::message_box::CHATBOX_MAX_LENGTH;
use crate::notices::{Notice, NoticeTone};
use crate::setting_rows::{TextSpec, Texts, Writes, said_under, text_field};
use crate::settings_frame::{PageUi, sections};

/// The slots, as the core names them (`SAVED_PHRASE_IDS`).
pub const SLOTS: [&str; 8] =
    ["saved_phrase_1", "saved_phrase_2", "saved_phrase_3", "saved_phrase_4", "saved_phrase_5", "saved_phrase_6", "saved_phrase_7", "saved_phrase_8"];
/// The longest phrase the core keeps, in characters.
pub const MAX_CHARS: usize = 500;
/// The longest audio a slot takes, in seconds.
pub const AUDIO_MAX_SECONDS: u32 = 30;
/// How often a recording is asked about while it runs.
pub const RECORDING_EVERY: Duration = Duration::from_millis(500);

/// The audio refusals that have words of their own (`config_page.saved_phrases.audio.errors`).
const AUDIO_ERRORS: [&str; 12] = [
    "saved_phrases_off",
    "saved_phrase_audio_request_invalid",
    "saved_phrase_audio_unreadable",
    "saved_phrase_audio_unsupported",
    "saved_phrase_audio_empty",
    "saved_phrase_audio_too_long",
    "saved_phrase_audio_too_large",
    "saved_phrase_audio_write_failed",
    "saved_phrase_audio_missing",
    "saved_phrase_audio_muted",
    "saved_phrase_audio_speech_off",
    "saved_phrase_audio_stopped",
];

/// Whether the Saved phrases feature is on.
pub fn is_on(config: &Config) -> bool {
    config.read_json(keys::EXPERIMENTAL_FEATURES).get("saved_phrases").and_then(Value::as_bool).unwrap_or(false)
}

/// The slot's number, 1 to 8, for a slot's id.
pub fn slot_number(id: &str) -> Option<usize> {
    SLOTS.iter().position(|slot| *slot == id).map(|index| index + 1)
}

/// What a slot's audio is.
#[derive(Debug, Clone, PartialEq)]
pub enum Audio {
    /// A file the user chose: its name and how long it plays.
    File { name: String, ms: u64 },
    /// The phrase recorded: the words it said and whether the voice changer converted it.
    Recording { text: String, converted: bool, ms: u64 },
}

impl Audio {
    fn seconds(&self) -> String {
        let ms = match self {
            Audio::File { ms, .. } | Audio::Recording { ms, .. } => *ms,
        };
        format!("{:.1}", ms.max(100) as f64 / 1000.0)
    }
}

/// A slot as the core keeps it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Slot {
    pub text: String,
    pub audio: Option<Audio>,
}

/// Each slot as saved, in order.
pub fn slots(config: &Config) -> Vec<Slot> {
    let saved = config.read_json(keys::SAVED_PHRASES);
    SLOTS.iter().map(|id| slot_of(&saved, id)).collect()
}

/// The slot `id` of a saved `SAVED_PHRASES`.
pub fn slot_of(saved: &Value, id: &str) -> Slot {
    let slot = &saved[id];
    let text = slot["text"].as_str().unwrap_or_default().to_owned();
    let audio = &slot["audio"];
    let ms = audio["ms"].as_u64();
    let audio = match (audio["file"].as_str(), audio["source"].as_str(), ms) {
        (Some(_), Some("file"), Some(ms)) => audio["name"].as_str().map(|name| Audio::File { name: name.to_owned(), ms }),
        (Some(_), Some("recording"), Some(ms)) => match (audio["text"].as_str(), audio["converted"].as_bool()) {
            (Some(said), Some(converted)) => Some(Audio::Recording { text: said.to_owned(), converted, ms }),
            _ => None,
        },
        _ => None,
    };
    Slot { text, audio }
}

/// Why the core would refuse a phrase, as a key of the page's words; none when it takes it: one
/// line of at most [`MAX_CHARS`] characters.
pub fn phrase_problem(text: &str) -> Option<Key> {
    if text.chars().any(astarot_core::config::schema::breaks_a_line) {
        return Some(text::errors::LINE_BREAK);
    }
    (text.chars().count() > MAX_CHARS).then_some(text::errors::TOO_LONG)
}

/// Keep the full accessible name and tooltip. The panel clips only the painted line.
pub fn label_of(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What the control panel's button shows of a slot: its words, or, for a slot with audio and no
/// words, the name of its file or the words it was recorded from.
pub fn button_label(slot: &Slot) -> String {
    if !slot.text.trim().is_empty() {
        return label_of(&slot.text);
    }
    match &slot.audio {
        Some(Audio::File { name, .. }) => label_of(name),
        Some(Audio::Recording { text, .. }) => label_of(text),
        None => String::new(),
    }
}

/// The words of an audio refusal's code.
fn audio_error_words(code: &str) -> String {
    let known = AUDIO_ERRORS.contains(&code);
    let key = Key::find(&format!("config_page.saved_phrases.audio.errors.{}", if known { code } else { "failed" }));
    key.map(|key| key.message().arg("max", AUDIO_MAX_SECONDS.to_string()).to_string()).unwrap_or_else(|| code.to_owned())
}

/// The words of a recording's failure.
fn recording_error_words(code: &str) -> String {
    match Key::find(&format!("config_page.saved_phrases.audio.recording_errors.{code}")).filter(|key| code != "failed" && key.variables().is_empty()) {
        Some(key) => key.to_string(),
        None => text::audio::recording_errors::FAILED.message().arg("code", code.to_owned()).to_string(),
    }
}

/// What the page knows of the recording.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Recording {
    /// The slot being recorded, or whose recording was asked for and not answered yet.
    pub slot: Option<&'static str>,
    /// The stage the core says: `speaking`, `converting` or `saving`; none while it is asked.
    pub stage: Option<String>,
    /// Why the last recording of a slot failed, in words, with the slot.
    pub failed: Option<(&'static str, String)>,
    /// The run of the last recording the core told the end of.
    last_run: Option<u64>,
}

impl Recording {
    /// Takes the core's `{state, slot, stage, last_run, last_slot, outcome, error_code}`.
    fn take(&mut self, status: &Value) {
        let slot = |value: &Value| value.as_str().and_then(|slot| SLOTS.iter().copied().find(|known| *known == slot));
        if status["state"] == "recording" {
            self.slot = slot(&status["slot"]).or(self.slot);
            self.stage = status["stage"].as_str().map(str::to_owned);
            return;
        }
        self.slot = None;
        self.stage = None;
        let run = status["last_run"].as_u64();
        if run.is_some() && run != self.last_run {
            self.last_run = run;
            if status["outcome"] == "failed"
                && let Some(slot) = slot(&status["last_slot"])
            {
                let code = status["error_code"].as_str().unwrap_or("failed");
                self.failed = Some((slot, recording_error_words(code)));
            }
        }
    }
}

/// The picker of a slot's audio.
fn picker(slot: &str) -> DialogKey {
    DialogKey::new(format!("saved-phrase-audio-{slot}"))
}

/// The page over a [`CoreLink`].
#[derive(Default)]
pub struct SavedPhrasesPage {
    /// The slot whose inline audio drawer is currently open (at most one at a time).
    expanded_slot: Option<&'static str>,
    writes: Writes,
    texts: Texts,
    /// The recording: asked for, run, and asked about while it runs.
    recording: Recording,
    record: RequestSlot,
    status_read: RequestSlot,
    status_asked: Option<Instant>,
    /// A change of a slot's audio on its way (a file chosen, a removal), with its slot.
    audio_change: Option<(&'static str, RequestSlot)>,
    /// An audition playback request on its way (`/run/play_saved_phrases_audio`), with its slot.
    audio_play: Option<(&'static str, RequestSlot)>,
    /// An audition never changes whether a saved phrase may be sent.
    play_problem: Option<(&'static str, String)>,
    /// A rejected change holds sending until the audio has been corrected.
    audio_problem: Option<(&'static str, String)>,
    /// The picker was not there when asked.
    picker_missing: bool,
    /// A recording pressed for while the slot's phrase was being saved: it starts once the
    /// core has saved the phrase, so that it reads the words just typed.
    record_after_save: Option<&'static str>,
    /// The slot whose text input held focus on the last frame, used to clear a stale refusal when
    /// Escape reverts that field back to the saved phrase.
    focused_slot: Option<&'static str>,
}

/// Why a slot's saved phrase must not be sent yet: an edit to its text (or audio) is still
/// saving, failed to save, or has not been saved to the core yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendHold {
    /// A save for this slot is still waiting for the core's answer.
    Saving,
    /// The last edit to this slot's phrase was rejected locally or refused by the core.
    Failed(String),
    /// The slot's text field holds edits that have not been saved to the core yet.
    Unsaved,
}

impl SavedPhrasesPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// What the page knows of the recording.
    pub fn recording(&self) -> &Recording {
        &self.recording
    }

    /// Once a frame while the page is shown: takes the core's answers and a file chosen in the
    /// picker, and asks how a recording goes while one runs. Returns how long until the next ask.
    pub fn poll(&mut self, link: &CoreLink, dialogs: &dyn DialogService, now: Instant) -> Option<Duration> {
        // A core that has ended answers nothing more: a recording it ran has ended with it, and
        // nothing is asked of it again.
        if link.exit_code().is_some() {
            self.recording.slot = None;
            self.recording.stage = None;
            self.record.cancel();
            self.status_read.cancel();
            self.audio_change = None;
            self.audio_play = None;
            self.record_after_save = None;
            return None;
        }
        self.writes.poll(link);
        // A recording that waited for its phrase's save starts once the core has saved it, and
        // not at all when it refused it or the words were not sent.
        if let Some(slot) = self.record_after_save
            && !self.writes.is_pending(slot)
            && !self.texts.is_changed(slot)
        {
            self.record_after_save = None;
            if self.writes.refusal(slot).is_none() && self.texts.problem(slot).is_none() && self.recording.slot.is_none() {
                self.start_recording(link, slot);
            }
        } else if let Some(slot) = self.record_after_save
            && !self.writes.is_pending(slot)
            && self.texts.problem(slot).is_some()
        {
            self.record_after_save = None;
        }
        for slot in SLOTS {
            match dialogs.take_outcome(&picker(slot)) {
                Some(DialogOutcome::Picked(paths)) => {
                    if let Some(path) = paths.first() {
                        let req = Option::<ImportSavedPhraseAudioRequest>::from_request(
                            &json!({ "slot": slot, "path": path.to_string_lossy() }),
                        );
                        self.change_audio(link, slot, CoreCommand::ImportSavedPhrasesAudio(req));
                    }
                }
                Some(DialogOutcome::Unavailable) => self.picker_missing = true,
                Some(DialogOutcome::Cancelled) | None => {}
            }
        }
        self.take_audio_answer(link);
        self.take_play_answer(link);
        if let Some(reply) = self.record.poll(link) {
            match &reply.outcome {
                Ok(status) => self.recording.take(status),
                Err(error) => {
                    let slot = self.recording.slot.take();
                    let code = error.error_code().unwrap_or("failed");
                    if let Some(slot) = slot {
                        self.recording.failed = Some((slot, recording_error_words(code)));
                        self.expanded_slot = Some(slot);
                    }
                }
            }
        }
        if let Some(reply) = self.status_read.poll(link)
            && let Ok(status) = &reply.outcome
        {
            self.recording.take(status);
            if let Some((slot, _)) = &self.recording.failed {
                self.expanded_slot = Some(slot);
            }
        }
        // A recording that waits for its phrase's save is looked at again in the next frame: the
        // field takes the saved text there, and the recording can start.
        if self.record_after_save.is_some() {
            return Some(Duration::from_millis(50));
        }
        // Asked about only while it runs.
        if self.recording.slot.is_none() || self.record.is_pending() {
            return None;
        }
        let due = self.status_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= RECORDING_EVERY);
        if due && !self.status_read.is_pending() {
            self.status_asked = Some(now);
            self.status_read.send_command(link, CoreCommand::GetSavedPhrasesRecording);
        }
        Some(RECORDING_EVERY)
    }

    /// Whether a change still waits for the core's answer: a phrase's words, or its audio taken
    /// in or removed.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.take_audio_answer(link);
        self.writes.has_pending() || self.audio_change.is_some()
    }

    /// Whether sending slot `id` must be held back so a pending, unsaved or failed edit never
    /// silently sends the previous saved text. Polls pending core replies first so a save that
    /// already finished takes effect immediately.
    pub fn send_hold(&mut self, config: &Config, link: &CoreLink, id: &str) -> Option<SendHold> {
        self.writes.poll(link);
        self.take_audio_answer(link);
        let number = slot_number(id)?;
        let slot_id = SLOTS[number - 1];
        if self.writes.is_pending(slot_id)
            || self.audio_change.as_ref().is_some_and(|(slot, _)| *slot == slot_id)
        {
            return Some(SendHold::Saving);
        }
        let audio_refused = self.audio_problem.as_ref().filter(|(slot, _)| *slot == slot_id).map(|(_, words)| words.as_str());
        if let Some(reason) = self.texts.problem(slot_id).or_else(|| self.writes.refusal(slot_id)).or(audio_refused) {
            return Some(SendHold::Failed(reason.to_owned()));
        }
        let saved = slot_of(&config.read_json(keys::SAVED_PHRASES), slot_id);
        if self.texts.is_changed(slot_id) && self.texts.text(slot_id) != Some(saved.text.as_str()) {
            return Some(SendHold::Unsaved);
        }
        None
    }

    /// Builds the user-visible notice explaining why slot `id` was held back from sending.
    pub fn hold_notice(id: &str, hold: &SendHold) -> Option<Notice> {
        let number = slot_number(id)?;
        let (tone, text) = match hold {
            SendHold::Saving => (
                NoticeTone::Warning,
                tr!(text::SAVING_NOTICE, number = number).to_string(),
            ),
            SendHold::Failed(reason) => (
                NoticeTone::Failed,
                tr!(text::SAVE_FAILED_NOTICE, number = number, reason = reason.as_str()).to_string(),
            ),
            SendHold::Unsaved => (
                NoticeTone::Warning,
                tr!(text::UNSAVED_NOTICE, number = number).to_string(),
            ),
        };
        Some(Notice {
            tone,
            text,
            key: format!("saved_phrase_hold_{number}"),
            sticky: false,
            replaces: None,
        })
    }

    /// Refuses a slot's write directly in tests that drive [`SavedPhrasesPage`] without making the
    /// core reject a valid text.
    #[doc(hidden)]
    pub fn refuse_write_for_test(&mut self, slot: &'static str, reason: &str) {
        self.writes.refuse_for_test(slot, reason);
    }

    /// Takes the answer to the audio taken in or removed, and why it failed.
    fn take_audio_answer(&mut self, link: &CoreLink) {
        if let Some((slot, change)) = &mut self.audio_change
            && let Some(reply) = change.poll(link)
        {
            let slot = *slot;
            if let Err(error) = &reply.outcome {
                self.audio_problem = Some((slot, audio_error_words(error.error_code().unwrap_or("failed"))));
                self.expanded_slot = Some(slot);
            }
            self.audio_change = None;
        }
    }

    /// Takes the answer to an audition playback request (`/run/play_saved_phrases_audio`).
    fn take_play_answer(&mut self, link: &CoreLink) {
        if let Some((slot, play)) = &mut self.audio_play
            && let Some(reply) = play.poll(link)
        {
            let slot = *slot;
            if let Err(error) = &reply.outcome {
                let code = error.error_code().unwrap_or("failed");
                if code != "saved_phrase_audio_stopped" {
                    self.play_problem = Some((slot, audio_error_words(code)));
                    self.expanded_slot = Some(slot);
                }
            }
            self.audio_play = None;
        }
    }

    /// The page is no longer shown, or the window lost focus: a phrase typed and not saved yet is
    /// saved now, as when the keyboard leaves its field. A recording that waited for that save
    /// does not start: only this page shows that the microphone records, and its Stop.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        self.record_after_save = None;
        let saved = config.read_json(keys::SAVED_PHRASES);
        for (id, typed) in self.texts.take_left() {
            if typed != slot_of(&saved, id).text {
                self.save_text(id, &typed, link);
            }
        }
    }

    fn save_text(&mut self, id: &'static str, typed: &str, link: Option<&CoreLink>) {
        self.save_slot(id, typed, None, link);
    }

    fn save_slot(&mut self, id: &'static str, typed: &str, mode: Option<bool>, link: Option<&CoreLink>) {
        if let Some(problem) = phrase_problem(typed) {
            self.texts.set_problem(id, Some(problem.message().arg("max", MAX_CHARS.to_string()).to_string()));
            return;
        }
        let Some(link) = link else { return };
        let mut change = serde_json::Map::new();
        let mut entry = json!({ "text": typed });
        if let Some(draft) = mode {
            entry["draft"] = Value::Bool(draft);
        }
        change.insert(id.to_owned(), entry);
        let parsed = Option::<SavedPhrasesChange>::from_request(&Value::Object(change));
        if self.writes.send_command(link, id, CoreCommand::SetSavedPhrases(parsed)) {
            self.texts.sent(id);
        }
    }

    fn start_recording(&mut self, link: &CoreLink, slot: &'static str) {
        self.recording.failed = None;
        self.audio_problem = None;
        self.play_problem = None;
        self.recording.slot = Some(slot);
        self.recording.stage = None;
        self.expanded_slot = Some(slot);
        self.record.send_command(
            link,
            CoreCommand::RecordSavedPhrasesAudio(Some(SavedPhraseSlotRequest { slot })),
        );
    }

    fn change_audio(&mut self, link: &CoreLink, slot: &'static str, command: CoreCommand) {
        if self.audio_change.is_some() || !link.is_ready() {
            return;
        }
        self.audio_problem = None;
        self.play_problem = None;
        let mut change = RequestSlot::new();
        change.send_command(link, command);
        self.audio_change = Some((slot, change));
    }

    fn play_audio(&mut self, link: &CoreLink, slot: &'static str) {
        if self.audio_play.is_some() || !link.is_ready() {
            return;
        }
        self.play_problem = None;
        let mut play = RequestSlot::new();
        play.send_command(link, CoreCommand::PlaySavedPhrasesAudio(Some(PlaySavedPhraseAudioRequest {
            slot,
            voice_generation: None,
        })));
        self.audio_play = Some((slot, play));
    }

    /// Draws the page as a compact 8-row list with an inline audio drawer for the selected slot
    /// (Decision 637, Candidate C + audition button).
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        dialogs: &dyn DialogService,
        hotkeys_page: &mut HotkeysPage,
        hotkeys: &dyn HotkeyService,
    ) {
        if ui.window_focused() {
            hotkeys_page.pause(hotkeys);
        } else {
            self.left(config, link);
            hotkeys_page.left(config, link, hotkeys);
        }
        let ready = link.is_some_and(CoreLink::is_ready);
        let saved = slots(config);
        let modes = config.read(keys::SAVED_PHRASES);
        let p = theme.palette;
        let factor = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
        let even = |v: f32| ((v * factor) / 2.0).round().max(11.0) * 2.0;
        let compact = Theme {
            control_height_sm: even(26.0),
            control_height: even(30.0),
            control_height_lg: even(30.0),
            row_height: even(26.0),
            font_size: (13.0 * factor).round().max(11.0),
            font_size_sm: (11.5 * factor).max(10.0),
            radius: 6.0,
            radius_sm: 4.0,
            spacing: (6.0 * factor).round(),
            border: p.border,
            border_strong: p.field_border,
            ..ui.theme()
        };
        let details_tip = format!(
            "{}\n{}",
            own_text::LEAD,
            tr!(own_text::LEAD_DETAILS, max = CHATBOX_MAX_LENGTH, seconds = AUDIO_MAX_SECONDS),
        );

        page.section(ui, sections::SAVED_PHRASES, |ui, page| {
            ui.with_theme(compact, |ui| {
                ui.column().w_fill().gap((8.0 * factor).round()).children(|ui| {
                    // Single quiet status strip: details live on the info icon's tooltip & aria description.
                    let info_size = (13.0 * factor).round().max(11.0);
                    let status_size = (12.0 * factor).round().max(10.0);
                    ui.row().w_fill().items_center().gap((6.0 * factor).round()).children(|ui| {
                        let lead_label = own_text::LEAD.to_string();
                        let info = ui
                            .icon(IconName::Info)
                            .size(info_size)
                            .text_color(p.description_text)
                            .aria_label(&lead_label)
                            .aria_description(&details_tip)
                            .response();
                        segal_cpui::tooltip(ui, theme, &info, &details_tip);
                        if !hotkeys.is_supported() {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Warning} message={&hotkeys::UNSUPPORTED.to_string()} />
                            });
                        } else if hotkeys_page.is_paused() {
                            let notice = hotkeys_text::DISABLED_NOTICE.to_string();
                            ui.text(&notice)
                                .w_fill()
                                .aria_role(Role::Status)
                                .aria_label(&notice)
                                .text_size(status_size)
                                .text_color(p.description_text);
                        }
                    });
                    crate::hotkeys_page::desktop_controls(ui, theme, page, hotkeys);
                    if self.picker_missing {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Warning} message={&path_picker::FILE_PICKER_UNAVAILABLE.to_string()} />
                        });
                    }

                    // Compact 8-row list surface separated by 1 px hairlines.
                    let any_audio = saved.iter().any(|slot| slot.audio.is_some())
                        || self.recording.slot.is_some()
                        || self.record_after_save.is_some();
                    let mut next_focused = None;
                    let escaped = ui.key_pressed(cpui::Key::Escape);
                    ui.column()
                        .w_fill()
                        .bg(p.surface)
                        .border(1.0, p.border)
                        .rounded(theme.radii.control)
                        .children(|ui| {
                            for (index, id) in SLOTS.into_iter().enumerate() {
                                if index > 0 {
                                    ui.column().w_fill().h(1.0).bg(p.border).children(|_| {});
                                }
                                let number = index + 1;
                                let slot = &saved[index];
                                let recording_here = self.recording.slot == Some(id) || self.record_after_save == Some(id);
                                let is_open = self.expanded_slot == Some(id) || recording_here;
                                let label = tr!(text::slot::LABEL, number = number).to_string();
                                let placeholder = if index == 0 {
                                    placeholder_text::SAVED_PHRASE_EXAMPLE
                                } else {
                                    placeholder_text::SAVED_PHRASE_EMPTY
                                }
                                .to_string();
                                let (mut focused, mut submitted) = (false, false);
                                let row_bg = if is_open { p.surface_elevated } else { p.surface };
                                let full_status = self.slot_audio_status(slot, recording_here);
                                let toggle_label = tr!(text::audio::TOGGLE_FOR, number = number).to_string();

                                ui.column()
                                    .w_fill()
                                    .bg(row_bg)
                                    .px((10.0 * factor).round())
                                    .py((if is_open { 6.0 } else { 5.0 } * factor).round())
                                    .gap((6.0 * factor).round())
                                    .children(|ui| {
                                        // Line 1: [#] [phrase input] [audio badge] [hotkey] [expand]
                                        ui.row()
                                            .w_fill()
                                            .h(even(30.0))
                                            .gap((8.0 * factor).round())
                                            .items_center()
                                            .children(|ui| {
                                                ui.row().w((16.0 * factor).round()).justify_end().children(|ui| {
                                                    ui.text(format!("{number}"))
                                                        .mono()
                                                        .text_size(status_size)
                                                        .text_color(if is_open { p.text } else { p.description_text });
                                                });
                                                segal_cpui::view!(ui, theme, {
                                                    <col class="w-full">
                                                        {
                                                            let spec = TextSpec {
                                                                blocked: None,
                                                                range: None,
                                                                id,
                                                                name: &label,
                                                                description: None,
                                                                saved: &slot.text,
                                                                placeholder: Some(&placeholder),
                                                                width: None,
                                                                disabled: !ready,
                                                                pending: self.writes.is_pending(id),
                                                            };
                                                            (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                                                        }
                                                    </col>
                                                });
                                                // Fixed-width audio badge column (when any slot has audio) so all 8 inputs align vertically.
                                                if any_audio {
                                                    ui.row()
                                                        .w((78.0 * factor).round())
                                                        .justify_end()
                                                        .items_center()
                                                        .children(|ui| {
                                                            self.audio_badge(ui, theme, factor, slot, recording_here, &full_status);
                                                        });
                                                }
                                                // Fixed-width compact hotkey column.
                                                ui.row()
                                                    .w((104.0 * factor).round())
                                                    .justify_end()
                                                    .items_center()
                                                    .children(|ui| {
                                                        hotkeys_page.compact_control(ui, theme, page, id, config, link, hotkeys);
                                                    });
                                                let toggle = icon_button(
                                                    ui,
                                                    theme,
                                                    if is_open { IconName::ChevronUp } else { IconName::ChevronDown },
                                                    false,
                                                    &toggle_label,
                                                    &toggle_label,
                                                    None,
                                                );
                                                page.tab_stop(&toggle);
                                                if toggle.clicked() {
                                                    self.expanded_slot = if self.expanded_slot == Some(id) { None } else { Some(id) };
                                                }
                                            });

                                        if let Some(typed) = self.texts.settle(id, &slot.text, focused, submitted) {
                                            self.save_text(id, &typed, link);
                                        } else if ((focused || self.focused_slot == Some(id)) && escaped)
                                            || (submitted && self.texts.text(id) == Some(slot.text.as_str()))
                                        {
                                            self.writes.clear_refusal(id);
                                        }
                                        if focused {
                                            next_focused = Some(id);
                                        }

                                        // Line 2: inline audio drawer (only for the selected/recording slot).
                                        if is_open {
                                            let locked = !ready || recording_here || self.writes.is_pending(id) || self.texts.is_changed(id);
                                            if !slot.text.trim().is_empty() {
                                                let mut draft = modes.get(id).is_some_and(|s| s.draft);
                                                let draft_label = text::DRAFT.to_string();
                                                let (mut switch_resp, row_resp) = ui
                                                    .row()
                                                    .w_fill()
                                                    .items_center()
                                                    .gap(theme.spacing.small)
                                                    .children_with_response(|ui| {
                                                        ui.text(&draft_label)
                                                            .w_fill()
                                                            .text_size(theme.typography.description)
                                                            .text_color(if locked { p.description_text } else { p.text });
                                                        segal_cpui::scaled_switch(
                                                            ui,
                                                            theme,
                                                            &mut draft,
                                                            "",
                                                            segal_cpui::SwitchOptions {
                                                                disabled: locked,
                                                                name: Some(&draft_label),
                                                                at_row_end: true,
                                                                ..segal_cpui::SwitchOptions::default()
                                                            },
                                                        )
                                                    });
                                                if !locked && !switch_resp.changed() && row_resp.clicked() {
                                                    draft = !draft;
                                                    switch_resp.mark_changed();
                                                    ui.focus(&switch_resp);
                                                    ui.request_repaint();
                                                }
                                                page.tab_stop(&switch_resp);
                                                if switch_resp.changed() && !locked {
                                                    self.save_slot(id, &slot.text, Some(draft), link);
                                                }
                                            } else if slot.audio.is_none() {
                                                let examples = ui.button(text::EXAMPLES.to_string()).small().outline().disabled(locked).response();
                                                page.tab_stop(&examples);
                                                ui.dropdown_menu(&examples).children(|ui| {
                                                    for example in [text::TYPING, text::WAIT, text::NO_THANKS, text::HELP] {
                                                        let words = example.to_string();
                                                        if ui.menu_item(&words).clicked() && !locked {
                                                            self.save_slot(id, &words, Some(true), link);
                                                        }
                                                    }
                                                });
                                            }
                                            self.audio_drawer(ui, theme, page, factor, id, number, slot, &full_status, link, ready, dialogs);
                                        }

                                        // Inline notices (only when present).
                                        let phrase_err = self.texts.problem(id).or(self.writes.refusal(id));
                                        let audio_err = match (&self.audio_problem, &self.recording.failed) {
                                            (Some((slot, words)), _) if *slot == id => Some(words.as_str()),
                                            (_, Some((slot, words))) if *slot == id && !recording_here => Some(words.as_str()),
                                            _ => None,
                                        };
                                        let play_err = self.play_problem.as_ref().filter(|(slot, _)| *slot == id).map(|(_, words)| words.as_str());
                                        if phrase_err.is_some() || audio_err.is_some() || play_err.is_some() {
                                            ui.column().w_fill().pl((24.0 * factor).round()).gap((2.0 * factor).round()).children(|ui| {
                                                said_under(ui, theme, None, phrase_err);
                                                said_under(ui, theme, None, audio_err);
                                                said_under(ui, theme, None, play_err);
                                            });
                                        }
                                        hotkeys_page.action_notices(ui, theme, id, config, hotkeys);
                                    });
                            }
                        });
                    self.focused_slot = next_focused;
                });
            });
        });
    }

    /// Full localized audio status string used for tooltips and assistive descriptions.
    fn slot_audio_status(&self, slot: &Slot, recording_here: bool) -> String {
        if recording_here {
            return match self.recording.stage.as_deref() {
                Some("speaking") => text::audio::stages::SPEAKING.to_string(),
                Some("converting") => text::audio::stages::CONVERTING.to_string(),
                Some("saving") => text::audio::stages::SAVING.to_string(),
                _ => text::audio::stages::PENDING.to_string(),
            };
        }
        match &slot.audio {
            None => text::audio::NONE.to_string(),
            Some(audio @ Audio::File { name, .. }) => {
                tr!(text::audio::CHOSEN, name = name.as_str(), seconds = audio.seconds()).to_string()
            }
            Some(audio @ Audio::Recording { text: said, converted, .. }) => {
                let recorded = if *converted {
                    tr!(text::audio::RECORDED_CONVERTED, seconds = audio.seconds()).to_string()
                } else {
                    tr!(text::audio::RECORDED, seconds = audio.seconds()).to_string()
                };
                if said.trim() != slot.text.trim() {
                    format!("{recorded} {}", text::audio::STALE)
                } else {
                    recorded
                }
            }
        }
    }

    /// Compact resting audio status chip shown in line 1 only when audio exists or recording runs.
    fn audio_badge(
        &self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        factor: f32,
        slot: &Slot,
        recording_here: bool,
        tooltip: &str,
    ) {
        let p = theme.palette;
        let (icon, label, color, bg): (IconName, String, Color, Color) = if recording_here {
            (IconName::Mic, text::audio::BADGE_RECORDING.to_string(), p.state_active, p.surface_elevated)
        } else {
            match &slot.audio {
                None => return,
                Some(audio @ Audio::File { .. }) => (
                    IconName::VolumeHigh,
                    tr!(text::audio::BADGE_SECONDS, seconds = audio.seconds()).to_string(),
                    p.secondary_text,
                    p.surface_elevated,
                ),
                Some(audio @ Audio::Recording { text: said, converted, .. }) => {
                    let stale = said.trim() != slot.text.trim();
                    if stale {
                        (
                            IconName::Warning,
                            tr!(text::audio::BADGE_SECONDS, seconds = audio.seconds()).to_string(),
                            p.state_warning,
                            tint_over(p.warning_tint, p.surface),
                        )
                    } else if *converted {
                        (
                            IconName::VolumeHigh,
                            tr!(text::audio::BADGE_RVC_SECONDS, seconds = audio.seconds()).to_string(),
                            p.state_active,
                            p.surface_elevated,
                        )
                    } else {
                        (
                            IconName::VolumeHigh,
                            tr!(text::audio::BADGE_SECONDS, seconds = audio.seconds()).to_string(),
                            p.state_active,
                            p.surface_elevated,
                        )
                    }
                }
            }
        };
        let chip_h = (22.0 * factor).round().max(18.0);
        let text_size = (11.5 * factor).max(10.0);
        let icon_size = (12.0 * factor).round().max(10.0);
        let (_, resp) = ui
            .row()
            .h(chip_h)
            .px((6.0 * factor).round())
            .gap((4.0 * factor).round())
            .items_center()
            .bg(bg)
            .rounded(theme.radii.small)
            .children_with_response(|ui| {
                ui.icon(icon).size(icon_size).text_color(color);
                ui.text(&label).text_size(text_size).text_color(color);
            });
        segal_cpui::tooltip(ui, theme, &resp, tooltip);
    }

    /// Inline drawer under the selected slot: concise audio summary on the left and icon-only
    /// actions (Play/Audition, Choose WAV, Record/Stop, Remove) on the right.
    #[allow(clippy::too_many_arguments)]
    fn audio_drawer(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        factor: f32,
        id: &'static str,
        number: usize,
        slot: &Slot,
        full_status: &str,
        link: Option<&CoreLink>,
        ready: bool,
        dialogs: &dyn DialogService,
    ) {
        let p = theme.palette;
        let label = tr!(text::audio::LABEL, number = number).to_string();
        let recording_here = self.recording.slot == Some(id) || self.record_after_save == Some(id);
        let recording_elsewhere = (self.recording.slot.is_some() && self.recording.slot != Some(id))
            || self.record_after_save.is_some_and(|other| other != id);
        let busy = self.audio_change.is_some() || self.record.is_pending();
        let playing = self.audio_play.is_some();

        let (summary_icon, summary_text, summary_color) = if recording_here {
            (Some(IconName::Mic), full_status.to_owned(), p.state_active)
        } else {
            match &slot.audio {
                None => (None, text::audio::DRAWER_NONE.to_string(), p.description_text),
                Some(audio @ Audio::File { name, .. }) => (
                    Some(IconName::VolumeHigh),
                    tr!(text::audio::DRAWER_FILE, name = name.as_str(), seconds = audio.seconds()).to_string(),
                    p.secondary_text,
                ),
                Some(audio @ Audio::Recording { text: said, converted, .. }) => {
                    let base = if *converted {
                        tr!(text::audio::DRAWER_RECORDED_CONVERTED, seconds = audio.seconds()).to_string()
                    } else {
                        tr!(text::audio::DRAWER_RECORDED, seconds = audio.seconds()).to_string()
                    };
                    if said.trim() != slot.text.trim() {
                        (Some(IconName::Warning), format!("{base} · {}", text::audio::DRAWER_STALE), p.state_warning)
                    } else {
                        (Some(IconName::VolumeHigh), base, p.secondary_text)
                    }
                }
            }
        };

        let row_h = ((26.0 * factor) / 2.0).round().max(11.0) * 2.0;
        let text_size = (11.5 * factor).max(10.0);
        let icon_size = (13.0 * factor).round().max(11.0);

        ui.row()
            .w_fill()
            .pl((24.0 * factor).round())
            .h(row_h)
            .items_center()
            .justify_between()
            .gap((8.0 * factor).round())
            .children(|ui| {
                ui.row().items_center().gap((6.0 * factor).round()).children(|ui| {
                    if let Some(icon) = summary_icon {
                        ui.icon(icon).size(icon_size).text_color(summary_color);
                    }
                    ui.text(&summary_text).text_size(text_size).text_color(summary_color);
                });
                segal_cpui::view!(ui, theme, {
                    <row class="items-center gap-[2.0]">
                        {
                            let locked = !ready || busy || recording_here;
                            if slot.audio.is_some() && !recording_here {
                                ui.key("play", |ui| {
                                    let play_off = locked || playing;
                                    let play_tip = text::audio::PLAY.to_string();
                                    let play_aria = tr!(text::audio::PLAY_FOR, number = number).to_string();
                                    let play = icon_button(ui, theme, IconName::Play, play_off, &play_aria, &play_tip, Some(full_status));
                                    if !play_off {
                                        page.tab_stop(&play);
                                    }
                                    if play.clicked() && !play_off
                                        && let Some(link) = link
                                    {
                                        self.play_audio(link, id);
                                    }
                                });
                            }

                            let choose = ui.key("choose", |ui| {
                                let choose_off = locked || !dialogs.is_available() || dialogs.is_pending(&picker(id));
                                let choose_words = path_picker::CHOOSE_FILE.to_string();
                                let choose_aria = [label.as_str(), choose_words.as_str()].join(": ");
                                let choose = icon_button(ui, theme, IconName::Folder, choose_off, &choose_aria, &choose_words, Some(full_status));
                                if !choose_off {
                                    page.tab_stop(&choose);
                                }
                                if choose.clicked() && !choose_off {
                                    let request = PickRequest::new(PickKind::File).title(choose_words.clone()).filter(FileFilter::new("WAV", &["wav"]));
                                    if dialogs.request(picker(id), request).is_err() && !dialogs.is_pending(&picker(id)) {
                                        self.picker_missing = true;
                                    }
                                }
                                choose
                            });

                            if recording_here {
                                ui.key("stop", |ui| {
                                    let stop_off = !ready || self.record.is_pending();
                                    let stop_tip = text::audio::STOP.to_string();
                                    let stop_aria = tr!(text::audio::STOP_FOR, number = number).to_string();
                                    let stop = icon_button(ui, theme, IconName::Stop, stop_off, &stop_aria, &stop_tip, Some(full_status));
                                    if !stop_off {
                                        page.tab_stop(&stop);
                                    }
                                    if stop.clicked() && !stop_off {
                                        if self.record_after_save == Some(id) {
                                            self.record_after_save = None;
                                        } else if let Some(link) = link {
                                            link.send_command(CoreCommand::StopSavedPhrasesRecording);
                                        }
                                    }
                                });
                            } else {
                                ui.key("record", |ui| {
                                    let record_off = !ready || busy || recording_elsewhere || slot.text.trim().is_empty();
                                    let record_tip = text::audio::RECORD.to_string();
                                    let record_aria = tr!(text::audio::RECORD_FOR, number = number).to_string();
                                    let record = icon_button(ui, theme, IconName::Mic, record_off, &record_aria, &record_tip, Some(full_status));
                                    if !record_off {
                                        page.tab_stop(&record);
                                    }
                                    if record.clicked()
                                        && !record_off
                                        && let Some(link) = link
                                    {
                                        if self.writes.is_pending(id) || self.texts.is_changed(id) {
                                            self.recording.failed = None;
                                            self.record_after_save = Some(id);
                                        } else {
                                            self.start_recording(link, id);
                                        }
                                    }
                                });
                            }

                            if slot.audio.is_some() {
                                ui.key("remove", |ui| {
                                    let remove_tip = text::audio::REMOVE.to_string();
                                    let remove_aria = tr!(text::audio::REMOVE_FOR, number = number).to_string();
                                    let remove = icon_button(ui, theme, IconName::Close, locked, &remove_aria, &remove_tip, Some(full_status));
                                    if !locked {
                                        page.tab_stop(&remove);
                                    }
                                    if remove.clicked()
                                        && !locked
                                        && let Some(link) = link
                                    {
                                        self.change_audio(link, id, CoreCommand::RemoveSavedPhrasesAudio(Some(SavedPhraseSlotRequest { slot: id })));
                                        page.hand_over(ui, &choose);
                                    }
                                });
                            }
                        }
                    </row>
                });
            });
    }
}

fn icon_button(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    icon: IconName,
    disabled: bool,
    aria_label: &str,
    tooltip: &str,
    description: Option<&str>,
) -> Response {
    let mut style = ui.theme();
    let side = style.control_height_sm;
    style.spacing = 0.0;
    let response = ui.with_theme(style, |ui| {
        let btn = ui
            .button("")
            .w(side)
            .icon(icon)
            .small()
            .ghost()
            .disabled(disabled)
            .aria_label(aria_label);
        match description {
            Some(desc) => btn.aria_description(desc).response(),
            None => btn.response(),
        }
    });
    segal_cpui::tooltip(ui, theme, &response, tooltip);
    response
}

/// Sends the saved phrases, for their hotkeys and the control panel's buttons.
#[derive(Default)]
pub struct PhraseSender {
    /// The plays of slots without words on their way, with their slot.
    plays: Vec<(&'static str, RequestSlot)>,
    count: u64,
}

impl PhraseSender {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends the slot `id`'s phrase as typed text, naming the slot when it has audio, or plays
    /// the audio of a slot without words. A slot with neither is told to be empty. Nothing is
    /// sent while the feature is off or the core is not ready. Answers whether something went.
    pub fn send(&mut self, config: &Config, link: &CoreLink, id: &str, notices: &mut crate::notices::Notices) -> bool {
        let Some(number) = slot_number(id) else { return false };
        if !is_on(config) || !link.is_ready() {
            return false;
        }
        let slot_id = SLOTS[number - 1];
        let slot = slot_of(&config.read_json(keys::SAVED_PHRASES), slot_id);
        if !slot.text.trim().is_empty() {
            // Kept by an older version that allowed it: a phrase that is not one line is not sent.
            if phrase_problem(&slot.text).is_some() {
                return false;
            }
            self.count += 1;
            let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let id = format!("cpui-phrase-{}-{}", since_epoch.as_millis(), self.count);
            link.send_command(CoreCommand::SendMessageBox(SendMessageBoxRequest::Text {
                id: json!(id),
                message: slot.text,
                voice_generation: None,
                saved_phrase: slot.audio.is_some().then_some(slot_id),
            }));
            return true;
        }
        if slot.audio.is_some() {
            let mut play = RequestSlot::new();
            play.send_command(
                link,
                CoreCommand::PlaySavedPhrasesAudio(Some(PlaySavedPhraseAudioRequest {
                    slot: slot_id,
                    voice_generation: None,
                })),
            );
            self.plays.push((slot_id, play));
            return true;
        }
        notices.add(Notice {
            tone: NoticeTone::Warning,
            text: tr!(text::EMPTY_NOTICE, number = number).to_string(),
            key: "saved_phrase_empty".into(),
            sticky: false,
            replaces: None,
        });
        false
    }

    /// Takes the answers to the plays: a refusal is told, as nothing else shows that the press
    /// did nothing. A stop pressed before it played is not.
    pub fn poll(&mut self, link: &CoreLink, notices: &mut crate::notices::Notices) {
        self.plays.retain_mut(|(slot, play)| {
            let Some(reply) = play.poll(link) else { return play.is_pending() };
            if let Err(error) = &reply.outcome {
                let code = error.error_code().unwrap_or("failed");
                if code != "saved_phrase_audio_stopped" {
                    let reason = audio_error_words(code);
                    let number = slot_number(slot).unwrap_or(0);
                    notices.add(Notice {
                        tone: NoticeTone::Warning,
                        text: tr!(text::audio::PLAY_NOTICE, number = number, reason = reason.as_str()).to_string(),
                        key: "saved_phrase_audio".into(),
                        sticky: false,
                        replaces: None,
                    });
                }
            }
            false
        });
    }

    /// Whether a play still waits for its answer.
    pub fn is_waiting(&self) -> bool {
        !self.plays.is_empty()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slots_are_the_cores() {
        assert_eq!(SLOTS.to_vec(), astarot_core::config::schema::SAVED_PHRASE_IDS.to_vec());
        assert_eq!(slot_number("saved_phrase_3"), Some(3));
        assert_eq!(slot_number("saved_phrase_9"), None);
    }

    #[test]
    fn a_phrase_is_one_line_of_at_most_500_characters() {
        assert_eq!(phrase_problem("おはよう"), None);
        assert_eq!(phrase_problem(&"あ".repeat(500)), None);
        assert_eq!(phrase_problem(&"あ".repeat(501)), Some(text::errors::TOO_LONG));
        assert_eq!(phrase_problem("a\nb"), Some(text::errors::LINE_BREAK));
        assert_eq!(phrase_problem("a\tb"), Some(text::errors::LINE_BREAK));
        assert_eq!(phrase_problem("a\u{2028}b"), Some(text::errors::LINE_BREAK), "Unicode's line separator");
        assert_eq!(phrase_problem("a\u{2029}b"), Some(text::errors::LINE_BREAK), "and its paragraph separator");
    }

    #[test]
    fn the_panel_label_keeps_the_words_that_distinguish_long_phrases() {
        assert_eq!(label_of("  よろしく  お願いします "), "よろしく お願いします");
        let long = "あ".repeat(100);
        assert_eq!(label_of(&format!("{long} A")), format!("{long} A"));
        assert_ne!(label_of(&format!("{long} A")), label_of(&format!("{long} B")));
    }

    #[test]
    fn a_slot_with_audio_and_no_words_is_named_by_its_audio_on_the_panel() {
        let words = Slot { text: "  やあ ".into(), audio: Some(Audio::File { name: "laughter.wav".into(), ms: 900 }) };
        assert_eq!(button_label(&words), "やあ", "its words where it has them");
        let file = Slot { text: String::new(), audio: Some(Audio::File { name: "laughter.wav".into(), ms: 900 }) };
        assert_eq!(button_label(&file), "laughter.wav");
        let recorded = Slot { text: " ".into(), audio: Some(Audio::Recording { text: "前の文".into(), converted: false, ms: 900 }) };
        assert_eq!(button_label(&recorded), "前の文");
    }

    #[test]
    fn a_slot_is_read_with_its_audio_as_the_core_keeps_it() {
        let saved = json!({
            "saved_phrase_1": { "text": "やあ", "audio": { "file": "a.wav", "source": "file", "name": "hello.wav", "ms": 1234 } },
            "saved_phrase_2": { "text": "", "audio": { "file": "b.wav", "source": "recording", "text": "前の文", "converted": true, "ms": 50 } },
            "saved_phrase_3": { "text": "x", "audio": { "file": "c.wav", "source": "file", "ms": 1 } },
        });
        assert_eq!(slot_of(&saved, "saved_phrase_1"), Slot { text: "やあ".into(), audio: Some(Audio::File { name: "hello.wav".into(), ms: 1234 }) });
        let second = slot_of(&saved, "saved_phrase_2");
        assert_eq!(second.audio, Some(Audio::Recording { text: "前の文".into(), converted: true, ms: 50 }));
        assert_eq!(second.audio.as_ref().map(Audio::seconds).as_deref(), Some("0.1"), "at least a tenth of a second");
        assert_eq!(slot_of(&saved, "saved_phrase_3").audio, None, "a file without its name is no audio");
        assert_eq!(slot_of(&saved, "saved_phrase_4"), Slot::default());
    }

    #[test]
    fn a_recordings_end_is_taken_once_and_its_failure_is_said_for_its_slot() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut recording = Recording::default();
        recording.take(&json!({ "state": "recording", "slot": "saved_phrase_2", "stage": "speaking", "last_run": null }));
        assert_eq!((recording.slot, recording.stage.as_deref()), (Some("saved_phrase_2"), Some("speaking")));
        recording.take(&json!({ "state": "idle", "last_run": 1, "last_slot": "saved_phrase_2", "outcome": "failed", "error_code": "saved_phrase_recording_speech_off" }));
        assert_eq!(recording.slot, None);
        let (slot, words) = recording.failed.clone().expect("said");
        assert_eq!(slot, "saved_phrase_2");
        assert!(words.starts_with("Turn on Text to speech"), "{words}");
        // The same end read again is not said again once it was cleared.
        recording.failed = None;
        recording.take(&json!({ "state": "idle", "last_run": 1, "last_slot": "saved_phrase_2", "outcome": "failed", "error_code": "x" }));
        assert_eq!(recording.failed, None);
        // A code without words of its own is said with the code.
        recording.take(&json!({ "state": "idle", "last_run": 2, "last_slot": "saved_phrase_1", "outcome": "failed", "error_code": "odd_code" }));
        assert!(recording.failed.expect("said").1.contains("odd_code"));
    }

    #[test]
    fn hold_notices_name_the_slot_and_reason_for_each_hold_state() {
        let _language = astarot_i18n::testing::use_language("en");
        let saving = SavedPhrasesPage::hold_notice("saved_phrase_2", &SendHold::Saving).expect("saving notice");
        assert_eq!(saving.tone, NoticeTone::Warning);
        assert_eq!(saving.key, "saved_phrase_hold_2");
        assert!(saving.text.contains("Saved phrase 2") && saving.text.contains("still saving"), "{}", saving.text);

        let failed = SavedPhrasesPage::hold_notice("saved_phrase_2", &SendHold::Failed("Save refused.".into())).expect("failed notice");
        assert_eq!(failed.tone, NoticeTone::Failed);
        assert_eq!(failed.key, "saved_phrase_hold_2");
        assert!(failed.text.contains("Saved phrase 2") && failed.text.contains("Save refused."), "{}", failed.text);

        let unsaved = SavedPhrasesPage::hold_notice("saved_phrase_2", &SendHold::Unsaved).expect("unsaved notice");
        assert_eq!(unsaved.tone, NoticeTone::Warning);
        assert_eq!(unsaved.key, "saved_phrase_hold_2");
        assert!(unsaved.text.contains("Saved phrase 2") && unsaved.text.contains("unsaved"), "{}", unsaved.text);

        assert_eq!(SavedPhrasesPage::hold_notice("not_a_slot", &SendHold::Saving), None);
    }
}
