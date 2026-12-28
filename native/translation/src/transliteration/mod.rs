//! Kana and romaji readings of Japanese text (`src-python/models/transliteration/`).
//!
//! The readings come from a morphological analyzer: Python used SudachiPy with SudachiDict
//! full in split mode C, and the Rust side uses sudachi.rs the same way (module `sudachi`, feature `sudachi`). The
//! analyzer is a [`Tokenizer`] given from outside, so tests can give fixed morphemes. Everything
//! after it is here and matches Python: the split of a word's reading over its kanji and kana,
//! the context rule for 何, katakana to hiragana and to Hepburn.

mod hepburn;
#[cfg(feature = "sudachi")]
pub mod sudachi;

pub use hepburn::katakana_to_hepburn;

/// One morpheme as the analyzer gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Morpheme {
    pub surface: String,
    /// The reading in katakana (`reading_form`).
    pub reading: String,
    /// The first part-of-speech field (`part_of_speech()[0]`), e.g. `名詞` or `補助記号`.
    pub part_of_speech: String,
}

/// The analyzer could not run (no dictionary, or it failed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unavailable;

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("transliteration_unavailable")
    }
}

impl std::error::Error for Unavailable {}

/// A morphological analyzer with readings.
pub trait Tokenizer: Send + Sync {
    fn tokenize(&self, text: &str) -> Result<Vec<Morpheme>, Unavailable>;

    /// Why [`Tokenizer::tokenize`] gave [`Unavailable`], for the process log (a file name,
    /// never any text).
    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

/// An analyzer that never runs: no readings.
pub struct NoDictionary;

impl Tokenizer for NoDictionary {
    fn tokenize(&self, _text: &str) -> Result<Vec<Morpheme>, Unavailable> {
        Err(Unavailable)
    }
}

/// The reading of one part of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub orig: String,
    pub kana: String,
    pub hira: String,
    pub hepburn: String,
}

fn is_kanji(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
}

/// Katakana to hiragana (`kata_to_hira`): ァ to ン move down; the rest stays.
pub fn kata_to_hira(text: &str) -> String {
    text.chars()
        .map(|c| if ('ァ'..='ン').contains(&c) { char::from_u32(c as u32 - 0x60).unwrap_or(c) } else { c })
        .collect()
}

fn reading(orig: String, kana: String, use_macron: bool) -> Reading {
    let hira = kata_to_hira(&kana);
    let hepburn = katakana_to_hepburn(&kana, use_macron);
    Reading { orig, kana, hira, hepburn }
}

/// Splits a word and its reading over its kanji and non-kanji blocks
/// (`split_kanji_okurigana`): each block first gets as many kana as it has characters, extra
/// kana go to the kanji blocks left to right and then to every block in turn, and a short
/// reading is taken back from the right.
pub fn split_kanji_okurigana(surface: &str, reading_kana: &str, use_macron: bool) -> Vec<Reading> {
    let mut blocks: Vec<(bool, String)> = Vec::new();
    for c in surface.chars() {
        let kanji = is_kanji(c);
        match blocks.last_mut() {
            Some((last, text)) if *last == kanji => text.push(c),
            _ => blocks.push((kanji, c.to_string())),
        }
    }
    let kana: Vec<char> = reading_kana.chars().collect();
    let mut allocs: Vec<usize> = blocks.iter().map(|(_, part)| part.chars().count()).collect();
    let mut remaining = kana.len() as i64 - allocs.iter().sum::<usize>() as i64;
    if remaining > 0 {
        for (at, (kanji, _)) in blocks.iter().enumerate() {
            if remaining <= 0 {
                break;
            }
            if *kanji {
                allocs[at] += 1;
                remaining -= 1;
            }
        }
        let mut at = 0;
        while remaining > 0 && !blocks.is_empty() {
            allocs[at] += 1;
            remaining -= 1;
            at = (at + 1) % blocks.len();
        }
    }
    if remaining < 0 {
        let mut need = -remaining;
        let mut at = blocks.len() as i64 - 1;
        while need > 0 && at >= 0 {
            let index = at as usize;
            let take = if allocs[index] > 1 { (allocs[index] as i64 - 1).min(need) } else { 0 };
            allocs[index] -= take as usize;
            need -= take;
            at -= 1;
        }
    }
    let mut position = 0;
    let mut out = Vec::new();
    for ((_, part), count) in blocks.into_iter().zip(allocs) {
        let start = position.min(kana.len());
        let end = (position + count).min(kana.len());
        position += count;
        out.push(reading(part, kana[start..end].iter().collect(), use_macron));
    }
    out
}

