//! What Talk AI answered, in words, for the window's log page: one notice for each answer, once the
//! service has finished it or it was cut short.
//!
//! - The words are the transcript the service sends with the answer's voice. The user's own words
//!   are not here: the app asks no service to write them down.
//! - Only a conversation tells them. The proxy conversation has a transcript of its own
//!   (`/run/talk_ai_proxy_transcript`), and none of it comes here.
//! - A draft of a reply to VRChat ([`super::review`]) is not told either: only its review shows it.
//! - The words go to the window and nowhere else: the notice is not logged
//!   ([`crate::log::UNLOGGED_ENDPOINTS`]), and the core keeps nothing of an answer once the next
//!   one plays.

use astarot_talk_ai::{Event, Status};
use serde_json::{Value, json};

/// The notice an answer goes out on: `/run/talk_ai_answer`.
pub(super) const NOTICE: &str = "talk_ai_answer";
/// The most bytes of one answer that are kept: far more than a service says in one, so that a
/// server that never ends an answer does not fill the memory.
const LIMIT: usize = 64 * 1024;

/// An answer's words so far.
#[derive(Clone, Debug, Default, PartialEq)]
struct Answer {
    /// The service's number of the turn, where it tells one with the words (Gemini Live).
    turn: Option<u64>,
    text: String,
    /// Audio of it came, so stopping what plays stops this one.
    voiced: bool,
    /// The words did not all fit in [`LIMIT`].
    full: bool,
    /// It is a draft of a reply to VRChat, so its words are not told ([`Answers::withhold`]).
    draft: bool,
}

/// The answers of one conversation, as pure state: [`Answers::hear`] and [`Answers::say`] return
/// the notice to send, if there is one.
#[derive(Debug, Default)]
pub(super) struct Answers {
    session_id: u64,
    /// The number of the answer told last, from 1 in each conversation.
    id: u64,
    /// The answer being made.
    open: Option<Answer>,
    /// The words of the answer told last (`id`), while it may still be playing: stopped now, it is
    /// told again as cut short.
    told: Option<String>,
    /// Answers the service said it started, and did not yet say it finished. Gemini Live never says
    /// it starts one.
    unfinished: u64,
}

impl Answers {
    pub(super) fn new(session_id: u64) -> Answers {
        Answers { session_id, ..Answers::default() }
    }

    /// What happened to the conversation.
    pub(super) fn hear(&mut self, event: &Event) -> Option<Value> {
        match event {
            Event::AnswerStarted => {
                self.unfinished += 1;
                let cut = self.end(true);
                self.open = Some(Answer::default());
                cut
            }
            // It can be the first the app hears of an answer: not every service says it starts one.
            Event::Audio { item_id, .. } => {
                let cut = astarot_talk_ai::gemini::turn_of(item_id).and_then(|turn| self.turn(Some(turn)));
                self.open.get_or_insert_default().voiced = true;
                self.told = None;
                cut
            }
            Event::Transcript { text, .. } => self.say(None, text),
            Event::AnswerDone { status } => {
                // A status the app does not know says nothing about the answer being cut short.
                let cut = matches!(status, Status::Cancelled | Status::Incomplete | Status::Failed);
                // An answer that was cut can end after the next one started. The end of a whole one
                // is always the open one's, also where the service left out an end before it.
                if cut && self.unfinished > 1 {
                    self.unfinished -= 1;
                    return None;
                }
                self.unfinished = 0;
                self.end(cut)
            }
            Event::StopPlayback => {
                // The next answer's words can come while the one before it still plays.
                if self.open.as_ref().is_some_and(|open| open.voiced) {
                    return self.end(true);
                }
                let text = self.told.take()?;
                Some(self.notice(&text, true))
            }
            Event::Ready | Event::UserSpeaking | Event::ServiceError { .. } => None,
        }
    }

    /// The conversation ended. `playing` is whether an answer still had unheard audio.
    pub(super) fn closed(&mut self, playing: bool) -> Vec<Value> {
        let mut notices = Vec::new();
        if playing && !self.open.as_ref().is_some_and(|open| open.voiced) {
            if let Some(text) = self.told.take() {
                notices.push(self.notice(&text, true));
            }
        } else {
            self.told = None;
        }
        if let Some(notice) = self.end(true) {
            notices.push(notice);
        }
        notices
    }

