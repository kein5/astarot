//! The captions of the lines that are not the microphone's: what Listening hears, what chat
//! reading reads, what is typed and what Talk AI answers.
//!
//! The core says with each line whether the workflow that runs leads it to the captions
//! (`desktop_caption`). These lines have no session in the window, unlike the microphone's: they
//! show whether the microphone is on or off. A stop of everything takes them down, and so does
//! turning off what they came from.
//!
//! The window has room for one line, and the last one takes it. A line that is still being said
//! waits while another line has its display time, so that two people who talk at once do not take
//! the window from each other at every word.

use super::*;

/// Whose line a caption is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    /// It goes with the session of the microphone.
    Microphone,
    Other,
}

/// What a hide takes down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Down {
    pub all: bool,
    /// The microphone's captions up to this epoch.
    pub microphone: Option<u64>,
    /// The other captions up to this epoch.
    pub other: Option<u64>,
}

impl Down {
    pub(super) const ALL: Self = Self { all: true, microphone: None, other: None };

    pub(super) fn microphone(epoch: u64) -> Self {
        Self { microphone: Some(epoch), ..Self::default() }
    }

    fn other(epoch: u64) -> Self {
        Self { other: Some(epoch), ..Self::default() }
    }

    pub(super) fn and(self, more: Self) -> Self {
        // `None` is less than any epoch.
        Self { all: self.all || more.all, microphone: self.microphone.max(more.microphone), other: self.other.max(more.other) }
    }

    /// Whether it takes down a caption of `side` and `epoch`; one without an epoch is of any.
    pub(super) fn takes(self, side: Side, epoch: Option<u64>) -> bool {
        let up_to = match side {
            Side::Microphone => self.microphone,
            Side::Other => self.other,
        };
        self.all || up_to.is_some_and(|down| epoch.is_none_or(|epoch| epoch <= down))
    }
}

/// What the window was last given.
pub(super) struct OnWindow {
    side: Side,
    /// It is still being said.
    preview: bool,
    /// When it has had its display time.
    until: Instant,
    seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    Listening,
    ChatReading,
    Typed,
    TalkAi,
}

/// A line that is not the microphone's, as the captions show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
    origin: Origin,
    /// Tells it from another line of its origin; empty where the core gives none.
    key: String,
    speakers: Vec<String>,
    original: String,
    translation: String,
    preview: bool,
}

/// A caption for the window.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Push {
    pub side: Side,
    pub text: String,
    pub prefix_colors: Vec<Option<[u8; 4]>>,
    pub epoch: u64,
    pub seq: u64,
}

/// Cycle by the server label (A, B, ..., AA), independent of names and speaking order.
fn speaker_color(label: &str) -> [u8; 4] {
    const COLORS: [[u8; 4]; 8] = [
        [126, 214, 255, 255], [255, 203, 122, 255], [145, 234, 182, 255], [243, 171, 219, 255],
        [194, 181, 255, 255], [251, 168, 155, 255], [132, 234, 224, 255], [222, 235, 146, 255],
    ];
    let number = label.bytes().fold(0usize, |n, b| (n * 26 + usize::from(b.saturating_sub(b'A')) + 1) % COLORS.len());
    COLORS[(number + COLORS.len() - 1) % COLORS.len()]
}

fn said(result: &Value) -> &str {
    result["original"]["message"].as_str().or_else(|| result["text"].as_str()).unwrap_or_default().trim()
}

impl SharedState {
    /// Whether a line of `side` takes the window now: a whole line does, and one still being said
    /// only when no other line has its time there.
    fn takes_window(&self, side: Side, preview: bool, now: Instant) -> bool {
        !preview
            || self.on_window.as_ref().is_none_or(|on| on.until <= now || (on.side == side && (on.preview || side == Side::Microphone)))
    }

    /// Whether a line that is not the microphone's has its time on the window.
    pub(super) fn other_on_window(&self, now: Instant) -> bool {
        self.on_window.as_ref().is_some_and(|on| on.side == Side::Other && on.until > now)
    }

    pub(super) fn release_window(&mut self, side: Side) {
        self.on_window.take_if(|on| on.side == side);
    }

