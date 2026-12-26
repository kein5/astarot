//! The entries. Comments for single entries are in [`catalog.py`]: Q8_0 for Nemotron is the file
//! speech.cpp fetches for that name; the VAD and diarization entries apply to fields of the asr
//! profile, not to its recognizer.
//!
//! [`catalog.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/catalog.py

use crate::*;

const fn file(filename: &'static str, size: u64, sha256: &'static str, role: &'static str) -> Artifact {
    Artifact { filename, size, sha256, role, remote: None }
}

const fn pinned(filename: &'static str, size: u64, sha256: &'static str, role: &'static str, (repo, revision, path): (&'static str, &'static str, &'static str)) -> Artifact {
    Artifact { filename, size, sha256, role, remote: Some(Remote { repo, revision, path }) }
}

// Both PDD downloads use the same naming scheme. Keep the license links
// pinned to the exact repository and revision used to fetch the weights.
macro_rules! irodori_pdd {
    ($steps:literal, $revision:literal, $size:literal, $sha256:literal) => {{
        macro_rules! source {
            ($suffix:literal) => {
                concat!("sakasegawa/Irodori-TTS-v5-Small-PDD-", $steps, "step-GGUF", $suffix)
            };
        }
        Model {
            id: concat!("irodori-v5-pdd", $steps, "-q8"),
            target: "japanese",
            name: concat!("Irodori-TTS v5 Small PDD", $steps, " · Q8_0"),
            provider: "DeNA / Aratako / sakasegawa",
            repo: source!(""),
            revision: $revision,
            license: "MIT + Apache-2.0",
            licenses: &[
                concat!("https://huggingface.co/", source!("/blob/"), $revision, "/README.md"),
                concat!("https://huggingface.co/", source!("/blob/"), $revision, "/LICENSE-MIT"),
                concat!("https://huggingface.co/", source!("/blob/"), $revision, "/LICENSE-APACHE-2.0"),
            ],
            notice: "irodori_v5_pdd",
            artifacts: &[file(concat!("Irodori-TTS-1.3B-PDD-", $steps, "step-v5-Q8_0.gguf"), $size, $sha256, "model")],
        }
    }};
}

/// The entries the catalog lists first, before the recognizers it builds from speech.cpp's
/// catalog: a voice for each speech target and for RVC.
pub const BEFORE_RECOGNIZERS: &[Model] = &[
    Model {
        id: "irodori-v41-f16",
        target: "japanese",
        name: "Irodori-TTS v4.1 Small MF · F16",
        provider: "Aratako / sakasegawa",
        repo: "sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF",
        revision: IRODORI_REV,
        license: "MIT + Apache-2.0",
        licenses: &[
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF/blob/9db7da1bec3d1069ef8e29732e0497be60c7b047/README.md",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF/blob/9db7da1bec3d1069ef8e29732e0497be60c7b047/LICENSE-MIT",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF/blob/9db7da1bec3d1069ef8e29732e0497be60c7b047/LICENSE-APACHE-2.0",
        ],
        notice: "irodori",
        artifacts: &[file("Irodori-TTS-866M-MF-v4.1-F16.gguf", 1920321792, "e237dc3eefe469b8bba87872beacf12fb7fe00dbdf85767edca8ec04ab910d13", "model")],
    },
    Model {
        id: "qwen3-06b-q8",
        target: "multilingual",
        name: "Qwen3-TTS 12Hz 0.6B CustomVoice · Q8_0",
        provider: "Qwen / sakasegawa",
        repo: "sakasegawa/Qwen3-TTS-12Hz-0.6B-CustomVoice-GGUF",
        revision: QWEN_REV,
        license: "Apache-2.0",
        licenses: &["https://huggingface.co/sakasegawa/Qwen3-TTS-12Hz-0.6B-CustomVoice-GGUF/blob/fd9df9364613a92a86b4137074bc281204823033/README.md", "https://www.apache.org/licenses/LICENSE-2.0"],
        notice: "qwen",
        artifacts: &[file("Qwen3-TTS-12Hz-0.6B-CustomVoice-Q8_0.gguf", 1213534464, "f606ea3981aa42762b16db9a94826d2d560eb60f0b102001618f40d5a2f78cc6", "model")],
    },
    Model {
        id: "rvc-saisho",
        target: "rvc",
        name: "Saisho Utane · RVC v2",
        provider: "Saisho Utane",
        repo: "Saisho-Utane/Saisho-Model-RVC",
        revision: RVC_REV,
        license: "CC BY 4.0",
        licenses: &["https://huggingface.co/Saisho-Utane/Saisho-Model-RVC/blob/7a61b17e4f014fc5013a489f2b5cd3a7ee9e2b1a/README.md", "https://creativecommons.org/licenses/by/4.0/"],
        notice: "rvc",
        artifacts: &[
            file("model.pth", 57577658, "82312a29a3996a451aaa3d3776566cec85b47b5414fce53da82b2d66b04f3d35", "model"),
            file("model.index", 278065619, "e9f7396e5db3077274c720d055e43abb8f1eac5609cbdf48b198ca4f4a35cad5", "index"),
        ],
    },
];