    /// Words of an answer, and the service's number of its turn where it tells one. Another turn's
    /// words end the answer before them.
    pub(super) fn say(&mut self, turn: Option<u64>, text: &str) -> Option<Value> {
        let cut = self.turn(turn);
        let open = self.open.get_or_insert_default();
        let left = LIMIT.saturating_sub(open.text.len());
        let taken = text.floor_char_boundary(left);
        open.text.push_str(&text[..taken]);
        open.full |= taken < text.len();
        cut
    }

    /// The answer of `turn` is a draft of a reply to VRChat. None of its words are told, and it
    /// stays so when the user drops the draft before the answer ends.
    pub(super) fn withhold(&mut self, turn: u64) -> Option<Value> {
        let cut = self.turn(Some(turn));
        self.open.get_or_insert_default().draft = true;
        cut
    }

    /// What comes next belongs to `turn`: an answer of another turn ends here.
    fn turn(&mut self, turn: Option<u64>) -> Option<Value> {
        let Some(turn) = turn else { return None };
        let another = self.open.as_ref().is_some_and(|open| open.turn.is_some_and(|prev| prev != turn));
        let cut = if another { self.end(true) } else { None };
        self.open.get_or_insert_default().turn = Some(turn);
        cut
    }

    /// The answer being made ends. One without words is not told, and neither is a draft.
    fn end(&mut self, cut: bool) -> Option<Value> {
        let answer = self.open.take()?;
        let text = answer.text.trim();
        if text.is_empty() || answer.draft {
            return None;
        }
        self.id += 1;
        let cut = cut || answer.full;
        self.told = (!cut).then(|| text.to_owned());
        Some(self.notice(text, cut))
    }

