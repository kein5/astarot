//! In-app VOICEVOX in the core (ADR-019): where its files are, and the voices it offers.
//!
//! The worker ships with the app (`build/astarot-voicevox-worker`); a package without it, such as
//! the Microsoft Store version, offers no in-app VOICEVOX. The runtime is the VOICEVOX runtime of
//! the runtime setup (`vc_runtimes/voicevox`), and a voice model is the download of its catalog
//! entry (`downloaded_models/<id>/<revision>/<file>`). Each is looked up when a worker starts, so
//! what was set up or downloaded since the app started counts.

use std::path::{Path, PathBuf};

use astarot_model_catalog::voicevox::{VoicePack, VOICE_PACKS};
use astarot_tts::Code as TtsCode;
use astarot_tts::in_app_voicevox::Files;
use astarot_voicevox::protocol::codes;
use astarot_voice_conversion::runtime::{voicevox_runtime_folder, Target, VOICEVOX_CORE_TAG};
use serde_json::{json, Value};

use crate::errors::UiErrorCode;

/// Where a voice model's download is, when its file is on disk.
pub(super) fn downloaded_model(models_root: &Path, pack: &VoicePack) -> Option<PathBuf> {
    let artifact = pack.model.artifacts.first()?;
    let path = models_root.join(pack.model.id).join(pack.model.revision).join(artifact.filename);
    path.is_file().then_some(path)
}

/// The files to read `style` with, or the code of what is missing: the worker
/// (`voicevox_worker_missing`), the runtime (`voicevox_runtime_missing`), a voice the catalog does
/// not know (`tts_engine_voice_missing`) or its voice model (`voicevox_model_missing`).
pub(super) fn files(worker: Option<&Path>, runtimes_root: &Path, models_root: &Path, target: Option<Target>, style: u32) -> Result<Files, &'static str> {
    let worker = worker.ok_or(UiErrorCode::VoicevoxWorkerMissing.as_str())?.to_owned();
    let runtime = target.and_then(|target| voicevox_runtime_folder(runtimes_root, target)).ok_or(UiErrorCode::VoicevoxRuntimeMissing.as_str())?;
    let (pack, _) = astarot_model_catalog::voicevox::character_of_style(style).ok_or(TtsCode::TtsEngineVoiceMissing.as_str())?;
    let model = downloaded_model(models_root, pack).ok_or(UiErrorCode::VoicevoxModelMissing.as_str())?;
    Ok(Files { worker, runtime, model })
}

/// A fixed code of in-app VOICEVOX as a `'static` one for the UI, or `voicevox_worker_failed`: what
/// is missing to read ([`files`]), the worker's own codes (`astarot_voicevox::protocol::codes`), or
/// a code of text to speech's that a reading with the worker ends with.
pub(super) fn static_code(code: &str) -> &'static str {
    const MISSING: [UiErrorCode; 3] = [UiErrorCode::VoicevoxWorkerMissing, UiErrorCode::VoicevoxRuntimeMissing, UiErrorCode::VoicevoxModelMissing];
    const SPEECH: [TtsCode; 9] = [
        TtsCode::VoicevoxWorkerFailed,
        TtsCode::VoicevoxWorkerExited,
        TtsCode::VoicevoxWorkerStalled,
        TtsCode::TtsEngineVoiceMissing,
        TtsCode::TtsEngineVoiceUnset,
        TtsCode::TtsEngineLanguage,
        TtsCode::InvalidText,
        TtsCode::Cancelled,
        TtsCode::AudioDurationLimit,
    ];
    let worker = codes::START.iter().chain(&codes::REQUEST).copied();
    MISSING.iter().map(|known| known.as_str())
        .chain(SPEECH.iter().map(|known| known.as_str()))
        .chain(worker)
        .find(|known| *known == code)
        .unwrap_or(TtsCode::VoicevoxWorkerFailed.as_str())
}

