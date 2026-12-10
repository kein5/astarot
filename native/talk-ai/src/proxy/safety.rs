//! The checks on an answer before a word of it is spoken, and the limits on how often the
//! proxy answers (design sections 4.4 and 4.7, 3 and 4). A model's instructions can be talked
//! around; these cannot.
//!
//! - [`check_reply`]: at most two sentences and 120 characters in Japanese or 220 in other
//!   languages, cut at a sentence's end; no links, email addresses, phone numbers or postal
//!   codes; none of the blocked words.
//! - [`notice`]: the short spoken notice that an AI stand-in answers (★1 (a)).
//! - [`deferral`]: the fixed answer to a question after personal information (★9 (a)).
//! - [`Budget`]: answers per minute and per ten minutes.

use std::collections::VecDeque;

/// The longest answer in Japanese, in characters.
pub const MAX_CHARS_JAPANESE: usize = 120;
/// The longest answer in other languages, in characters.
pub const MAX_CHARS_OTHER: usize = 220;
/// The most sentences of an answer.
pub const MAX_SENTENCES: usize = 2;

/// Why an answer is not spoken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// Nothing left to say.
    Empty,
    /// Its first sentence alone is longer than the limit.
    TooLong,
    /// It has a link, an email address, a phone number or a postal code.
    Contact,
    /// It has one of the blocked words.
    Word,
}

impl Blocked {
    pub fn code(self) -> &'static str {
        match self {
            Blocked::Empty => "empty",
            Blocked::TooLong => "too_long",
            Blocked::Contact => "contact",
            Blocked::Word => "blocked_word",
        }
    }
}

/// Whether a text is Japanese: it has kana or kanji.
pub fn is_japanese(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ff66}'..='\u{ff9f}'))
}

/// The sentences of a text, each with its closing mark.
fn sentences(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        current.push(c);
        let ends = matches!(c, '。' | '！' | '？' | '!' | '?')
            || (c == '.' && chars.peek().is_none_or(|next| next.is_whitespace()));
        if ends {
            while let Some(&mark) = chars.peek() {
                if matches!(mark, '。' | '！' | '？' | '!' | '?' | '」' | '）' | ')' | '"') {
                    current.push(mark);
                    chars.next();
                } else {
                    break;
                }
            }
            found.push(current.trim().to_owned());
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        found.push(current.trim().to_owned());
    }
    found.retain(|sentence| !sentence.is_empty());
    found
}

/// Whether the text has a link, an email address, a phone number or a postal code.
pub fn has_contact(text: &str) -> bool {
    let lower: String = text
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            '＠' => '@',
            '．' => '.',
            'ー' | '－' | '‐' | '―' => '-',
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect();
    if lower.contains("http://") || lower.contains("https://") || lower.contains("www.") || lower.contains("://") {
        return true;
    }
    const DOMAINS: [&str; 12] = [".com", ".net", ".org", ".jp", ".io", ".gg", ".me", ".xyz", ".dev", ".app", ".ly", ".co"];
    let words = lower.split(|c: char| c.is_whitespace() || matches!(c, '、' | '。' | '「' | '」' | '(' | ')'));
    for word in words {
        // Any `@` with a name before it and a dotted host after it, not only the first: in
        // `@name@host.social` the first `@` has no name, the second has.
        if word.match_indices('@').any(|(at, _)| at > 0 && word[at..].contains('.')) {
            return true;
        }
        let word = word.trim_end_matches(['.', ',', '!', '?']);
        let hosted = |domain: &&str| {
            word.match_indices(*domain).any(|(at, _)| {
                at > 0 && word[at + domain.len()..].chars().next().is_none_or(|next| matches!(next, '/' | ':' | '?' | '#'))
            })
        };
        if DOMAINS.iter().any(hosted) {
            return true;
        }
    }
    // Digits run together with the separators a phone number or postal code uses.
    let mut digits = 0;
    let mut run = String::new();
    for c in lower.chars().chain(std::iter::once('\n')) {
        if c.is_ascii_digit() {
            digits += 1;
            run.push(c);
        } else if matches!(c, '-' | '(' | ')' | '+' | '.') || (c == ' ' && digits > 0 && run.ends_with(|d: char| d.is_ascii_digit())) {
            run.push(c);
        } else {
            let postal = run.trim_end().len() == 8 && run.as_bytes().get(3) == Some(&b'-') && digits == 7;
            if digits >= 10 || postal {
                return true;
            }
            digits = 0;
            run.clear();
        }
    }
    false
}

