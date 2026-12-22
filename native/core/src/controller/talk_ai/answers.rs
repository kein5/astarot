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

use astarot_talk_ai::{Event, Status, Update};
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
    pub(super) fn hear(&mut self, update: &Update) -> Option<Value> {
        match update {
            Update::Event(Event::AnswerStarted) => {
                self.unfinished += 1;
                let cut = self.end(true);
                self.open = Some(Answer::default());
                cut
            }
            // It can be the first the app hears of an answer: not every service says it starts one.
            Update::Event(Event::Audio { .. }) => {
                self.open.get_or_insert_default().voiced = true;
                self.told = None;
                None
            }
            Update::Event(Event::Transcript { text, .. }) => self.say(None, text),
            Update::Event(Event::AnswerDone { status }) => {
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
            Update::Event(Event::StopPlayback) => {
                // The next answer's words can come while the one before it still plays.
                if self.open.as_ref().is_some_and(|open| open.voiced) {
                    return self.end(true);
                }
                let text = self.told.take()?;
                Some(self.notice(&text, true))
            }
            Update::Closed(_) => self.end(true),
            Update::Event(Event::Ready | Event::UserSpeaking | Event::ServiceError { .. }) => None,
        }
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
        let another = self.open.as_ref().is_some_and(|open| open.turn.is_some() && open.turn != turn);
        let cut = if another { self.end(true) } else { None };
        self.open.get_or_insert_default().turn = turn;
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
    use astarot_talk_ai::session::Closed;

    fn started() -> Update {
        Update::Event(Event::AnswerStarted)
    }

    fn audio() -> Update {
        Update::Event(Event::Audio { item_id: "item".into(), pcm: vec![0; 4] })
    }

    fn words(text: &str) -> Update {
        Update::Event(Event::Transcript { item_id: "item".into(), text: text.into() })
    }

    fn done(status: Status) -> Update {
        Update::Event(Event::AnswerDone { status })
    }

    fn stopped() -> Update {
        Update::Event(Event::StopPlayback)
    }

    fn told(id: u64, text: &str, cut: bool) -> Option<Value> {
        Some(json!({ "session_id": 7, "id": id, "text": text, "cut": cut }))
    }

    /// The notices of `updates`, in order.
    fn heard(answers: &mut Answers, updates: &[Update]) -> Vec<Value> {
        updates.iter().filter_map(|update| answers.hear(update)).collect()
    }

    #[test]
    fn an_answer_is_told_once_with_all_of_its_words() {
        let mut answers = Answers::new(7);
        assert!(heard(&mut answers, &[Update::Event(Event::Ready), Update::Event(Event::UserSpeaking), started(), words(" こん"), audio(), words("にちは。\n")]).is_empty());
        assert_eq!(answers.hear(&done(Status::Completed)), told(1, "こんにちは。", false));
        assert_eq!(answers.hear(&done(Status::Completed)), None, "nothing is left to tell");
        assert!(heard(&mut answers, &[started(), words("またね")]).is_empty());
        assert_eq!(answers.hear(&done(Status::Other)), told(2, "またね", false), "a status the app does not know is no cut");
        assert_eq!(answers.hear(&Update::Closed(Closed::Stopped)), None);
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
        assert_eq!(answers.hear(&Update::Closed(Closed::Stopped)), told(2, "さいごに", true));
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
}
