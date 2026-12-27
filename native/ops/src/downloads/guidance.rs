//! Measured examples, not minimum requirements or cross-vendor guarantees ([`guidance.py`]).
//!
//! Memory: speech.cpp v0.9.0 model docs, RTX 2080/Vulkan, 20 Japanese sentences, seed 1.
//! Values are decimal GB. Validation is recorded separately per fixed artifact; no model is
//! executed here. Summary: docs/internals/model-downloads.md.
//!
//! Local translation (core only; Python has no translation entries): the peak working set of
//! `astarot-translate` while translating 30 English→Japanese and 30 Japanese→English sentences on
//! the CPU (Windows 11, ONNX Runtime 1.32.0, 4 threads), the figure of the download notice
//! `translation_nllb_600m`. NLLB-200 distilled 1.3B and M2M100 1.2B were measured on Linux instead
//! (scope `translation_onnx_cpu_linux`): the largest resident set (VmHWM) over the same sentences
//! and 61 more, reached while loading, as the peak working set is. A model not measured stays
//! `unknown`.
//!
//! [`guidance.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/guidance.py

use crate::json::{Json, Object};

const RTX_4080_SUPER: &str = "NVIDIA GeForce RTX 4080 SUPER";
const I7_1255U: &str = "Intel Core i7-1255U";
const RYZEN_9_9950X3D: &str = "AMD Ryzen 9 9950X3D";
/// NLLB-200 distilled 600M, int8 (PR #687): 1,490,300,928 bytes, about 1.39 GiB.
const NLLB_600M_PEAK: u64 = 1_490_300_928;
/// M2M100 418M, int8 (PR #687), measured the same way: 1,044,295,680 bytes, about 0.97 GiB.
const M2M100_418M_PEAK: u64 = 1_044_295_680;
/// NLLB-200 distilled 1.3B, int8, the published files: VmHWM on Linux (ONNX Runtime 1.32.0, 4
/// threads), 2,841,083,904 bytes, about 2.65 GiB. Not the Windows working set of the two above.
const NLLB_1_3B_PEAK: u64 = 2_841_083_904;
/// M2M100 1.2B, int8, the files staged for publishing (2026-12-02), measured as NLLB-200 distilled
/// 1.3B was: VmHWM on Linux, the larger of two runs, 2,401,570,816 bytes, about 2.24 GiB.
const M2M100_1_2B_PEAK: u64 = 2_401_570_816;

fn validation(state: &str, scope: Option<&str>, device: Option<&str>, sampled_peak_bytes: Option<u64>) -> Object {
    let mut object = Object::new().with("state", state).with("scope", scope).with("device", device);
    if let Some(peak) = sampled_peak_bytes {
        object.insert("sampled_peak_bytes", peak);
    }
    object
}

fn guidance(tier: &str, reference_memory_bytes: Option<u64>, validation: Object) -> Json {
    Object::new().with("tier", tier).with("reference_memory_bytes", reference_memory_bytes).with("validation", validation).into()
}

