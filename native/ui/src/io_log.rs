//! The log of what went in and out: what the microphone, the message box, Listening and Chat
//! reading took, where the app sent it, what Talk AI answered, and the notifications, in one order
//! of time.
//!
//! It is put together from the lines the core sends by itself, read once a frame whether the log
//! page is open or not:
//!
//! - A recorder's line and one read in the chat come whole, with their translations.
//! - A realtime line comes in steps on `/run/realtime_caption`: its final text, then its
//!   translations, then its outcome. The steps share a connection and an item. The text while
//!   someone speaks is no entry.
//! - `/run/io_trace` says how long each step of a line took, and where one of the microphone or of
//!   the message box went. Typed text and its translations are known from it alone. Speech that
//!   starts later sends the trace again.
//! - `/run/word_filter` says which line the word filter took. Of a recorder's line and one read in
//!   the chat it is all there is.
//!
//! - `/run/talk_ai_answer` has one answer of a conversation with Talk AI, once the service has
//!   finished it, and again if it is stopped while it plays. What the user says to Talk AI is not
//!   written down anywhere, so it is no entry.
//!
//! An outcome is not changed once it is known, except that of an answer stopped while it plays. The
//! proxy conversation is no part of the log: it is private to its own page.
//!
//! The log is kept in memory only, [`KEEP`] entries of it, and is gone when the app ends.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use astarot_core::local_time::{self, LocalTime};
use astarot_i18n::keys::config_page::side_menu_labels;
use astarot_i18n::keys::io_flow as flow;
use astarot_i18n::keys::main_page::message_log as said;
use astarot_i18n::keys::node_graph::{self as ng, log as text};
use astarot_i18n::{Key, tr};
use cpui::IconName;
use serde_json::Value;

use crate::core_link::{CoreLink, Push};
use crate::io_flow::{Input, Trace};
use crate::notices::{Notice, NoticeTone};
use crate::role_icon::RoleIcon;

/// How many entries are kept; the oldest give way.
pub const KEEP: usize = 500;
/// How long a line may be without an outcome. The core settles a final within seconds, so after
/// this the outcome was lost: the connection to the core ended.
pub const SETTLES_WITHIN: Duration = Duration::from_secs(60);
/// How far back a recorder's line, which has no id, is looked for. Its trace follows it within the
/// same message.
const LOOK_BACK: usize = 16;

/// What an entry is of: what the page filters by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Mic,
    Typed,
    Heard,
    Read,
    /// What Talk AI answered.
    Talk,
    Notice,
}

impl Kind {
    pub const ALL: [Self; 6] = [Self::Mic, Self::Typed, Self::Heard, Self::Read, Self::Talk, Self::Notice];

    pub fn name(self) -> Key {
        match self {
            Self::Mic => flow::FILE_MIC,
            Self::Typed => flow::FILE_CHAT,
            Self::Heard => flow::FILE_SPEAKER,
            Self::Read => flow::FILE_OCR,
            Self::Talk => side_menu_labels::TALK_AI,
            Self::Notice => ng::NOTIFICATIONS,
        }
    }

    /// The icon of the node a line came from.
    pub(crate) fn icon(self) -> RoleIcon {
        match self {
            Self::Mic => RoleIcon::of("core.mic"),
            Self::Typed => RoleIcon::of("core.chat"),
            Self::Heard => RoleIcon::of("core.speaker"),
            Self::Read => RoleIcon::of("core.ocr"),
            Self::Talk => RoleIcon::of("core.talk_ai"),
            Self::Notice => IconName::Bell.into(),
        }
    }

    /// Whether its lines are the user's own, which go out of the app. Of the others' lines, the
    /// user reads the translation.
    pub fn own(self) -> bool {
        matches!(self, Self::Mic | Self::Typed)
    }
}

/// Why a line went no further.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Expired,
    Revoked,
    Superseded,
    Filtered,
    Quiet,
    Held,
    CaptionsOnly,
    Unknown,
}

impl Reason {
    fn parse(reason: Option<&str>) -> Self {
        match reason {
            Some("expired") => Self::Expired,
            Some("revoked") => Self::Revoked,
            Some("superseded") => Self::Superseded,
            Some("filtered") => Self::Filtered,
            Some("quiet") => Self::Quiet,
            Some("held") => Self::Held,
            Some("captions_only") => Self::CaptionsOnly,
            _ => Self::Unknown,
        }
    }
}

/// How far a line came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Working,
    /// It went through the app. The trace says where to.
    Done,
    /// The same, with sending to VRChat off.
    ChatboxOff,
    Withheld(Reason),
    /// An answer of Talk AI that stopped before its end.
    CutShort,
    Failed,
}

impl Outcome {
    fn of_line(reason: Option<&str>) -> Self {
        match reason {
            None => Self::Done,
            Some("vrchat_off") => Self::ChatboxOff,
            reason => Self::Withheld(Reason::parse(reason)),
        }
    }
}

/// What a row says of its line at its end: a few words, and whether they need the user's eye.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Warning,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub text: String,
    pub tone: Tone,
    /// Whether the line went out: to VRChat or as speech.
    pub out: bool,
}

impl Mark {
    fn new(tone: Tone, key: Key) -> Self {
        Self { text: key.to_string(), tone, out: false }
    }

    fn out(key: Key) -> Self {
        Self { out: true, ..Self::new(Tone::Plain, key) }
    }
}

