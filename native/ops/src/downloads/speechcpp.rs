//! Recognition models offered from speech.cpp's own catalog.
//!
//! The data is in `data/` (its README describes the fields): the snapshot of `speech models
//! --json` (`speechcpp_models.json`, written by tools/speechcpp_models.py) and the reviewed offers
//! and profiles (`speechcpp_asr.json`).

use std::sync::OnceLock;

use serde::Deserialize;

use super::catalog::{Artifact, Model};
use crate::json::{Json, Object};

const SNAPSHOT_TEXT: &str = include_str!("../../data/speechcpp_models.json");
const OFFERS_TEXT: &str = include_str!("../../data/speechcpp_asr.json");

/// `speechcpp_asr.json`.
#[derive(Deserialize)]
struct Reviewed {
    offers: Vec<Offer>,
    id_prefixes: std::collections::BTreeMap<String, String>,
    tiers: Vec<(String, u64)>,
    /// Name -> the models measured more accurate, the most accurate first, which the app recommends
    /// in place of the name, the first of them that the PC can run (#517). For a recognizer, the
    /// offered recognizers measured more accurate on the same test set in their pinned model cards;
    /// for a voice, the profiled voices whose speech speech.cpp's own measurements, at the bundled
    /// version, heard with fewer mistakes (decided on 2026-12-11 in PR #2135).
    stronger: std::collections::BTreeMap<String, Vec<String>>,
    /// Language -> the offered recognizer recommended for the talk AI's proxy conversation, which
    /// hears the people around the user through Listening's recognition (decided on 2026-12-04,
    /// PR #1800). The app recommends it there for the screen's language; it does not change which
    /// model a source uses.
    talk_ai: std::collections::BTreeMap<String, String>,
    profiles: std::collections::BTreeMap<String, Profile>,
}

#[derive(Deserialize)]
struct Snapshot {
    version: String,
    models: Vec<SpeechModel>,
}

#[derive(Deserialize)]
struct SpeechModel {
    name: String,
    repository: String,
    revision: String,
    task: String,
    languages: Vec<String>,
    start: Vec<String>,
    #[serde(rename = "type")]
    kind: String,
    files: Vec<SpeechFile>,
}

#[derive(Deserialize)]
struct SpeechFile {
    #[serde(rename = "type")]
    kind: String,
    file: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct Offer {
    name: String,
    label: String,
    provider: String,
    license: String,
    licenses: Vec<String>,
    notice: String,
}

/// What a user compares before choosing (`profiles` in `speechcpp_asr.json`).
#[derive(Deserialize)]
struct Profile {
    summary: String,
    id: Option<String>,
    /// File type -> catalog id, for a name whose files are pinned in [`catalog.py`] (the speech models).
    ///
    /// [`catalog.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/catalog.py
    ids: Option<std::collections::BTreeMap<String, String>>,
    /// Replaces speech.cpp's start languages.
    recommended_for: Option<Vec<String>>,
    memory_measured_on: Option<String>,
    cpu: String,
    gpu: String,
    memory: Option<std::collections::BTreeMap<String, u64>>,
}

fn reviewed() -> &'static Reviewed {
    static REVIEWED: OnceLock<Reviewed> = OnceLock::new();
    REVIEWED.get_or_init(|| serde_json::from_str(OFFERS_TEXT).unwrap_or_else(|e| panic!("speechcpp_asr.json: {e}")))
}

#[cfg(test)]
fn profiles() -> &'static std::collections::BTreeMap<String, Profile> {
    &reviewed().profiles
}

/// The models measured more accurate than `name`, the most accurate first ([`Reviewed::stronger`]).
fn stronger_in<'a>(reviewed: &'a Reviewed, name: &str) -> &'a [String] {
    reviewed.stronger.get(name).map_or(&[], Vec::as_slice)
}

/// The languages for which `name` is the talk AI's recognizer ([`Reviewed::talk_ai`]).
#[cfg(test)]
fn talk_ai_languages(name: &str) -> Vec<&'static str> {
    talk_ai_languages_in(reviewed(), name)
}

fn talk_ai_languages_in<'a>(reviewed: &'a Reviewed, name: &str) -> Vec<&'a str> {
    reviewed.talk_ai.iter().filter(|(_, other)| other.as_str() == name).map(|(code, _)| code.as_str()).collect()
}