    /// Gives a caption of the microphone the window, if the workflow leads the microphone's lines
    /// to the captions and the window is free for it.
    pub(super) fn show_own(&mut self, text: String, epoch: u64, seq: u64, preview: bool, display: Duration, now: Instant) -> Option<Push> {
        if !self.mic_to_captions || !self.takes_window(Side::Microphone, preview, now) {
            return None;
        }
        self.on_window = Some(OnWindow { side: Side::Microphone, preview, until: now + display, seq });
        Some(Push { side: Side::Microphone, prefix_colors: Vec::new(), text, epoch, seq })
    }

    /// Takes a line of the core that is not the microphone's; `None` when the window keeps what it
    /// has.
    pub(super) fn hear(&mut self, endpoint: &str, result: &Value, overlay: &CaptionOverlayHandle, display: Duration, now: Instant) -> Option<Push> {
        if result["desktop_caption"] == false {
            // If a realtime utterance already showed a partial preview and its caption plugin
            // later suppressed the final, take down that preview instead of leaving stale text on
            // the desktop caption window.
            if endpoint == "/run/realtime_caption"
                && let (Some(ns), Some(item)) = (result["namespace"].as_str(), result["item_id"].as_str())
            {
                let key = format!("{ns}:{item}");
                if self.other.as_ref().is_some_and(|other| {
                    other.origin == Origin::Listening && other.key == key && other.preview
                }) {
                    self.take_down_others(overlay, |_| true);
                }
            }
            return None;
        }
        let whole = |origin, key: Option<&str>, original: &str| {
            let caption_original = result
                .get("caption_text")
                .and_then(Value::as_str)
                .unwrap_or(original);
            let caption_translation = result
                .get("caption_translated_text")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| extract_translations(result).join(" / "));
            Line {
                origin,
                speakers: Vec::new(),
                key: key.unwrap_or_default().to_owned(),
                original: caption_original.to_owned(),
                translation: caption_translation,
                preview: false,
            }
        };
        let line = match endpoint {
            "/run/realtime_caption" => self.step(result, overlay, now)?,
            "/run/sound_event" => {
                // Never replace words someone is still reading with a sound cue.
                if self.on_window.as_ref().is_some_and(|on| on.until > now) {
                    return None;
                }
                whole(Origin::Listening, None, said(result))
            }
            "/run/transcription_receive_speaker_message" => whole(Origin::Listening, result["id"].as_str(), said(result)),
            "/run/transcription_ocr_message" => whole(Origin::ChatReading, result["id"].as_str(), said(result)),
            "/run/send_message_box" => whole(Origin::Typed, result["id"].as_str(), said(result)),
            "/run/talk_ai_answer" => {
                let line = whole(Origin::TalkAi, Some(&format!("{}:{}", result["session_id"], result["id"])), said(result));
                // An answer cut short is told a second time, with the words it had.
                if self.other.as_ref().is_some_and(|other| other.origin == line.origin && other.key == line.key) {
                    return None;
                }
                line
            }
            _ => return None,
        };
        if line.original.is_empty() && line.translation.is_empty() {
            return None;
        }
        self.latest_caption_seq += 1;
        let seq = self.latest_caption_seq;
        let push = self.display_line(&line, seq);
        self.on_window = Some(OnWindow { side: Side::Other, preview: line.preview, until: now + display, seq });
        self.other = Some(line);
        Some(push)
    }

    /// One step of a line Listening hears.
    fn step(&mut self, result: &Value, overlay: &CaptionOverlayHandle, now: Instant) -> Option<Line> {
        let state = result["state"].as_str()?;
        let preview = state == "partial";
        // Before the order counts it: a line that waits for the window does not keep the
        // translation of the one before it out.
        if !self.takes_window(Side::Other, preview, now) || !self.other_order.accept(result, state) {
            return None;
        }
        let key = format!("{}:{}", result["namespace"].as_str()?, result["item_id"].as_str()?);
        let same = self.other.as_ref().filter(|other| other.origin == Origin::Listening && other.key == key);
        let mut speakers: Vec<_> = result["speakers"].as_array().into_iter().flatten()
            .filter_map(Value::as_str).map(String::from).collect();
        if preview || result["source"] != "speaker" {
            speakers.clear();
        } else if speakers.is_empty() && let Some(line) = same {
            speakers.clone_from(&line.speakers);
        }
        match state {
            "discarded" => {
                if same.is_some_and(|line| line.preview) {
                    self.take_down_others(overlay, |_| true);
                }
                None
            }
            "partial" | "final" => Some(Line { origin: Origin::Listening, key, speakers, original: said(result).to_owned(), translation: String::new(), preview }),
            "translated" => {
                let original = match result
                    .get("caption_text")
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| said(result))
                {
                    "" => same.map(|line| line.original.clone()).unwrap_or_default(),
                    said => said.to_owned(),
                };
                let translation = result
                    .get("caption_translated_text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| extract_translations(result).join(" / "));
                Some(Line { origin: Origin::Listening, key, speakers, original, translation, preview })
            }
            _ => None,
        }
    }

    fn display_line(&self, line: &Line, seq: u64) -> Push {
        let mut text = String::new();
        let mut prefix_colors = Vec::new();
        if line.origin == Origin::Listening && !line.preview && !line.speakers.is_empty() {
            let namespace = line.key.split_once(':').map_or("", |(ns, _)| ns);
            for label in &line.speakers {
                if !text.is_empty() {
                    text.push_str(" · ");
                    prefix_colors.push(None);
                }
                let name = self.names.display_name(namespace, label);
                let color = speaker_color(label);
                prefix_colors.extend(name.chars().filter(|c| !c.is_whitespace()).map(|_| Some(color)));
                text.push_str(&name);
            }
            text.push_str("  ");
        }
        text.push_str(&overlay_caption(&line.original, &line.translation, self.caption_translation_only));
        Push { side: Side::Other, text, prefix_colors, epoch: self.other_epoch, seq }
    }

    /// Takes the caption that is not the microphone's off the window, if `of` says so of what it
    /// came from.
    pub(super) fn take_down_others(&mut self, overlay: &CaptionOverlayHandle, of: impl Fn(Origin) -> bool) {
        if self.other.take_if(|line| of(line.origin)).is_none() {
            return;
        }
        self.release_window(Side::Other);
        let epoch = self.other_epoch;
        self.other_epoch += 1;
        overlay.gate.lock().unwrap_or_else(|e| e.into_inner()).other_epoch = self.other_epoch;
        overlay.take_down(Down::other(epoch), 0);
    }

    /// The caption the window has or would have, in the look of now: for a window that opens again
    /// and for a new look.
    pub(super) fn caption_now(&self, now: Instant) -> Option<Push> {
        if self.other_on_window(now) {
            let (on, line) = (self.on_window.as_ref()?, self.other.as_ref()?);
            return Some(self.display_line(line, on.seq));
        }
        (self.accepting_speech && self.mic_to_captions && self.has_caption()).then(|| Push {
            side: Side::Microphone,
            text: self.desktop_caption(),
            prefix_colors: Vec::new(),
            epoch: self.session_epoch,
            seq: self.latest_caption_seq,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{RecordingBackend, test_state_with_backend};
    use super::*;

    const DISPLAY: Duration = Duration::from_secs(6);

    /// The controller's state with a window that notes what it shows. The microphone is off.
    struct Desk {
        state: Arc<Mutex<SharedState>>,
        overlay: CaptionOverlaySlot,
        down: Arc<AtomicBool>,
        shown: Arc<Mutex<Vec<OverlayWindowSpec>>>,
        closed: mpsc::Receiver<()>,
    }

    impl Desk {
        fn new() -> Self {
            let shown = Arc::new(Mutex::new(Vec::new()));
            let (tx, closed) = mpsc::channel();
            let backend: Box<dyn OverlayBackend> = Box::new(RecordingBackend { shown: Arc::clone(&shown), closed: tx, open: false });
            let (state, overlay, down) = test_state_with_backend(true, backend);
            state.lock().unwrap().accepting_speech = false;
            overlay.gate.lock().unwrap().session_active = false;
            Self { state, overlay, down, shown, closed }
        }

        fn line(&self, endpoint: &str, result: Value) {
            handle_backend_line(&json!({ "endpoint": endpoint, "result": result }).to_string(), &self.state, &self.overlay, &self.down, &OnceLock::new());
        }

        /// The microphone turns on.
        fn speak(&self) {
            self.line("/set/enable/transcription_send", json!(true));
        }

        fn step(&self, source: &str, order: u64, state: &str, original: &str, translation: &str) {
            let revision = ["partial", "final", "translated"].iter().position(|s| *s == state).unwrap_or(1) as u64 + 1;
            self.line("/run/realtime_caption", json!({
                "source": source, "generation": 1, "namespace": "n", "connection_revision": 0, "start_order": order, "item_id": order.to_string(),
                "revision": revision, "state": state, "text": original, "original": { "message": original },
                "translations": if translation.is_empty() { json!([]) } else { json!([{ "message": translation }]) }, "desktop_caption": true,
            }));
        }

        /// What the window was given, once it was given `n` captions.
        fn after(&self, n: usize) -> Vec<String> {
            let end = Instant::now() + Duration::from_secs(5);
            while self.shown.lock().unwrap().len() < n && Instant::now() < end {
                thread::sleep(Duration::from_millis(2));
            }
            self.texts()
        }

        fn texts(&self) -> Vec<String> {
            self.shown.lock().unwrap().iter().map(|spec| spec.caption_text.clone().unwrap()).collect()
        }

        /// The window has done everything it was asked for.
        fn settled(&self) -> Vec<String> {
            let none = Down { microphone: Some(0), other: None, all: false };
            let reply = self.overlay.take_down(none, 0);
            let _ = self.overlay.wait_hide(reply);
            self.texts()
        }

        fn closed(&self) {
            self.closed.recv_timeout(Duration::from_secs(5)).expect("the window closes");
        }
    }

    #[test]
    fn only_confirmed_listening_labels_color_the_prefix_and_keep_their_colors_after_renaming() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let desk = Desk::new();
        for (state, revision) in [("partial", 1), ("final", 2)] {
            desk.line("/run/realtime_caption", json!({
                "source":"speaker", "generation":1, "namespace":"n", "connection_revision":0,
                "start_order":1, "item_id":"1", "revision":revision, "state":state,
                "text":"Hello", "speakers":["A","B"], "desktop_caption":true
            }));
            desk.after(revision);
        }
        assert_eq!(desk.texts(), ["Hello", "話者A · 話者B  Hello"]);
        let a = Some(speaker_color("A"));
        let b = Some(speaker_color("B"));
        assert_ne!(a, b);
        {
            let shown = desk.shown.lock().unwrap();
            assert!(shown[0].caption_style.as_ref().unwrap().prefix_colors.is_empty());
            assert_eq!(shown[1].caption_style.as_ref().unwrap().prefix_colors, [a, a, a, None, b, b, b]);
        }
        assert!(desk.state.lock().unwrap().names.accept(&json!({"namespace":"n","names":{"A":"ミカ"}})));
        desk.step("speaker", 1, "translated", "Hello", "こんにちは");
        assert_eq!(desk.after(3)[2], "ミカ · 話者B  こんにちは (Hello)");
        let shown = desk.shown.lock().unwrap();
        assert_eq!(shown[2].caption_style.as_ref().unwrap().prefix_colors, [a, a, None, b, b, b]);
    }

    #[test]
    fn listening_keeps_the_name_when_only_the_translation_arrives() {
        let desk = Desk::new();
        assert!(desk.state.lock().unwrap().names.accept(&json!({"namespace":"n","names":{"A":"Mika"}})));
        desk.line("/run/realtime_caption", json!({
            "source":"speaker", "generation":1, "namespace":"n", "connection_revision":0,
            "start_order":1, "item_id":"1", "revision":2, "state":"final",
            "text":"Hello", "speakers":["A"], "desktop_caption":true
        }));
        assert_eq!(desk.after(1), ["Mika  Hello"]);
        desk.step("speaker", 1, "translated", "Hello", "こんにちは");
        assert_eq!(desk.after(2)[1], "Mika  こんにちは (Hello)");
    }

    #[test]
    fn what_others_say_shows_with_the_microphone_off() {
        let desk = Desk::new();
        desk.step("speaker", 1, "final", "Hello", "");
        assert_eq!(desk.after(1), ["Hello"]);
        desk.step("speaker", 1, "translated", "Hello", "こんにちは");
        assert_eq!(desk.after(2), ["Hello", "こんにちは (Hello)"]);
        // The words of the two other engines, of the chat and of the box, and an answer.
        let whole = |id: &str, said: &str| json!({ "id": id, "original": { "message": said }, "translations": [{ "message": "訳" }], "desktop_caption": true });
        desk.line("/run/transcription_receive_speaker_message", whole("a", "one"));
        assert_eq!(desk.after(3)[2], "訳 (one)");
        desk.line("/run/transcription_ocr_message", whole("b", "two"));
        assert_eq!(desk.after(4)[3], "訳 (two)");
        desk.line("/run/send_message_box", whole("c", "three"));
        assert_eq!(desk.after(5)[4], "訳 (three)");
        let answer = |cut: bool| json!({ "session_id": 1, "id": 1, "text": "four", "cut": cut, "desktop_caption": true });
        desk.line("/run/talk_ai_answer", answer(false));
        assert_eq!(desk.after(6)[5], "four");
        // An answer stopped while it plays is told again, and is no new line.
        desk.line("/run/talk_ai_answer", answer(true));
        assert_eq!(desk.settled().len(), 6);
        assert!(desk.state.lock().unwrap().snapshot.caption_overlay_open);
    }

    #[test]
    fn sound_events_yield_to_speech_and_never_replace_visible_words() {
        let desk = Desk::new();
        desk.line("/run/sound_event", json!({"text":"[Knock]"}));
        assert_eq!(desk.after(1), ["[Knock]"]);
        desk.step("speaker", 1, "final", "Hello", "");
        assert_eq!(desk.after(2)[1], "Hello");
        desk.line("/run/sound_event", json!({"text":"[Chime]"}));
        assert_eq!(desk.settled().len(), 2);
    }

    #[test]
    fn a_line_the_workflow_leads_elsewhere_is_no_caption() {
        let desk = Desk::new();
        desk.speak();
        let said = |text: &str| json!({ "id": "x", "original": { "message": text }, "translations": [], "desktop_caption": false });
        for endpoint in ["/run/transcription_receive_speaker_message", "/run/transcription_ocr_message", "/run/send_message_box", "/run/transcription_send_mic_message"] {
            desk.line(endpoint, said("no"));
        }
        desk.line("/run/talk_ai_answer", json!({ "session_id": 1, "id": 1, "text": "no", "cut": false, "desktop_caption": false }));
        for source in ["mic", "speaker"] {
            for (revision, state) in ["partial", "final", "translated"].iter().enumerate() {
                desk.line("/run/realtime_caption", json!({
                    "source": source, "generation": 1, "namespace": "n", "connection_revision": 0, "start_order": 1, "item_id": "1",
                    "revision": revision + 1, "state": state, "text": "no", "original": { "message": "no" }, "desktop_caption": false,
                }));
            }
        }
        assert_eq!(desk.settled(), [""; 0]);
        // The microphone's words still reach the rest of the window, and none come back with it.
        let state = desk.state.lock().unwrap();
        assert_eq!(state.snapshot.latest_original, "no");
        assert!(state.caption_now(Instant::now()).is_none());
    }

    #[test]
    fn each_side_leaves_the_window_with_what_it_came_from() {
        let desk = Desk::new();
        desk.speak();
        desk.step("speaker", 1, "final", "Hello", "");
        assert_eq!(desk.after(1), ["Hello"]);
        // The microphone and chat reading end: what is heard stays.
        desk.line("/set/disable/transcription_send", json!(false));
        desk.line("/set/disable/ocr_capture", json!(false));
        desk.settled();
        assert!(desk.closed.try_recv().is_err(), "the heard line was taken down with the microphone");
        assert!(desk.state.lock().unwrap().snapshot.caption_overlay_open);
        // A refused stop of Listening changes nothing; the stop does.
        desk.line("/set/disable/transcription_receive", json!(true));
        desk.settled();
        assert!(desk.closed.try_recv().is_err());
        desk.line("/set/disable/transcription_receive", json!(false));
        desk.closed();
        // The next session of Listening shows again.
        desk.step("speaker", 2, "final", "Again", "");
        assert_eq!(desk.after(2)[1], "Again");
        // And the end of Listening leaves the microphone's line.
        desk.speak();
        desk.step("mic", 1, "final", "わたし", "");
        assert_eq!(desk.after(3)[2], "わたし");
        desk.line("/set/disable/transcription_receive", json!(false));
        desk.settled();
        assert!(desk.closed.try_recv().is_err(), "the microphone's line was taken down with Listening");
        desk.line("/set/disable/transcription_send", json!(false));
        desk.closed();
    }

    #[test]
    fn a_caption_that_waits_for_the_window_is_taken_down_with_its_side_alone() {
        let both = Down::microphone(3).and(Down::other(1));
        for (side, epoch, takes) in [
            (Side::Microphone, Some(3), true),
            (Side::Microphone, Some(4), false),
            (Side::Other, Some(1), true),
            (Side::Other, Some(2), false),
            (Side::Other, None, true),
        ] {
            assert_eq!(both.takes(side, epoch), takes, "{side:?} {epoch:?}");
        }
        assert!(!Down::microphone(9).takes(Side::Other, None));
        assert!(Down::ALL.and(Down::other(0)).takes(Side::Microphone, Some(9)));
    }

    #[test]
    fn a_line_still_being_said_waits_for_the_time_of_another() {
        let desk = Desk::new();
        let mut state = desk.state.lock().unwrap();
        let start = Instant::now();
        let row = |order: u64, state: &str, text: &str, translation: &[&str]| json!({
            "source": "speaker", "generation": 1, "namespace": "n", "connection_revision": 0, "start_order": order, "item_id": order.to_string(),
            "revision": if state == "partial" { text.len() as u64 } else if state == "final" { 100 } else { 101 }, "state": state, "text": text,
            "original": { "message": text }, "translations": translation.iter().map(|t| json!({ "message": t })).collect::<Vec<_>>(),
        });
        let hear = |state: &mut SharedState, row: Value, at: Duration| {
            state.hear("/run/realtime_caption", &row, &desk.overlay, DISPLAY, start + at).map(|push| push.text)
        };
        let secs = Duration::from_secs;
        assert_eq!(hear(&mut state, row(1, "partial", "Hel", &[]), secs(0)).as_deref(), Some("Hel"));
        assert_eq!(hear(&mut state, row(1, "final", "Hello", &[]), secs(1)).as_deref(), Some("Hello"));
        // The next one starts before the translation comes. It waits, and the translation shows.
        assert_eq!(hear(&mut state, row(2, "partial", "How", &[]), secs(2)), None);
        assert_eq!(hear(&mut state, row(1, "translated", "Hello", &["こんにちは"]), secs(3)).as_deref(), Some("こんにちは (Hello)"));
        // The microphone's own words wait too while they are being said, and show once whole.
        state.accepting_speech = true;
        assert_eq!(state.show_own("わた".into(), 1, 90, true, DISPLAY, start + secs(4)), None);
        assert_eq!(hear(&mut state, row(2, "final", "How are you?", &[]), secs(5)).as_deref(), Some("How are you?"));
        assert!(state.show_own("わたし".into(), 1, 91, false, DISPLAY, start + secs(6)).is_some());
        // What is heard waits for the microphone's line as well, until its time is over.
        assert_eq!(hear(&mut state, row(3, "partial", "I", &[]), secs(11)), None);
        assert_eq!(hear(&mut state, row(3, "partial", "I am", &[]), secs(12)).as_deref(), Some("I am"));
        // Its own next words need not wait, and neither do the microphone's for its own.
        assert_eq!(hear(&mut state, row(3, "final", "I am here", &[]), secs(13)).as_deref(), Some("I am here"));
        assert!(state.show_own("a".into(), 1, 92, false, DISPLAY, start + secs(14)).is_some());
        assert!(state.show_own("b".into(), 1, 93, true, DISPLAY, start + secs(15)).is_some());
    }

    #[test]
    fn a_heard_line_that_comes_to_nothing_leaves_the_window() {
        let desk = Desk::new();
        desk.step("speaker", 1, "partial", "Hm", "");
        assert_eq!(desk.after(1), ["Hm"]);
        desk.step("speaker", 1, "discarded", "", "");
        desk.closed();
        // One said whole is not taken back.
        desk.step("speaker", 2, "final", "Yes", "");
        assert_eq!(desk.after(2)[1], "Yes");
        desk.step("speaker", 2, "discarded", "", "");
        desk.settled();
        assert!(desk.closed.try_recv().is_err());
    }

    #[test]
    fn a_window_that_opens_again_and_a_new_look_have_the_last_line() {
        let desk = Desk::new();
        let mut state = desk.state.lock().unwrap();
        let now = Instant::now();
        let row = json!({ "id": "x", "original": { "message": "Hello" }, "translations": [{ "message": "こんにちは" }] });
        let push = state.hear("/run/transcription_receive_speaker_message", &row, &desk.overlay, DISPLAY, now).unwrap();
        assert_eq!(state.caption_now(now), Some(Push { side: Side::Other, prefix_colors: Vec::new(), text: "こんにちは (Hello)".into(), epoch: push.epoch, seq: push.seq }));
        state.caption_translation_only = true;
        assert_eq!(state.caption_now(now).unwrap().text, "こんにちは");
        assert_eq!(state.caption_now(now + DISPLAY), None);
        // The microphone's line comes back while it is on, as before.
        state.accepting_speech = true;
        state.snapshot.latest_original = "わたし".into();
        state.snapshot.latest_caption = "わたし".into();
        state.latest_caption_epoch = Some(state.session_epoch);
        assert_eq!(state.caption_now(now + DISPLAY).map(|push| (push.side, push.text)), Some((Side::Microphone, "わたし".into())));
        state.mic_to_captions = false;
        assert_eq!(state.caption_now(now + DISPLAY), None);
    }

    #[test]
    fn caption_plugin_fields_apply_to_realtime_speaker_and_mic_messages() {
        let desk = Desk::new();
        // 1. Realtime speaker translated caption prefers caption_text / caption_translated_text.
        desk.line("/run/realtime_caption", json!({
            "source": "speaker", "generation": 1, "namespace": "n", "connection_revision": 0,
            "start_order": 1, "item_id": "s1", "revision": 3, "state": "translated",
            "text": "raw", "original": { "message": "raw" },
            "translations": [{ "message": "raw-ja" }],
            "caption_text": "[CAP] raw",
            "caption_translated_text": "[CAP] raw-ja",
            "desktop_caption": true,
        }));
        assert_eq!(desk.after(1), ["[CAP] raw-ja ([CAP] raw)"]);

        // 2. Recorder mic notification prefers caption fields while keeping original snapshot fields.
        desk.speak();
        desk.line("/run/transcription_send_mic_message", json!({
            "id": "m1",
            "original": { "message": "orig mic" },
            "translations": [{ "message": "orig tr" }],
            "caption_text": "[CAP] orig mic",
            "caption_translated_text": "[CAP] orig tr",
            "desktop_caption": true,
        }));
        assert_eq!(desk.after(2)[1], "[CAP] orig tr ([CAP] orig mic)");
        {
            let state = desk.state.lock().unwrap();
            assert_eq!(state.snapshot.latest_original, "orig mic");
            assert_eq!(state.snapshot.latest_translation, "orig tr");
        }

        // 3. Suppressed desktop_caption: false on mic notifications pushes no desktop caption.
        desk.line("/run/transcription_send_mic_message", json!({
            "id": "m2",
            "original": { "message": "secret" },
            "translations": [],
            "desktop_caption": false,
        }));
        desk.line("/run/realtime_caption", json!({
            "source": "mic", "generation": 1, "namespace": "n", "connection_revision": 0,
            "start_order": 2, "item_id": "m3", "revision": 3, "state": "translated",
            "text": "secret2", "original": { "message": "secret2" },
            "translations": [],
            "desktop_caption": false,
        }));
        desk.settled();
        assert_eq!(desk.shown.lock().unwrap().len(), 2);

        // 4. Realtime speaker partial preview is taken down when caption plugin suppresses the final.
        let speaker_desk = Desk::new();
        speaker_desk.step("speaker", 2, "partial", "live preview", "");
        assert_eq!(speaker_desk.after(1), ["live preview"]);
        speaker_desk.line("/run/realtime_caption", json!({
            "source": "speaker", "generation": 1, "namespace": "n", "connection_revision": 0,
            "start_order": 2, "item_id": "2", "revision": 4, "state": "translated",
            "text": "live preview full", "original": { "message": "live preview full" },
            "translations": [],
            "desktop_caption": false,
        }));
        speaker_desk.closed();
        assert_eq!(speaker_desk.shown.lock().unwrap().len(), 1);

        // 5. Realtime mic partial preview is cleared when caption plugin suppresses the final.
        let mic_desk = Desk::new();
        mic_desk.speak();
        mic_desk.step("mic", 3, "partial", "mic preview", "");
        assert_eq!(mic_desk.after(1), ["mic preview"]);
        mic_desk.line("/run/realtime_caption", json!({
            "source": "mic", "generation": 1, "namespace": "n", "connection_revision": 0,
            "start_order": 3, "item_id": "3", "revision": 4, "state": "translated",
            "text": "mic preview full", "original": { "message": "mic preview full" },
            "translations": [],
            "desktop_caption": false,
        }));
        mic_desk.closed();
        assert_eq!(mic_desk.shown.lock().unwrap().len(), 1);
    }
}
