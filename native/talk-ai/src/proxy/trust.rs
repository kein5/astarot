//! Whether something heard nearby may reach the proxy at all (#1561, design section 4.7, 1).
//!
//! The proxy answers without asking the user, so it must not answer what nobody said, nor itself.
//! Two layers stand between the recognition and the proxy:
//!
//! - [`screen`] looks at a transcript alone. It refuses one with too little voice in it, one with
//!   no words, one character said over and over (a recognition loop), and one made mostly of the
//!   vocabulary hint the recognition was given (`VRChat用語: …`), which a recognition can write
//!   out when it heard silence (#1508). The recognition's own filter of the hint (#1508) comes
//!   first; this is the proxy's second line. How much voice there was is what the core measured
//!   of a realtime final's sound, as it measures a microphone final's to hold back noise (#1516);
//!   the listening captions themselves are not judged.
//! - [`EchoGuard`] remembers the proxy's last answers. While one plays, and for
//!   [`ECHO_TAIL_MS`] after it, nothing heard is taken; and a transcript that is mostly an answer
//!   the proxy said is refused at any time, so that another player's open microphone cannot
//!   bring an answer back as something to answer.
//!
//! A refusal is a fixed code ([`Refusal::code`]); the transcript is never part of it.

use std::collections::{HashSet, VecDeque};

/// The least voice a transcript must come from, when the recognition says how much there was.
///
/// The shortest replies such as 「はい」, 「ええ」 and 「うん」 had 260 to 280 ms of voice when they
/// played loud, and less when they played quieter. 350 ms (#1561) refused about one in ten of the
/// replies that the speech detection passed (#1822). At 200 ms none of them was refused, and in
/// the same evaluation the noise that reached the proxy grew by one run in 160 (a 「は」 with
/// 320 ms of sound, which 300 ms takes too). A burst of noise shorter than 200 ms is still refused.
pub const MIN_VOICED_MS: u64 = 200;
/// The share of a transcript's words that, found in the vocabulary hint, makes it the hint.
pub const HINT_OVERLAP: f64 = 0.40;
/// How long after an answer stopped playing nothing heard is taken: the room's echo of it, and
/// the listening device's own delay.
pub const ECHO_TAIL_MS: u64 = 400;
/// The share of a transcript's character trigrams that, found in one of the proxy's last answers,
/// makes it that answer coming back.
pub const ECHO_SIMILARITY: f64 = 0.70;
/// How many of the proxy's answers [`EchoGuard`] keeps.
pub const ECHO_MEMORY: usize = 2;

/// Why something heard does not reach the proxy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Less voice than [`MIN_VOICED_MS`].
    TooShort,
    /// Only spaces and punctuation.
    Blank,
    /// One character, over and over.
    Repetition,
    /// Mostly the vocabulary hint the recognition was given.
    VocabularyHint,
    /// Heard while an answer played, or within [`ECHO_TAIL_MS`] after it.
    PlaybackTail,
    /// Mostly one of the proxy's own last answers.
    SelfEcho,
}

impl Refusal {
    /// A fixed code for counts and diagnostics.
    pub fn code(self) -> &'static str {
        match self {
            Refusal::TooShort => "too_short",
            Refusal::Blank => "blank",
            Refusal::Repetition => "repetition",
            Refusal::VocabularyHint => "vocabulary_hint",
            Refusal::PlaybackTail => "playback_tail",
            Refusal::SelfEcho => "self_echo",
        }
    }
}

/// Whether a transcript, by itself, may reach the proxy. `voiced_ms` is how much voice it came
/// from, when the recognition knows; `hint` is the vocabulary hint the recognition was given
/// (`speechcpp::prompt_text`), or empty when it had none.
pub fn screen(text: &str, voiced_ms: Option<u64>, hint: &str) -> Result<(), Refusal> {
    if voiced_ms.is_some_and(|ms| ms < MIN_VOICED_MS) {
        return Err(Refusal::TooShort);
    }
    let letters = normalized(text);
    if letters.is_empty() {
        return Err(Refusal::Blank);
    }
    if is_repetition(&letters) {
        return Err(Refusal::Repetition);
    }
    if hint_overlap(text, hint) >= HINT_OVERLAP {
        return Err(Refusal::VocabularyHint);
    }
    Ok(())
}