/// One line of the log.
pub struct Entry {
    /// Its number in the log, which stays with it.
    pub id: u64,
    pub at: LocalTime,
    /// When it was added, on a clock that only goes forward.
    since: Instant,
    pub kind: Kind,
    pub text: String,
    pub translations: Vec<String>,
    /// The letters of the voices heard.
    pub speakers: Vec<String>,
    pub(crate) namespace: String,
    pub outcome: Outcome,
    /// The tone of a notification.
    pub tone: Tone,
    pub trace: Option<Trace>,
    /// The core's id of the line, where it has one.
    line: Option<String>,
}

impl Entry {
    /// Whether what became of the line is still to come: its outcome, or its speech where that is
    /// all of it. The core does not say when speech that waited was dropped for its age.
    fn waits(&self) -> bool {
        match self.outcome {
            Outcome::Working => true,
            Outcome::Done | Outcome::ChatboxOff => {
                self.speech() == Some("queued") && matches!(self.chatbox(), None | Some("off"))
            }
            Outcome::Withheld(_) | Outcome::CutShort | Outcome::Failed => false,
        }
    }

    fn follow_stop(&mut self, stopped: Option<Instant>) {
        if stopped.is_some_and(|from| self.since < from)
            && let Some(trace) = &mut self.trace
        {
            trace.stop_speech();
        }
    }

    /// Whether it waited longer than that takes.
    fn lost(&self, now: Instant) -> bool {
        self.waits() && now.saturating_duration_since(self.since) >= SETTLES_WITHIN
    }

    /// What became of the line at the chatbox. That sending was off is the line's own outcome.
    fn chatbox(&self) -> Option<&str> {
        if self.outcome == Outcome::ChatboxOff { Some("off") } else { self.trace.as_ref().and_then(Trace::chatbox_state) }
    }

    fn speech(&self) -> Option<&str> {
        self.trace.as_ref().and_then(Trace::speech_state)
    }

    /// The few words at the end of the row. A line of someone else says nothing while all is well.
    pub fn mark(&self, now: Instant) -> Option<Mark> {
        use Tone::{Failed, Plain, Warning};
        if self.kind == Kind::Notice {
            return None;
        }
        if self.lost(now) {
            return Some(Mark::new(Plain, text::mark::UNKNOWN));
        }
        Some(match self.outcome {
            Outcome::Working => Mark::new(Plain, said::PROCESSING),
            Outcome::Failed => Mark::new(Failed, text::mark::FAILED),
            Outcome::CutShort => Mark::new(Plain, text::mark::CUT_SHORT),
            Outcome::Withheld(Reason::Held) => Mark::new(Plain, text::mark::HELD),
            Outcome::Withheld(Reason::CaptionsOnly) => Mark::new(Plain, text::mark::CAPTIONS_ONLY),
            Outcome::Withheld(Reason::Filtered) => Mark::new(Plain, text::mark::FILTERED),
            Outcome::Withheld(Reason::Revoked) => Mark::new(Plain, text::mark::CANCELLED),
            Outcome::Withheld(_) if self.kind.own() => Mark::new(Warning, text::mark::NOT_SENT),
            Outcome::Withheld(_) => Mark::new(Plain, text::mark::CANCELLED),
            Outcome::Done | Outcome::ChatboxOff if self.kind.own() => self.reached()?,
            Outcome::Done | Outcome::ChatboxOff => return None,
        })
    }

    /// Where a line of the user's own went, or none while the core has not said.
    fn reached(&self) -> Option<Mark> {
        let (chatbox, speech) = (self.chatbox(), self.speech());
        Some(match (chatbox, speech) {
            (None, None) => return None,
            (Some("failed"), _) => Mark::new(Tone::Failed, text::mark::SEND_FAILED),
            (_, Some("failed")) => Mark::new(Tone::Failed, text::mark::SPEECH_FAILED),
            (Some("superseded" | "withheld"), _) => Mark::new(Tone::Warning, text::mark::NOT_SENT),
            (Some("sent"), Some("playing")) => Mark::out(text::mark::SENT_AND_SPOKEN),
            (Some("sent"), _) => Mark::out(text::mark::SENT),
            (_, Some("playing")) => Mark::out(text::mark::SPOKEN),
            (_, Some("queued")) => Mark::new(Tone::Plain, flow::state::QUEUED),
            (_, Some("stopped")) => Mark::new(Tone::Plain, text::mark::SPEECH_STOPPED),
            _ => Mark::new(Tone::Plain, text::mark::SENDING_OFF),
        })
    }

    /// The outcome in a sentence, where the row's few words leave out why.
    pub fn explanation(&self, now: Instant) -> Option<String> {
        if self.kind == Kind::Notice {
            return None;
        }
        let own = self.kind.own();
        if self.lost(now) {
            return Some(if own { said::SEND_UNCONFIRMED } else { text::OUTCOME_UNKNOWN }.to_string());
        }
        let key = match self.outcome {
            Outcome::Working | Outcome::Done | Outcome::ChatboxOff if own => match (self.chatbox(), self.speech()) {
                (Some("failed"), _) => text::SEND_FAILED,
                (Some("sent"), Some("failed")) => text::SENT_NOT_SPOKEN,
                (_, Some("failed")) => text::SPEECH_FAILED,
                (Some("superseded"), _) => said::NOT_SENT_SUPERSEDED,
                (Some("withheld"), _) => said::NOT_SENT,
                (Some("sent"), Some("stopped")) => text::SENT_SPEECH_STOPPED,
                (_, Some("stopped")) => text::SPEECH_STOPPED,
                (Some("off"), _) => said::SENT_VRCHAT_OFF,
                _ => return None,
            },
            Outcome::Working | Outcome::Done | Outcome::ChatboxOff => return None,
            Outcome::Failed => said::PROCESSING_FAILED,
            Outcome::CutShort => text::CUT_SHORT,
            Outcome::Withheld(Reason::Filtered) => if own { said::NOT_SENT_FILTERED } else { text::FILTERED },
            Outcome::Withheld(_) if !own => said::PROCESSING_STOPPED,
            Outcome::Withheld(reason) => match reason {
                Reason::Expired => said::NOT_SENT_EXPIRED,
                Reason::Revoked => said::NOT_SENT_REVOKED,
                Reason::Superseded => said::NOT_SENT_SUPERSEDED,
                Reason::Quiet => said::NOT_SENT_QUIET,
                Reason::Held => said::NOT_SENT_HELD,
                Reason::CaptionsOnly => text::CAPTIONS_ONLY,
                Reason::Filtered | Reason::Unknown => said::NOT_SENT,
            },
        };
        Some(key.to_string())
    }

