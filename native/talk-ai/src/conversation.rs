//! What a conversation is doing, and what each thing that happens asks of it, whichever service
//! it is with. Pure: no I/O, no clock and no service's wire format. The session's thread feeds it
//! and carries out what it returns.
//!
//! A service's adapter reads the service's messages as [`ProviderEvent`]s and writes the
//! [`ProviderCommand`]s the conversation returns as the service's messages, or as none where the
//! service has no such thing: [`crate::openai::OpenAi`] for OpenAI Realtime, and Gemini Live's in
//! [`crate::gemini`]. A service that gives its answers no IDs has them numbered by its adapter.
//!
//! The service makes an answer's audio faster than it plays. When the user cuts in, the app stops
//! playing it, and the service is told where the user stopped hearing it
//! ([`ProviderCommand::Truncate`]), so that the model knows what was said. The app tells how far it
//! played each item; the cut is never past the audio that came. Each answer is assumed to carry one
//! audio item: if a response brings a second audio item, tracking moves to the latest item, so
//! interrupting only truncates that last item. The audio of an answer that was stopped is dropped
//! by the answer's response ID, also when it comes late.
//!
//! Nothing goes to the service before it is there, only the settings go before it took them, and
//! nothing at all goes once the app stopped the conversation (ADR-018).

/// The sample rate of the audio both ways.
pub const RATE: u32 = 24_000;
/// Bytes of audio in one millisecond (16-bit mono at 24 kHz).
pub const BYTES_PER_MS: u64 = 48;

/// Who says that the user has finished speaking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnTaking {
    /// The service hears where the user stops, and answers by itself.
    Service,
    /// The app says so ([`Input::EndTurn`]).
    App,
}

/// How an answer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Completed,
    Cancelled,
    /// Cut short, for one by the most tokens it may have.
    Incomplete,
    Failed,
    /// A status this crate does not know.
    Other,
}

/// What a service said, in the conversation's terms.
#[derive(Clone, Debug, PartialEq)]
pub enum ProviderEvent {
    /// The service is there and waits for the session's settings.
    SessionOpened,
    /// The settings were taken: audio and pictures may be sent.
    SessionReady,
    /// The service heard the user start speaking.
    SpeechStarted,
    /// The service stopped the answer it was making because the user cut in (barge-in). It
    /// stopped by itself, so it is not asked to.
    Interrupted,
    /// An answer is being made.
    ResponseStarted { response_id: String },
    /// Part of an answer's audio, 16-bit PCM at [`RATE`], in order.
    AudioDelta { response_id: String, item_id: String, pcm: Vec<u8> },
    /// What an answer says, as it is spoken.
    Transcript { item_id: String, text: String },
    /// The service finished sending an answer.
    ResponseDone { response_id: String, status: Status },
    /// The service refused something. Only a code is kept: a message can quote what was sent.
    Error { code: Option<String> },
}

/// What the conversation asks of the service, in its own terms.
#[derive(Clone, Debug, PartialEq)]
pub enum ProviderCommand {
    /// The session's settings, which the adapter holds.
    UpdateSession,
    /// The user's audio: 16-bit PCM, mono, little-endian, at [`RATE`].
    SendAudio(Vec<u8>),
    /// A picture of what the user sees, as JPEG. It joins the conversation without asking for an
    /// answer.
    SendImage(Vec<u8>),
    /// Stop making the answer.
    CancelResponse { response_id: String },
    /// The answer's item keeps only what was heard of it: `played_ms` from its start.
    Truncate { item_id: String, played_ms: u64 },
    /// The user's turn ends with the audio sent so far: answer it ([`TurnTaking::App`] only).
    EndTurn,
}

