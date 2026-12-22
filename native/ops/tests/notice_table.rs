//! Every model of the catalog has its name in NOTICE.md, whose table "Downloadable models" is the
//! reference for the licenses of the models the app downloads. A model added to the catalog alone,
//! or a row taken out of the table, fails here.
//!
//! The table is written for people, so names are compared as a person reads them ([`names`]): the
//! case, the punctuation and the notes in parentheses do not matter, one row covers all the files of
//! a model (`· Q8_0`, `· F16`), and a cell may list several models. The VOICEVOX voice models have
//! one row, which points to a section that lists them by file. No other section counts, such as
//! those about the models of earlier versions.
//!
//! Only the names are checked, and only from the catalog to the table: not the makers and licenses
//! of a row, nor whether a row still has a model. HuBERT and RMVPE have a row but no entry in the
//! catalog, because they come with the RVC runtime.

use astarot_ops::downloads::catalog::{catalog, Artifact, Model, VOICEVOX_TARGET};

const NOTICE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../NOTICE.md");
const MODELS: &str = "Downloadable models";
const VOICES: &str = "VOICEVOX CORE for in-app TTS";

/// The cells under `column` of the table in the section `## heading`.
fn cells<'a>(notice: &'a str, heading: &str, column: &str) -> Vec<&'a str> {
    let mut rows = notice
        .lines()
        .skip_while(|line| line.strip_prefix("## ") != Some(heading))
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .filter(|line| line.starts_with('|'))
        .map(|line| line.trim_matches('|').split('|').map(str::trim).collect::<Vec<_>>());
    let header = rows.next().unwrap_or_else(|| panic!("NOTICE.md has no table under \"## {heading}\""));
    let at = header.iter().position(|name| *name == column).unwrap_or_else(|| panic!("the table under \"## {heading}\" has no column \"{column}\""));
    // The line after the header is the divider.
    rows.skip(1).filter_map(|row| row.get(at).copied()).collect()
}

/// `text` in lower case without its notes in parentheses, such as `(GGUF)` and `(default)`.
fn plain(text: &str) -> String {
    let mut depth = 0;
    text.to_lowercase()
        .chars()
        .filter(|c| {
            match c {
                '(' => depth += 1,
                ')' if depth > 0 => {
                    depth -= 1;
                    return false;
                }
                _ => {}
            }
            depth == 0
        })
        .collect()
}

/// The words of a name: `Qwen3-ASR 0.6B` is `qwen3`, `asr`, `0.6b`. The "for" of "PP-OCRv5 mobile
/// for Korean" is the table's, not the model's.
fn words(name: &str) -> Vec<String> {
    plain(name).split(|c: char| !c.is_alphanumeric() && c != '.').filter(|word| !word.is_empty() && *word != "for").map(str::to_owned).collect()
}

/// What a word is: a number (`0.6b`, `2.0`), a version or a code (`v5`, `pdd4`), or letters (`thai`).
fn kind(word: &str) -> (bool, bool) {
    (word.starts_with(|c: char| c.is_ascii_digit()), word.contains(|c: char| c.is_ascii_digit()))
}

/// The names a cell of the table lists, each in full and as its words. A cell lists several models
/// as a sentence does, with commas and "and", and leaves out what the names share:
///
/// - "Qwen3-ASR 0.6B and 1.7B": a later name begins at the word it changes, which is the last word
///   of the same [`kind`] in the last name written in full.
/// - "Qwen3-TTS 12Hz 0.6B and 1.7B CustomVoice": after "and", the words that follow a changed word
///   belong to the names before it too. In "Cohere Transcribe 2.0 and 2.0 Nano", "2.0" is repeated,
///   so "Nano" tells the two apart and is not shared.
fn names(cell: &str) -> Vec<Vec<String>> {
    let mut names: Vec<Vec<String>> = Vec::new();
    // The last name written in full, and where it is in `names`.
    let (mut full, mut group) = (Vec::new(), 0);
    for part in plain(cell).split(',') {
        for (i, item) in part.split(" and ").map(words).enumerate() {
            let Some(first) = item.first() else { continue };
            let changed = full.iter().rposition(|word: &String| kind(word) == kind(first));
            let Some(at) = changed.filter(|_| *first != full[0]) else {
                (full, group) = (item.clone(), names.len());
                names.push(item);
                continue;
            };
            if i > 0 && !names[group..].iter().flatten().any(|word| word == first) {
                names[group..].iter_mut().for_each(|name| name.extend_from_slice(&item[1..]));
            }
            names.push([&full[..at], &item].concat());
        }
    }
    names
}

/// The models NOTICE.md does not list, as `name (id)`.
fn missing(notice: &str, models: &[Model]) -> Vec<String> {
    let table: Vec<Vec<String>> = cells(notice, MODELS, "Model").into_iter().flat_map(names).collect();
    let voices = cells(notice, VOICES, "Component");
    let voices_have_a_row = table.iter().flatten().any(|word| word == "voicevox");
    let listed = |model: &Model| {
        if model.target == VOICEVOX_TARGET {
            return voices_have_a_row && model.artifacts.iter().all(|file| voices.iter().any(|cell| cell.contains(&format!("`{}`", file.filename))));
        }
        // What follows the `·` tells a model's files apart (`Q8_0`) or describes it. Where the
        // table names a model by it (`PP-OCRv5 mobile · Thai`), only the whole name is there.
        let short = model.name.split('·').next().unwrap_or_default();
        [short, &model.name].into_iter().any(|name| table.contains(&words(name)))
    };
    models.iter().filter(|model| !listed(model)).map(|model| format!("{} ({})", model.name, model.id)).collect()
}