    /// Whether the explanation says why the speech was not heard. If it does not, it is about the
    /// chatbox or the whole line.
    pub fn explains_speech(&self) -> bool {
        match self.speech() {
            Some("failed") => self.chatbox() != Some("failed"),
            Some("stopped") => !matches!(self.chatbox(), Some("failed" | "superseded" | "withheld")),
            _ => false,
        }
    }

    /// Who spoke, where the voices were told apart.
    pub fn speaker_words(&self) -> Option<String> {
        (!self.speakers.is_empty())
            .then(|| tr!(said::SPEAKERS, speakers = self.speakers.join(&said::SPEAKERS_SEPARATOR.to_string())).to_string())
    }

    fn settle(&mut self, outcome: Outcome) {
        if self.outcome == Outcome::Working {
            self.outcome = outcome;
        }
    }
}

/// The entries kept, oldest first.
#[derive(Default)]
pub struct IoLog {
    entries: VecDeque<Entry>,
    /// How many entries there have been.
    added: u64,
    /// The last line of the core that was read.
    seq: u64,
    /// When the user last stopped the speech.
    stopped: Option<Instant>,
}

/// Says how many entries there are, not what they say: they hold what people said.
impl std::fmt::Debug for IoLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IoLog").field("entries", &self.entries.len()).finish_non_exhaustive()
    }
}

impl IoLog {
    /// Reads what the core sent since the last look, up to its line `read`, and the notices read
    /// until then, each with the line it came after. Call it each turn, with the window hidden too.
    pub fn poll(&mut self, link: &CoreLink, read: u64, notices: &[(u64, Notice)]) {
        let mut pushes = link.pushes_since(self.seq);
        // The notices of a line that came since are read next time, and so is the line.
        pushes.retain(|push| push.seq <= read);
        self.take_all(&pushes, notices);
    }

    /// Takes the core's lines and the notices in the order they came.
    pub(crate) fn take_all(&mut self, pushes: &[Push], notices: &[(u64, Notice)]) {
        if pushes.is_empty() && notices.is_empty() {
            return;
        }
        let at = local_time::now();
        let mut notices = notices.iter().peekable();
        for push in pushes {
            while let Some((_, notice)) = notices.next_if(|(after, _)| *after < push.seq) {
                self.note(notice, at.clone());
            }
            self.seq = push.seq;
            self.take(push, &at);
        }
        for (_, notice) in notices {
            self.note(notice, at.clone());
        }
    }

    /// The user stopped the speech at `from`: what waited then to be read aloud is not read any
    /// more. Call it after [`Self::poll`], with the last stop each time.
    pub fn speech_stopped(&mut self, from: Option<Instant>) {
        let Some(from) = from.filter(|from| self.stopped.is_none_or(|last| *from > last)) else { return };
        self.stopped = Some(from);
        for entry in self.entries.iter_mut().filter(|entry| entry.since < from) {
            entry.follow_stop(Some(from));
        }
    }

    pub fn entries(&self) -> &VecDeque<Entry> {
        &self.entries
    }

    /// Whether a line still waits for its outcome, and so may turn out lost.
    pub fn waits(&self, now: Instant) -> bool {
        self.entries.iter().any(|entry| entry.waits() && !entry.lost(now))
    }

    pub fn note(&mut self, notice: &Notice, at: LocalTime) {
        let tone = match notice.tone {
            NoticeTone::Failed => Tone::Failed,
            NoticeTone::Warning => Tone::Warning,
            NoticeTone::Info | NoticeTone::Success => Tone::Plain,
        };
        self.add(Kind::Notice, &notice.text, at).tone = tone;
    }

    /// Takes one line the core sent at `at`.
    pub fn take(&mut self, push: &Push, at: &LocalTime) {
        if push.status != 200 {
            return;
        }
        let result = &push.result;
        match push.endpoint.as_str() {
            "/run/transcription_send_mic_message" => self.whole(Kind::Mic, result, at),
            "/run/transcription_receive_speaker_message" => self.whole(Kind::Heard, result, at),
            "/run/transcription_ocr_message" => self.whole(Kind::Read, result, at),
            "/run/realtime_caption" => self.step(result, at),
            "/run/word_filter" => self.filtered(result, at),
            "/run/io_trace" => self.traced(result, at),
            "/run/talk_ai_answer" => self.answered(result, at),
            _ => {}
        }
    }

    fn add(&mut self, kind: Kind, text: &str, at: LocalTime) -> &mut Entry {
        if self.entries.len() == KEEP {
            self.entries.pop_front();
        }
        self.added += 1;
        self.entries.push_back(Entry {
            id: self.added,
            at,
            since: Instant::now(),
            kind,
            text: text.trim().to_owned(),
            translations: Vec::new(),
            speakers: Vec::new(),
            namespace: String::new(),
            outcome: Outcome::Done,
            tone: Tone::Plain,
            trace: None,
            line: None,
        });
        self.entries.back_mut().expect("an entry was added")
    }