/// What happens to a conversation.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Provider(ProviderEvent),
    /// The user's audio: 16-bit PCM, mono, little-endian, at [`RATE`].
    Audio(Vec<u8>),
    /// A picture of what the user sees, as JPEG.
    Image(Vec<u8>),
    /// The app played this much of an item's audio, from its start.
    Played { item_id: String, ms: u64 },
    /// The app stops the answer (the user cut in, or pressed stop).
    Interrupt,
    /// The user's turn ends ([`TurnTaking::App`] only).
    EndTurn,
    /// The app stopped the conversation: nothing more goes to the service.
    Stop,
}

/// What the app hears of a conversation.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The settings were taken: audio and pictures may be sent.
    Ready,
    /// Audio of an answer to play, in order.
    Audio { item_id: String, pcm: Vec<u8> },
    /// Stop playing the answer and drop what is waiting to play.
    StopPlayback,
    /// What an answer says, as it is spoken.
    Transcript { item_id: String, text: String },
    /// The service heard the user start speaking.
    UserSpeaking,
    /// The service started making an answer; its audio has not come yet (#977: the avatar
    /// thinks). A service that says nothing before the audio (Gemini Live) never tells it.
    AnswerStarted,
    /// The service finished an answer (it may still be playing).
    AnswerDone { status: Status },
    /// The service refused something; the conversation goes on.
    ServiceError { code: Option<String> },
}

/// What the conversation asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Send(ProviderCommand),
    Tell(Event),
}

/// An answer being made or played.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// Known from [`ProviderEvent::ResponseStarted`] (or its first audio).
    pub response_id: String,
    /// The item its audio belongs to, from its first audio. Each answer is assumed to carry one
    /// audio item; a later item in the same response replaces the tracked item and its counts.
    pub item_id: Option<String>,
    /// Bytes of audio that came for the item.
    pub received: u64,
    /// Milliseconds of the item the app played.
    pub played_ms: u64,
    /// The service finished sending it.
    pub done: bool,
}

impl Answer {
    fn received_ms(&self) -> u64 {
        self.received / BYTES_PER_MS
    }