fn snapshot() -> &'static Snapshot {
    static SNAPSHOT: OnceLock<Snapshot> = OnceLock::new();
    SNAPSHOT.get_or_init(|| serde_json::from_str(SNAPSHOT_TEXT).unwrap_or_else(|e| panic!("speechcpp_models.json: {e}")))
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars().filter(|c| *c != '.') {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// q8_0 -> q8, q5_k -> q5, f16 -> f16, iq4_nl -> iq4nl.
fn type_slug(kind: &str) -> String {
    let b = kind.as_bytes();
    if b.len() == 4 && b[0] == b'q' && b[1].is_ascii_digit() && b[2] == b'_' && (b[3] == b'0' || b[3] == b'k') {
        kind[..2].to_string()
    } else {
        kind.chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect()
    }
}

/// The id prefix of a name whose entry existed before the table ("haas-ja-q8").
fn id_prefix_in(reviewed: &Reviewed, name: &str) -> String {
    reviewed.id_prefixes.get(name).cloned().unwrap_or_else(|| slug(name))
}

fn entry_id(name: &str, kind: &str) -> String {
    entry_id_in(reviewed(), name, kind)
}

fn entry_id_in(reviewed: &Reviewed, name: &str, kind: &str) -> String {
    format!("{}-{}", id_prefix_in(reviewed, name), type_slug(kind))
}

fn offered() -> Vec<(&'static Offer, &'static SpeechModel)> {
    offered_in(reviewed(), snapshot())
}

fn offered_in<'a>(reviewed: &'a Reviewed, snapshot: &'a Snapshot) -> Vec<(&'a Offer, &'a SpeechModel)> {
    reviewed
        .offers
        .iter()
        .map(|offer| {
            let model = snapshot.models.iter().find(|m| m.name == offer.name).expect("an offered name is in speech.cpp's catalog");
            assert_eq!(model.task, "recognition", "{} recognizes speech", offer.name);
            (offer, model)
        })
        .collect()
}

fn license_url(model: &SpeechModel, link: &str) -> String {
    if link.starts_with("https://") { link.to_string() } else { format!("https://huggingface.co/{}/blob/{}/{link}", model.repository, model.revision) }
}

/// One entry per file of each offered name, the file speech.cpp fetches for the name first.
pub fn asr_models() -> Vec<Model> {
    let mut rows = Vec::new();
    for (offer, model) in offered() {
        let mut files: Vec<&SpeechFile> = model.files.iter().collect();
        files.sort_by_key(|f| f.kind != model.kind);
        for file in files {
            rows.push(Model {
                id: entry_id(&model.name, &file.kind),
                target: "asr".into(),
                name: format!("{} · {}", offer.label, file.kind.to_uppercase()),
                provider: offer.provider.clone(),
                repo: model.repository.clone(),
                revision: model.revision.clone(),
                license: offer.license.clone(),
                licenses: offer.licenses.iter().map(|link| license_url(model, link)).collect(),
                notice: offer.notice.clone(),
                artifacts: vec![Artifact { filename: file.file.clone(), size: file.size, sha256: file.sha256.clone(), role: "model".into(), remote: None }],
            });
        }
    }
    rows
}

/// What a user compares before choosing an entry, or null for entries outside speech.cpp.
pub fn model_profile(id: &str) -> Json {
    model_profile_in(reviewed(), snapshot(), id)
}

fn model_profile_in(reviewed: &Reviewed, snapshot: &Snapshot, id: &str) -> Json {
    let stronger = |name: &str| stronger_in(reviewed, name);
    for (name, profile) in &reviewed.profiles {
        let model = snapshot.models.iter().find(|m| &m.name == name).expect("a profiled name is in speech.cpp's catalog");
        let wanted = |f: &&SpeechFile| match &profile.ids {
            Some(ids) => ids.contains_key(&f.kind),
            None => profile.id.is_none() || f.kind == model.kind,
        };
        for file in model.files.iter().filter(wanted) {
            let entry = match &profile.ids {
                Some(ids) => ids[&file.kind].clone(),
                None => profile.id.clone().unwrap_or_else(|| entry_id_in(reviewed, name, &file.kind)),
            };
            if entry != id {
                continue;
            }
            let words = |list: &[String]| list.iter().map(|w| Json::from(w.as_str())).collect::<Vec<_>>();
            let memory = profile.memory.as_ref().and_then(|m| m.get(&file.kind)).copied();
            let tier = memory.map(|bytes| reviewed.tiers.iter().find(|(_, limit)| bytes <= *limit).map_or("heavy", |(name, _)| name.as_str()));
            let start = if file.kind == model.kind { words(profile.recommended_for.as_ref().unwrap_or(&model.start)) } else { Vec::new() };
            // Like the recommendation, on the file the name fetches first (#517).
            let better = if file.kind == model.kind { words(stronger(name)) } else { Vec::new() };
            // The talk AI's recommendation too.
            let talk_ai: Vec<Json> = if file.kind == model.kind { talk_ai_languages_in(reviewed, name).into_iter().map(Json::from).collect() } else { Vec::new() };
            return Object::new()
                // speech.cpp's name, which `stronger` names: a voice has no `speech` to say it.
                .with("name", name.as_str())
                .with("summary", profile.summary.as_str())
                .with("languages", words(&model.languages))
                .with("recommended_for", start)
                .with("stronger", better)
                .with("talk_ai", talk_ai)
                .with("memory_bytes", memory)
                .with("memory_measured_on", memory.and(profile.memory_measured_on.as_deref()))
                .with("tier", tier)
                .with("cpu", profile.cpu.as_str())
                .with("gpu", profile.gpu.as_str())
                .into();
        }
    }
    Json::from(None::<Json>)
}