    /// The entry of the core's line `line`.
    fn of_line(&mut self, line: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().rev().find(|entry| entry.line.as_deref() == Some(line))
    }

    /// A line that comes at once with all there is of it.
    fn whole(&mut self, kind: Kind, result: &Value, at: &LocalTime) {
        let said = result["original"]["message"].as_str().unwrap_or_default();
        if said.trim().is_empty() {
            return;
        }
        let entry = self.add(kind, said, at.clone());
        entry.translations = translations(result);
        entry.outcome = Outcome::of_line(result["delivery_reason"].as_str());
        entry.line = result["id"].as_str().map(str::to_owned);
    }

    /// One step of a realtime line.
    fn step(&mut self, result: &Value, at: &LocalTime) {
        let kind = match result["source"].as_str() {
            Some("mic") => Kind::Mic,
            Some("speaker") => Kind::Heard,
            _ => return,
        };
        let (Some(connection), Some(item)) = (result["namespace"].as_str(), result["item_id"].as_str()) else { return };
        if result["streaming"] == true {
            return;
        }
        // The id the core gives the line's trace.
        let line = format!("{connection}:{item}");
        match result["state"].as_str() {
            Some("final" | "translated") => {
                let said = result["original"]["message"].as_str().or_else(|| result["text"].as_str()).unwrap_or_default();
                let found = self.of_line(&line).is_some();
                if !found {
                    if said.trim().is_empty() {
                        return;
                    }
                    let entry = self.add(kind, said, at.clone());
                    entry.outcome = Outcome::Working;
                    entry.namespace = connection.to_owned();
                    entry.line = Some(line.clone());
                }
                let speakers = strings(&result["speakers"]);
                if !speakers.is_empty() && let Some(entry) = self.of_line(&line) {
                    entry.speakers = speakers;
                }
                let translated = translations(result);
                if !translated.is_empty()
                    && let Some(entry) = self.of_line(&line)
                {
                    entry.translations = translated;
                }
            }
            Some("outcome") => {
                let reason = result["reason"].as_str();
                let outcome = match result["outcome"].as_str() {
                    Some("delivered") => Outcome::of_line(reason),
                    Some("not_delivered") => Outcome::Withheld(Reason::parse(reason)),
                    Some("failed") => Outcome::Failed,
                    _ => return,
                };
                if let Some(entry) = self.of_line(&line) {
                    entry.settle(outcome);
                }
            }
            _ => {}
        }
    }

    /// The word filter took a line: a realtime one already listed, or one that is told by this
    /// alone.
    fn filtered(&mut self, result: &Value, at: &LocalTime) {
        let kind = match result["source"].as_str() {
            Some("mic") => Kind::Mic,
            Some("speaker") => Kind::Heard,
            Some("ocr") => Kind::Read,
            _ => return,
        };
        let outcome = Outcome::Withheld(Reason::Filtered);
        let line = result["id"].as_str();
        if let Some(entry) = line.and_then(|line| self.of_line(line)) {
            entry.settle(outcome);
            return;
        }
        let said = result["text"].as_str().unwrap_or_default();
        if !said.trim().is_empty() {
            let entry = self.add(kind, said, at.clone());
            entry.outcome = outcome;
            entry.line = line.map(str::to_owned);
        }
    }

    /// An answer of Talk AI, or the end of one listed already: stopped while it played.
    fn answered(&mut self, result: &Value, at: &LocalTime) {
        let (Some(session), Some(id), Some(said)) = (result["session_id"].as_u64(), result["id"].as_u64(), result["text"].as_str()) else { return };
        if said.trim().is_empty() {
            return;
        }
        let outcome = if result["cut"] == true { Outcome::CutShort } else { Outcome::Done };
        let line = format!("talk_ai:{session}:{id}");
        if let Some(entry) = self.of_line(&line) {
            entry.outcome = outcome;
            return;
        }
        let entry = self.add(Kind::Talk, said, at.clone());
        entry.outcome = outcome;
        entry.line = Some(line);
    }

    /// The times of a line, and where one of the user's own went. A recorder's line has no id, and is
    /// told by its text.
    fn traced(&mut self, result: &Value, at: &LocalTime) {
        let Some(trace) = Trace::parse(result) else { return };
        let stopped = self.stopped;
        if let Some(entry) = self.of_line(trace.id()) {
            entry.trace = Some(trace);
            entry.follow_stop(stopped);
            return;
        }
        let kind = match trace.input() {
            Input::Voice => Kind::Mic,
            Input::Chat => Kind::Typed,
            Input::Speaker => Kind::Heard,
            Input::Ocr => Kind::Read,
        };
        // A realtime line, timed from its final text, has an id. A line held for the user to check
        // went nowhere, so no trace is of it.
        let recorder = result["origin"] != "final";
        let recorded = self.entries.iter_mut().rev().take(LOOK_BACK).filter(|_| recorder).find(|entry| {
            entry.kind == kind
                && entry.line.is_none()
                && entry.trace.is_none()
                && entry.outcome != Outcome::Withheld(Reason::Held)
                && entry.text == trace.text().trim()
        });
        let line = trace.id().to_owned();
        if let Some(entry) = recorded {
            entry.line = Some(line);
            entry.trace = Some(trace);
            entry.follow_stop(stopped);
            return;
        }
        // Of a realtime line without captions the trace is all there is. What a recorder heard and
        // what was read in the chat came whole before: one that is gone is not listed again.
        if trace.text().trim().is_empty() || (recorder && !trace.input().own()) {
            return;
        }
        let entry = self.add(kind, trace.text(), at.clone());
        entry.translations = translations(result);
        entry.line = Some(line);
        entry.trace = Some(trace);
    }
}