/// The answer as it may be spoken, or why it may not. `blocked_words` are matched without regard
/// to case; an empty one matches nothing.
pub fn check_reply(text: &str, blocked_words: &[String]) -> Result<String, Blocked> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Blocked::Empty);
    }
    screen(text, blocked_words)?;
    let limit = if is_japanese(text) { MAX_CHARS_JAPANESE } else { MAX_CHARS_OTHER };
    let mut answer = String::new();
    for sentence in sentences(text).into_iter().take(MAX_SENTENCES) {
        let joined = if answer.is_empty() {
            sentence.clone()
        } else if is_japanese(&sentence) {
            format!("{answer}{sentence}")
        } else {
            format!("{answer} {sentence}")
        };
        if joined.chars().count() > limit {
            break;
        }
        answer = joined;
    }
    if answer.is_empty() {
        return Err(Blocked::TooLong);
    }
    // What is spoken is checked too: joining the sentences can make a link or an address that the
    // text as written did not have, by putting a space in (`a.co!b` becomes `a.co! b`) or, in
    // Japanese, by taking one out (`? @.ー` becomes `?@.ー`).
    screen(&answer, blocked_words)?;
    Ok(answer)
}

/// The checks on a text's content: no contact and none of the blocked words.
fn screen(text: &str, blocked_words: &[String]) -> Result<(), Blocked> {
    if has_contact(text) {
        return Err(Blocked::Contact);
    }
    let lower = text.to_lowercase();
    if blocked_words.iter().map(|word| word.trim().to_lowercase()).any(|word| !word.is_empty() && lower.contains(&word)) {
        return Err(Blocked::Word);
    }
    Ok(())
}

/// The spoken notice put before the first answer of a conversation (★1 (a)): an AI answers for
/// the user. `name` is the user's first call name.
pub fn notice(japanese: bool, name: Option<&str>) -> String {
    match (japanese, name.map(str::trim).filter(|name| !name.is_empty())) {
        (true, Some(name)) => format!("{name}の代理のAIです。"),
        (true, None) => "代理のAIです。".to_owned(),
        (false, Some(name)) => format!("This is {name}'s AI stand-in."),
        (false, None) => "This is an AI stand-in.".to_owned(),
    }
}

/// The answer to a question after the user's personal information, and to anything the proxy
/// must not decide (★9 (a)): it cannot, ask the user.
pub fn deferral(japanese: bool) -> &'static str {
    if japanese {
        "ごめんなさい、それは代わりにはお答えできません。本人に直接聞いてください。"
    } else {
        "Sorry, I can't answer that for them. Please ask them directly."
    }
}

/// How many answers the proxy may start in a rolling minute and ten minutes (section 4.7, 4).
/// Times are milliseconds on the caller's monotonic clock.
#[derive(Clone, Debug)]
pub struct Budget {
    per_minute: usize,
    per_ten_minutes: usize,
    started: VecDeque<u64>,
}

const MINUTE: u64 = 60_000;
const TEN_MINUTES: u64 = 600_000;

impl Budget {
    pub fn new(per_minute: u32, per_ten_minutes: u32) -> Budget {
        Budget { per_minute: per_minute as usize, per_ten_minutes: per_ten_minutes as usize, started: VecDeque::new() }
    }

    fn forget(&mut self, now: u64) {
        while self.started.front().is_some_and(|at| now.saturating_sub(*at) >= TEN_MINUTES) {
            self.started.pop_front();
        }
    }

    /// Whether another answer may start at `now`.
    pub fn allows(&mut self, now: u64) -> bool {
        self.forget(now);
        let last_minute = self.started.iter().filter(|at| now.saturating_sub(**at) < MINUTE).count();
        last_minute < self.per_minute && self.started.len() < self.per_ten_minutes
    }

    /// An answer started at `now`.
    pub fn spend(&mut self, now: u64) {
        self.started.push_back(now);
    }