#[test]
fn every_model_of_the_catalog_is_in_the_notice() {
    let notice = std::fs::read_to_string(NOTICE).unwrap_or_else(|error| panic!("{NOTICE}: {error}"));
    let missing = missing(&notice, &catalog());
    assert!(
        missing.is_empty(),
        "NOTICE.md does not list these models of the catalog. Add each to the table \"{MODELS}\" with its maker and license, \
         or a VOICEVOX voice model to the table under \"{VOICES}\":\n  {}",
        missing.join("\n  ")
    );
}

/// A small NOTICE.md: two models in one row, a voice model, and a model of earlier versions.
const SAMPLE: &str = "\
## Downloadable models

| Used for | Model | Made by | License |
|---|---|---|---|
| Speech recognition | Alpha-ASR 0.6B and 1.7B (GGUF) | Alpha | MIT |
| Text to speech | VOICEVOX voice models | VOICEVOX | See below |

## Weights in earlier versions

| Used for | Model | Made by | License |
|---|---|---|---|
| Speech recognition | Omega-ASR 1B | Omega | MIT |

## VOICEVOX CORE for in-app TTS

| Component | Version | License or terms |
|---|---|---|
| Voice models `10.vvm` and `11.vvm` | 1 | Terms |
";

fn model(target: &str, name: &str, filename: &str) -> Model {
    let entry = catalog().remove(0);
    let file = Artifact { filename: filename.into(), ..entry.artifacts[0].clone() };
    Model { id: "an-id".into(), target: target.into(), name: name.into(), artifacts: vec![file], ..entry }
}

#[test]
fn a_model_the_notice_leaves_out_is_reported() {
    let asr = |name: &str| model("asr", name, "model.gguf");
    let voice = |filename: &str| model(VOICEVOX_TARGET, &format!("VOICEVOX {filename}"), filename);
    let listed = [asr("Alpha-ASR 0.6B · Q8_0"), asr("Alpha-ASR 0.6B · F16"), asr("Alpha-ASR 1.7B · Q8_0"), voice("10.vvm"), voice("11.vvm")];
    assert_eq!(missing(SAMPLE, &listed), Vec::<String>::new());
    // Another size of a listed model, a model only earlier versions had, and a voice model whose
    // file name ends like a listed one.
    let left_out = [asr("Alpha-ASR 4B · Q8_0"), asr("Omega-ASR 1B · Q8_0"), voice("0.vvm")];
    assert_eq!(missing(SAMPLE, &left_out), ["Alpha-ASR 4B · Q8_0 (an-id)", "Omega-ASR 1B · Q8_0 (an-id)", "VOICEVOX 0.vvm (an-id)"]);
    // Each row of the table taken out: its models are the ones reported.
    let without = |row: &str| SAMPLE.lines().filter(|line| !line.contains(row)).collect::<Vec<_>>().join("\n");
    assert_eq!(missing(&without("Alpha-ASR"), &listed).len(), 3);
    assert_eq!(missing(&without("VOICEVOX voice models"), &listed), ["VOICEVOX 10.vvm (an-id)", "VOICEVOX 11.vvm (an-id)"]);
}

#[test]
fn a_cell_is_read_as_the_full_names_it_lists() {
    let cases: [(&str, &[&str]); 9] = [
        ("Silero VAD v6.2 (GGUF)", &["Silero VAD v6.2"]),
        ("Qwen3-ASR 0.6B and 1.7B (GGUF)", &["Qwen3-ASR 0.6B", "Qwen3-ASR 1.7B"]),
        // The case, the punctuation and the order are the writer's choice.
        ("qwen3 asr 1.7B, 0.6B", &["Qwen3-ASR 1.7B", "Qwen3-ASR 0.6B"]),
        ("Qwen3-TTS 12Hz 0.6B and 1.7B CustomVoice (GGUF)", &["Qwen3-TTS 12Hz 0.6B CustomVoice", "Qwen3-TTS 12Hz 1.7B CustomVoice"]),
        ("Cohere Transcribe 2.0 and 2.0 Nano (GGUF)", &["Cohere Transcribe 2.0", "Cohere Transcribe 2.0 Nano"]),
        ("Irodori-TTS v4.1 Small, v5 Small and v5 Small MF", &["Irodori-TTS v4.1 Small", "Irodori-TTS v5 Small", "Irodori-TTS v5 Small MF"]),
        ("Irodori-TTS v5 Small PDD4 and PDD2 (GGUF)", &["Irodori-TTS v5 Small PDD4", "Irodori-TTS v5 Small PDD2"]),
        ("Parakeet TDT-CTC 0.6B ja and Parakeet TDT 0.6B v3 (GGUF)", &["Parakeet TDT-CTC 0.6B ja", "Parakeet TDT 0.6B v3"]),
        ("PP-OCRv6 small, and PP-OCRv5 mobile for Korean, Cyrillic and Thai (ONNX)", &["PP-OCRv6 small", "PP-OCRv5 mobile · Korean", "PP-OCRv5 mobile · Cyrillic", "PP-OCRv5 mobile · Thai"]),
    ];
    for (cell, listed) in cases {
        assert_eq!(names(cell), listed.iter().map(|name| words(name)).collect::<Vec<_>>(), "{cell}");
    }
}