/// The same language list used by the download cards, before a server starts.
pub fn recognition_languages(id: &str) -> Option<&'static [String]> {
    offered().into_iter().find_map(|(_, model)| {
        model.files.iter().any(|file| entry_id(&model.name, &file.kind) == id).then_some(model.languages.as_slice())
    })
}

/// What speech.cpp's catalog says of an entry (its name, type, languages), or null.
pub fn speech_model(id: &str) -> Json {
    speech_model_in(reviewed(), snapshot(), id)
}

fn speech_model_in(reviewed: &Reviewed, snapshot: &Snapshot, id: &str) -> Json {
    for (offer, model) in offered_in(reviewed, snapshot) {
        for file in &model.files {
            if entry_id_in(reviewed, &model.name, &file.kind) == id {
                let words = |list: &[String]| list.iter().map(|w| Json::from(w.as_str())).collect::<Vec<_>>();
                return Object::new()
                    .with("name", model.name.as_str())
                    .with("label", offer.label.as_str())
                    .with("type", file.kind.as_str())
                    .with("default", file.kind == model.kind)
                    .with("languages", words(&model.languages))
                    // A recognizer of several languages tells which one it hears: its language
                    // option defaults to "auto" among them, as the server's `/v1/models` says once
                    // it runs (`detects` in astarot_transcription's speechcpp, #1242). One of a
                    // single language does not.
                    .with("detects", model.languages.len() > 1)
                    .with("start", words(&model.start))
                    .with("version", snapshot.version.as_str())
                    .into();
            }
        }
    }
    Json::from(None::<Json>)
}

#[cfg(test)]
mod tests {
    use super::{asr_models, model_profile, offered, reviewed, speech_model, talk_ai_languages, type_slug};
    use crate::json::Json;

    // The catalog's rows in its order, each with speech.cpp's name of its profile.
    fn named_rows() -> Vec<(String, String, Option<String>)> {
        super::super::catalog::catalog()
            .into_iter()
            .map(|row| {
                let name = model_profile(&row.id).get("name").and_then(Json::as_str).map(str::to_string);
                (row.id, row.target, name)
            })
            .collect()
    }

    // #517: a model offered as more accurate is one the catalog offers for the same use as the one
    // it stands in for (a recognizer for a recognizer, a voice for a voice of the same speech
    // server's profile, decided on 2026-12-11 in PR #2135) and takes every language of it, so taking
    // it loses no language; and the list names each once.
    #[test]
    fn a_stronger_model_is_offered_for_the_same_use_and_takes_every_language_of_the_one_it_replaces() {
        let rows = named_rows();
        let target = |name: &str| rows.iter().find(|(_, _, named)| named.as_deref() == Some(name)).map(|(_, target, _)| target.clone());
        let model = |name: &str| super::snapshot().models.iter().find(|model| model.name == name);
        assert!(!reviewed().stronger.is_empty());
        for (name, better) in &reviewed().stronger {
            let base = model(name).unwrap_or_else(|| panic!("{name} is in speech.cpp's catalog"));
            let serves = target(name).unwrap_or_else(|| panic!("{name} is offered"));
            assert!(!better.is_empty(), "{name}");
            for (at, other) in better.iter().enumerate() {
                assert!(other != name && !better[..at].contains(other), "{name}: {other} once, and not itself");
                assert_eq!(target(other).as_deref(), Some(serves.as_str()), "{other} is offered for what {name} does");
                let other = model(other).unwrap_or_else(|| panic!("{other} is in speech.cpp's catalog"));
                assert_eq!(other.task, base.task, "{} does what {name} does", other.name);
                assert!(base.languages.iter().all(|code| other.languages.contains(code)), "{} takes every language of {name}", other.name);
            }
        }
    }

    // The list goes with the file the name fetches first, as the recommendation does.
    #[test]
    fn the_stronger_models_are_on_the_file_the_name_fetches_first() {
        let words = |id: &str, key: &str| match model_profile(id).get(key) {
            Some(Json::Array(rows)) => rows.iter().map(|row| row.as_str().unwrap().to_string()).collect::<Vec<_>>(),
            other => panic!("{id}: {key} is {other:?}"),
        };
        assert_eq!(words("reazonspeech-v2-q8", "stronger"), ["parakeet-tdt_ctc-0.6b-ja-dialogue", "parakeet-tdt_ctc-0.6b-ja"]);
        assert_eq!(words("qwen3-asr-06b-q8", "stronger"), ["qwen3-asr-1.7b"]);
        assert!(words("reazonspeech-v2-f16", "stronger").is_empty(), "not the file the name fetches first");
        assert!(words("qwen3-asr-17b-q8", "stronger").is_empty(), "none measured more accurate");
        assert!(words("silero-vad-v62", "stronger").is_empty());
        // The Japanese voice (decided on 2026-12-11 in PR #2135).
        assert_eq!(words("irodori-v41-f16", "stronger"), ["irodori-tts-v5-mf"]);
        assert!(words("irodori-v41-q8", "stronger").is_empty(), "not the file the name fetches first");
        assert!(words("irodori-v5-mf-q8", "stronger").is_empty());
    }