/// The entries the catalog lists after the recognizers: VAD, diarization, the other voices and
/// chat reading's models.
pub const AFTER_RECOGNIZERS: &[Model] = &[
    Model {
        id: "silero-vad-v62",
        target: "vad",
        name: "Silero VAD v6.2 · F32",
        provider: "Silero Team / sakasegawa",
        repo: "sakasegawa/silero-vad-GGUF",
        revision: SILERO_REV,
        license: "MIT",
        licenses: &[
            "https://huggingface.co/sakasegawa/silero-vad-GGUF/blob/7fcb7aa2a70c312f8579fc987b3e1cdecf9321ca/README.md",
            "https://huggingface.co/sakasegawa/silero-vad-GGUF/blob/7fcb7aa2a70c312f8579fc987b3e1cdecf9321ca/LICENSE",
        ],
        notice: "silero",
        artifacts: &[file("silero-vad-309K-v6.2-F32.gguf", 1238624, "2fc312514e5fc4fa4ffd02b25c76a4853fa4130e8fb9777d01502183b01238cb", "model")],
    },
    Model {
        id: "nemotron-3-diarization-q8",
        target: "diarization",
        name: "Nemotron 3 Diarization · Q8_0 (up to 8 speakers)",
        provider: "NVIDIA / sakasegawa",
        repo: "sakasegawa/Nemotron-3-Diarization-GGUF",
        revision: NEMOTRON_DIARIZATION_REV,
        license: "OpenMDW-1.1",
        licenses: &[
            "https://huggingface.co/sakasegawa/Nemotron-3-Diarization-GGUF/blob/9096d41cb78bba7ac882b96d453e25239eac692b/README.md",
            "https://huggingface.co/sakasegawa/Nemotron-3-Diarization-GGUF/blob/9096d41cb78bba7ac882b96d453e25239eac692b/LICENSE.OpenMDW-1.1",
        ],
        notice: "nemotron_diarization",
        artifacts: &[file("Nemotron-3-Diarization-99M-Q8_0.gguf", 106179488, "336df6350dce2ea5ff06aa6e2b249d331a859ced13305fbb45c44bdb3c0abe20", "model")],
    },
    Model {
        id: "irodori-v41-q8",
        target: "japanese",
        name: "Irodori-TTS v4.1 Small MF · Q8_0",
        provider: "Aratako / sakasegawa",
        repo: "sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF",
        revision: IRODORI_REV,
        license: "MIT + Apache-2.0",
        licenses: &[
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF/blob/9db7da1bec3d1069ef8e29732e0497be60c7b047/README.md",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF/blob/9db7da1bec3d1069ef8e29732e0497be60c7b047/LICENSE-MIT",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF/blob/9db7da1bec3d1069ef8e29732e0497be60c7b047/LICENSE-APACHE-2.0",
        ],
        notice: "irodori",
        artifacts: &[file("Irodori-TTS-866M-MF-v4.1-Q8_0.gguf", 1207133984, "2d161b0bbcd74f906f6b07e03d031075f8ae916db1b8bd4daf16cb37b451086a", "model")],
    },
    Model {
        id: "qwen3-06b-q5",
        target: "multilingual",
        name: "Qwen3-TTS 12Hz 0.6B CustomVoice · Q5_K",
        provider: "Qwen / sakasegawa",
        repo: "sakasegawa/Qwen3-TTS-12Hz-0.6B-CustomVoice-GGUF",
        revision: QWEN_REV,
        license: "Apache-2.0",
        licenses: &["https://huggingface.co/sakasegawa/Qwen3-TTS-12Hz-0.6B-CustomVoice-GGUF/blob/fd9df9364613a92a86b4137074bc281204823033/README.md", "https://www.apache.org/licenses/LICENSE-2.0"],
        notice: "qwen",
        artifacts: &[file("Qwen3-TTS-12Hz-0.6B-CustomVoice-Q5_K.gguf", 873894144, "4bb9ba9e822ab614798c416c7f0187994f349be41221966fa911aca24f237930", "model")],
    },
    // More speech.cpp TTS models (TTS_CATALOG in catalog.py): what speech.cpp 0.10.0 and 0.11.0
    // fetch for irodori-tts, irodori-tts-large and qwen3-tts-1.7b. drama-3 is left out.
    Model {
        id: "irodori-v41-small-f16",
        target: "japanese",
        name: "Irodori-TTS v4.1 Small · F16",
        provider: "Aratako / sakasegawa",
        repo: "sakasegawa/Irodori-TTS-v4.1-Small-GGUF",
        revision: IRODORI_SMALL_REV,
        license: "MIT + Apache-2.0",
        licenses: &[
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-GGUF/blob/66fe2cde1973fd44e7202fbe36df722103958188/README.md",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-GGUF/blob/66fe2cde1973fd44e7202fbe36df722103958188/LICENSE-MIT",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-GGUF/blob/66fe2cde1973fd44e7202fbe36df722103958188/LICENSE-APACHE-2.0",
        ],
        notice: "irodori",
        artifacts: &[file("Irodori-TTS-859M-v4.1-F16.gguf", 1905903936, "f334932bdf166579bada0a3c8bdabb7199af85682fdcefb6f1cb7e444f5c75b3", "model")],
    },
    Model {
        id: "irodori-v4-large-q8",
        target: "japanese",
        name: "Irodori-TTS v4 Large · Q8_0",
        provider: "Aratako / sakasegawa",
        repo: "sakasegawa/Irodori-TTS-v4-Large-GGUF",
        revision: IRODORI_LARGE_REV,
        license: "Gemma Terms of Use + MIT + Apache-2.0",
        licenses: &[
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4-Large-GGUF/blob/79cae5947a97e941c62912749e1387c8b35ec16b/README.md",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4-Large-GGUF/blob/79cae5947a97e941c62912749e1387c8b35ec16b/GEMMA_TERMS_OF_USE.md",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4-Large-GGUF/blob/79cae5947a97e941c62912749e1387c8b35ec16b/GEMMA_PROHIBITED_USE_POLICY.md",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4-Large-GGUF/blob/79cae5947a97e941c62912749e1387c8b35ec16b/LICENSE-MIT",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v4-Large-GGUF/blob/79cae5947a97e941c62912749e1387c8b35ec16b/LICENSE-APACHE-2.0",
        ],
        notice: "irodori_large",
        artifacts: &[file("Irodori-TTS-3.4B-v4-Q8_0.gguf", 3875154272, "836a2deda5115e4400d25674612ff30d704a358d0b16cf96a3eb510dc416bc4e", "model")],
    },
    // What speech.cpp 0.15.0 fetches for irodori-tts-v5. The other types of its catalog are left out.
    Model {
        id: "irodori-v5-q8",
        target: "japanese",
        name: "Irodori-TTS v5 Small · Q8_0",
        provider: "Aratako / sakasegawa",
        repo: "sakasegawa/Irodori-TTS-v5-Small-GGUF",
        revision: IRODORI_V5_REV,
        license: "MIT + Apache-2.0",
        licenses: &[
            "https://huggingface.co/sakasegawa/Irodori-TTS-v5-Small-GGUF/blob/2ee8d8a2446038ea34ef09d55f5c0ad51251af33/README.md",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v5-Small-GGUF/blob/2ee8d8a2446038ea34ef09d55f5c0ad51251af33/LICENSE-MIT",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v5-Small-GGUF/blob/2ee8d8a2446038ea34ef09d55f5c0ad51251af33/LICENSE-APACHE-2.0",
        ],
        notice: "irodori_v5",
        artifacts: &[file("Irodori-TTS-1.3B-v5-Q8_0.gguf", 1658369632, "b7e32a22df96c0de6c720b8f1fefcb44e4f4f2660e8e55d1ca310e703ac6cda7", "model")],
    },
    // What speech.cpp 0.16.0 fetches for irodori-tts-v5-mf, v5 Small distilled with MeanFlow. The other
    // types of its catalog are left out, as for v5.
    Model {
        id: "irodori-v5-mf-q8",
        target: "japanese",
        name: "Irodori-TTS v5 Small MF · Q8_0",
        provider: "Aratako / sakasegawa",
        repo: "sakasegawa/Irodori-TTS-v5-Small-MF-GGUF",
        revision: IRODORI_V5_MF_REV,
        license: "MIT + Apache-2.0",
        licenses: &[
            "https://huggingface.co/sakasegawa/Irodori-TTS-v5-Small-MF-GGUF/blob/6b7f6db8ff613a2c176af66abca74abef3164246/README.md",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v5-Small-MF-GGUF/blob/6b7f6db8ff613a2c176af66abca74abef3164246/LICENSE-MIT",
            "https://huggingface.co/sakasegawa/Irodori-TTS-v5-Small-MF-GGUF/blob/6b7f6db8ff613a2c176af66abca74abef3164246/LICENSE-APACHE-2.0",
        ],
        notice: "irodori_v5_mf",
        artifacts: &[file("Irodori-TTS-1.3B-MF-v5-Q8_0.gguf", 1647491296, "4f490910588f6ca63165a397c822f7435d438830bbcbb68b36682c96b163d507", "model")],
    },
    irodori_pdd!(4, "555e378bc9b97d75ea17888bfc2c03dcd256d479", 1759757216, "33b87bec3b9bcc7d777b7ecdaebd2b987584883098e119949f9aaf40cb3ad25d"),
    irodori_pdd!(2, "e74afc94f947742e59ffbbcd85f5ce6c851b72a5", 1759669920, "de80a83609274d9808ea59ddcafdf5ec6208b5e7c73aa273493a7b4250f59976"),
    // Lightweight 24 kHz codec decoder for Irodori-TTS v5 on `irodori-cpu` (ADR-031).
    Model {
        id: IRODORI_FAST_24K_ID,
        target: CODEC_DECODER_TARGET,
        name: "Semantic-DACVAE-Japanese-32dim Fast Decoder · fast-24k",
        provider: "Aratako",
        repo: IRODORI_FAST_24K_REPO,
        revision: IRODORI_FAST_24K_REV,
        license: "MIT",
        licenses: &[
            "https://huggingface.co/Aratako/Semantic-DACVAE-Japanese-32dim-Fast-Decoder/blob/07a777cadedefe89c69a542abf3299b9f90e98c0/README.md",
        ],
        notice: "irodori_fast_24k",
        artifacts: &[file(IRODORI_FAST_24K_FILE, IRODORI_FAST_24K_SIZE, IRODORI_FAST_24K_SHA256, "model")],
    },
    Model {
        id: "qwen3-17b-q8",
        target: "multilingual",
        name: "Qwen3-TTS 12Hz 1.7B CustomVoice · Q8_0",
        provider: "Qwen / sakasegawa",
        repo: "sakasegawa/Qwen3-TTS-12Hz-1.7B-CustomVoice-GGUF",
        revision: QWEN_17B_REV,
        license: "Apache-2.0",
        licenses: &["https://huggingface.co/sakasegawa/Qwen3-TTS-12Hz-1.7B-CustomVoice-GGUF/blob/a72e6c6575d67652488cdffc1c863215a9899978/README.md", "https://www.apache.org/licenses/LICENSE-2.0"],
        notice: "qwen",
        artifacts: &[file("Qwen3-TTS-12Hz-1.7B-CustomVoice-Q8_0.gguf", 2287780352, "1bc0ef69547c003507b6536639a6080c8856382f4d0963b15d4475528330592d", "model")],
    },
    Model {
        id: "ppocrv6-small",
        target: OCR_TARGET,
        name: "PP-OCRv6 small · Japanese, English, Chinese, Latin",
        provider: "PaddlePaddle (PaddleOCR)",
        repo: OCR_REC_REPO,
        revision: OCR_REC_REV,
        license: "Apache-2.0",
        licenses: &[
            "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/blob/b8f84f0b80c529de40b4fbb3544b84fa7233a513/README.md",
            "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det_onnx/blob/28fe5895c24fd108c19eb3e8479f4ab385fbfc62/README.md",
            "https://www.apache.org/licenses/LICENSE-2.0",
        ],
        notice: "ppocr",
        artifacts: &[
            pinned("det.onnx", 9880512, "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e", "det", (OCR_DET_REPO, OCR_DET_REV, "inference.onnx")),
            pinned("rec.onnx", 21159378, "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634", "rec", (OCR_REC_REPO, OCR_REC_REV, "inference.onnx")),
            pinned("rec.yml", 150579, "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1", "dict", (OCR_REC_REPO, OCR_REC_REV, "inference.yml")),
        ],
    },
    Model {
        id: "ppocrv5-korean",
        target: OCR_TARGET,
        name: "PP-OCRv5 mobile · Korean",
        provider: "PaddlePaddle (PaddleOCR)",
        repo: "PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx",
        revision: "5c6f574b8e2230adf4287b33e736d71b9fabd28e",
        license: "Apache-2.0",
        licenses: &["https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/blob/5c6f574b8e2230adf4287b33e736d71b9fabd28e/README.md", "https://www.apache.org/licenses/LICENSE-2.0"],
        notice: "ppocr",
        artifacts: &[
            pinned(
                "rec.onnx",
                13418787,
                "92f0b7785e64fc9090106a241cf4c1eb97472824558272751b88a2a4476d3a08",
                "rec",
                ("PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx", "5c6f574b8e2230adf4287b33e736d71b9fabd28e", "inference.onnx"),
            ),
            pinned(
                "rec.yml",
                96039,
                "f757fa1c40e99edcf27e9cce879b93eb2a51fa46f5ef39095689b8c37dd75998",
                "dict",
                ("PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx", "5c6f574b8e2230adf4287b33e736d71b9fabd28e", "inference.yml"),
            ),
        ],
    },
    Model {
        id: "ppocrv5-cyrillic",
        target: OCR_TARGET,
        name: "PP-OCRv5 mobile · Cyrillic",
        provider: "PaddlePaddle (PaddleOCR)",
        repo: "PaddlePaddle/cyrillic_PP-OCRv5_mobile_rec_onnx",
        revision: "2cef88145434beb8afa9dd82d77d799eb1ad7b29",
        license: "Apache-2.0",
        licenses: &["https://huggingface.co/PaddlePaddle/cyrillic_PP-OCRv5_mobile_rec_onnx/blob/2cef88145434beb8afa9dd82d77d799eb1ad7b29/README.md", "https://www.apache.org/licenses/LICENSE-2.0"],
        notice: "ppocr",
        artifacts: &[
            pinned(
                "rec.onnx",
                8048799,
                "5371ee1ddaa7983cc62d0818d99e982b6804638c85e4f960d59a574094e172e5",
                "rec",
                ("PaddlePaddle/cyrillic_PP-OCRv5_mobile_rec_onnx", "2cef88145434beb8afa9dd82d77d799eb1ad7b29", "inference.onnx"),
            ),
            pinned(
                "rec.yml",
                6991,
                "5c76cc91fa98410178a09f498db10050d0ec1634a660053d3005ab7be581f501",
                "dict",
                ("PaddlePaddle/cyrillic_PP-OCRv5_mobile_rec_onnx", "2cef88145434beb8afa9dd82d77d799eb1ad7b29", "inference.yml"),
            ),
        ],
    },
    Model {
        id: "ppocrv5-thai",
        target: OCR_TARGET,
        name: "PP-OCRv5 mobile · Thai",
        provider: "PaddlePaddle (PaddleOCR)",
        repo: "PaddlePaddle/th_PP-OCRv5_mobile_rec_onnx",
        revision: "1d4adbbafb1034a2fd6618498575b81ea7b69f69",
        license: "Apache-2.0",
        licenses: &["https://huggingface.co/PaddlePaddle/th_PP-OCRv5_mobile_rec_onnx/blob/1d4adbbafb1034a2fd6618498575b81ea7b69f69/README.md", "https://www.apache.org/licenses/LICENSE-2.0"],
        notice: "ppocr",
        artifacts: &[
            pinned(
                "rec.onnx",
                7891015,
                "27618be66018f8598ac0a526a593f9f1cebf794e7eded93428e8fb016e537f5f",
                "rec",
                ("PaddlePaddle/th_PP-OCRv5_mobile_rec_onnx", "1d4adbbafb1034a2fd6618498575b81ea7b69f69", "inference.onnx"),
            ),
            pinned(
                "rec.yml",
                4667,
                "f6ba7fefc38ca1ff398ddafa75d67d16e0b3757c4e6c833adffee98a981766c9",
                "dict",
                ("PaddlePaddle/th_PP-OCRv5_mobile_rec_onnx", "1d4adbbafb1034a2fd6618498575b81ea7b69f69", "inference.yml"),
            ),
        ],
    },
    Model {
        id: "ppocrv5-arabic",
        target: OCR_TARGET,
        name: "PP-OCRv5 mobile · Arabic",
        provider: "PaddlePaddle (PaddleOCR)",
        repo: "PaddlePaddle/arabic_PP-OCRv5_mobile_rec_onnx",
        revision: "14aaedcd75825982689ecf5cd64ab33ee083215a",
        license: "Apache-2.0",
        licenses: &["https://huggingface.co/PaddlePaddle/arabic_PP-OCRv5_mobile_rec_onnx/blob/14aaedcd75825982689ecf5cd64ab33ee083215a/README.md", "https://www.apache.org/licenses/LICENSE-2.0"],
        notice: "ppocr",
        artifacts: &[
            pinned(
                "rec.onnx",
                7998947,
                "799113ebf267fbe742deb99eb36e8d42c9ddc5291ceacf92add41b4d52a59110",
                "rec",
                ("PaddlePaddle/arabic_PP-OCRv5_mobile_rec_onnx", "14aaedcd75825982689ecf5cd64ab33ee083215a", "inference.onnx"),
            ),
            pinned(
                "rec.yml",
                6165,
                "21368419e6c016c31db55d316d59e11c128e1913e6e6fe10287084710043d3a6",
                "dict",
                ("PaddlePaddle/arabic_PP-OCRv5_mobile_rec_onnx", "14aaedcd75825982689ecf5cd64ab33ee083215a", "inference.yml"),
            ),
        ],
    },
    Model {
        id: "ppocrv5-devanagari",
        target: OCR_TARGET,
        name: "PP-OCRv5 mobile · Devanagari",
        provider: "PaddlePaddle (PaddleOCR)",
        repo: "PaddlePaddle/devanagari_PP-OCRv5_mobile_rec_onnx",
        revision: "251aec19e36739540d35e2cc943f6aa7503b98e5",
        license: "Apache-2.0",
        licenses: &["https://huggingface.co/PaddlePaddle/devanagari_PP-OCRv5_mobile_rec_onnx/blob/251aec19e36739540d35e2cc943f6aa7503b98e5/README.md", "https://www.apache.org/licenses/LICENSE-2.0"],
        notice: "ppocr",
        artifacts: &[
            pinned(
                "rec.onnx",
                7912311,
                "cb789212ce96c69d3e74728ae4309d179281d68cb3945d0616b67cafab41c986",
                "rec",
                ("PaddlePaddle/devanagari_PP-OCRv5_mobile_rec_onnx", "251aec19e36739540d35e2cc943f6aa7503b98e5", "inference.onnx"),
            ),
            pinned(
                "rec.yml",
                5027,
                "9bd172dd26440c8ce94d1cde5d5baea6aefdc7cf3c5c8492e0beedef656d4e54",
                "dict",
                ("PaddlePaddle/devanagari_PP-OCRv5_mobile_rec_onnx", "251aec19e36739540d35e2cc943f6aa7503b98e5", "inference.yml"),
            ),
        ],
    },
    Model {
        id: DETECTOR_MODEL_ID,
        target: OCR_TARGET,
        name: "VRCT-VOX chatbox detector · YOLOX-Tiny",
        provider: "VRCT-VOX",
        repo: DETECTOR_REPO,
        revision: DETECTOR_REVISION,
        license: "MIT",
        licenses: &[
            "https://huggingface.co/kein5/vrct-vox-chatbox-detector/blob/3febea9f3ad213738730177c7907cc434dca2267/README.md",
            "https://huggingface.co/kein5/vrct-vox-chatbox-detector/blob/3febea9f3ad213738730177c7907cc434dca2267/LICENSE",
        ],
        notice: "chatbox",
        artifacts: &[file(DETECTOR_FILE_NAME, DETECTOR_SIZE, DETECTOR_SHA256, "detector")],
    },
];