/// The context rules (`transliteration_context_rules.DEFAULT_RULES`): 何 reads ナン before a
/// part starting with タ, チ, ツ, テ, ト, ダ, ヂ, ヅ, デ, ド, ナ, ニ, ヌ, ネ or ノ, else ナニ. The
/// rule rewrites `kana` and clears `hira` and `hepburn` until they are worked out again.
pub fn apply_context_rules(results: &mut [Reading]) {
    const NAN_BEFORE: &str = "タチツテトダヂヅデドナニヌネノ";
    for at in 0..results.len() {
        if results[at].orig != "何" {
            continue;
        }
        let neighbor = results[at + 1..].iter().find(|r| !r.orig.is_empty());
        let condition = match neighbor {
            Some(next) if !next.kana.is_empty() => next.kana.chars().next().is_some_and(|c| NAN_BEFORE.contains(c)),
            Some(next) => {
                next.orig.chars().next().is_some_and(|c| ('ァ'..='ン').contains(&c) && NAN_BEFORE.contains(c))
            }
            None => false,
        };
        let entry = &mut results[at];
        entry.kana = if condition { "ナン" } else { "ナニ" }.to_string();
        entry.hira.clear();
        entry.hepburn.clear();
    }
}

/// The readings of a text (`Transliterator.analyze`).
pub fn analyze(tokenizer: &dyn Tokenizer, text: &str, use_macron: bool) -> Result<Vec<Reading>, Unavailable> {
    let mut results = Vec::new();
    for morpheme in tokenizer.tokenize(text)? {
        let surface = morpheme.surface;
        let kana = morpheme.reading;
        if ["記号", "補助記号", "空白"].contains(&morpheme.part_of_speech.as_str()) {
            results.push(Reading { orig: surface.clone(), kana: surface.clone(), hira: surface.clone(), hepburn: surface });
        } else if surface == kana || surface.chars().count() == 1 {
            results.push(reading(surface, kana, use_macron));
        } else {
            results.extend(split_kanji_okurigana(&surface, &kana, use_macron));
        }
    }
    apply_context_rules(&mut results);
    for entry in &mut results {
        // Only context rules clear a completed reading. Keep literal symbols and spaces intact.
        if entry.hira.is_empty() && !entry.kana.is_empty() {
            entry.hira = kata_to_hira(&entry.kana);
            entry.hepburn = katakana_to_hepburn(&entry.kana, use_macron);
        }
    }
    Ok(results)
}