/// The letters of a text: lower case, without spaces, punctuation and symbols.
fn normalized(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// One character three times or more, and nothing else.
fn is_repetition(letters: &[char]) -> bool {
    letters.len() >= 3 && letters.iter().all(|c| *c == letters[0])
}

/// The words of a text, split at spaces, punctuation and symbols, in lower case.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The share of a transcript's words that are in the hint. A word counts when the hint, without
/// its separators, contains it: a recognition that writes the hint out may drop the commas
/// between the terms and run them together. A word of one character counts only as a whole
/// term of the hint.
pub fn hint_overlap(text: &str, hint: &str) -> f64 {
    let heard = words(text);
    if heard.is_empty() || hint.trim().is_empty() {
        return 0.0;
    }
    let terms: HashSet<String> = words(hint).into_iter().collect();
    let joined: String = normalized(hint).into_iter().collect();
    let found = heard
        .iter()
        .filter(|word| terms.contains(*word) || (word.chars().count() >= 2 && joined.contains(word.as_str())))
        .count();
    found as f64 / heard.len() as f64
}

/// The character trigrams of a text's letters.
fn trigrams(letters: &[char]) -> HashSet<[char; 3]> {
    letters.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

/// How much of what was heard is in what the proxy said: the share of the heard letters'
/// trigrams found in the said ones, from 0 to 1. A cut-off echo of a long answer is still all
/// in it. Heard text too short for a trigram is in it when the said letters contain it.
pub fn similarity(heard: &str, said: &str) -> f64 {
    let (heard, said) = (normalized(heard), normalized(said));
    if heard.is_empty() || said.is_empty() {
        return 0.0;
    }
    let heard_grams = trigrams(&heard);
    if heard_grams.is_empty() {
        let contained = said.windows(heard.len()).any(|window| window == heard.as_slice());
        return if contained { 1.0 } else { 0.0 };
    }
    let said_grams = trigrams(&said);
    heard_grams.iter().filter(|gram| said_grams.contains(*gram)).count() as f64 / heard_grams.len() as f64
}

/// What the proxy said and when its voice stopped, to keep it from answering itself.
///
/// Times are milliseconds on one monotonic clock of the caller's.
#[derive(Clone, Debug, Default)]
pub struct EchoGuard {
    /// The last [`ECHO_MEMORY`] answers that started playing, the newest last.
    said: VecDeque<String>,
    playing: bool,
    /// When the last answer stopped playing.
    stopped_at: Option<u64>,
}

impl EchoGuard {
    pub fn new() -> EchoGuard {
        EchoGuard::default()
    }

    /// An answer starts playing into the virtual microphone.
    pub fn playback_started(&mut self, answer: &str) {
        if self.said.len() == ECHO_MEMORY {
            self.said.pop_front();
        }
        self.said.push_back(answer.to_owned());
        self.playing = true;
    }

    /// The answer stopped playing, played out or cut, at `now`.
    pub fn playback_ended(&mut self, now: u64) {
        if self.playing {
            self.playing = false;
            self.stopped_at = Some(now);
        }
    }

    /// Whether an answer plays, or stopped less than [`ECHO_TAIL_MS`] before `now`.
    pub fn gated(&self, now: u64) -> bool {
        self.playing || self.stopped_at.is_some_and(|at| now.saturating_sub(at) < ECHO_TAIL_MS)
    }

    /// Whether a transcript that arrived at `now` may reach the proxy.
    pub fn check(&self, text: &str, now: u64) -> Result<(), Refusal> {
        if self.gated(now) {
            return Err(Refusal::PlaybackTail);
        }
        if self.said.iter().any(|said| similarity(text, said) >= ECHO_SIMILARITY) {
            return Err(Refusal::SelfEcho);
        }
        Ok(())
    }

    /// Forget every answer: the session ended.
    pub fn clear(&mut self) {
        *self = EchoGuard::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const HINT: &str = "VRChat用語: インスタンス、アバター、ワールド、フレンド、ミュート";

    // CT-34 (docs/spec/contracts.md): text with no words and sound too short are dropped.
    #[test]
    fn silence_and_noise_never_reach_the_proxy() {
        for blank in ["", "   ", "。", "、、、", "...", "!?", " ・ ", "♪"] {
            assert_eq!(screen(blank, None, HINT), Err(Refusal::Blank), "{blank:?}");
        }
        // A short burst of noise that the recognition still wrote something for (#1516).
        assert_eq!(screen("あ", Some(120), HINT), Err(Refusal::TooShort));
        assert_eq!(screen("hello there", Some(MIN_VOICED_MS - 1), ""), Err(Refusal::TooShort));
        assert_eq!(screen("hello there", Some(MIN_VOICED_MS), ""), Ok(()));
        // Without a length from the recognition the text decides.
        assert_eq!(screen("hello there", None, ""), Ok(()));
    }

    #[test]
    fn a_short_reply_has_enough_voice() {
        // #1822: read by speech synthesis and measured as the core measures a listening final, the
        // shortest 「はい」 and 「ええ」 had 280 ms of voice, and the shortest 「うん」 260 ms.
        for (reply, voiced) in [("はい", 280), ("ええ", 280), ("うん", 260)] {
            assert_eq!(screen(reply, Some(voiced), ""), Ok(()), "{reply}");
        }
    }

    // CT-34 (docs/spec/contracts.md): one character said over and over is dropped.
    #[test]
    fn a_recognition_loop_of_one_character_is_refused() {
        for looped in ["ああああああ", "ん、ん、ん、ん", "AAAA", "aaa", "ーーーー"] {
            let letters = normalized(looped);
            if letters.is_empty() {
                assert_eq!(screen(looped, None, ""), Err(Refusal::Blank), "{looped}");
            } else {
                assert_eq!(screen(looped, None, ""), Err(Refusal::Repetition), "{looped}");
            }
        }
        // Two characters, or more than one character, are words.
        for word in ["はい", "うん", "aab", "ハハハハ笑"] {
            assert_eq!(screen(word, None, ""), Ok(()), "{word}");
        }
    }

    // CT-34 (docs/spec/contracts.md): the vocabulary hint written out is dropped.
    #[test]
    fn the_vocabulary_hint_written_out_for_silence_is_refused() {
        // #1508: Qwen3-ASR gave back its own hint when nobody spoke.
        for echoed in [
            HINT,
            "VRChat用語 インスタンス アバター",
            "VRChat用語、インスタンス、アバター、それでね",
            "VRChat用語インスタンスアバター",
            "インスタンス、アバター",
        ] {
            assert_eq!(screen(echoed, None, HINT), Err(Refusal::VocabularyHint), "{echoed}");
        }
        // A sentence that uses a term is still speech.
        for said in ["みおさん、インスタンスに行こう", "Mio, nice avatar today", "アバター変えた？", "みおちゃん、アバター、すごい"] {
            assert_eq!(screen(said, None, HINT), Ok(()), "{said}");
        }
        // No hint, no overlap.
        assert_eq!(screen("インスタンス、アバター", None, ""), Ok(()));
    }

    #[test]
    fn the_overlap_counts_words_found_in_the_hint() {
        assert_eq!(hint_overlap("", HINT), 0.0);
        assert_eq!(hint_overlap("インスタンス", ""), 0.0);
        assert_eq!(hint_overlap("インスタンス", HINT), 1.0);
        assert!((hint_overlap("インスタンス、それ、あれ", HINT) - 1.0 / 3.0).abs() < 1e-9);
        // One letter of the hint alone is not a term of it.
        assert_eq!(hint_overlap("ス", HINT), 0.0);
        assert_eq!(hint_overlap("a", "VRChat用語: a"), 1.0);
    }

    #[test]
    fn an_echo_is_measured_against_what_was_said() {
        let said = "こんにちは、みおは少し席を外しています。戻ったら伝えますね。";
        assert_eq!(similarity(said, said), 1.0);
        // The listening device picked up part of the answer.
        assert!(similarity("みおは少し席を外しています", said) >= ECHO_SIMILARITY);
        assert!(similarity("Mio stepped away", "Hi, Mio stepped away for a bit.") >= ECHO_SIMILARITY);
        // Someone answering it is not an echo.
        assert!(similarity("そうなんだ、じゃあまたあとで来るね", said) < ECHO_SIMILARITY);
        // Too short for a trigram: contained or not.
        assert_eq!(similarity("みお", said), 1.0);
        assert_eq!(similarity("ねこ", said), 0.0);
        assert_eq!(similarity("", said), 0.0);
        assert_eq!(similarity("みお", ""), 0.0);
    }

    // CT-34 (docs/spec/contracts.md): what arrives while it speaks or just after is dropped.
    #[test]
    fn nothing_heard_is_taken_while_an_answer_plays_and_just_after() {
        let mut guard = EchoGuard::new();
        assert_eq!(guard.check("Mio, are you there?", 0), Ok(()));
        guard.playback_started("Mio stepped away for a bit.");
        assert_eq!(guard.check("anything at all", 100), Err(Refusal::PlaybackTail));
        guard.playback_ended(1_000);
        assert_eq!(guard.check("anything at all", 1_000 + ECHO_TAIL_MS - 1), Err(Refusal::PlaybackTail));
        assert_eq!(guard.check("anything at all", 1_000 + ECHO_TAIL_MS), Ok(()));
        // An end with nothing playing changes nothing.
        guard.playback_ended(5_000);
        assert_eq!(guard.check("anything at all", 5_000), Ok(()));
    }

    // CT-34 (docs/spec/contracts.md): its own recent answers heard again are dropped.
    #[test]
    fn an_answer_coming_back_through_an_open_microphone_is_refused() {
        let mut guard = EchoGuard::new();
        guard.playback_started("Hi, Mio stepped away for a bit. I can pass on a message.");
        guard.playback_ended(0);
        guard.playback_started("Sorry, I cannot arrange plans for Mio.");
        guard.playback_ended(10_000);
        let later = 60_000;
        // Both of the last two answers are remembered.
        assert_eq!(guard.check("Mio stepped away for a bit", later), Err(Refusal::SelfEcho));
        assert_eq!(guard.check("I cannot arrange plans", later), Err(Refusal::SelfEcho));
        assert_eq!(guard.check("Okay, tell Mio I said hi", later), Ok(()));
        // A third answer pushes the first out.
        guard.playback_started("Thanks, I will pass that on.");
        guard.playback_ended(20_000);
        assert_eq!(guard.check("Mio stepped away for a bit", later), Ok(()));
        assert_eq!(guard.check("I will pass that on", later), Err(Refusal::SelfEcho));
        guard.clear();
        assert_eq!(guard.check("I will pass that on", later), Ok(()));
    }

    #[test]
    fn every_refusal_has_its_own_code() {
        let all = [
            Refusal::TooShort,
            Refusal::Blank,
            Refusal::Repetition,
            Refusal::VocabularyHint,
            Refusal::PlaybackTail,
            Refusal::SelfEcho,
        ];
        let codes: HashSet<&str> = all.iter().map(|refusal| refusal.code()).collect();
        assert_eq!(codes.len(), all.len());
        assert!(codes.iter().all(|code| code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')));
    }

    proptest! {
        /// The measures stay between 0 and 1 whatever the text, and an answer heard back whole
        /// is always an echo.
        #[test]
        fn the_measures_are_shares(heard in "\\PC{0,40}", said in "\\PC{0,40}") {
            let overlap = hint_overlap(&heard, &said);
            prop_assert!((0.0..=1.0).contains(&overlap));
            let measured = similarity(&heard, &said);
            prop_assert!((0.0..=1.0).contains(&measured));
            if !normalized(&said).is_empty() {
                prop_assert_eq!(similarity(&said, &said), 1.0);
            }
        }

        /// Nothing heard while an answer plays reaches the proxy.
        #[test]
        fn the_playback_gate_holds_whatever_is_heard(text in "\\PC{0,40}", at in 0_u64..10_000) {
            let mut guard = EchoGuard::new();
            guard.playback_started("hello");
            prop_assert_eq!(guard.check(&text, at), Err(Refusal::PlaybackTail));
        }
    }
}