    // The first row for each name is the file speech.cpp fetches by default.
    #[test]
    fn the_first_row_of_a_profiled_name_is_the_file_it_fetches_first() {
        let rows = named_rows();
        for (name, profile) in super::profiles() {
            let model = super::snapshot().models.iter().find(|model| &model.name == name).expect("a profiled name is in speech.cpp's catalog");
            let fetched = match (&profile.ids, &profile.id) {
                (Some(ids), _) => ids.get(&model.kind).cloned(),
                (None, Some(id)) => Some(id.clone()),
                (None, None) => Some(super::entry_id(name, &model.kind)),
            };
            let Some(fetched) = fetched else { continue };
            let first = rows.iter().find(|(_, _, named)| named.as_deref() == Some(name.as_str())).map(|(id, _, _)| id.clone());
            assert_eq!(first, Some(fetched), "{name}");
        }
    }

    // The talk AI's recognizer (decided on 2026-12-04, PR #1800) is an offered recognizer that takes
    // the language it is recommended for, and the list goes with the file its name fetches first.
    #[test]
    fn the_talk_ai_recognizer_is_offered_takes_its_language_and_is_on_the_file_the_name_fetches_first() {
        assert!(!reviewed().talk_ai.is_empty());
        for (code, name) in &reviewed().talk_ai {
            let (_, model) = offered().into_iter().find(|(_, model)| &model.name == name).unwrap_or_else(|| panic!("{name} is offered"));
            assert!(model.languages.contains(code), "{name} takes {code}");
            assert_eq!(talk_ai_languages(name), [code.as_str()], "{name}: one language each");
        }
        let words = |id: &str| match model_profile(id).get("talk_ai") {
            Some(Json::Array(rows)) => rows.iter().map(|row| row.as_str().unwrap().to_string()).collect::<Vec<_>>(),
            other => panic!("{id}: talk_ai is {other:?}"),
        };
        assert_eq!(words("parakeet-tdt-ctc-06b-ja-dialogue-q8"), ["ja"]);
        assert!(words("parakeet-tdt-ctc-06b-ja-dialogue-f16").is_empty(), "not the file the name fetches first");
        assert!(words("parakeet-tdt-ctc-06b-ja-q8").is_empty());
        assert!(words("silero-vad-v62").is_empty());
    }