/// `{tier, reference_memory_bytes, validation: {state, scope, device[, sampled_peak_bytes]}}`.
pub fn model_guidance(id: &str) -> Json {
    match id {
        "irodori-v41-f16" => guidance("standard", Some(2_300_000_000), validation("passed", Some("tts_native_vulkan"), Some(RTX_4080_SUPER), None)),
        "irodori-v41-q8" => guidance("compact", Some(1_590_000_000), validation("passed", Some("tts_native_vulkan"), Some(RTX_4080_SUPER), Some(1_571_815_424))),
        "qwen3-06b-q8" => guidance("standard", Some(1_330_000_000), validation("passed", Some("tts_native_vulkan"), Some(RTX_4080_SUPER), Some(1_396_703_232))),
        "qwen3-06b-q5" => guidance("compact", Some(990_000_000), validation("passed", Some("tts_native_vulkan"), Some(RTX_4080_SUPER), Some(1_048_576_000))),
        // speech.cpp 0.10.0 model cards (RTX 2080, Vulkan); not yet checked here.
        "irodori-v41-small-f16" => guidance("standard", Some(2_200_000_000), validation("pending", None, None, None)),
        // Both PDD files include both distilled decoders. Reference: 1.98 GiB on Vulkan
        // (speech.cpp 0.19.0). Sampled after synthesis, as in resource_budget::TTS_LOADS.
        "irodori-v5-pdd4-q8" | "irodori-v5-pdd2-q8" => guidance("standard", Some(2_126_008_812), validation("passed", Some("tts_speechcpp_0190_vulkan"), Some(RTX_4080_SUPER), Some(2_340_421_632))),
        "irodori-v4-large-q8" => guidance("large", Some(4_445_291_151), validation("pending", None, None, None)),
        // The reference: speech.cpp 0.15.0's model docs (RTX 2080, Vulkan, 1.95 GiB). The peak: the
        // whole card's increase while the bundled speech.cpp 0.15.0 read 20 Japanese sentences on
        // 2026-12-09, 3,820 MiB, twice the memory it takes once loaded (1,945 MiB).
        "irodori-v5-q8" => guidance("standard", Some(2_093_796_557), validation("passed", Some("tts_speechcpp_0150_vulkan"), Some(RTX_4080_SUPER), Some(4_005_560_320))),
        // The reference: speech.cpp 0.16.0's model docs (RTX 2080, Vulkan, 1.88 GiB). The peak: the
        // whole card's increase while the bundled speech.cpp 0.16.0 read 20 Japanese sentences on
        // 2026-12-11, 3,180 MiB, against 1,918 MiB once loaded and v5's 3,819 MiB on the same run.
        "irodori-v5-mf-q8" => guidance("standard", Some(2_018_634_629), validation("passed", Some("tts_speechcpp_0160_vulkan"), Some(RTX_4080_SUPER), Some(3_334_471_680))),
        // Fast 24 kHz codec decoder for irodori-cpu (ADR-031): ~837 MiB peak RSS with v5 Small MF on Linux x64 CPU.
        "irodori-fast-24k" => guidance("compact", Some(36_973_632), validation("passed", Some("tts_irodori_cpu_021_linux"), Some(RYZEN_9_9950X3D), Some(877_342_720))),
        "rvc-saisho" => guidance("voice", None, validation("passed", Some("rvc_runtime"), None, None)),
        // The translation's catalog id (publish.py), not the CTranslate2 weight's name.
        "nllb-200-distilled-600m-onnx-int8" => {
            guidance("translation", Some(NLLB_600M_PEAK), validation("passed", Some("translation_onnx_cpu"), Some(I7_1255U), Some(NLLB_600M_PEAK)))
        }
        "m2m100-418m-onnx-int8" => {
            guidance("translation", Some(M2M100_418M_PEAK), validation("passed", Some("translation_onnx_cpu"), Some(I7_1255U), Some(M2M100_418M_PEAK)))
        }
        "nllb-200-distilled-1-3b-onnx-int8" => guidance(
            "translation",
            Some(NLLB_1_3B_PEAK),
            validation("passed", Some("translation_onnx_cpu_linux"), Some(RYZEN_9_9950X3D), Some(NLLB_1_3B_PEAK)),
        ),
        "m2m100-1-2b-onnx-int8" => guidance(
            "translation",
            Some(M2M100_1_2B_PEAK),
            validation("passed", Some("translation_onnx_cpu_linux"), Some(RYZEN_9_9950X3D), Some(M2M100_1_2B_PEAK)),
        ),
        _ => guidance("unknown", None, validation("pending", None, None, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_published_translation_models_carry_their_measured_cpu_memory() {
        for (id, peak, scope) in [
            ("nllb-200-distilled-600m-onnx-int8", NLLB_600M_PEAK, "translation_onnx_cpu"),
            ("m2m100-418m-onnx-int8", M2M100_418M_PEAK, "translation_onnx_cpu"),
            ("nllb-200-distilled-1-3b-onnx-int8", NLLB_1_3B_PEAK, "translation_onnx_cpu_linux"),
            ("m2m100-1-2b-onnx-int8", M2M100_1_2B_PEAK, "translation_onnx_cpu_linux"),
        ] {
            let found = model_guidance(id);
            assert_eq!(found.get("tier").and_then(Json::as_str), Some("translation"), "{id}");
            assert_eq!(found.get("reference_memory_bytes").cloned(), Some(Json::from(peak)), "{id}");
            let validation = found.get("validation").unwrap();
            assert_eq!(validation.get("state").and_then(Json::as_str), Some("passed"), "{id}");
            assert_eq!(validation.get("scope").and_then(Json::as_str), Some(scope), "{id}");
            assert_eq!(validation.get("sampled_peak_bytes").cloned(), Some(Json::from(peak)), "{id}");
        }
    }

    #[test]
    fn translation_models_not_measured_have_no_figure() {
        for id in ["nllb-200-3-3b-onnx-int8", "nllb-200-distilled-600M-ct2-int8"] {
            let found = model_guidance(id);
            assert_eq!(found.get("tier").and_then(Json::as_str), Some("unknown"), "{id}");
            assert_eq!(found.get("reference_memory_bytes"), Some(&Json::Null), "{id}");
        }
    }

    #[test]
    fn speech_models_report_their_reference_memory_and_sampled_peaks() {
        let pdd4 = model_guidance("irodori-v5-pdd4-q8");
        assert_eq!(pdd4, model_guidance("irodori-v5-pdd2-q8"));
        assert_eq!(pdd4.get("tier").and_then(Json::as_str), Some("standard"));
        assert_eq!(pdd4.get("reference_memory_bytes"), Some(&Json::from(2_126_008_812_u64)));
        let pdd_validation = pdd4.get("validation").unwrap();
        assert_eq!(pdd_validation.get("scope").and_then(Json::as_str), Some("tts_speechcpp_0190_vulkan"));
        assert_eq!(pdd_validation.get("device").and_then(Json::as_str), Some(RTX_4080_SUPER));
        assert_eq!(pdd_validation.get("sampled_peak_bytes"), Some(&Json::from(2_340_421_632_u64)));

        let large = model_guidance("irodori-v4-large-q8");
        assert_eq!(large.get("tier").and_then(Json::as_str), Some("large"));
        assert_eq!(large.get("reference_memory_bytes"), Some(&Json::from(4_445_291_151_u64)));
        assert_eq!(large.get("validation").unwrap().get("state").and_then(Json::as_str), Some("pending"));
    }

    #[test]
    fn unsampled_entries_omit_sampled_peak_bytes_instead_of_emitting_null() {
        assert_eq!(
            model_guidance("").to_python_compact_ascii(),
            r#"{"tier":"unknown","reference_memory_bytes":null,"validation":{"state":"pending","scope":null,"device":null}}"#
        );
        assert_eq!(
            model_guidance("rvc-saisho").to_python_compact_ascii(),
            r#"{"tier":"voice","reference_memory_bytes":null,"validation":{"state":"passed","scope":"rvc_runtime","device":null}}"#
        );
        let f16 = model_guidance("irodori-v41-f16");
        assert_eq!(f16.get("reference_memory_bytes"), Some(&Json::from(2_300_000_000_u64)));
        assert!(f16.get("validation").unwrap().get("sampled_peak_bytes").is_none());
    }

    #[test]
    fn translation_models_record_their_measurement_devices() {
        for (id, device) in [
            ("nllb-200-distilled-600m-onnx-int8", I7_1255U),
            ("m2m100-418m-onnx-int8", I7_1255U),
            ("nllb-200-distilled-1-3b-onnx-int8", RYZEN_9_9950X3D),
            ("m2m100-1-2b-onnx-int8", RYZEN_9_9950X3D),
        ] {
            assert_eq!(model_guidance(id).get("validation").unwrap().get("device").and_then(Json::as_str), Some(device), "{id}");
        }
    }
}
