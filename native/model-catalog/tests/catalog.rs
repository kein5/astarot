//! What only the table can get wrong: each id once, each license page at a pin the entry holds,
//! and the lookups the download manager and chat reading make. The rules every catalog entry keeps
//! are `validate_catalog`'s, in `native/ops`.

use astarot_model_catalog::{find, models, of_target, AFTER_RECOGNIZERS, BEFORE_RECOGNIZERS, DETECTOR_FILE_NAME, DETECTOR_MODEL_ID, KINDS, OCR_TARGET, TARGETS, TRANSLATION_TARGET};

#[test]
fn each_entry_is_listed_once_under_a_target_of_the_catalog() {
    let ids: Vec<&str> = models().map(|m| m.id).collect();
    assert_eq!(ids.len(), BEFORE_RECOGNIZERS.len() + AFTER_RECOGNIZERS.len());
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "{ids:?}");
    for model in models() {
        assert!(TARGETS.contains(&model.target) && model.target != TRANSLATION_TARGET, "{}", model.id);
        assert_eq!(find(model.id), Some(model));
    }
    assert_eq!(find("not-an-entry"), None);
}

/// A license page on Hugging Face is the page of the entry's own pin or of one of its files' pins:
/// the review shows the license of the files it fetches.
#[test]
fn each_license_page_is_at_a_pin_of_its_entry() {
    for model in models() {
        let mut pins = vec![(model.repo, model.revision)];
        pins.extend(model.artifacts.iter().filter_map(|a| a.remote.map(|r| (r.repo, r.revision))));
        assert!(!model.licenses.is_empty(), "{}", model.id);
        for url in model.licenses {
            let Some(page) = url.strip_prefix("https://huggingface.co/") else {
                assert!(url.starts_with("https://creativecommons.org/") || url.starts_with("https://www.apache.org/licenses/"), "{url}");
                continue;
            };
            assert!(pins.iter().any(|(repo, revision)| page.starts_with(&format!("{repo}/blob/{revision}/"))), "{}: {url}", model.id);
        }
    }
}

#[test]
fn chat_reading_finds_its_entries_and_their_files_by_role() {
    let ocr: Vec<&str> = of_target(OCR_TARGET).map(|m| m.id).collect();
    assert_eq!(ocr, ["ppocrv6-small", "ppocrv5-korean", "ppocrv5-cyrillic", "ppocrv5-thai", "ppocrv5-arabic", "ppocrv5-devanagari", DETECTOR_MODEL_ID]);
    let base = find("ppocrv6-small").unwrap();
    assert_eq!(["det", "rec", "dict"].map(|role| base.artifact(role).map(|a| a.filename)), [Some("det.onnx"), Some("rec.onnx"), Some("rec.yml")]);
    assert_eq!(base.artifact("detector"), None);
    let detector = find(DETECTOR_MODEL_ID).unwrap();
    assert_eq!(detector.artifact("detector").map(|a| a.filename), Some(DETECTOR_FILE_NAME));
}

/// Every target has its kind, in the targets' order, and the files a model of one's own takes go
/// with a path the settings hold: a kind that holds none takes none.
#[test]
fn each_target_has_its_kind() {
    let ids: Vec<&str> = KINDS.iter().map(|kind| kind.id).collect();
    assert_eq!(ids, [&TARGETS[..], &[TRANSLATION_TARGET, astarot_model_catalog::VOICEVOX_TARGET]].concat());
    for kind in &KINDS {
        assert_eq!(astarot_model_catalog::kind(kind.id), Some(kind));
        assert_eq!(kind.pathless, kind.user_files.is_empty(), "{}", kind.id);
        if let Some((role, _)) = kind.user_files.first() {
            assert_eq!(*role, "model", "{}: the model file comes first", kind.id);
        }
    }
    assert_eq!(astarot_model_catalog::kind("not-a-target"), None);
    let speech: Vec<&str> = KINDS.iter().filter(|kind| kind.speech).map(|kind| kind.id).collect();
    assert_eq!(speech, ["japanese", "multilingual"]);
}

#[test]
fn kind_user_files_and_pathless_flags_match_each_target() {
    for id in ["japanese", "multilingual", "asr", "vad", "diarization"] {
        let k = astarot_model_catalog::kind(id).unwrap();
        assert!(!k.pathless, "{id}");
        assert_eq!(k.user_files, [("model", ".gguf")], "{id}");
    }
    let rvc = astarot_model_catalog::kind("rvc").unwrap();
    assert!(!rvc.pathless);
    assert_eq!(rvc.user_files, [("model", ".pth"), ("index", ".index")]);
    for id in ["ocr", "codec_decoder", "translation", "voicevox"] {
        let k = astarot_model_catalog::kind(id).unwrap();
        assert!(k.pathless && k.user_files.is_empty(), "{id}");
    }
}

#[test]
fn kind_matches_target_names_exactly() {
    for id in ["", "ocr ", "OCR", "ocr2", " voicevox", "rvc\0"] {
        assert_eq!(astarot_model_catalog::kind(id), None, "{id:?}");
    }
}

#[test]
fn of_target_lists_multilingual_order_and_requires_exact_target() {
    let ids: Vec<&str> = of_target("multilingual").map(|m| m.id).collect();
    assert_eq!(ids, ["qwen3-06b-q8", "qwen3-06b-q5", "qwen3-17b-q8"]);
    assert!(of_target("asr").next().is_none());
    assert!(of_target("oc").next().is_none());
}

#[test]
fn find_and_artifact_require_exact_ids_and_roles() {
    assert_eq!(find("ppocrv5"), None);
    assert_eq!(find("rvc-saisho "), None);
    let rvc = find("rvc-saisho").unwrap();
    assert_eq!(rvc.artifact("index").unwrap().filename, "model.index");
    assert_eq!(rvc.artifact("model").unwrap().filename, "model.pth");
    assert_eq!(rvc.artifact("ind"), None);
}