/// The answer of `/get/data/tts_engine_voices` for in-app VOICEVOX: the characters of the
/// downloaded voice models with their credit, terms page and restrictions, and the worker's
/// state. Nothing is started. `connected` means it can read: the worker ships, the runtime is set
/// up and a voice model is downloaded; `error_code` names the first of these that is missing.
pub(super) fn voices_answer(request_id: &str, worker: Option<&Path>, runtimes_root: &Path, models_root: &Path, target: Option<Target>, status: Value) -> Value {
    let runtime = target.and_then(|target| voicevox_runtime_folder(runtimes_root, target)).is_some();
    let downloaded: Vec<&VoicePack> = VOICE_PACKS.iter().filter(|pack| downloaded_model(models_root, pack).is_some()).collect();
    let mut voices = Vec::new();
    for pack in &downloaded {
        for character in pack.characters {
            for style in character.styles {
                voices.push(json!({
                    "id": style.id.to_string(), "speaker": character.name, "style": style.name, "model": pack.model.id,
                    "speaker_uuid": character.speaker_uuid, "credit": character.credit, "terms": character.terms, "restrictions": character.restrictions,
                }));
            }
        }
    }
    let error_code = if worker.is_none() {
        Some(UiErrorCode::VoicevoxWorkerMissing.as_str())
    } else if !runtime {
        Some(UiErrorCode::VoicevoxRuntimeMissing.as_str())
    } else if downloaded.is_empty() {
        Some(UiErrorCode::VoicevoxModelMissing.as_str())
    } else {
        None
    };
    json!({
        "request_id": request_id, "engine": astarot_tts::settings::VOICEVOX_CORE, "url": null,
        "connected": error_code.is_none(), "version": if error_code.is_none() { json!(VOICEVOX_CORE_TAG) } else { Value::Null },
        "voices": voices, "error_code": error_code, "voicevox": status,
        "runtime_ready": runtime, "models": downloaded.iter().map(|pack| pack.model.id).collect::<Vec<_>>(),
        // The GPU route is DirectML: Windows only (ADR-019).
        "gpu_route": target == Some(Target::Windows),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_model_catalog::voicevox::find_pack;

    fn place_model(models_root: &Path) {
        place(models_root, "voicevox-vvm-0");
    }

    fn place(models_root: &Path, id: &str) {
        let pack = find_pack(id).unwrap();
        let folder = models_root.join(pack.model.id).join(pack.model.revision);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(pack.model.artifacts[0].filename), b"vvm").unwrap();
    }

    #[test]
    fn each_missing_file_has_its_own_code() {
        let dir = tempfile::tempdir().unwrap();
        let (runtimes, models) = (dir.path().join("vc_runtimes"), dir.path().join("downloaded_models"));
        let worker = dir.path().join("astarot-voicevox-worker");
        assert_eq!(files(None, &runtimes, &models, Some(Target::Linux), 3).unwrap_err(), "voicevox_worker_missing");
        assert_eq!(files(Some(&worker), &runtimes, &models, Some(Target::Linux), 3).unwrap_err(), "voicevox_runtime_missing");
        assert_eq!(files(Some(&worker), &runtimes, &models, None, 3).unwrap_err(), "voicevox_runtime_missing", "no runtime on this platform");
        let answer = voices_answer("r", Some(&worker), &runtimes, &models, Some(Target::Linux), json!({}));
        assert_eq!((answer["connected"].clone(), answer["error_code"].clone(), answer["voices"].clone()), (json!(false), json!("voicevox_runtime_missing"), json!([])));
        place_model(&models);
        let answer = voices_answer("r", Some(&worker), &runtimes, &models, Some(Target::Linux), json!({}));
        assert_eq!(answer["voices"].as_array().unwrap().len(), 10, "the ten talk styles of 0.vvm, listed before the runtime is set up");
        assert_eq!(answer["voices"][9], json!({
            "id": "10", "speaker": "雨晴はう", "style": "ノーマル", "model": "voicevox-vvm-0", "speaker_uuid": "3474ee95-c274-47f9-aa1a-8322163d96f1",
            "credit": "VOICEVOX:雨晴はう", "terms": "https://amehau.com/?page_id=225", "restrictions": ["no_voice_conversion"],
        }));
        assert_eq!(answer["models"], json!(["voicevox-vvm-0"]));
        assert_eq!(answer["gpu_route"], false, "Linux reads on the CPU");
        assert_eq!(voices_answer("r", Some(&worker), &runtimes, &models, Some(Target::Windows), json!({}))["gpu_route"], true);
    }

    // A voice of a pack with restricted characters (Issue #1747) is listed once that pack is
    // downloaded, with its characters' restrictions; the pack is found by its own file.
    #[test]
    fn the_voices_of_each_downloaded_pack_carry_their_characters_restrictions() {
        let dir = tempfile::tempdir().unwrap();
        let (runtimes, models) = (dir.path().join("vc_runtimes"), dir.path().join("downloaded_models"));
        let worker = dir.path().join("astarot-voicevox-worker");
        let mixed = find_pack("voicevox-vvm-15").unwrap();
        place_model(&models);
        assert_eq!(downloaded_model(&models, mixed), None);
        let answer = voices_answer("r", Some(&worker), &runtimes, &models, Some(Target::Linux), json!({}));
        assert!(answer["voices"].as_array().unwrap().iter().all(|voice| voice["model"] == "voicevox-vvm-0"));
        place(&models, "voicevox-vvm-15");
        assert!(downloaded_model(&models, mixed).is_some_and(|path| path.ends_with("15.vvm")));
        let answer = voices_answer("r", Some(&worker), &runtimes, &models, Some(Target::Linux), json!({}));
        assert_eq!(answer["models"], json!(["voicevox-vvm-0", "voicevox-vvm-15"]));
        let mochiko: Vec<&Value> = answer["voices"].as_array().unwrap().iter().filter(|v| v["speaker"] == "もち子さん").collect();
        assert_eq!(mochiko.len(), 6);
        assert_eq!(mochiko[0]["credit"], "VOICEVOX:もち子(cv 明日葉よもぎ)");
        assert_eq!(mochiko[0]["restrictions"], json!(["company_use_needs_permission", "no_audio_works"]));
        assert_eq!(mochiko[0]["model"], "voicevox-vvm-15");
        let sayo = answer["voices"].as_array().unwrap().iter().find(|v| v["speaker"] == "小夜/SAYO").unwrap();
        assert_eq!(sayo["restrictions"], json!([]), "a standard character of the same pack");
    }

    #[test]
    fn unknown_codes_are_one_fixed_code() {
        assert_eq!(static_code("voicevox_gpu_unavailable"), "voicevox_gpu_unavailable");
        assert_eq!(static_code("anything else"), "voicevox_worker_failed");
        // The codes the list held as strings until #1796 are kept as they are; another code of
        // text to speech is not one in-app VOICEVOX ends with.
        let kept = [
            "voicevox_worker_missing", "voicevox_runtime_missing", "voicevox_model_missing", "voicevox_worker_failed",
            "voicevox_worker_exited", "voicevox_worker_stalled", "voicevox_runtime_incomplete", "voicevox_library_failed",
            "voicevox_onnxruntime_failed", "voicevox_dictionary_failed", "voicevox_gpu_unavailable", "voicevox_synthesizer_failed",
            "voicevox_model_failed", "voicevox_arguments_invalid", "voicevox_style_missing", "voicevox_text_invalid",
            "voicevox_synthesis_failed", "tts_engine_voice_missing", "tts_engine_voice_unset", "tts_engine_language", "invalid_text",
            "cancelled", "audio_duration_limit",
        ];
        for code in kept {
            assert_eq!(static_code(code), code);
        }
        assert_eq!(static_code("transport_error"), "voicevox_worker_failed");
    }
}