/// What the message pipeline sends (`Model.convertMessageToTransliteration`): `orig`, with
/// `hira` and `hepburn` when asked for, as JSON objects in that order.
pub fn convert(
    tokenizer: &dyn Tokenizer,
    text: &str,
    hiragana: bool,
    romaji: bool,
) -> Result<Vec<serde_json::Value>, Unavailable> {
    if !hiragana && !romaji {
        return Ok(Vec::new());
    }
    let readings = analyze(tokenizer, text, false)?;
    Ok(readings
        .into_iter()
        .map(|r| {
            let mut object = serde_json::Map::new();
            object.insert("orig".into(), r.orig.into());
            if hiragana {
                object.insert("hira".into(), r.hira.into());
            }
            if romaji {
                object.insert("hepburn".into(), r.hepburn.into());
            }
            serde_json::Value::Object(object)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Morphemes as SudachiDict full gives them, written out by hand for the tests.
    struct Fixed(Vec<(&'static str, &'static str, &'static str)>);

    impl Tokenizer for Fixed {
        fn tokenize(&self, _text: &str) -> Result<Vec<Morpheme>, Unavailable> {
            Ok(self
                .0
                .iter()
                .map(|(s, r, p)| Morpheme {
                    surface: s.to_string(),
                    reading: r.to_string(),
                    part_of_speech: p.to_string(),
                })
                .collect())
        }
    }

    fn row(r: &Reading) -> (&str, &str, &str) {
        (r.orig.as_str(), r.hira.as_str(), r.hepburn.as_str())
    }

    #[test]
    fn readings_split_over_kanji_and_okurigana() {
        let parts = split_kanji_okurigana("美しい", "ウツクシイ", false);
        assert_eq!(parts.iter().map(row).collect::<Vec<_>>(), [("美", "うつく", "utsuku"), ("しい", "しい", "shii")]);
        let parts = split_kanji_okurigana("取り敢えず", "トリアエズ", false);
        assert_eq!(
            parts.iter().map(row).collect::<Vec<_>>(),
            [("取", "と", "to"), ("り", "り", "ri"), ("敢", "あ", "a"), ("えず", "えず", "ezu")]
        );
        // A reading shorter than the word is taken back from the right.
        let parts = split_kanji_okurigana("東京都", "ト", false);
        assert_eq!(parts[0].kana, "ト");
        // Extra kana beyond the kanji blocks go round every block.
        let parts = split_kanji_okurigana("今日は", "キョウハハ", false);
        assert_eq!(parts.iter().map(|p| p.kana.as_str()).collect::<Vec<_>>(), ["キョウハ", "ハ"]);
    }

    #[test]
    fn readings_shorter_or_longer_than_the_word_split_as_in_python() {
        // The expected splits are the Python function's output for the same words.
        let kana = |surface: &str, reading: &str| {
            split_kanji_okurigana(surface, reading, false).into_iter().map(|p| p.kana).collect::<Vec<_>>()
        };
        // Short: a block of one kana keeps it; the kana come off the blocks to its left.
        assert_eq!(kana("東京の", "トノ"), ["ト", "ノ"]);
        assert_eq!(kana("美しい", "ウツ"), ["ウ", "ツ"]);
        // Every block keeps at least one kana's share, even when the reading runs out first.
        assert_eq!(kana("東京の", "ノ"), ["ノ", ""]);
        // Once enough has come off the right, the blocks to the left keep theirs.
        assert_eq!(kana("東京の京都", "トウノキ"), ["トウ", "ノ", "キ"]);
        // Long: the kanji blocks take one more each, then every block in turn from the left.
        assert_eq!(kana("取り敢えず", "トリアエズアイ"), ["トリ", "ア", "エズ", "アイ"]);
        assert_eq!(kana("取り敢えず", "トリアエズアイウ"), ["トリア", "エ", "ズア", "イウ"]);
        assert_eq!(kana("取り敢えず", "トリアエズアイウエ"), ["トリア", "エズ", "アイ", "ウエ"]);
    }

    #[test]
    fn single_extra_kana_goes_only_to_the_first_kanji_block() {
        let kana: Vec<String> = split_kanji_okurigana("取り敢えず", "トリアエズア", false)
            .into_iter()
            .map(|p| p.kana)
            .collect();
        assert_eq!(kana, ["トリ", "ア", "エ", "ズア"]);
    }

    #[test]
    fn a_next_part_without_a_reading_is_judged_by_its_own_katakana() {
        // The expected readings are the Python rule's for the same parts.
        let part = |orig: &str, kana: &str| Reading {
            orig: orig.into(),
            kana: kana.into(),
            hira: "x".into(),
            hepburn: "x".into(),
        };
        for (next, expected) in
            [(part("デ", ""), "ナン"), (part("カ", ""), "ナニ"), (part("で", ""), "ナニ"), (part("ダ", "カ"), "ナニ")]
        {
            let label = format!("{next:?}");
            let mut results = [part("何", "ナニ"), next];
            apply_context_rules(&mut results);
            assert_eq!(results[0].kana, expected, "{label}");
            assert_eq!((results[0].hira.as_str(), results[0].hepburn.as_str()), ("", ""), "{label}");
        }
        // A part with no surface is passed over.
        let mut results = [part("何", "ナン"), part("", "ノ")];
        apply_context_rules(&mut results);
        assert_eq!(results[0].kana, "ナニ");
    }

    #[test]
    fn the_unavailable_analyzer_reads_as_its_code_and_gives_no_reason() {
        assert_eq!(Unavailable.to_string(), "transliteration_unavailable");
        assert_eq!(NoDictionary.unavailable_reason(), None);
    }

    #[test]
    fn nan_or_nani_follows_the_next_part() {
        let tokenizer = Fixed(vec![("何", "ナニ", "代名詞"), ("色", "イロ", "名詞"), ("です", "デス", "助動詞")]);
        let readings = analyze(&tokenizer, "", false).unwrap();
        assert_eq!(row(&readings[0]), ("何", "なに", "nani"));
        let tokenizer = Fixed(vec![("何", "ナニ", "代名詞"), ("です", "デス", "助動詞"), ("か", "カ", "助詞")]);
        let readings = analyze(&tokenizer, "", false).unwrap();
        assert_eq!(row(&readings[0]), ("何", "なん", "nan"));
        // The last part has no next part.
        let tokenizer = Fixed(vec![("何", "ナン", "代名詞")]);
        assert_eq!(row(&analyze(&tokenizer, "", false).unwrap()[0]), ("何", "なに", "nani"));
    }

    #[test]
    fn symbols_keep_their_surface_and_romaji_is_recomputed() {
        let tokenizer =
            Fixed(vec![("ラーメン", "ラーメン", "名詞"), ("！", "キゴウ", "補助記号"), ("ID", "ID", "名詞")]);
        let readings = analyze(&tokenizer, "", false).unwrap();
        assert_eq!(row(&readings[0]), ("ラーメン", "らーめん", "raamen"));
        assert_eq!(row(&readings[1]), ("！", "！", "！"));
        // A surface that is its own reading still goes through the conversion (lower-cased).
        assert_eq!(row(&readings[2]), ("ID", "ID", "id"));
    }

    #[test]
    fn spaces_and_hyphens_keep_their_spelling_between_words() {
        let tokenizer = Fixed(vec![(" ", "スペース", "空白"), ("-", "ハイフン", "記号"), ("カ", "カ", "名詞")]);
        let readings = analyze(&tokenizer, "", false).unwrap();
        assert_eq!(row(&readings[0]), (" ", " ", " "));
        assert_eq!(row(&readings[1]), ("-", "-", "-"));
        assert_eq!(row(&readings[2]), ("カ", "か", "ka"));
    }

    #[test]
    fn the_pipeline_keeps_only_the_readings_asked_for() {
        let tokenizer = Fixed(vec![("東京", "トウキョウ", "名詞"), ("に", "ニ", "助詞")]);
        let both = convert(&tokenizer, "", true, true).unwrap();
        assert_eq!(
            serde_json::Value::Array(both).to_string(),
            r#"[{"orig":"東京","hira":"とうきょう","hepburn":"toukyou"},{"orig":"に","hira":"に","hepburn":"ni"}]"#
        );
        let romaji = convert(&tokenizer, "", false, true).unwrap();
        assert_eq!(
            serde_json::Value::Array(romaji).to_string(),
            r#"[{"orig":"東京","hepburn":"toukyou"},{"orig":"に","hepburn":"ni"}]"#
        );
        assert!(convert(&NoDictionary, "", false, false).unwrap().is_empty());
        assert_eq!(convert(&NoDictionary, "日本", true, false), Err(Unavailable));
    }

    #[test]
    fn hiragana_comes_from_katakana_only() {
        assert_eq!(kata_to_hira("ァアンヴー漢a"), "ぁあんヴー漢a");
    }

    // Properties of the readings, for any input where the tests above check examples. The
    // readings are laid over the text part by part, so the parts must give the text and its
    // whole reading back, in order.
    mod properties {
        use super::super::*;
        use proptest::prelude::*;
        use proptest::sample::select;

        /// Words of kanji, kana and other characters. 々 is not kanji to the split.
        fn words() -> impl Strategy<Value = String> {
            "[東京何美取敢日本語々あいうえおしアイウエオーa！]{0,8}"
        }

        /// Readings in katakana, and now and then any text at all.
        fn readings() -> impl Strategy<Value = String> {
            prop_oneof![3 => "[ァ-ヶー]{0,16}", 1 => "\\PC{0,16}"]
        }

        fn morpheme() -> impl Strategy<Value = Morpheme> {
            let parts = vec!["名詞", "助詞", "代名詞", "記号", "補助記号", "空白"];
            (words(), readings(), select(parts)).prop_map(|(surface, reading, part)| Morpheme {
                surface,
                reading,
                part_of_speech: part.into(),
            })
        }

        /// The morphemes as given, for analyzing without a dictionary.
        struct Given(Vec<Morpheme>);

        impl Tokenizer for Given {
            fn tokenize(&self, _text: &str) -> Result<Vec<Morpheme>, Unavailable> {
                Ok(self.0.clone())
            }
        }

        proptest! {
            /// Hiragana is katakana moved down one character at a time: the length stays, only
            /// ァ to ン change, and a second pass changes nothing.
            #[test]
            fn hiragana_changes_only_katakana_one_for_one(text in prop_oneof!["\\PC{0,40}", "[ぁ-ヿ]{0,20}"]) {
                let hira = kata_to_hira(&text);
                prop_assert_eq!(hira.chars().count(), text.chars().count());
                for (before, after) in text.chars().zip(hira.chars()) {
                    prop_assert_eq!(before != after, ('ァ'..='ン').contains(&before), "{}", before);
                }
                prop_assert_eq!(kata_to_hira(&hira), hira);
            }

            /// The parts of a word give back the word and, when it has any character, its whole
            /// reading in order. Kanji and other characters take turns, and when the reading has
            /// a kana for every part, no part is left without one.
            #[test]
            fn the_parts_give_back_the_word_and_its_reading(surface in words(), reading in readings()) {
                let parts = split_kanji_okurigana(&surface, &reading, false);
                prop_assert_eq!(parts.iter().map(|p| p.orig.as_str()).collect::<String>(), surface.clone());
                if !surface.is_empty() {
                    prop_assert_eq!(parts.iter().map(|p| p.kana.as_str()).collect::<String>(), reading.clone());
                }
                let kinds: Vec<bool> = parts.iter().map(|p| p.orig.chars().any(is_kanji)).collect();
                for (part, kanji) in parts.iter().zip(&kinds) {
                    prop_assert!(!part.orig.is_empty() && part.orig.chars().all(|c| is_kanji(c) == *kanji), "{parts:?}");
                }
                prop_assert!(kinds.windows(2).all(|pair| pair[0] != pair[1]), "{parts:?}");
                if reading.chars().count() >= parts.len() {
                    prop_assert!(parts.iter().all(|p| !p.kana.is_empty()), "{parts:?}");
                }
            }

            /// Whatever the analyzer gives, the original parts the pipeline sends give back the
            /// text in order, and each object has `orig` and only the readings asked for. A word
            /// whose reading is not its own surface is read in parts of kanji only or of other
            /// characters only, so that its kana can stand over its kanji.
            #[test]
            fn the_readings_give_back_the_text(
                morphemes in proptest::collection::vec(morpheme(), 0..8),
                hiragana in any::<bool>(),
                romaji in any::<bool>(),
            ) {
                for word in &morphemes {
                    let symbol = ["記号", "補助記号", "空白"].contains(&word.part_of_speech.as_str());
                    if !symbol && word.surface != word.reading {
                        for part in analyze(&Given(vec![word.clone()]), "", false).unwrap() {
                            let kanji = part.orig.chars().filter(|c| is_kanji(*c)).count();
                            prop_assert!(kanji == 0 || kanji == part.orig.chars().count(), "{word:?} gave {part:?}");
                        }
                    }
                }
                let text: String = morphemes.iter().map(|m| m.surface.as_str()).collect();
                let sent = convert(&Given(morphemes), &text, hiragana, romaji).unwrap();
                if hiragana || romaji {
                    let keys: Vec<&str> =
                        [(true, "orig"), (hiragana, "hira"), (romaji, "hepburn")].iter().filter(|k| k.0).map(|k| k.1).collect();
                    let mut orig = String::new();
                    for object in &sent {
                        let object = object.as_object().unwrap();
                        prop_assert_eq!(object.keys().map(String::as_str).collect::<Vec<_>>(), keys.clone());
                        orig.push_str(object["orig"].as_str().unwrap());
                    }
                    prop_assert_eq!(orig, text);
                } else {
                    prop_assert!(sent.is_empty());
                }
            }
        }
    }
}
