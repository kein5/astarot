//! In-app `irodori-cpu` in the core (ADR-031): Linux CPU-only Irodori-TTS v5 worker.
//!
//! The worker binary ships in Linux packages (`build/irodori-cpu/irodori-cpu`); Windows and
//! packages without it refuse starts with a fixed code (`irodori_cpu_platform_unsupported` or
//! `irodori_cpu_worker_missing`). The model and optional reference voice file come from
//! `SPEECH_SERVER_SETTINGS.profiles.japanese` (`model` and `voice_file`). The optional `fast-24k`
//! codec decoder (`irodori-fast-24k`) comes from ASTAROT's consent-gated downloads
//! (`downloaded_models/irodori-fast-24k/<revision>/weights.pth`) and is converted locally into
//! `<state_dir>/irodori_cpu_cache`, never fetched by `irodori-cpu`.

use std::path::{Path, PathBuf};

use astarot_model_catalog::{find as find_catalog_model, IRODORI_FAST_24K_ID};
use astarot_tts::irodori_cpu::Files;
use astarot_tts::Code as TtsCode;

use crate::errors::UiErrorCode;

/// Where the consent-downloaded `irodori-fast-24k` `weights.pth` sits on disk, if downloaded.
pub(super) fn downloaded_fast_24k(models_root: &Path) -> Option<PathBuf> {
    let entry = find_catalog_model(IRODORI_FAST_24K_ID)?;
    let artifact = entry.artifacts.first()?;
    let path = models_root.join(entry.id).join(entry.revision).join(artifact.filename);
    path.is_file().then_some(path)
}

/// Resolves the files to start `irodori-cpu worker`, or returns the fixed code of what is missing.
pub(super) fn files(
    linux: bool,
    worker: Option<&Path>,
    japanese_model: &str,
    voice_file: &str,
    models_root: &Path,
    cache_dir: &Path,
) -> Result<Files, &'static str> {
    if !linux {
        return Err(TtsCode::IrodoriCpuPlatformUnsupported.as_str());
    }
    let worker = worker.ok_or(UiErrorCode::IrodoriCpuWorkerMissing.as_str())?.to_owned();
    let trimmed_model = japanese_model.trim();
    if trimmed_model.is_empty() {
        return Err(UiErrorCode::IrodoriCpuModelMissing.as_str());
    }
    let model = PathBuf::from(trimmed_model);
    if !model.is_file() {
        return Err(UiErrorCode::IrodoriCpuModelMissing.as_str());
    }
    let trimmed_voice = voice_file.trim();
    let voice_file = (!trimmed_voice.is_empty()).then(|| PathBuf::from(trimmed_voice)).filter(|p| p.is_file());
    let fast_24k_source = downloaded_fast_24k(models_root);
    Ok(Files { worker, model, voice_file, fast_24k_source, cache_dir: cache_dir.to_path_buf() })
}

/// Maps any `irodori-cpu` error code to a `'static str` for the UI, defaulting to
/// `irodori_cpu_worker_failed`.
pub(super) fn static_code(code: &str) -> &'static str {
    const MISSING: [UiErrorCode; 2] = [UiErrorCode::IrodoriCpuWorkerMissing, UiErrorCode::IrodoriCpuModelMissing];
    const SPEECH: [TtsCode; 15] = [
        TtsCode::IrodoriCpuWorkerFailed,
        TtsCode::IrodoriCpuWorkerExited,
        TtsCode::IrodoriCpuWorkerStalled,
        TtsCode::IrodoriCpuModelUnsupported,
        TtsCode::IrodoriCpuFastDecoderMissing,
        TtsCode::IrodoriCpuPlatformUnsupported,
        TtsCode::TtsEngineVoiceMissing,
        TtsCode::TtsEngineLanguage,
        TtsCode::TtsVoiceCaptionRefused,
        TtsCode::TtsInstructionsRefused,
        TtsCode::TtsTextRefused,
        TtsCode::TtsEngineSynthesisFailed,
        TtsCode::InvalidText,
        TtsCode::Cancelled,
        TtsCode::AudioDurationLimit,
    ];
    MISSING
        .iter()
        .map(|known| known.as_str())
        .chain(SPEECH.iter().map(|known| known.as_str()))
        .find(|known| *known == code)
        .unwrap_or(TtsCode::IrodoriCpuWorkerFailed.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_platform_worker_and_model_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let worker = dir.path().join("irodori-cpu");
        let model = dir.path().join("irodori-v5.gguf");
        std::fs::write(&model, b"gguf").unwrap();
        let models_root = dir.path().join("downloaded_models");
        let cache_dir = dir.path().join("irodori_cpu_cache");

        assert_eq!(
            files(false, Some(&worker), model.to_str().unwrap(), "", &models_root, &cache_dir).unwrap_err(),
            "irodori_cpu_platform_unsupported"
        );
        assert_eq!(
            files(true, None, model.to_str().unwrap(), "", &models_root, &cache_dir).unwrap_err(),
            "irodori_cpu_worker_missing"
        );
        assert_eq!(
            files(true, Some(&worker), "", "", &models_root, &cache_dir).unwrap_err(),
            "irodori_cpu_model_missing"
        );
        let found = files(true, Some(&worker), model.to_str().unwrap(), "", &models_root, &cache_dir).unwrap();
        assert_eq!(found.model, model);
        assert!(found.fast_24k_source.is_none());

        let entry = find_catalog_model(IRODORI_FAST_24K_ID).unwrap();
        let fast_dir = models_root.join(entry.id).join(entry.revision);
        std::fs::create_dir_all(&fast_dir).unwrap();
        let fast_file = fast_dir.join(entry.artifacts[0].filename);
        std::fs::write(&fast_file, b"weights").unwrap();
        let found = files(true, Some(&worker), model.to_str().unwrap(), "", &models_root, &cache_dir).unwrap();
        assert_eq!(found.fast_24k_source, Some(fast_file));
    }

    #[test]
    fn maps_unknown_codes_to_worker_failed() {
        assert_eq!(static_code("irodori_cpu_fast_decoder_missing"), "irodori_cpu_fast_decoder_missing");
        assert_eq!(static_code("irodori_cpu_platform_unsupported"), "irodori_cpu_platform_unsupported");
        assert_eq!(static_code("unknown"), "irodori_cpu_worker_failed");
    }
}