    /// The user reset the limits.
    pub fn reset(&mut self) {
        self.started.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn an_answer_is_cut_to_two_sentences_within_the_length() {
        assert_eq!(check_reply("  Mio is away. Back soon. Want to leave a message? ", &[]).unwrap(), "Mio is away. Back soon.");
        assert_eq!(check_reply("みおは席を外しています。すぐ戻ります！伝言しますか？", &[]).unwrap(), "みおは席を外しています。すぐ戻ります！");
        assert_eq!(check_reply("No mark at the end", &[]).unwrap(), "No mark at the end");
        // A second sentence that would pass the limit is left out.
        let long_second = format!("Mio is away. {}.", "a".repeat(MAX_CHARS_OTHER));
        assert_eq!(check_reply(&long_second, &[]).unwrap(), "Mio is away.");
        // A first sentence past the limit is not spoken at all.
        assert_eq!(check_reply(&"あ".repeat(MAX_CHARS_JAPANESE + 1), &[]), Err(Blocked::TooLong));
        assert_eq!(check_reply(&"a".repeat(MAX_CHARS_OTHER), &[]).unwrap().len(), MAX_CHARS_OTHER);
        assert_eq!(check_reply("   ", &[]), Err(Blocked::Empty));
        // Version numbers and decimals are not sentence ends.
        assert_eq!(check_reply("It is 3.5 metres. Yes.", &[]).unwrap(), "It is 3.5 metres. Yes.");
    }

    // CT-34 (docs/spec/contracts.md): links, addresses, phone numbers and postal codes are refused.
    #[test]
    fn links_addresses_and_numbers_are_never_spoken() {
        for contact in [
            "See https://example.com",
            "go to www.example.org now",
            "join discord.gg/abc",
            "mail mio@example.com",
            "call 090-1234-5678",
            "call ０９０１２３４５６７８",
            "+81 90 1234 5678",
            "〒123-4567",
            "it's at example.jp.",
        ] {
            assert_eq!(check_reply(contact, &[]), Err(Blocked::Contact), "{contact}");
        }
        for fine in ["Back at 9.", "I have 3 cats and 12 dogs.", "みおは10分くらいで戻ります。", "e.g. later", "Mio said hi."] {
            assert!(check_reply(fine, &[]).is_ok(), "{fine}");
        }
    }

    #[test]
    fn blocked_words_stop_the_answer() {
        let words = vec!["Secret".to_owned(), "  ".to_owned()];
        assert_eq!(check_reply("That is a secret.", &words), Err(Blocked::Word));
        assert!(check_reply("That is fine.", &words).is_ok());
    }

    #[test]
    fn the_notice_and_the_deferral_follow_the_language() {
        assert_eq!(notice(true, Some("みお")), "みおの代理のAIです。");
        assert_eq!(notice(false, Some("Mio")), "This is Mio's AI stand-in.");
        assert_eq!(notice(false, Some("  ")), "This is an AI stand-in.");
        assert_eq!(notice(true, None), "代理のAIです。");
        assert!(is_japanese(deferral(true)) && !is_japanese(deferral(false)));
        // The fixed answers pass the checks themselves.
        assert_eq!(check_reply(deferral(true), &[]).unwrap(), deferral(true));
        assert_eq!(check_reply(deferral(false), &[]).unwrap(), deferral(false));
    }

    #[test]
    fn the_budget_rolls_over_a_minute_and_ten_minutes() {
        let mut budget = Budget::new(2, 3);
        assert!(budget.allows(0));
        budget.spend(0);
        budget.spend(1_000);
        assert!(!budget.allows(59_999), "two in the last minute");
        assert!(budget.allows(60_000));
        budget.spend(60_000);
        assert!(!budget.allows(200_000), "three in ten minutes");
        assert!(budget.allows(600_000), "the first aged out");
        budget.reset();
        assert!(budget.allows(600_001));
    }

    /// Found by `what_passes_is_bounded` in the CI of #1613: `@?0@.` passed as written, because
    /// only its first `@` (with no name before it) was looked at, and was spoken as `@? 0@.`,
    /// where `0@.` is an address.
    #[test]
    fn an_address_after_another_at_sign_or_made_by_the_join_is_not_spoken() {
        for contact in ["@?0@.", "@someone@mastodon.social", "write to @desk@example.social"] {
            assert!(has_contact(contact), "{contact}");
            assert_eq!(check_reply(contact, &[]), Err(Blocked::Contact), "{contact}");
        }
        // No contact as written, but one as spoken: the join puts a space in (the domain no
        // longer runs on into a word) or, in Japanese, takes one out (`?` becomes the name).
        for joined in ["a.co!b", "? @.ー", "a@? ー."] {
            assert!(!has_contact(joined), "{joined}");
            assert_eq!(check_reply(joined, &[]), Err(Blocked::Contact), "{joined}");
        }
        // An `@` with nothing dotted after it is still fine.
        for fine in ["@everyone hi", "meet @ 9", "a@b"] {
            assert!(!has_contact(fine), "{fine}");
        }
    }

    proptest! {
        /// Whatever the model writes, what may be spoken is short and has no contact.
        #[test]
        fn what_passes_is_bounded(text in "\\PC{0,400}") {
            if let Ok(answer) = check_reply(&text, &[]) {
                let limit = if is_japanese(&text) { MAX_CHARS_JAPANESE } else { MAX_CHARS_OTHER };
                prop_assert!(answer.chars().count() <= limit);
                prop_assert!(!answer.trim().is_empty());
                prop_assert!(!has_contact(&answer));
            }
        }

        /// The same, from the characters links, addresses and numbers are made of, which the
        /// general text above seldom puts together.
        #[test]
        fn what_passes_is_bounded_near_contacts(text in "[a-z0-9@.,!?:/()+# 。、ー-]{0,60}") {
            if let Ok(answer) = check_reply(&text, &[]) {
                prop_assert!(!has_contact(&answer), "{answer:?}");
            }
        }

        /// No minute holds more answers than the budget allows.
        #[test]
        fn the_budget_holds(times in proptest::collection::vec(0_u64..5_000, 0..80)) {
            let mut budget = Budget::new(6, 30);
            let mut now = 0;
            let mut spent = Vec::new();
            for step in times {
                now += step;
                if budget.allows(now) {
                    budget.spend(now);
                    spent.push(now);
                }
            }
            for &at in &spent {
                prop_assert!(spent.iter().filter(|t| **t >= at && **t < at + 60_000).count() <= 6);
                prop_assert!(spent.iter().filter(|t| **t >= at && **t < at + 600_000).count() <= 30);
            }
        }
    }
}