fn translations(result: &Value) -> Vec<String> {
    let texts = result["translations"].as_array().map(Vec::as_slice).unwrap_or_default();
    texts
        .iter()
        .filter_map(|text| text["message"].as_str().or_else(|| text.as_str()))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .collect()
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn heard(log: &mut IoLog, lines: &[(&str, Value)]) {
        for (endpoint, result) in lines {
            let push = Push { seq: 1, endpoint: (*endpoint).to_owned(), status: 200, result: result.clone() };
            log.take(&push, &local_time::now());
        }
    }

    fn step(state: &str, item: &str, more: Value) -> (&'static str, Value) {
        let mut row = json!({ "source": "mic", "namespace": "c1", "item_id": item, "state": state, "text": "", "translations": [] });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        ("/run/realtime_caption", row)
    }

    fn trace(id: &str, input: &str, text: &str, outputs: Value) -> (&'static str, Value) {
        ("/run/io_trace", json!({ "id": id, "input": input, "text": text, "translations": [], "origin": "send", "stages": { "deliver": 4 }, "outputs": outputs }))
    }

    fn mark(log: &IoLog, at: usize) -> Option<(String, Tone)> {
        log.entries()[at].mark(Instant::now()).map(|mark| (mark.text, mark.tone))
    }

    #[test]
    fn a_realtime_line_is_one_entry_from_its_final_to_its_outcome() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut log = IoLog::default();
        heard(&mut log, &[step("partial", "1", json!({ "text": "こん" }))]);
        assert!(log.entries().is_empty(), "the text while someone speaks is no entry");
        heard(&mut log, &[step("final", "1", json!({ "text": "こんにちは" }))]);
        assert_eq!(mark(&log, 0), Some(("処理中…".into(), Tone::Plain)));
        heard(&mut log, &[
            trace("c1:1", "voice", "こんにちは", json!({ "chatbox": { "state": "sent", "at_ms": 210 }, "speech": { "state": "queued", "at_ms": null } })),
            step("translated", "1", json!({ "original": { "message": "こんにちは" }, "translations": [{ "message": "Hello" }, { "message": "" }] })),
            step("outcome", "1", json!({ "outcome": "delivered", "reason": null })),
        ]);
        assert_eq!(log.entries().len(), 1);
        let entry = &log.entries()[0];
        assert_eq!((entry.kind, entry.text.as_str(), entry.translations.as_slice()), (Kind::Mic, "こんにちは", &["Hello".to_owned()][..]));
        assert_eq!(mark(&log, 0), Some(("送信済み".into(), Tone::Plain)), "its speech has not started");
        // A later word on a settled line changes nothing.
        heard(&mut log, &[step("outcome", "1", json!({ "outcome": "not_delivered", "reason": "expired" }))]);
        assert_eq!(log.entries()[0].outcome, Outcome::Done);
        // The same item of another connection is another line.
        heard(&mut log, &[step("final", "1", json!({ "namespace": "c2", "text": "またね" }))]);
        assert_eq!(log.entries().len(), 2);
    }

    #[test]
    fn a_streamed_preview_is_no_entry() {
        let mut log = IoLog::default();
        heard(&mut log, &[step("final", "1", json!({ "text": "途中", "streaming": true }))]);
        assert!(log.entries().is_empty());
    }

    #[test]
    fn every_reason_not_to_send_says_what_happened() {
        let _lang = astarot_i18n::testing::use_language("ja");
        for (reason, short, tone, full) in [
            (json!("expired"), "送信せず", Tone::Warning, "間に合わなかったため送信しませんでした"),
            (json!("superseded"), "送信せず", Tone::Warning, "新しいメッセージを先に送ったため送信しませんでした"),
            (json!("quiet"), "送信せず", Tone::Warning, "声が小さかったため送信しませんでした"),
            (json!(null), "送信せず", Tone::Warning, "送信しませんでした"),
            (json!("revoked"), "取り消し", Tone::Plain, "送信を取り消しました"),
            (json!("held"), "入力欄へ", Tone::Plain, "送らずにメッセージ入力欄に入れました"),
        ] {
            let mut log = IoLog::default();
            heard(&mut log, &[
                step("final", "1", json!({ "text": "やあ" })),
                step("outcome", "1", json!({ "outcome": "not_delivered", "reason": reason })),
            ]);
            assert_eq!(mark(&log, 0), Some((short.into(), tone)), "{reason}");
            assert_eq!(log.entries()[0].explanation(Instant::now()).as_deref(), Some(full), "{reason}");
        }
    }

    #[test]
    fn a_recorded_line_takes_the_trace_that_follows_it() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut log = IoLog::default();
        let line = |text: &str| ("/run/transcription_send_mic_message", json!({ "original": { "message": text }, "translations": [] }));
        heard(&mut log, &[line("はい"), line("はい")]);
        assert_eq!(mark(&log, 1), None, "not known until the trace says");
        let sent = json!({ "chatbox": { "state": "sent", "at_ms": 5 } });
        heard(&mut log, &[trace("a", "voice", "はい", sent.clone())]);
        assert_eq!((mark(&log, 0), mark(&log, 1)), (None, Some(("送信済み".into(), Tone::Plain))));
        // Its speech starts: the same trace again, not another line's.
        heard(&mut log, &[trace("a", "voice", "はい", json!({ "chatbox": { "state": "sent", "at_ms": 5 }, "speech": { "state": "playing", "at_ms": 900 } }))]);
        assert_eq!((mark(&log, 0), mark(&log, 1)), (None, Some(("送信済み・読み上げ".into(), Tone::Plain))));
        // The start of another text is not that text.
        heard(&mut log, &[line("はい、そうです"), trace("b", "voice", "はい、", sent)]);
        assert_eq!(log.entries().len(), 4);
        assert!(log.entries()[2].trace.is_none());
    }

    #[test]
    fn a_recorded_line_leaves_the_traces_of_other_lines_alone() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let line = |reason: Value| ("/run/transcription_send_mic_message", json!({ "original": { "message": "はい" }, "translations": [], "delivery_reason": reason }));
        let sent = || trace("a", "voice", "はい", json!({ "chatbox": { "state": "sent", "at_ms": 5 } }));
        // One held for the user to check went nowhere, so what was sent is another line.
        let mut log = IoLog::default();
        heard(&mut log, &[line(json!("held")), sent()]);
        assert_eq!((mark(&log, 0), mark(&log, 1)), (Some(("入力欄へ".into(), Tone::Plain)), Some(("送信済み".into(), Tone::Plain))));
        // So is a realtime line whose captions did not come.
        let mut log = IoLog::default();
        let mut realtime = sent();
        realtime.1["origin"] = json!("final");
        heard(&mut log, &[line(json!(null)), realtime]);
        assert_eq!((mark(&log, 0), mark(&log, 1)), (None, Some(("送信済み".into(), Tone::Plain))));
    }

    #[test]
    fn notices_stand_among_the_lines_in_the_order_they_came() {
        let mut log = IoLog::default();
        let line = |seq: u64| Push {
            seq,
            endpoint: "/run/transcription_send_mic_message".into(),
            status: 200,
            result: json!({ "original": { "message": format!("line {seq}") } }),
        };
        let notice = |after: u64| {
            (after, Notice { tone: NoticeTone::Warning, text: format!("after {after}"), key: "k".into(), sticky: false, replaces: None })
        };
        log.take_all(&[line(2), line(4)], &[notice(0), notice(1), notice(2), notice(5)]);
        log.take_all(&[], &[notice(5)]);
        log.take_all(&[line(6)], &[]);
        let texts: Vec<_> = log.entries().iter().map(|entry| entry.text.as_str()).collect();
        assert_eq!(texts, ["after 0", "after 1", "line 2", "after 2", "line 4", "after 5", "after 5", "line 6"]);
    }

    #[test]
    fn typed_text_is_known_from_its_trace() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut log = IoLog::default();
        let mut typed = trace("cpui-message-1", "chat", "よろしく", json!({ "chatbox": { "state": "off", "at_ms": null } }));
        typed.1["translations"] = json!(["Nice to meet you", "잘 부탁해요"]);
        heard(&mut log, &[typed]);
        let entry = &log.entries()[0];
        assert_eq!((entry.kind, entry.text.as_str()), (Kind::Typed, "よろしく"));
        assert_eq!(entry.translations, ["Nice to meet you", "잘 부탁해요"]);
        assert_eq!(mark(&log, 0), Some(("送信オフ".into(), Tone::Plain)));
        let long = "あ".repeat(1_000);
        heard(&mut log, &[trace("cpui-message-2", "chat", &long, json!({ "chatbox": { "state": "failed", "at_ms": null } }))]);
        assert_eq!(log.entries()[1].text, long);
        assert_eq!(mark(&log, 1), Some(("送信失敗".into(), Tone::Failed)));
    }

    #[test]
    fn an_answer_of_talk_ai_is_an_entry_and_the_proxy_conversation_is_none() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut log = IoLog::default();
        let answer = |session: u64, id: u64, text: &str, cut: bool| ("/run/talk_ai_answer", json!({ "session_id": session, "id": id, "text": text, "cut": cut }));
        heard(&mut log, &[
            answer(3, 1, "雨は夕方にはやみそうです。", false),
            answer(3, 2, "明日は", true),
            answer(3, 3, " ", false),
            ("/run/talk_ai_proxy_transcript", json!({ "session_id": 4, "silent": 0, "entries": [{ "id": 1, "at_ms": 1, "role": "proxy", "speaker": null, "text": "席を外しています", "outcome": null }] })),
        ]);
        let texts: Vec<_> = log.entries().iter().map(|entry| (entry.kind, entry.text.as_str())).collect();
        assert_eq!(texts, [(Kind::Talk, "雨は夕方にはやみそうです。"), (Kind::Talk, "明日は")]);
        assert_eq!((mark(&log, 0), log.entries()[0].explanation(Instant::now())), (None, None));
        assert_eq!(mark(&log, 1), Some(("途中まで".into(), Tone::Plain)));
        // Stopped while it plays: the same entry. The next conversation counts from 1 again.
        heard(&mut log, &[answer(3, 1, "雨は夕方にはやみそうです。", true), answer(5, 1, "こんばんは。", false)]);
        assert_eq!(log.entries().len(), 3);
        assert_eq!(mark(&log, 0), Some(("途中まで".into(), Tone::Plain)));
        assert_eq!(log.entries()[0].explanation(Instant::now()).as_deref(), Some("途中で止まった応答です。再生されなかった部分も含むことがあります。"));
        assert_eq!(mark(&log, 2), None);
        assert!(!log.waits(Instant::now()));
    }

    #[test]
    fn the_word_filter_settles_the_line_it_names_or_adds_its_own() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut log = IoLog::default();
        let filter = |source: &str, id: Value| ("/run/word_filter", json!({ "message": "Detected", "source": source, "id": id, "text": "だめな語" }));
        let outcome = |item: &str| step("outcome", item, json!({ "outcome": "not_delivered", "reason": "filtered" }));
        // The same words twice, the second before the first is settled.
        heard(&mut log, &[
            step("final", "1", json!({ "text": "だめな語" })),
            step("final", "2", json!({ "text": "だめな語" })),
            filter("mic", json!("c1:1")),
            outcome("1"),
        ]);
        assert_eq!((log.entries()[0].outcome, log.entries()[1].outcome), (Outcome::Withheld(Reason::Filtered), Outcome::Working));
        heard(&mut log, &[filter("mic", json!("c1:2")), outcome("2")]);
        assert_eq!(log.entries().len(), 2);
        assert_eq!(log.entries()[1].explanation(Instant::now()).as_deref(), Some("ワードフィルターにより送信しませんでした"));
        // A line of a recorder and one read in the chat are told by the filter alone.
        heard(&mut log, &[filter("mic", json!(null)), filter("speaker", json!(null)), filter("ocr", json!(null))]);
        assert_eq!(log.entries().iter().skip(2).map(|entry| entry.kind).collect::<Vec<_>>(), [Kind::Mic, Kind::Heard, Kind::Read]);
        assert_eq!(mark(&log, 4), Some(("除外".into(), Tone::Plain)));
        assert_eq!(log.entries()[4].explanation(Instant::now()).as_deref(), Some("ワードフィルターで除きました"));
    }

    #[test]
    fn a_line_says_how_far_it_came_at_each_output() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let state = |state: &str| json!({ "state": state, "at_ms": if state == "sent" || state == "playing" { json!(9) } else { json!(null) } });
        for (chatbox, speech, short, out, full) in [
            ("sent", "playing", "送信済み・読み上げ", true, None),
            ("sent", "not_spoken", "送信済み", true, None),
            ("sent", "failed", "読み上げ失敗", false, Some("VRChatには送信しましたが、読み上げに失敗しました")),
            ("failed", "playing", "送信失敗", false, Some("VRChatに送信できませんでした")),
            ("superseded", "playing", "送信せず", false, Some("新しいメッセージを先に送ったため送信しませんでした")),
            ("withheld", "playing", "送信せず", false, Some("送信しませんでした")),
            ("off", "playing", "読み上げ", true, Some("VRChatには未送信（設定でオフ）")),
            ("off", "failed", "読み上げ失敗", false, Some("読み上げに失敗しました")),
            ("off", "queued", "読み上げ待ち", false, Some("VRChatには未送信（設定でオフ）")),
            ("off", "not_spoken", "送信オフ", false, Some("VRChatには未送信（設定でオフ）")),
        ] {
            let mut log = IoLog::default();
            heard(&mut log, &[trace("m-1", "chat", "やあ", json!({ "chatbox": state(chatbox), "speech": state(speech) }))]);
            let entry = &log.entries()[0];
            let mark = entry.mark(Instant::now()).unwrap();
            assert_eq!((mark.text.as_str(), mark.out), (short, out), "{chatbox}, {speech}");
            assert_eq!(entry.explanation(Instant::now()).as_deref(), full, "{chatbox}, {speech}");
        }
        // Sending was switched off while a realtime line waited for the chatbox.
        let mut log = IoLog::default();
        heard(&mut log, &[
            step("final", "1", json!({ "text": "やあ" })),
            trace("c1:1", "voice", "やあ", json!({ "chatbox": state("superseded") })),
            step("outcome", "1", json!({ "outcome": "delivered", "reason": "vrchat_off" })),
        ]);
        assert_eq!(mark(&log, 0), Some(("送信オフ".into(), Tone::Plain)));
    }

    #[test]
    fn what_others_said_and_wrote_takes_its_times() {
        let mut log = IoLog::default();
        let whole = |id: Value, text: &str| json!({ "id": id, "original": { "message": text }, "translations": [{ "message": "やあ" }] });
        // A realtime line whose captions the workflow does not show comes by its times alone.
        let mut uncaptioned = trace("c1:2", "speaker", "Bye", json!({}));
        uncaptioned.1["origin"] = json!("final");
        uncaptioned.1["translations"] = json!(["またね"]);
        heard(&mut log, &[
            step("final", "1", json!({ "source": "speaker", "text": "Hello" })),
            trace("c1:1", "speaker", "Hello", json!({})),
            // A recorder's line has no id.
            ("/run/transcription_receive_speaker_message", whole(json!(null), "Hey")),
            trace("a", "speaker", "Hey", json!({})),
            ("/run/transcription_ocr_message", whole(json!("transcription-ocr-1"), "Hi")),
            trace("transcription-ocr-1", "ocr", "Hi", json!({})),
            // Its line gave way to newer ones.
            trace("transcription-ocr-0", "ocr", "Earlier", json!({})),
            uncaptioned,
        ]);
        let timed: Vec<_> = log.entries().iter().map(|entry| (entry.kind, entry.text.as_str(), entry.trace.as_ref().and_then(Trace::measured))).collect();
        assert_eq!(timed, [(Kind::Heard, "Hello", Some(4)), (Kind::Heard, "Hey", Some(4)), (Kind::Read, "Hi", Some(4)), (Kind::Heard, "Bye", Some(4))]);
        assert_eq!((log.entries()[3].translations.as_slice(), mark(&log, 3)), (["またね".to_owned()].as_slice(), None));
    }

    #[test]
    fn what_others_said_shows_no_outcome_while_all_is_well() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut log = IoLog::default();
        heard(&mut log, &[
            ("/run/transcription_ocr_message", json!({ "original": { "message": "Hi" }, "translations": [{ "message": "やあ" }], "source": "ocr" })),
            step("final", "1", json!({ "source": "speaker", "text": "Hello", "speakers": ["A", "B"] })),
            step("outcome", "1", json!({ "source": "speaker", "outcome": "delivered", "reason": null })),
        ]);
        assert_eq!(log.entries().iter().map(|entry| entry.kind).collect::<Vec<_>>(), [Kind::Read, Kind::Heard]);
        assert_eq!((mark(&log, 0), mark(&log, 1)), (None, None));
        assert_eq!(log.entries()[1].speaker_words().as_deref(), Some("話者A・B"));
    }

    #[test]
    fn a_line_that_never_settles_says_its_outcome_is_not_known() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut log = IoLog::default();
        heard(&mut log, &[step("final", "1", json!({ "text": "もしもし" }))]);
        let now = Instant::now();
        assert!(log.waits(now));
        let late = now + SETTLES_WITHIN;
        assert!(!log.waits(late));
        assert_eq!(log.entries()[0].mark(late).unwrap().text, "結果不明");
        assert_eq!(log.entries()[0].explanation(late).as_deref(), Some("送信を確認できません"));
        // Speech that waited and was dropped is never spoken of again, unless the line was sent too.
        let queued = json!({ "state": "queued", "at_ms": null });
        heard(&mut log, &[
            trace("m-1", "chat", "あとで", json!({ "chatbox": { "state": "off", "at_ms": null }, "speech": queued })),
            trace("m-2", "chat", "いま", json!({ "chatbox": { "state": "sent", "at_ms": 3 }, "speech": queued })),
        ]);
        assert_eq!(log.entries()[1].mark(late).unwrap().text, "読み上げ待ち");
        let later = Instant::now() + SETTLES_WITHIN;
        assert_eq!((log.entries()[1].mark(later).unwrap().text, log.entries()[2].mark(later).unwrap().text), ("結果不明".into(), "送信済み".into()));
    }

    #[test]
    fn speech_that_waited_for_a_stop_says_that_it_was_stopped() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let outputs = |chatbox: &str, speech: &str| json!({ "chatbox": { "state": chatbox, "at_ms": null }, "speech": { "state": speech, "at_ms": null } });
        let mut log = IoLog::default();
        heard(&mut log, &[
            trace("m-1", "chat", "あとで", outputs("off", "queued")),
            trace("m-2", "chat", "いま", outputs("sent", "queued")),
            trace("m-3", "chat", "読んだ", outputs("off", "playing")),
            trace("m-4", "chat", "だめ", outputs("failed", "queued")),
        ]);
        let told = |log: &IoLog, at: usize| {
            let entry = &log.entries()[at];
            (entry.mark(Instant::now()).unwrap().text, entry.explanation(Instant::now()), entry.explains_speech())
        };
        let waiting = (0..4).map(|at| told(&log, at)).collect::<Vec<_>>();
        log.speech_stopped(None);
        assert_eq!((0..4).map(|at| told(&log, at)).collect::<Vec<_>>(), waiting);

        let stop = Instant::now();
        log.speech_stopped(Some(stop));
        assert_eq!(told(&log, 0), ("読み上げ中止".into(), Some("読み上げが始まる前に止めました".into()), true));
        assert_eq!(told(&log, 1), ("送信済み".into(), Some("VRChatには送信しました。読み上げは始まる前に止めました".into()), true));
        assert_eq!(told(&log, 2), waiting[2], "it was read before the stop");
        assert_eq!(told(&log, 3), waiting[3], "that it was not sent comes first");
        assert!(!log.entries()[0].waits() && log.entries()[0].mark(stop + SETTLES_WITHIN).unwrap().text == "読み上げ中止");

        // The core tells of a line from before the stop again, and of one that came after it.
        heard(&mut log, &[trace("m-1", "chat", "あとで", outputs("off", "queued")), trace("m-5", "chat", "次", outputs("off", "queued"))]);
        log.speech_stopped(Some(stop));
        assert_eq!((told(&log, 0).0.as_str(), told(&log, 4).0.as_str()), ("読み上げ中止", "読み上げ待ち"));
    }

    #[test]
    fn the_oldest_entries_give_way_and_the_rest_keep_their_numbers() {
        let mut log = IoLog::default();
        let notice = |text: String| Notice { tone: NoticeTone::Warning, text, key: "k".into(), sticky: false, replaces: None };
        for i in 0..KEEP {
            log.note(&notice(i.to_string()), local_time::now());
        }
        log.note(&notice("last".into()), local_time::now());
        assert_eq!((log.entries().len(), log.entries()[0].text.as_str(), log.entries()[0].id), (KEEP, "1", 2));
        assert_eq!(log.entries().back().unwrap().tone, Tone::Warning);
        assert_eq!(format!("{log:?}"), "IoLog { entries: 500, .. }", "what was said stays out of debug output");
    }

    #[test]
    fn refusals_and_other_lines_are_no_entries() {
        let mut log = IoLog::default();
        let refused = Push { seq: 1, endpoint: "/run/transcription_send_mic_message".into(), status: 400, result: json!({ "original": { "message": "x" } }) };
        log.take(&refused, &local_time::now());
        heard(&mut log, &[("/run/talk_ai_proxy_transcript", json!({ "source": "mic", "id": "1", "text": "private", "original": { "message": "private" } })), ("/run/transcription_send_mic_message", json!({ "original": { "message": "  " } }))]);
        assert!(log.entries().is_empty());
    }
}