    /// Whether some of its audio was not played yet.
    fn unheard(&self) -> bool {
        self.item_id.is_some() && self.played_ms < self.received_ms()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Waiting for the service, then for the settings to be taken. `asked`: the settings went.
    Opening { asked: bool },
    /// No answer is being made or played.
    Listening,
    Answering(Answer),
    /// The app stopped the conversation. Nothing happens any more.
    Stopped,
}

#[derive(Clone, Debug)]
pub struct Conversation {
    turns: TurnTaking,
    phase: Phase,
    /// The answer stopped last, by its response ID: its late audio is dropped.
    cut: Option<String>,
}

impl Conversation {
    pub fn new(turns: TurnTaking) -> Conversation {
        Conversation { turns, phase: Phase::Opening { asked: false }, cut: None }
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// Whether audio and pictures go to the service: the settings were taken, and the app has not
    /// stopped the conversation.
    pub fn ready(&self) -> bool {
        matches!(self.phase, Phase::Listening | Phase::Answering(_))
    }

    /// Whether an answer still has unheard audio playing.
    pub fn playing(&self) -> bool {
        matches!(&self.phase, Phase::Answering(answer) if answer.unheard())
    }

    pub fn step(&mut self, input: Input) -> Vec<Effect> {
        if self.phase == Phase::Stopped {
            return Vec::new();
        }
        match input {
            Input::Provider(event) => self.on_provider(event),
            Input::Audio(pcm) => self.send_media(ProviderCommand::SendAudio(pcm)),
            Input::Image(jpeg) => self.send_media(ProviderCommand::SendImage(jpeg)),
            Input::Played { item_id, ms } => self.on_played(&item_id, ms),
            Input::Interrupt => self.interrupt(true),
            Input::EndTurn => self.end_turn(),
            Input::Stop => {
                self.phase = Phase::Stopped;
                Vec::new()
            }
        }
    }

    /// The user's audio and pictures go once the settings were taken; before, they are dropped.
    fn send_media(&mut self, command: ProviderCommand) -> Vec<Effect> {
        if !self.ready() {
            return Vec::new();
        }
        vec![Effect::Send(command)]
    }

    fn on_provider(&mut self, event: ProviderEvent) -> Vec<Effect> {
        if let Phase::Opening { asked } = &mut self.phase {
            return match event {
                // The settings go once the service is there.
                ProviderEvent::SessionOpened if !*asked => {
                    *asked = true;
                    vec![Effect::Send(ProviderCommand::UpdateSession)]
                }
                ProviderEvent::SessionReady => {
                    self.phase = Phase::Listening;
                    vec![Effect::Tell(Event::Ready)]
                }
                ProviderEvent::Error { code } => vec![Effect::Tell(Event::ServiceError { code })],
                _ => Vec::new(),
            };
        }
        match event {
            ProviderEvent::SessionOpened | ProviderEvent::SessionReady => Vec::new(),
            ProviderEvent::Error { code } => vec![Effect::Tell(Event::ServiceError { code })],
            ProviderEvent::SpeechStarted => vec![Effect::Tell(Event::UserSpeaking)],
            // The service stopped the answer by itself; what is left to do is stopping what plays
            // and cutting the item there.
            ProviderEvent::Interrupted => self.interrupt(false),
            ProviderEvent::ResponseStarted { response_id } => {
                // An answer that comes while one still plays (one the app asked for) replaces it.
                let mut effects = self.interrupt(false);
                self.phase = Phase::Answering(Answer { response_id, ..Answer::default() });
                effects.push(Effect::Tell(Event::AnswerStarted));
                effects
            }
            ProviderEvent::AudioDelta { response_id, item_id, pcm } => self.on_audio(response_id, item_id, pcm),
            ProviderEvent::Transcript { item_id, text } => match &self.phase {
                Phase::Answering(answer) if answer.item_id.as_deref().is_none_or(|current| current == item_id) => {
                    vec![Effect::Tell(Event::Transcript { item_id, text })]
                }
                _ => Vec::new(),
            },
            ProviderEvent::ResponseDone { response_id, status } => {
                if let Phase::Answering(answer) = &mut self.phase
                    && (answer.response_id.is_empty() || answer.response_id == response_id)
                {
                    answer.done = true;
                    if !answer.unheard() {
                        self.phase = Phase::Listening;
                    }
                }
                let status = if self.cut.as_deref() == Some(response_id.as_str())
                    && !matches!(status, Status::Cancelled | Status::Incomplete | Status::Failed)
                {
                    Status::Cancelled
                } else {
                    status
                };
                vec![Effect::Tell(Event::AnswerDone { status })]
            }
        }
    }

    fn on_audio(&mut self, response_id: String, item_id: String, pcm: Vec<u8>) -> Vec<Effect> {
        if pcm.is_empty() || self.cut.as_deref() == Some(response_id.as_str()) {
            return Vec::new();
        }
        let mut effects = Vec::new();
        let another = match &self.phase {
            Phase::Answering(answer) => !answer.response_id.is_empty() && answer.response_id != response_id,
            _ => true,
        };
        if another {
            // No start of the answer was seen: the audio starts it, and replaces one that still
            // plays.
            effects = self.interrupt(false);
            self.phase = Phase::Answering(Answer { response_id: response_id.clone(), ..Answer::default() });
        }
        let Phase::Answering(answer) = &mut self.phase else { unreachable!("set above") };
        if answer.response_id.is_empty() {
            answer.response_id = response_id;
        }
        if answer.item_id.as_deref() != Some(item_id.as_str()) {
            // A new item of the answer: its own count.
            answer.item_id = Some(item_id.clone());
            answer.received = 0;
            answer.played_ms = 0;
        }
        answer.received += pcm.len() as u64;
        effects.push(Effect::Tell(Event::Audio { item_id, pcm }));
        effects
    }

    fn on_played(&mut self, item_id: &str, ms: u64) -> Vec<Effect> {
        let Phase::Answering(answer) = &mut self.phase else { return Vec::new() };
        if answer.item_id.as_deref() != Some(item_id) {
            return Vec::new();
        }
        answer.played_ms = answer.played_ms.max(ms.min(answer.received_ms()));
        if answer.done && !answer.unheard() {
            self.phase = Phase::Listening;
        }
        Vec::new()
    }

    /// Stops the answer: what plays stops and the item is cut where it was heard. `cancel` also
    /// asks the service to stop making it, when it still does.
    fn interrupt(&mut self, cancel: bool) -> Vec<Effect> {
        if !matches!(self.phase, Phase::Answering(_)) {
            return Vec::new();
        }
        let Phase::Answering(answer) = std::mem::replace(&mut self.phase, Phase::Listening) else { unreachable!("checked above") };
        let mut effects = Vec::new();
        if cancel && !answer.done {
            effects.push(Effect::Send(ProviderCommand::CancelResponse { response_id: answer.response_id.clone() }));
        }
        if answer.unheard() {
            effects.push(Effect::Tell(Event::StopPlayback));
            if let Some(item_id) = answer.item_id {
                effects.push(Effect::Send(ProviderCommand::Truncate { item_id, played_ms: answer.played_ms }));
            }
        }
        if !answer.done {
            self.cut = Some(answer.response_id);
        }
        effects
    }

    fn end_turn(&mut self) -> Vec<Effect> {
        if self.turns != TurnTaking::App || !self.ready() {
            return Vec::new();
        }
        vec![Effect::Send(ProviderCommand::EndTurn)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ready(turns: TurnTaking) -> Conversation {
        let mut conversation = Conversation::new(turns);
        assert_eq!(conversation.step(Input::Provider(ProviderEvent::SessionOpened)), vec![Effect::Send(ProviderCommand::UpdateSession)]);
        assert_eq!(conversation.step(Input::Provider(ProviderEvent::SessionReady)), vec![Effect::Tell(Event::Ready)]);
        conversation
    }

    fn event(event: ProviderEvent) -> Input {
        Input::Provider(event)
    }

    fn started(response: &str) -> Input {
        event(ProviderEvent::ResponseStarted { response_id: response.into() })
    }

    /// `ms` milliseconds of audio of `item` in `response`.
    fn audio(response: &str, item: &str, ms: u64) -> Input {
        event(ProviderEvent::AudioDelta { response_id: response.into(), item_id: item.into(), pcm: vec![0; (ms * BYTES_PER_MS) as usize] })
    }

    fn done(response: &str, status: Status) -> Input {
        event(ProviderEvent::ResponseDone { response_id: response.into(), status })
    }

    fn played(item: &str, ms: u64) -> Input {
        Input::Played { item_id: item.into(), ms }
    }

    fn sent(effects: &[Effect]) -> Vec<ProviderCommand> {
        effects.iter().filter_map(|e| if let Effect::Send(c) = e { Some(c.clone()) } else { None }).collect()
    }

    fn truncate(item: &str, played_ms: u64) -> ProviderCommand {
        ProviderCommand::Truncate { item_id: item.into(), played_ms }
    }

    #[test]
    fn only_the_settings_go_out_before_they_are_taken() {
        let mut conversation = Conversation::new(TurnTaking::App);
        assert!(!conversation.ready());
        assert!(conversation.step(Input::Audio(vec![1, 2])).is_empty(), "audio before the service is there");
        assert_eq!(conversation.step(event(ProviderEvent::SessionOpened)), vec![Effect::Send(ProviderCommand::UpdateSession)]);
        assert!(conversation.step(event(ProviderEvent::SessionOpened)).is_empty(), "the settings go once");
        assert!(conversation.step(Input::Audio(vec![1, 2])).is_empty());
        assert!(conversation.step(Input::Image(vec![0xff, 0xd8])).is_empty());
        assert!(conversation.step(Input::EndTurn).is_empty());
        assert!(conversation.step(audio("r", "i", 10)).is_empty());
        let refused = conversation.step(event(ProviderEvent::Error { code: Some("invalid_value".into()) }));
        assert_eq!(refused, vec![Effect::Tell(Event::ServiceError { code: Some("invalid_value".into()) })]);
        assert!(!conversation.ready());
    }

    #[test]
    fn audio_and_pictures_go_once_the_settings_are_taken() {
        let mut conversation = ready(TurnTaking::Service);
        assert_eq!(conversation.step(Input::Audio(vec![1, 2])), vec![Effect::Send(ProviderCommand::SendAudio(vec![1, 2]))]);
        assert_eq!(conversation.step(Input::Image(vec![0xff, 0xd8])), vec![Effect::Send(ProviderCommand::SendImage(vec![0xff, 0xd8]))]);
    }

    #[test]
    fn nothing_goes_out_once_the_app_stopped_the_conversation() {
        let mut conversation = ready(TurnTaking::App);
        conversation.step(started("r1"));
        conversation.step(audio("r1", "item_1", 500));
        assert!(conversation.step(Input::Stop).is_empty());
        assert_eq!(conversation.phase(), &Phase::Stopped);
        assert!(!conversation.ready());
        for input in [
            Input::Audio(vec![1, 2]),
            Input::Image(vec![0xff, 0xd8]),
            Input::EndTurn,
            Input::Interrupt,
            played("item_1", 100),
            event(ProviderEvent::SessionReady),
            event(ProviderEvent::SpeechStarted),
            event(ProviderEvent::Interrupted),
            audio("r1", "item_1", 100),
            started("r2"),
            done("r1", Status::Completed),
        ] {
            assert!(conversation.step(input.clone()).is_empty(), "{input:?} after the stop");
        }
        assert_eq!(conversation.phase(), &Phase::Stopped);
    }

    #[test]
    fn stopping_while_opening_sends_no_settings() {
        let mut conversation = Conversation::new(TurnTaking::Service);
        conversation.step(Input::Stop);
        assert!(conversation.step(event(ProviderEvent::SessionOpened)).is_empty());
        assert!(conversation.step(event(ProviderEvent::SessionReady)).is_empty());
        assert!(!conversation.ready());
    }

    #[test]
    fn speech_during_an_answer_stops_it_and_cuts_its_item_where_it_was_heard() {
        let mut conversation = ready(TurnTaking::Service);
        conversation.step(started("r1"));
        assert_eq!(conversation.step(audio("r1", "item_1", 500)).len(), 1);
        conversation.step(played("item_1", 180));
        assert_eq!(conversation.step(event(ProviderEvent::SpeechStarted)), vec![Effect::Tell(Event::UserSpeaking)]);
        let effects = conversation.step(event(ProviderEvent::Interrupted));
        assert!(effects.contains(&Effect::Tell(Event::StopPlayback)));
        // The service stopped the answer itself; only the cut is sent.
        assert_eq!(sent(&effects), vec![truncate("item_1", 180)]);
        assert_eq!(conversation.phase(), &Phase::Listening);
        // Audio of the stopped answer that was already on its way is dropped.
        assert!(conversation.step(audio("r1", "item_1", 100)).is_empty());
        // The next answer plays.
        assert_eq!(conversation.step(audio("r2", "item_2", 100)).len(), 1);
    }

    #[test]
    fn the_user_speaking_with_nothing_playing_only_tells_it() {
        let mut conversation = ready(TurnTaking::Service);
        assert_eq!(conversation.step(event(ProviderEvent::SpeechStarted)), vec![Effect::Tell(Event::UserSpeaking)]);
        assert!(conversation.step(event(ProviderEvent::Interrupted)).is_empty());
        assert_eq!(conversation.phase(), &Phase::Listening);
    }

    #[test]
    fn an_answer_without_a_start_begins_with_its_audio() {
        let mut conversation = ready(TurnTaking::Service);
        assert_eq!(conversation.step(audio("turn_0", "turn_0", 40)), vec![Effect::Tell(Event::Audio { item_id: "turn_0".into(), pcm: vec![0; 40 * 48] })]);
        assert!(matches!(conversation.phase(), Phase::Answering(Answer { response_id, .. }) if response_id == "turn_0"));
        conversation.step(played("turn_0", 10));
        let effects = conversation.step(event(ProviderEvent::Interrupted));
        assert_eq!(effects, vec![Effect::Tell(Event::StopPlayback), Effect::Send(truncate("turn_0", 10))]);
        assert!(conversation.step(audio("turn_0", "turn_0", 40)).is_empty(), "the rest of the cut answer");
        assert_eq!(conversation.step(done("turn_0", Status::Cancelled)), vec![Effect::Tell(Event::AnswerDone { status: Status::Cancelled })]);
        assert_eq!(conversation.step(audio("turn_1", "turn_1", 40)).len(), 1, "the next answer");
    }

    #[test]
    fn the_cut_is_never_past_the_audio_that_came() {
        let mut conversation = ready(TurnTaking::App);
        conversation.step(audio("r1", "item_1", 300));
        conversation.step(played("item_1", 299));
        // A count from another item, or past what came, changes nothing.
        conversation.step(played("item_0", 10));
        conversation.step(played("item_1", 900));
        let effects = conversation.step(Input::Interrupt);
        // All of it was heard: nothing to stop or cut.
        assert_eq!(sent(&effects), vec![ProviderCommand::CancelResponse { response_id: "r1".into() }]);
        assert!(!effects.contains(&Effect::Tell(Event::StopPlayback)));
    }

    #[test]
    fn stopping_an_answer_the_service_still_makes_cancels_it_too() {
        let mut conversation = ready(TurnTaking::App);
        conversation.step(started("r1"));
        conversation.step(audio("r1", "item_1", 400));
        conversation.step(played("item_1", 100));
        let effects = conversation.step(Input::Interrupt);
        assert_eq!(sent(&effects), vec![ProviderCommand::CancelResponse { response_id: "r1".into() }, truncate("item_1", 100)]);
        // Audio of the cancelled answer that was on its way is dropped.
        assert!(conversation.step(audio("r1", "item_1", 100)).is_empty());
        // The cancelled answer's end is still told, and nothing waits on it.
        assert_eq!(conversation.step(done("r1", Status::Cancelled)), vec![Effect::Tell(Event::AnswerDone { status: Status::Cancelled })]);
        assert_eq!(conversation.phase(), &Phase::Listening);
    }

    #[test]
    fn an_answer_ends_once_it_was_made_and_played() {
        let mut conversation = ready(TurnTaking::App);
        conversation.step(started("r1"));
        conversation.step(audio("r1", "item_1", 200));
        assert_eq!(conversation.step(done("r1", Status::Completed)), vec![Effect::Tell(Event::AnswerDone { status: Status::Completed })]);
        assert!(matches!(conversation.phase(), Phase::Answering(Answer { done: true, .. })), "it still plays");
        conversation.step(played("item_1", 200));
        assert_eq!(conversation.phase(), &Phase::Listening);
        // Stopping then has nothing to stop.
        assert!(conversation.step(Input::Interrupt).is_empty());
    }

    #[test]
    fn speech_while_a_finished_answer_still_plays_cuts_it_without_cancelling() {
        let mut conversation = ready(TurnTaking::App);
        conversation.step(audio("r1", "item_1", 1000));
        conversation.step(done("r1", Status::Completed));
        conversation.step(played("item_1", 400));
        let effects = conversation.step(Input::Interrupt);
        assert_eq!(sent(&effects), vec![truncate("item_1", 400)]);
    }

    #[test]
    fn the_app_ends_the_turn_only_when_it_has_the_turns() {
        let mut conversation = ready(TurnTaking::App);
        assert_eq!(sent(&conversation.step(Input::EndTurn)), vec![ProviderCommand::EndTurn]);
        let mut vad = ready(TurnTaking::Service);
        assert!(vad.step(Input::EndTurn).is_empty(), "the service ends the turns");
    }

    #[test]
    fn a_new_answer_while_one_plays_stops_the_old_one() {
        let mut conversation = ready(TurnTaking::App);
        conversation.step(audio("r1", "item_1", 600));
        conversation.step(played("item_1", 50));
        let effects = conversation.step(started("r2"));
        assert!(effects.contains(&Effect::Tell(Event::StopPlayback)));
        assert!(matches!(conversation.phase(), Phase::Answering(Answer { response_id, .. }) if response_id == "r2"));
        assert_eq!(conversation.step(audio("r2", "item_2", 10)).len(), 1);
    }

    #[test]
    fn the_start_of_an_answer_is_told_before_its_audio() {
        // #977: the avatar thinks from the start of an answer until its audio plays.
        let mut conversation = ready(TurnTaking::Service);
        assert_eq!(conversation.step(started("r1")), vec![Effect::Tell(Event::AnswerStarted)]);
        // An answer that starts with its audio is not told twice.
        assert_eq!(conversation.step(audio("r1", "item_1", 10)).len(), 1);
    }

    #[test]
    fn a_transcript_of_another_item_is_left() {
        let mut conversation = ready(TurnTaking::App);
        conversation.step(audio("r1", "item_1", 10));
        let said = |item: &str| event(ProviderEvent::Transcript { item_id: item.into(), text: "Hi".into() });
        assert_eq!(conversation.step(said("item_1")), vec![Effect::Tell(Event::Transcript { item_id: "item_1".into(), text: "Hi".into() })]);
        assert!(conversation.step(said("item_0")).is_empty());
    }

    /// One thing that happens, from a small set of answers and items, so that they meet.
    fn any_input() -> impl Strategy<Value = Input> {
        let response = (0..3_u8).prop_map(|n| format!("r{n}"));
        prop_oneof![
            Just(event(ProviderEvent::SessionOpened)),
            Just(event(ProviderEvent::SessionReady)),
            Just(event(ProviderEvent::SpeechStarted)),
            Just(event(ProviderEvent::Interrupted)),
            Just(event(ProviderEvent::Error { code: None })),
            response.clone().prop_map(|r| event(ProviderEvent::ResponseStarted { response_id: r })),
            (response.clone(), 0..200_u64).prop_map(|(r, ms)| audio(&r, &format!("item_{r}"), ms)),
            response.clone().prop_map(|r| done(&r, Status::Completed)),
            (response, 0..400_u64).prop_map(|(r, ms)| played(&format!("item_{r}"), ms)),
            Just(Input::Audio(vec![0; 4])),
            Just(Input::Image(vec![0xff, 0xd8])),
            Just(Input::Interrupt),
            Just(Input::EndTurn),
            Just(Input::Stop),
        ]
    }

    proptest! {
        /// Whatever happens and in whatever order: only the settings go before they were taken,
        /// nothing goes after the stop, and no cut is past the audio that came for its item.
        #[test]
        fn nothing_goes_before_the_settings_or_after_the_stop(
            inputs in proptest::collection::vec(any_input(), 0..64),
            turns in prop_oneof![Just(TurnTaking::Service), Just(TurnTaking::App)],
        ) {
            let mut conversation = Conversation::new(turns);
            let mut was_ready = false;
            let mut stopped = false;
            let mut came_ms = std::collections::HashMap::<String, u64>::new();
            for input in inputs {
                if let Input::Provider(ProviderEvent::AudioDelta { item_id, pcm, .. }) = &input {
                    *came_ms.entry(item_id.clone()).or_default() += pcm.len() as u64 / BYTES_PER_MS;
                }
                stopped |= input == Input::Stop;
                let effects = conversation.step(input);
                if stopped {
                    prop_assert!(effects.is_empty(), "{effects:?} after the stop");
                }
                for command in sent(&effects) {
                    if !was_ready {
                        prop_assert_eq!(&command, &ProviderCommand::UpdateSession);
                    }
                    if let ProviderCommand::Truncate { item_id, played_ms } = &command {
                        prop_assert!(*played_ms <= came_ms.get(item_id).copied().unwrap_or(0));
                    }
                }
                was_ready |= conversation.ready();
            }
        }
    }

    #[test]
    fn gap_every_part_of_an_items_audio_counts() {
        let mut c = ready(TurnTaking::App);
        c.step(audio("r1", "item_1", 100));
        c.step(audio("r1", "item_1", 100));
        c.step(played("item_1", 150));
        assert_eq!(sent(&c.step(Input::Interrupt)), vec![ProviderCommand::CancelResponse { response_id: "r1".into() }, truncate("item_1", 150)]);
    }

    #[test]
    fn gap_a_second_item_has_its_own_count() {
        let mut c = ready(TurnTaking::App);
        c.step(audio("r1", "item_1", 300));
        c.step(played("item_1", 300));
        c.step(audio("r1", "item_2", 100));
        assert!(matches!(c.phase(), Phase::Answering(Answer { played_ms: 0, .. })));
        c.step(done("r1", Status::Completed));
        c.step(played("item_2", 100));
        assert_eq!(c.phase(), &Phase::Listening);
    }

    #[test]
    fn gap_an_answer_heard_before_its_end_is_told_ends_with_it() {
        let mut c = ready(TurnTaking::App);
        c.step(audio("r1", "item_1", 100));
        c.step(played("item_1", 100));
        assert!(matches!(c.phase(), Phase::Answering(_)));
        c.step(done("r1", Status::Completed));
        assert_eq!(c.phase(), &Phase::Listening);
    }

    #[test]
    fn gap_another_answer_replaces_one_without_cancelling_it() {
        for (start, first) in [(false, audio("r2", "item_2", 10)), (true, started("r2"))] {
            let mut c = ready(TurnTaking::App);
            c.step(audio("r1", "item_1", 600));
            c.step(played("item_1", 50));
            let effects = c.step(first);
            assert_eq!(effects[..2], [Effect::Tell(Event::StopPlayback), Effect::Send(truncate("item_1", 50))], "{start}");
            assert_eq!(effects.len(), 3);
        }
    }

    #[test]
    fn gap_an_answer_that_starts_without_an_id_takes_it_from_its_audio() {
        let mut c = ready(TurnTaking::App);
        c.step(started(""));
        c.step(audio("r1", "item_1", 10));
        assert_eq!(sent(&c.step(Input::Interrupt))[0], ProviderCommand::CancelResponse { response_id: "r1".into() });
    }

    #[test]
    fn a_cut_answer_whose_completion_arrives_late_is_reported_as_cancelled() {
        let mut c = ready(TurnTaking::Service);
        c.step(started("r1"));
        c.step(audio("r1", "item_1", 100));
        c.step(played("item_1", 100));
        assert!(!c.playing());
        c.step(Input::Interrupt);
        assert_eq!(c.step(done("r1", Status::Completed)), vec![Effect::Tell(Event::AnswerDone { status: Status::Cancelled })]);
        assert_eq!(c.step(done("r1", Status::Other)), vec![Effect::Tell(Event::AnswerDone { status: Status::Cancelled })]);
        assert_eq!(c.step(done("r1", Status::Incomplete)), vec![Effect::Tell(Event::AnswerDone { status: Status::Incomplete })]);
        assert_eq!(c.step(done("r1", Status::Failed)), vec![Effect::Tell(Event::AnswerDone { status: Status::Failed })]);
    }

    #[test]
    fn playing_tracks_whether_an_answer_still_has_unheard_audio() {
        let mut c = ready(TurnTaking::App);
        assert!(!c.playing());
        c.step(started("r1"));
        assert!(!c.playing());
        c.step(audio("r1", "item_1", 500));
        assert!(c.playing());
        c.step(done("r1", Status::Completed));
        assert!(c.playing());
        c.step(played("item_1", 200));
        assert!(c.playing());
        c.step(played("item_1", 500));
        assert!(!c.playing());
    }
}
