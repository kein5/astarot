//! Every model of the catalog has its name in NOTICE.md, whose table "Downloadable models" is the
//! reference for the licenses of the models the app downloads. A model added to the catalog alone,
//! or a row taken out of the table, fails here.
//!
//! The table is written for people, so names are compared as a person reads them ([`lists`]): the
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

/// Whether a cell of the table lists the model called `name`. A cell lists several models as a
/// sentence does, with commas and "and", and leaves out what the names share:
///
/// - "Qwen3-ASR 0.6B and 1.7B": a later name takes its first words from one before it.
/// - "Qwen3-TTS 12Hz 0.6B and 1.7B CustomVoice": the words after the first of the last name belong
///   to the ones before it too.
///
/// Every other word must be there, so "Irodori-TTS v5 Small MF" alone does not list v5 Small.
fn lists(cell: &str, name: &[String]) -> bool {
    let parts = plain(cell).replace(" and ", ",");
    let items: Vec<Vec<String>> = parts.split(',').map(words).filter(|item| !item.is_empty()).collect();
    let shared_end = items.last().map_or(&[][..], |last| &last[1..]);
    items.iter().enumerate().any(|(i, item)| {
        let ends_with_item = |name: &[String]| {
            let shared_start = name.strip_suffix(item.as_slice());
            shared_start.is_some_and(|start| start.is_empty() || items[..i].iter().any(|earlier| earlier.starts_with(start)))
        };
        ends_with_item(name) || name.strip_suffix(shared_end).is_some_and(ends_with_item)
    })
}

/// The models NOTICE.md does not list, as `name (id)`.
fn missing(notice: &str, models: &[Model]) -> Vec<String> {
    let table = cells(notice, MODELS, "Model");
    let voices = cells(notice, VOICES, "Component");
    let voices_have_a_row = table.iter().any(|cell| words(cell).iter().any(|word| word == "voicevox"));
    let listed = |model: &Model| {
        if model.target == VOICEVOX_TARGET {
            return voices_have_a_row && model.artifacts.iter().all(|file| voices.iter().any(|cell| cell.contains(&format!("`{}`", file.filename))));
        }
        // What follows the `·` tells a model's files apart (`Q8_0`) or describes it. Where the
        // table names a model by it (`PP-OCRv5 mobile · Thai`), only the whole name is there.
        let short = model.name.split('·').next().unwrap_or_default();
        [short, &model.name, &model.id].into_iter().map(words).any(|name| table.iter().any(|cell| lists(cell, &name)))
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
fn a_cell_lists_the_models_it_names_and_no_other() {
    let cases: [(&str, &[&str], &[&str]); 6] = [
        ("Qwen3-ASR 0.6B and 1.7B (GGUF)", &["Qwen3-ASR 0.6B", "Qwen3-ASR 1.7B"], &["Qwen3-ASR 4B", "Qwen3-TTS 0.6B", "Qwen3-ASR"]),
        // The case, the punctuation and the order are the writer's choice.
        ("qwen3 asr 1.7B, 0.6B", &["Qwen3-ASR 0.6B", "Qwen3-ASR 1.7B"], &["Qwen3-ASR 4B"]),
        ("Qwen3-TTS 12Hz 0.6B and 1.7B CustomVoice (GGUF)", &["Qwen3-TTS 12Hz 0.6B CustomVoice", "Qwen3-TTS 12Hz 1.7B CustomVoice"], &["Qwen3-TTS 12Hz 4B CustomVoice", "Qwen3-TTS 12Hz 1.7B"]),
        // v4.1 Small MF is not there, though each of its words is.
        (
            "Irodori-TTS v4.1 Small, v5 Small and v5 Small MF",
            &["Irodori-TTS v4.1 Small", "Irodori-TTS v5 Small", "Irodori-TTS v5 Small MF"],
            &["Irodori-TTS v4.1 Small MF", "Irodori-TTS v5 Small PDD4"],
        ),
        ("Parakeet TDT-CTC 0.6B ja and Parakeet TDT 0.6B v3 (GGUF)", &["Parakeet TDT-CTC 0.6B ja", "Parakeet TDT 0.6B v3"], &["Parakeet TDT 0.6B ja", "Parakeet TDT-CTC 0.6B ja dialogue"]),
        (
            "PP-OCRv6 small, and PP-OCRv5 mobile for Korean, Cyrillic and Thai (ONNX)",
            &["PP-OCRv6 small", "PP-OCRv5 mobile · Korean", "PP-OCRv5 mobile · Thai"],
            &["PP-OCRv5 mobile · Greek", "PP-OCRv5 mobile"],
        ),
    ];
    for (cell, listed, others) in cases {
        for name in listed {
            assert!(lists(cell, &words(name)), "\"{cell}\" lists {name}");
        }
        for name in others {
            assert!(!lists(cell, &words(name)), "\"{cell}\" does not list {name}");
        }
    }
}
