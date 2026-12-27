//! The contract of the readings (issue #277): `tests/contract/transliteration.json`, recorded
//! from the Python transliteration with SudachiPy and the full SudachiDict.
//!
//! The recorded morphemes of each text go into the Rust readings ([`analyze`]), which must give
//! the readings Python gave with and without macrons, except for the literal symbols and spaces
//! listed in the test below (#2916). Every kana string must still give Python's
//! Hepburn. This needs no dictionary. The last test is ignored, because it needs one: with the path
//! of a SudachiDict `system.dic` (the version the file names), sudachi.rs must also give the
//! recorded morphemes.
//!
//!     ASTAROT_SUDACHI_DICTIONARY=<system.dic> cargo test --manifest-path native/translation/Cargo.toml --test transliteration_contract -- --ignored

use serde_json::Value;
use astarot_translation::transliteration::sudachi::Sudachi;
use astarot_translation::transliteration::{analyze, katakana_to_hepburn, Morpheme, Reading, Tokenizer, Unavailable};

const CONTRACT: &str = include_str!("contract/transliteration.json");

fn document() -> Value {
    serde_json::from_str(CONTRACT).expect("the contract is JSON")
}

fn text(value: &Value) -> String {
    value.as_str().expect("a string").to_string()
}

fn morphemes(sentence: &Value) -> Vec<Morpheme> {
    sentence["morphemes"]
        .as_array()
        .expect("morphemes")
        .iter()
        .map(|m| Morpheme { surface: text(&m[0]), reading: text(&m[1]), part_of_speech: text(&m[2]) })
        .collect()
}

/// The morphemes as the analyzer gave them for one text.
struct Recorded(Vec<Morpheme>);

impl Tokenizer for Recorded {
    fn tokenize(&self, _text: &str) -> Result<Vec<Morpheme>, Unavailable> {
        Ok(self.0.clone())
    }
}

fn rows(readings: &[Reading]) -> Vec<[String; 4]> {
    readings.iter().map(|r| [r.orig.clone(), r.kana.clone(), r.hira.clone(), r.hepburn.clone()]).collect()
}

fn recorded_rows(value: &Value) -> Vec<[String; 4]> {
    value.as_array().expect("readings").iter().map(|r| [text(&r[0]), text(&r[1]), text(&r[2]), text(&r[3])]).collect()
}

#[test]
fn the_readings_of_every_text_are_python_s() {
    let document = document();
    // Decision 614 (#2916): 記号, 補助記号 and 空白 keep their surface spelling.
    // These five sentences differ in both macron modes. Only the listed Hepburn cells
    // change, including the standalone long-vowel mark and the space after ˘.
    let exceptions: [(&str, &[usize]); 5] = [
        ("すっごーい", &[2]),
        ("I'm fine, thank you.", &[3, 6]),
        ("日本 語", &[1]),
        ("  空白  ", &[0, 1, 3, 4]),
        ("( ˘ω˘ )", &[1, 4]),
    ];
    let mut remaining = std::collections::BTreeMap::from(exceptions);
    let mut broken = Vec::new();
    for sentence in document["sentences"].as_array().expect("sentences") {
        let tokenizer = Recorded(morphemes(sentence));
        let input = sentence["text"].as_str().unwrap();
        let literal_rows = remaining.remove(input).unwrap_or_default();
        if !literal_rows.is_empty() {
            // In these five fixtures each morpheme has exactly one reading.
            assert_eq!(tokenizer.0.len(), sentence["readings"].as_array().unwrap().len());
        }
        for (macron, key) in [(false, "readings"), (true, "readings_macron")] {
            let got = rows(&analyze(&tokenizer, input, macron).expect("fixed morphemes"));
            let mut expected = recorded_rows(&sentence[key]);
            for &index in literal_rows {
                let word = &tokenizer.0[index];
                assert!(matches!(word.part_of_speech.as_str(), "記号" | "補助記号" | "空白"));
                assert_eq!(expected[index][0], word.surface);
                assert_ne!(expected[index][3], word.surface);
                expected[index][3].clone_from(&word.surface);
            }
            if got != expected {
                broken.push(format!("{input:?} ({key}): {got:?}"));
            }
        }
    }
    assert!(remaining.is_empty(), "missing sentences: {remaining:?}");
    assert!(broken.is_empty(), "{} reading(s) differ from the contract:\n{}", broken.len(), broken.join("\n"));
}

#[test]
fn every_kana_reads_as_python_reads_it() {
    let document = document();
    let mut broken = Vec::new();
    for row in document["hepburn"].as_array().expect("hepburn") {
        let kana = row[0].as_str().unwrap();
        for (macron, at) in [(false, 1), (true, 2)] {
            let got = katakana_to_hepburn(kana, macron);
            if got != row[at].as_str().unwrap() {
                broken.push(format!("{kana:?} (macron {macron}): {got:?}, Python {}", row[at]));
            }
        }
    }
    assert!(broken.is_empty(), "{} kana read differently:\n{}", broken.len(), broken.join("\n"));
}

#[test]
#[ignore = "requires ASTAROT_SUDACHI_DICTIONARY"]
fn sudachi_gives_the_recorded_morphemes() {
    let path = std::env::var_os("ASTAROT_SUDACHI_DICTIONARY").filter(|p| !p.is_empty()).expect("set ASTAROT_SUDACHI_DICTIONARY");
    let sudachi = Sudachi::open(std::path::Path::new(&path)).expect("the dictionary opens");
    let document = document();
    let mut broken = Vec::new();
    for sentence in document["sentences"].as_array().expect("sentences") {
        let input = sentence["text"].as_str().unwrap();
        let got = sudachi.tokenize(input).expect("analyzed");
        if got != morphemes(sentence) {
            broken.push(format!("{input:?}: {got:?}"));
        }
    }
    assert!(broken.is_empty(), "{} text(s) analyzed differently:\n{}", broken.len(), broken.join("\n"));
}