    /// `cut`: the answer stopped before its end. Its words can go beyond what was heard, because
    /// they come before the voice plays.
    fn notice(&self, text: &str, cut: bool) -> Value {
        json!({ "session_id": self.session_id, "id": self.id, "text": text, "cut": cut })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started() -> Event {
        Event::AnswerStarted
    }

    fn audio() -> Event {
        Event::Audio { item_id: "item".into(), pcm: vec![0; 4] }
    }

    fn words(text: &str) -> Event {
        Event::Transcript { item_id: "item".into(), text: text.into() }
    }

    fn done(status: Status) -> Event {
        Event::AnswerDone { status }
    }

    fn stopped() -> Event {
        Event::StopPlayback
    }

    fn told(id: u64, text: &str, cut: bool) -> Option<Value> {
        Some(json!({ "session_id": 7, "id": id, "text": text, "cut": cut }))
    }

    /// The notices of `events`, in order.
    fn heard(answers: &mut Answers, events: &[Event]) -> Vec<Value> {
        events.iter().filter_map(|event| answers.hear(event)).collect()
    }

    #[test]
    fn an_answer_is_told_once_with_all_of_its_words() {
        let mut answers = Answers::new(7);
        assert!(heard(&mut answers, &[Event::Ready, Event::UserSpeaking, started(), words(" こん"), audio(), words("にちは。\n")]).is_empty());
        assert_eq!(answers.hear(&done(Status::Completed)), told(1, "こんにちは。", false));
        assert_eq!(answers.hear(&done(Status::Completed)), None, "nothing is left to tell");
        assert!(heard(&mut answers, &[started(), words("またね")]).is_empty());
        assert_eq!(answers.hear(&done(Status::Other)), told(2, "またね", false), "a status the app does not know is no cut");
        assert!(answers.closed(false).is_empty());
    }

    #[test]
    fn an_answer_without_words_is_not_told() {
        let mut answers = Answers::new(7);
        assert!(heard(&mut answers, &[started(), audio(), words(" \n"), done(Status::Completed), started(), done(Status::Failed), stopped()]).is_empty());
        heard(&mut answers, &[started(), words("はい")]);
        assert_eq!(answers.hear(&done(Status::Completed)), told(1, "はい", false), "the numbers count what was told");
    }

    #[test]
    fn an_answer_that_stops_before_its_end_is_told_as_cut_short() {
        for status in [Status::Cancelled, Status::Incomplete, Status::Failed] {
            let mut answers = Answers::new(7);
            heard(&mut answers, &[started(), words("途中")]);
            assert_eq!(answers.hear(&done(status)), told(1, "途中", true), "{status:?}");
            assert_eq!(answers.hear(&stopped()), None, "it was told so already");
        }
        // The user cuts in while the service still makes it. Its own end comes after.
        let mut answers = Answers::new(7);
        heard(&mut answers, &[started(), words("途中"), audio()]);
        assert_eq!(answers.hear(&stopped()), told(1, "途中", true));
        assert_eq!(answers.hear(&done(Status::Cancelled)), None);
        // The conversation ends while an answer is made.
        heard(&mut answers, &[started(), words("さいごに")]);
        assert_eq!(answers.closed(false), vec![told(2, "さいごに", true).unwrap()]);
    }

    #[test]
    fn a_whole_answer_stopped_while_it_plays_is_told_again_under_its_number() {
        let mut answers = Answers::new(7);
        heard(&mut answers, &[started(), words("長い話"), audio()]);
        assert_eq!(answers.hear(&done(Status::Completed)), told(1, "長い話", false));
        assert_eq!(answers.hear(&stopped()), told(1, "長い話", true));
        assert_eq!(answers.hear(&stopped()), None);
        // Once the next answer started, a stop is the next one's.
        heard(&mut answers, &[started(), words("ひとつ")]);
        assert_eq!(answers.hear(&done(Status::Completed)), told(2, "ひとつ", false));
        assert!(heard(&mut answers, &[audio(), stopped()]).is_empty(), "the answer without words was stopped, not the one before it");
    }

    #[test]
    fn an_earlier_answer_s_late_end_leaves_the_next_one_open() {
        let mut answers = Answers::new(7);
        heard(&mut answers, &[started(), words("まえ")]);
        assert_eq!(answers.hear(&started()), told(1, "まえ", true), "the next one replaces it");
        answers.hear(&words("つぎ"));
        assert_eq!(answers.hear(&done(Status::Cancelled)), None, "the first one's end");
        assert_eq!(answers.hear(&done(Status::Completed)), told(2, "つぎ", false));
    }

    #[test]
    fn an_end_the_service_left_out_does_not_cut_the_later_answers() {
        let mut answers = Answers::new(7);
        heard(&mut answers, &[started(), words("まえ")]);
        assert_eq!(answers.hear(&started()), told(1, "まえ", true));
        for (id, text) in [(2, "つぎ"), (3, "そのつぎ")] {
            answers.hear(&words(text));
            assert_eq!(answers.hear(&done(Status::Completed)), told(id, text, false));
            answers.hear(&started());
        }
    }

    #[test]
    fn words_with_a_turn_make_an_answer_of_each_turn() {
        // Gemini Live says no start; the words come with the number of their turn.
        let mut answers = Answers::new(7);
        assert_eq!(answers.say(Some(0), "ひと"), None);
        answers.hear(&audio());
        assert_eq!(answers.say(Some(0), "つめ"), None);
        assert_eq!(answers.hear(&done(Status::Completed)), told(1, "ひとつめ", false));
        // The audio comes first, and the turn's end never does.
        answers.hear(&audio());
        assert_eq!(answers.say(Some(1), "ふたつめ"), None);
        assert_eq!(answers.say(Some(2), "みっつめ"), told(2, "ふたつめ", true));
        assert_eq!(answers.hear(&done(Status::Completed)), told(3, "みっつめ", false));
    }

    #[test]
    fn a_stop_belongs_to_the_answer_that_plays() {
        // Gemini Live: the first turn is whole and still plays when the next one's words come. Its
        // audio then stops the first, and the words are not cut.
        let mut answers = Answers::new(7);
        answers.say(Some(0), "まえ");
        answers.hear(&audio());
        assert_eq!(answers.hear(&done(Status::Completed)), told(1, "まえ", false));
        assert_eq!(answers.say(Some(1), "つぎ"), None);
        assert_eq!(answers.hear(&stopped()), told(1, "まえ", true));
        answers.hear(&audio());
        assert_eq!(answers.say(Some(1), "です"), None);
        assert_eq!(answers.hear(&done(Status::Completed)), told(2, "つぎです", false));
    }

    #[test]
    fn a_draft_of_a_reply_is_not_told() {
        let mut answers = Answers::new(7);
        answers.say(Some(0), "まえ");
        assert_eq!(answers.withhold(1), told(1, "まえ", true), "the answer before it ends as usual");
        answers.hear(&audio());
        assert_eq!(answers.withhold(1), None);
        // The user drops the draft here, so the rest of the answer comes as words.
        assert_eq!(answers.say(Some(1), "文案の続き"), None);
        assert_eq!(answers.hear(&done(Status::Completed)), None);
        assert_eq!(answers.hear(&stopped()), None);
        assert_eq!(answers.say(Some(2), "つぎ"), None);
        assert_eq!(answers.hear(&done(Status::Completed)), told(2, "つぎ", false));
    }

    #[test]
    fn an_answer_that_never_ends_keeps_its_first_words() {
        let mut answers = Answers::new(7);
        answers.hear(&started());
        // Three bytes each: the limit falls inside a character.
        for _ in 0..LIMIT / 3 + 100 {
            answers.hear(&words("あ"));
        }
        let notice = answers.hear(&done(Status::Completed)).unwrap();
        assert_eq!(notice["text"], "あ".repeat(LIMIT / 3));
        assert_eq!(notice["cut"], true, "its end is missing");
    }

    #[test]
    fn gap_an_audio_only_answer_clears_the_previous_one_even_after_it_ends() {
        let mut answers = Answers::new(7);
        heard(&mut answers, &[started(), words("ひとつ"), audio()]);
        assert_eq!(answers.hear(&done(Status::Completed)), told(1, "ひとつ", false));
        // The next answer has audio but no words, and finishes.
        assert!(heard(&mut answers, &[audio(), done(Status::Completed)]).is_empty());
        // A late stop must not tell the first answer again as cut short.
        assert_eq!(answers.hear(&stopped()), None);
    }

    #[test]
    fn gap_a_left_out_end_does_not_swallow_a_later_cancelled_answer() {
        let mut answers = Answers::new(7);
        heard(&mut answers, &[started(), words("まえ")]);
        assert_eq!(answers.hear(&started()), told(1, "まえ", true));
        // The first answer's end is left out; the second finishes whole.
        heard(&mut answers, &[words("つぎ")]);
        assert_eq!(answers.hear(&done(Status::Completed)), told(2, "つぎ", false));
        // A third answer that stops before its end must still be told.
        heard(&mut answers, &[started(), words("みっつめ")]);
        assert_eq!(answers.hear(&done(Status::Cancelled)), told(3, "みっつめ", true));
    }

    struct ConversationHarness {
        conversation: astarot_talk_ai::conversation::Conversation,
        answers: Answers,
        told: Vec<Value>,
    }

    impl ConversationHarness {
        fn new() -> Self {
            use astarot_talk_ai::conversation::{Conversation, ProviderEvent, TurnTaking};
            let mut app = Self {
                conversation: Conversation::new(TurnTaking::Service),
                answers: Answers::new(7),
                told: Vec::new(),
            };
            app.provider(ProviderEvent::SessionOpened);
            app.provider(ProviderEvent::SessionReady);
            app
        }

        fn step(&mut self, input: astarot_talk_ai::conversation::Input) {
            for effect in self.conversation.step(input) {
                if let astarot_talk_ai::conversation::Effect::Tell(event) = effect {
                    self.told.extend(self.answers.hear(&event));
                }
            }
        }

        fn provider(&mut self, event: astarot_talk_ai::conversation::ProviderEvent) {
            self.step(astarot_talk_ai::conversation::Input::Provider(event));
        }

        fn start(&mut self, response: &str) {
            self.provider(astarot_talk_ai::conversation::ProviderEvent::ResponseStarted { response_id: response.into() });
        }

        fn word(&mut self, item: &str, text: &str) {
            self.provider(astarot_talk_ai::conversation::ProviderEvent::Transcript { item_id: item.into(), text: text.into() });
        }

        fn sound(&mut self, id: &str, ms: usize) {
            self.provider(astarot_talk_ai::conversation::ProviderEvent::AudioDelta {
                response_id: id.into(),
                item_id: id.into(),
                pcm: vec![0; ms * astarot_talk_ai::BYTES_PER_MS as usize],
            });
        }

        fn done(&mut self, response: &str, status: Status) {
            self.provider(astarot_talk_ai::conversation::ProviderEvent::ResponseDone { response_id: response.into(), status });
        }

        fn close(&mut self) {
            let playing = self.conversation.playing();
            self.conversation.step(astarot_talk_ai::conversation::Input::Stop);
            self.told.extend(self.answers.closed(playing));
        }
    }

    #[test]
    fn a_whole_answer_that_plays_when_the_conversation_ends_is_told_as_cut_short() {
        let mut app = ConversationHarness::new();
        app.start("r1");
        app.word("r1", "長い話");
        app.sound("r1", 5000);
        app.done("r1", Status::Completed);
        app.step(astarot_talk_ai::conversation::Input::Played { item_id: "r1".into(), ms: 800 });
        app.close();
        assert_eq!(app.told, [told(1, "長い話", false).unwrap(), told(1, "長い話", true).unwrap()]);

        // Once all of its audio played, closing does not tell it again.
        let mut finished = ConversationHarness::new();
        finished.start("r1");
        finished.word("r1", "長い話");
        finished.sound("r1", 5000);
        finished.done("r1", Status::Completed);
        finished.step(astarot_talk_ai::conversation::Input::Played { item_id: "r1".into(), ms: 5000 });
        finished.close();
        assert_eq!(finished.told, [told(1, "長い話", false).unwrap()]);
    }

    #[test]
    fn closing_while_the_previous_answer_plays_and_the_next_has_words_cuts_both() {
        let mut app = ConversationHarness::new();
        app.told.extend(app.answers.say(Some(0), "まえ"));
        app.sound("gemini_0", 5000);
        app.done("gemini_0", Status::Completed);
        app.step(astarot_talk_ai::conversation::Input::Played { item_id: "gemini_0".into(), ms: 800 });
        app.told.extend(app.answers.say(Some(1), "つぎ"));
        app.close();
        assert_eq!(
            app.told,
            [told(1, "まえ", false).unwrap(), told(1, "まえ", true).unwrap(), told(2, "つぎ", true).unwrap()]
        );
    }

    #[test]
    fn an_answer_stopped_with_nothing_left_to_play_is_told_as_cut_short() {
        let mut app = ConversationHarness::new();
        app.start("r1");
        app.word("r1", "はい");
        app.sound("r1", 100);
        app.step(astarot_talk_ai::conversation::Input::Played { item_id: "r1".into(), ms: 100 });
        app.step(astarot_talk_ai::conversation::Input::Interrupt);
        app.word("r1", "、それは");
        app.sound("r1", 900);
        app.done("r1", Status::Completed);
        assert_eq!(app.told, [told(1, "はい", true).unwrap()]);

        // Even when the next answer already started, the cut answer's late Completed leaves it open.
        let mut raced = ConversationHarness::new();
        raced.start("r1");
        raced.word("r1", "はい");
        raced.sound("r1", 100);
        raced.step(astarot_talk_ai::conversation::Input::Played { item_id: "r1".into(), ms: 100 });
        raced.step(astarot_talk_ai::conversation::Input::Interrupt);
        raced.start("r2");
        raced.word("r2", "つぎ");
        raced.done("r1", Status::Completed);
        raced.word("r2", "です");
        raced.done("r2", Status::Completed);
        assert_eq!(raced.told, [told(1, "はい", true).unwrap(), told(2, "つぎです", false).unwrap()]);
    }

    #[test]
    fn a_stop_before_the_audio_does_not_reach_the_answer_before() {
        let mut app = ConversationHarness::new();
        app.start("r1");
        app.word("r1", "ひとつめ");
        app.sound("r1", 100);
        app.done("r1", Status::Completed);
        app.step(astarot_talk_ai::conversation::Input::Played { item_id: "r1".into(), ms: 100 });
        app.start("r2");
        app.word("r2", "ふたつめ");
        app.step(astarot_talk_ai::conversation::Input::Interrupt);
        app.done("r2", Status::Cancelled);
        assert_eq!(app.told, [told(1, "ひとつめ", false).unwrap(), told(2, "ふたつめ", true).unwrap()]);
    }

    #[test]
    fn with_gemini_the_end_of_the_next_answer_does_not_close_the_cut_one_as_whole() {
        let mut app = ConversationHarness::new();
        app.told.extend(app.answers.say(Some(0), "まえ"));
        app.provider(astarot_talk_ai::conversation::ProviderEvent::Interrupted);
        app.sound("gemini_1", 100);
        app.done("gemini_1", Status::Completed);
        assert_eq!(app.told, [told(1, "まえ", true).unwrap()]);
    }

    #[test]
    fn with_gemini_audio_before_words_after_a_cut_answer_honors_stop_playback() {
        let mut app = ConversationHarness::new();
        app.told.extend(app.answers.say(Some(0), "まえ"));
        app.provider(astarot_talk_ai::conversation::ProviderEvent::Interrupted);
        app.sound("gemini_1", 100);
        app.told.extend(app.answers.say(Some(1), "つぎ"));
        app.provider(astarot_talk_ai::conversation::ProviderEvent::Interrupted);
        app.sound("gemini_2", 100);
        app.done("gemini_2", Status::Completed);
        assert_eq!(app.told, [told(1, "まえ", true).unwrap(), told(2, "つぎ", true).unwrap()]);
    }
}