    // The dialogue model's entries (decided on 2026-12-04, PR #1800): one per file of speech.cpp's
    // catalog, at the reviewed revision, the license of its model card, and the memory its card
    // measured in GiB.
    #[test]
    fn parakeet_ja_dialogue_is_offered_at_its_reviewed_revision() {
        let rows: Vec<_> = asr_models().into_iter().filter(|row| row.repo == "sakasegawa/parakeet-tdt_ctc-0.6b-ja-dialogue-GGUF").collect();
        let ids: Vec<_> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["parakeet-tdt-ctc-06b-ja-dialogue-q8", "parakeet-tdt-ctc-06b-ja-dialogue-f16", "parakeet-tdt-ctc-06b-ja-dialogue-q6",
            "parakeet-tdt-ctc-06b-ja-dialogue-q5", "parakeet-tdt-ctc-06b-ja-dialogue-q4"]);
        for row in &rows {
            assert_eq!(row.revision, "e61a8410766c464040e5c03bdafa75e39f885548", "{}", row.id);
            assert_eq!((row.license.as_str(), row.notice.as_str()), ("CC BY 4.0", "parakeet_ja_dialogue"), "{}", row.id);
            assert_eq!(row.licenses, [
                "https://huggingface.co/sakasegawa/parakeet-tdt_ctc-0.6b-ja-dialogue-GGUF/blob/e61a8410766c464040e5c03bdafa75e39f885548/README.md",
                "https://creativecommons.org/licenses/by/4.0/",
            ], "{}", row.id);
        }
        let q8 = &rows[0].artifacts[0];
        assert_eq!((q8.filename.as_str(), q8.size), ("parakeet-tdt_ctc-0.6B-ja-dialogue-Q8_0.gguf", 661_012_608));
        assert_eq!(q8.sha256, "d0239343a9148010e54e55e24b703395a356a06d50980494b3f2d15ac26d3ab3");
        // 0.76 GiB on an Apple M5, more than ReazonSpeech v2's 0.79 GB (decimal) on its card.
        let memory = match model_profile("parakeet-tdt-ctc-06b-ja-dialogue-q8").get("memory_bytes") {
            Some(Json::Number(bytes)) => bytes.as_u64(),
            _ => None,
        };
        assert_eq!(memory, Some(816_043_786));
    }

    #[test]
    fn haas_15_offers_five_single_file_downloads_and_keeps_the_old_id() {
        let models = asr_models();
        assert!(models.iter().any(|row| row.id == "haas-ja-q8" && row.repo == "sakasegawa/Haas-ja-v1.0-GGUF"));
        let repo = "sakasegawa/Haas-ja-v1.5-GGUF";
        let revision = "ddee7137f2df76c246607664c136d2a29aba30a2";
        let rows: Vec<_> = models.iter().filter(|row| row.repo == repo).collect();
        let ids: Vec<_> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["haas-ja-v15-q8", "haas-ja-v15-f16", "haas-ja-v15-q6", "haas-ja-v15-q5", "haas-ja-v15-q4"]);
        for row in rows {
            assert_eq!(row.revision, revision);
            assert_eq!((row.license.as_str(), row.notice.as_str()), ("Apache-2.0", "haas_15"));
            assert_eq!(row.licenses, ["README.md", "LICENSE"].map(|file| format!("https://huggingface.co/{repo}/blob/{revision}/{file}")));
            assert_eq!(row.artifacts.len(), 1);
            let file = &row.artifacts[0];
            assert_eq!(super::super::catalog::artifact_url(row, file), format!("https://huggingface.co/{repo}/resolve/{revision}/{}", file.filename));
            let speech = speech_model(&row.id);
            assert_eq!(speech.get("languages"), Some(&Json::Array(vec![Json::from("ja")])));
            assert_eq!(speech.get("start"), Some(&Json::Array(Vec::new())));
            assert_eq!(speech.get("default"), Some(&Json::Bool(row.id == "haas-ja-v15-q8")));
        }
    }

    #[test]
    fn kanaria_has_five_reviewed_files_and_klab_stays_out_of_downloads() {
        let models = asr_models();
        assert!(models.iter().all(|row| !row.id.starts_with("klab-")));
        let repo = "sakasegawa/kanaria-GGUF";
        let revision = "289f179332124d1f0ef3d0288c2fd04e91ab718f";
        let rows: Vec<_> = models.iter().filter(|row| row.repo == repo).collect();
        let ids: Vec<_> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["kanaria-v10-q8", "kanaria-v10-f16", "kanaria-v10-q6", "kanaria-v10-q5", "kanaria-v10-q4"]);
        for row in &rows {
            assert_eq!(row.revision, revision);
            assert_eq!((row.license.as_str(), row.notice.as_str()), ("Apache-2.0", "kanaria"));
            assert_eq!(row.licenses, ["README.md", "LICENSE", "NOTICE", "LICENSE-MIT-ModernBERT-Ja-70M.txt"]
                .map(|file| format!("https://huggingface.co/{repo}/blob/{revision}/{file}")));
            let speech = speech_model(&row.id);
            assert_eq!(speech.get("languages"), Some(&Json::Array(vec![Json::from("ja")])));
            assert_eq!(speech.get("detects"), Some(&Json::Bool(false)));
            assert_eq!(speech.get("start"), Some(&Json::Array(Vec::new())));
        }
        let q8 = &rows[0].artifacts[0];
        assert_eq!((q8.filename.as_str(), q8.size), ("Kanaria-262M-v1.0-Q8_0.gguf", 281_774_656));
        assert_eq!(q8.sha256, "733435c6e149bd9085386d4510ae6d8d2f69c59b1c98bbc677d198e387050e01");
        assert_eq!(model_profile(&rows[0].id).get("memory_bytes"), Some(&Json::from(440_234_148_u64)));
    }

    // Cohere Transcribe 2.0 and its Nano (speech.cpp 0.13.0 added them; reviewed with the bump to
    // 0.15.0 on 2026-12-09): one entry per file, at the revision speech.cpp names, Apache-2.0 on the
    // cards and the repositories' own LICENSE, and the memory speech.cpp measured in GiB.
    #[test]
    fn cohere_transcribe_is_offered_at_its_reviewed_revision() {
        for (repo, revision, prefix, file, size, sha256, memory) in [
            ("sakasegawa/cohere-transcribe-2.0-GGUF", "2216e3e003943341daeebb0bdcd82cf9f749c188", "cohere-transcribe-20",
                "cohere-transcribe-2.1B-v2.0-Q8_0.gguf", 2_294_619_296, "1c4cd29d85424305b0f9b0b16b730a153e36fd0dd80f1e66a0f2f120c31caf7a", 2_501_818_450_u64),
            ("sakasegawa/cohere-transcribe-2.0-nano-GGUF", "4155e4a616703c5ca9c62e75b3fb73c12abaaecf", "cohere-transcribe-20-nano",
                "cohere-transcribe-456M-v2.0-Q8_0.gguf", 493_259_520, "5c697c255404e2dfc006c96500d34db677f2c750172065f5ff1ff3ce982fc672", 676_457_349),
        ] {
            let rows: Vec<_> = asr_models().into_iter().filter(|row| row.repo == repo).collect();
            let ids: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();
            assert_eq!(ids, ["q8", "f16", "q6", "q5", "q4"].map(|kind| format!("{prefix}-{kind}")), "{repo}");
            for row in &rows {
                assert_eq!(row.revision, revision, "{}", row.id);
                assert_eq!((row.license.as_str(), row.notice.as_str()), ("Apache-2.0", "cohere_asr"), "{}", row.id);
                assert_eq!(row.licenses, [
                    format!("https://huggingface.co/{repo}/blob/{revision}/README.md"),
                    format!("https://huggingface.co/{repo}/blob/{revision}/LICENSE"),
                ], "{}", row.id);
            }
            let q8 = &rows[0].artifacts[0];
            assert_eq!((q8.filename.as_str(), q8.size, q8.sha256.as_str()), (file, size, sha256), "{repo}");
            let profile = model_profile(&rows[0].id);
            assert_eq!(profile.get("memory_bytes").cloned(), Some(Json::from(memory)), "{repo}");
            assert_eq!(profile.get("memory_measured_on").and_then(Json::as_str), Some("Apple M5 (Metal)"), "{repo}");
            assert_eq!(speech_model(&rows[0].id).get("detects"), Some(&Json::Bool(true)), "{repo}: 14 languages");
        }
        // Neither stands in for another model yet: that is a decision of its own.
        assert!(reviewed().stronger.values().flatten().all(|name| !name.starts_with("cohere-")));
        assert!(reviewed().talk_ai.values().all(|name| !name.starts_with("cohere-")));
    }

    // Irodori-TTS v5 Small (speech.cpp 0.15.0): its hand-written entry has the profile of the name,
    // the memory speech.cpp measured on an Apple M5, and no language it is recommended for.
    #[test]
    fn irodori_v5_has_the_profile_of_its_name() {
        let profile = model_profile("irodori-v5-q8");
        assert_eq!(profile.get("summary").and_then(Json::as_str), Some("irodori_v5"));
        assert_eq!(profile.get("memory_bytes").cloned(), Some(Json::from(1_814_623_683_u64)));
        assert_eq!(profile.get("recommended_for"), Some(&Json::Array(Vec::new())));
        assert_eq!(profile.get("cpu").and_then(Json::as_str), Some("impractical"));
    }

    // Irodori-TTS v5 Small MF (speech.cpp 0.16.0), as v5: the profile of its own name, the memory
    // speech.cpp measured on an Apple M5 (1.68 GiB) and no language it is recommended for.
    #[test]
    fn irodori_v5_mf_has_the_profile_of_its_name() {
        let profile = model_profile("irodori-v5-mf-q8");
        assert_eq!(profile.get("name").and_then(Json::as_str), Some("irodori-tts-v5-mf"));
        assert_eq!(profile.get("summary").and_then(Json::as_str), Some("irodori_v5_mf"));
        assert_eq!(profile.get("memory_bytes").cloned(), Some(Json::from(1_803_886_264_u64)));
        assert_eq!(profile.get("recommended_for"), Some(&Json::Array(Vec::new())));
        assert_eq!(profile.get("cpu").and_then(Json::as_str), Some("impractical"));
    }

    #[test]
    fn pdd_offers_one_reviewed_file_per_model_and_changes_no_default() {
        let catalog = super::super::catalog::catalog();
        for steps in [4, 2] {
            let name = format!("irodori-tts-v5-pdd{steps}");
            let source = super::snapshot().models.iter().find(|m| m.name == name).unwrap();
            let file = source.files.iter().find(|f| f.kind == "q8_0").unwrap();
            let row = catalog.iter().find(|m| m.id == format!("irodori-v5-pdd{steps}-q8")).unwrap();
            assert_eq!(row.target, "japanese");
            assert_eq!(row.repo, source.repository);
            assert_eq!(row.revision, source.revision);
            assert_eq!(row.license, "MIT + Apache-2.0");
            assert_eq!(row.artifacts.len(), 1);
            assert_eq!(row.total_bytes(), file.size);
            assert_eq!(row.artifacts[0].filename, file.file);
            assert_eq!(row.artifacts[0].sha256, file.sha256);
            let profile = model_profile(&row.id);
            assert_eq!(profile.get("name").and_then(Json::as_str), Some(name.as_str()));
            assert_eq!(profile.get("recommended_for"), Some(&Json::Array(Vec::new())));
        }
    }

    // #1242: the catalog says which recognizers tell the language they hear, from speech.cpp's own
    // languages: Qwen3-ASR and Parakeet TDT v3 do, ReazonSpeech v2 and the Japanese-only ones do not.
    #[test]
    fn a_recognizer_of_several_languages_is_marked_as_telling_the_language() {
        let detects = |name: &str| {
            let row = asr_models().into_iter().find(|row| speech_model(&row.id).get("name").and_then(|n| n.as_str()) == Some(name));
            let row = row.unwrap_or_else(|| panic!("{name} is offered"));
            match speech_model(&row.id).get("detects") {
                Some(Json::Bool(detects)) => Some(*detects),
                _ => None,
            }
        };
        for (name, expected) in [("qwen3-asr-0.6b", true), ("parakeet-tdt-0.6b-v3", true), ("reazonspeech-v2", false), ("haas-ja-v1.0", false),
            ("parakeet-tdt_ctc-0.6b-ja-dialogue", false)] {
            assert_eq!(detects(name), Some(expected), "{name}");
        }
    }

    #[test]
    fn a_quantization_type_becomes_its_short_slug() {
        for (kind, slug) in [("q8_0", "q8"), ("q5_k", "q5"), ("q4_0", "q4"), ("f16", "f16"), ("iq4_nl", "iq4nl"), ("bf16", "bf16")] {
            assert_eq!(type_slug(kind), slug, "{kind}");
        }
        // Only `q<digit>_0` and `q<digit>_k` shorten; anything else keeps its letters and digits.
        for (kind, slug) in [("q4_1", "q41"), ("x8_0", "x80"), ("qx_0", "qx0"), ("q8x0", "q8x0"), ("q8_00", "q800"), ("Q8_0", "80")] {
            assert_eq!(type_slug(kind), slug, "{kind}");
        }
        assert_eq!(type_slug("q0_0"), "q0");
        assert_eq!(type_slug("q9_k"), "q9");
        assert_eq!(type_slug("q/_0"), "q0");
        assert_eq!(type_slug("q:_0"), "q0");
        assert_eq!(type_slug("az09"), "az09");
        assert_eq!(type_slug("Q_Z!"), "");
    }

    #[test]
    fn slug_and_license_url_handle_boundaries_and_unicode() {
        assert_eq!(super::slug(".._A__.-B.9--"), "a-b9");
        assert_eq!(super::slug("Z...0"), "z0");
        assert_eq!(super::slug("---"), "");
        assert_eq!(super::slug("声KİX"), "ki-x");
        assert_eq!(super::slug("A声９B"), "a-b");

        let model = super::SpeechModel {
            name: "m".into(),
            repository: "a/b".into(),
            revision: "v1".into(),
            task: "recognition".into(),
            languages: vec![],
            start: vec![],
            kind: "q8_0".into(),
            files: vec![],
        };
        assert_eq!(super::license_url(&model, "https://"), "https://");
        assert_eq!(super::license_url(&model, "https://x?q=1#f"), "https://x?q=1#f");
        assert_eq!(super::license_url(&model, "HTTPS://x"), "https://huggingface.co/a/b/blob/v1/HTTPS://x");
        assert_eq!(super::license_url(&model, "http://x"), "https://huggingface.co/a/b/blob/v1/http://x");
        assert_eq!(super::license_url(&model, ""), "https://huggingface.co/a/b/blob/v1/");
        assert_eq!(super::license_url(&model, "/LICENSE"), "https://huggingface.co/a/b/blob/v1//LICENSE");
    }

    #[test]
    fn synthetic_reviewed_data_covers_profile_prefix_talk_ai_and_speech_model_boundaries() {
        use std::collections::BTreeMap;
        use super::{Offer, Profile, Reviewed, Snapshot, SpeechFile, SpeechModel};

        let reviewed = Reviewed {
            offers: vec![
                Offer { name: "multi".into(), label: "Multi".into(), provider: "P".into(), license: "MIT".into(), licenses: vec![], notice: "asr".into() },
                Offer { name: "zero".into(), label: "Zero".into(), provider: "P".into(), license: "MIT".into(), licenses: vec![], notice: "asr".into() },
            ],
            id_prefixes: BTreeMap::from([
                ("haas-ja-v1.0".into(), "haas-ja".into()),
                ("empty-pref".into(), String::new()),
            ]),
            tiers: vec![("light".into(), 1_000), ("medium".into(), 2_000)],
            stronger: BTreeMap::from([("multi".into(), vec!["s1".into(), "s2".into(), "s3".into()])]),
            talk_ai: BTreeMap::from([("de".into(), "multi".into()), ("en".into(), "other".into()), ("ja".into(), "multi".into())]),
            profiles: BTreeMap::from([
                (
                    "multi".into(),
                    Profile {
                        summary: "s".into(),
                        id: None,
                        ids: None,
                        recommended_for: Some(vec![]),
                        memory_measured_on: Some("CPU".into()),
                        cpu: "ok".into(),
                        gpu: "ok".into(),
                        memory: Some(BTreeMap::from([("f16".into(), 1_000), ("q8_0".into(), 1_001)])),
                    },
                ),
                (
                    "rec-case".into(),
                    Profile {
                        summary: "s".into(),
                        id: None,
                        ids: None,
                        recommended_for: Some(vec!["en".into()]),
                        memory_measured_on: None,
                        cpu: "ok".into(),
                        gpu: "ok".into(),
                        memory: None,
                    },
                ),
                (
                    "map-wins".into(),
                    Profile {
                        summary: "s".into(),
                        id: Some("fixed".into()),
                        ids: Some(BTreeMap::from([("q8_0".into(), "mapped-id".into())])),
                        recommended_for: None,
                        memory_measured_on: None,
                        cpu: "ok".into(),
                        gpu: "ok".into(),
                        memory: None,
                    },
                ),
                (
                    "empty-id".into(),
                    Profile {
                        summary: "s".into(),
                        id: Some(String::new()),
                        ids: None,
                        recommended_for: None,
                        memory_measured_on: None,
                        cpu: "ok".into(),
                        gpu: "ok".into(),
                        memory: None,
                    },
                ),
            ]),
        };

        let file = |kind: &str| SpeechFile { kind: kind.into(), file: format!("{kind}.gguf"), size: 1, sha256: "0".repeat(64) };
        let snapshot = Snapshot {
            version: "1.0.0".into(),
            models: vec![
                SpeechModel {
                    name: "multi".into(),
                    repository: "o/r".into(),
                    revision: "0".repeat(40),
                    task: "recognition".into(),
                    languages: vec!["ja".into(), "en".into()],
                    start: vec!["ja".into()],
                    kind: "f16".into(),
                    files: vec![file("f16"), file("F16"), file("q8_0")],
                },
                SpeechModel {
                    name: "zero".into(),
                    repository: "o/r".into(),
                    revision: "0".repeat(40),
                    task: "recognition".into(),
                    languages: vec![],
                    start: vec![],
                    kind: "f16".into(),
                    files: vec![file("f16")],
                },
                SpeechModel {
                    name: "rec-case".into(),
                    repository: "o/r".into(),
                    revision: "0".repeat(40),
                    task: "recognition".into(),
                    languages: vec!["en".into()],
                    start: vec![],
                    kind: "f16".into(),
                    files: vec![file("f16"), file("F16")],
                },
                SpeechModel {
                    name: "map-wins".into(),
                    repository: "o/r".into(),
                    revision: "0".repeat(40),
                    task: "recognition".into(),
                    languages: vec!["ja".into()],
                    start: vec![],
                    kind: "q8_0".into(),
                    files: vec![file("q8_0")],
                },
                SpeechModel {
                    name: "empty-id".into(),
                    repository: "o/r".into(),
                    revision: "0".repeat(40),
                    task: "recognition".into(),
                    languages: vec!["ja".into()],
                    start: vec![],
                    kind: "q8_0".into(),
                    files: vec![file("q8_0")],
                },
            ],
        };

        // 123-A / 123-B: multiple talk_ai matches and exact case-sensitive name match.
        assert_eq!(super::talk_ai_languages_in(&reviewed, "multi"), ["de", "ja"]);
        assert!(super::talk_ai_languages_in(&reviewed, "MULTI").is_empty());

        // 124-A / 125-A / 127-B: explicit empty recommended_for overrides start; exact tier boundary; >2 stronger entries preserved.
        let p_default = super::model_profile_in(&reviewed, &snapshot, "multi-f16");
        assert_eq!(p_default.get("recommended_for"), Some(&Json::Array(vec![])));
        assert_eq!(p_default.get("tier").and_then(Json::as_str), Some("light"));
        assert_eq!(p_default.get("stronger"), Some(&Json::Array(vec![Json::from("s1"), Json::from("s2"), Json::from("s3")])));
        assert_eq!(p_default.get("talk_ai"), Some(&Json::Array(vec![Json::from("de"), Json::from("ja")])));

        // 124-B / 125-B / 127-A: case-sensitive file.kind matching for recommended_for, memory lookup, and stronger.
        let p_upper = super::model_profile_in(&reviewed, &snapshot, "multi-16");
        assert_eq!(p_upper.get("memory_bytes"), Some(&Json::Null));
        assert_eq!(p_upper.get("stronger"), Some(&Json::Array(vec![])));
        assert_eq!(p_upper.get("talk_ai"), Some(&Json::Array(vec![])));
        assert_eq!(super::model_profile_in(&reviewed, &snapshot, "rec-case-f16").get("recommended_for"), Some(&Json::Array(vec![Json::from("en")])));
        assert_eq!(super::model_profile_in(&reviewed, &snapshot, "rec-case-16").get("recommended_for"), Some(&Json::Array(vec![])));

        // 125-A: 1 byte above light limit moves to medium.
        let p_q8 = super::model_profile_in(&reviewed, &snapshot, "multi-q8");
        assert_eq!(p_q8.get("tier").and_then(Json::as_str), Some("medium"));

        // 126-A / 126-B: ids map takes precedence over profile.id; empty profile.id stays empty instead of falling back.
        assert_eq!(super::model_profile_in(&reviewed, &snapshot, "mapped-id").get("name").and_then(Json::as_str), Some("map-wins"));
        assert_eq!(super::model_profile_in(&reviewed, &snapshot, "fixed"), Json::Null);
        assert_eq!(super::model_profile_in(&reviewed, &snapshot, "").get("name").and_then(Json::as_str), Some("empty-id"));

        // 128-A / 128-B: detects requires >1 languages (exact 2 passes, 0 fails); default is case-sensitive.
        let sm_two = super::speech_model_in(&reviewed, &snapshot, "multi-f16");
        assert_eq!(sm_two.get("detects"), Some(&Json::Bool(true)));
        assert_eq!(sm_two.get("default"), Some(&Json::Bool(true)));
        let sm_upper = super::speech_model_in(&reviewed, &snapshot, "multi-16");
        assert_eq!(sm_upper.get("default"), Some(&Json::Bool(false)));
        let sm_zero = super::speech_model_in(&reviewed, &snapshot, "zero-f16");
        assert_eq!(sm_zero.get("detects"), Some(&Json::Bool(false)));

        // 129-A / 129-B: id_prefixes is case-sensitive and keeps an explicit empty prefix.
        assert_eq!(super::entry_id_in(&reviewed, "Haas-ja-v1.0", "q8_0"), "haas-ja-v10-q8");
        assert_eq!(super::entry_id_in(&reviewed, "empty-pref", "f16"), "-f16");
    }
}
