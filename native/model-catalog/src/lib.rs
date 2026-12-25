//! The reviewed models ASTAROT offers for download, written once (#1349): the speech, voice and
//! chat-reading entries with their pinned revisions, files, sizes, SHA-256 hashes and licenses.
//!
//! The download manager (`astarot_ops::downloads::catalog`) offers these entries, with the
//! recognizers it builds from speech.cpp's own catalog and the local translation models of
//! `native/ops/data/`, and fetches and checks their files. Chat reading
//! (`astarot_ocr_runtime::models`) finds and checks the downloaded files of the `ocr` entries.
//! Both read this table; neither keeps a copy of it. The crate is data only: it depends on
//! nothing, so chat reading does not pull in the HTTP and telemetry of `native/ops`.
//!
//! Revision, size and hash change together, in a review, never at run time. A change to an entry
//! bumps `CATALOG_VERSION` in `native/ops/src/downloads/catalog.rs`, so that a consent given to
//! the entry as it was fails. The rules every entry keeps (ids, repositories, pins, file names
//! and roles) are checked where the whole catalog is known, by `validate_catalog` there; the tests
//! of this crate check what only the table can get wrong.

mod entries;
pub mod voicevox;

pub use entries::{AFTER_RECOGNIZERS, BEFORE_RECOGNIZERS};

/// The targets of the entries the catalog offers (`catalog.py`'s list), the local translation
/// models apart ([`TRANSLATION_TARGET`]).
pub const TARGETS: [&str; 8] = ["japanese", "multilingual", "asr", "vad", "diarization", "rvc", OCR_TARGET, CODEC_DECODER_TARGET];
/// The target of chat reading's entries.
pub const OCR_TARGET: &str = "ocr";
/// The target of optional TTS codec decoders (such as `fast-24k` for `irodori-cpu`, ADR-031).
pub const CODEC_DECODER_TARGET: &str = "codec_decoder";
/// The target of the local translation models. Their entries are the reviewed data of
/// `native/ops/data/translation_models.json`, not of this table.
pub const TRANSLATION_TARGET: &str = "translation";
/// The target of the VOICEVOX voice models, which are listed apart in [`voicevox`].
pub use voicevox::VOICEVOX_TARGET;

/// What the app does with the models of one target, declared once (#1579). The downloads, the
/// models of one's own and the applying of paths read it here, and the catalog's answer
/// (`/get/data/model_download_catalog`, `kinds`) sends it to the UI, which keeps no list of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    /// The target of the kind's entries and of the models registered for it.
    pub id: &'static str,
    /// A voice of text to speech, read through the speech server of the same name.
    pub speech: bool,
    /// The files a model of one's own takes, as `(role, suffix)`: the model file first, which is
    /// required, then the optional ones (the RVC index). Empty: no model of one's own is taken.
    pub user_files: &'static [(&'static str, &'static str)],
    /// Its downloads hold no path in the settings: chat reading and the local translation find a
    /// verified download by its catalog id, and the local translation marks its model downloaded
    /// when it is applied.
    pub pathless: bool,
}

const GGUF: &[(&str, &str)] = &[("model", ".gguf")];

/// The kinds, in the order the catalog's targets are listed: [`TARGETS`], then
/// [`TRANSLATION_TARGET`].
pub const KINDS: [Kind; 10] = [
    Kind { id: "japanese", speech: true, user_files: GGUF, pathless: false },
    Kind { id: "multilingual", speech: true, user_files: GGUF, pathless: false },
    Kind { id: "asr", speech: false, user_files: GGUF, pathless: false },
    Kind { id: "vad", speech: false, user_files: GGUF, pathless: false },
    Kind { id: "diarization", speech: false, user_files: GGUF, pathless: false },
    Kind { id: "rvc", speech: false, user_files: &[("model", ".pth"), ("index", ".index")], pathless: false },
    Kind { id: OCR_TARGET, speech: false, user_files: &[], pathless: true },
    Kind { id: CODEC_DECODER_TARGET, speech: false, user_files: &[], pathless: true },
    Kind { id: TRANSLATION_TARGET, speech: false, user_files: &[], pathless: true },
    Kind { id: VOICEVOX_TARGET, speech: false, user_files: &[], pathless: true },
];

/// The kind of `target`, if it is one.
pub fn kind(target: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.id == target)
}

/// One file of an entry, stored as `<root>/<id>/<revision>/<filename>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub filename: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// What the file is: `model` and `index` (speech and RVC); `det`, `rec`, `dict` and
    /// `detector` (chat reading).
    pub role: &'static str,
    /// Where the file comes from when that is another pinned repository or another name there.
    /// `None`: `<model.repo>@<model.revision>/<filename>`.
    pub remote: Option<Remote>,
}

/// A file's pinned place in another repository, or under another name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Remote {
    pub repo: &'static str,
    pub revision: &'static str,
    pub path: &'static str,
}

/// One download the user consents to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: &'static str,
    pub target: &'static str,
    pub name: &'static str,
    pub provider: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    pub license: &'static str,
    /// The license texts the review shows, each at a pinned revision or a fixed address.
    pub licenses: &'static [&'static str],
    /// The words the review shows with it (`model_downloads.notice_<notice>` in `locales/`).
    pub notice: &'static str,
    pub artifacts: &'static [Artifact],
}

impl Model {
    /// The entry's file of `role`, if it has one.
    pub fn artifact(&self, role: &str) -> Option<&'static Artifact> {
        self.artifacts.iter().find(|artifact| artifact.role == role)
    }
}

/// Every entry of the table, in the order the catalog lists them.
pub fn models() -> impl Iterator<Item = &'static Model> {
    BEFORE_RECOGNIZERS.iter().chain(AFTER_RECOGNIZERS)
}

/// The entries of `target`, in order.
pub fn of_target(target: &str) -> impl Iterator<Item = &'static Model> + '_ {
    models().filter(move |model| model.target == target)
}

/// The entry `id`, if the table has it.
pub fn find(id: &str) -> Option<&'static Model> {
    models().find(|model| model.id == id)
}

pub const IRODORI_REV: &str = "9db7da1bec3d1069ef8e29732e0497be60c7b047";
pub const QWEN_REV: &str = "fd9df9364613a92a86b4137074bc281204823033";
pub const RVC_REV: &str = "7a61b17e4f014fc5013a489f2b5cd3a7ee9e2b1a";
/// The revision speech.cpp 0.10.0's own catalog pins for silero-vad.
pub const SILERO_REV: &str = "7fcb7aa2a70c312f8579fc987b3e1cdecf9321ca";
/// The files speech.cpp 0.10.0 names nemotron-3-diarization (docs/models/sortformer.md).
pub const NEMOTRON_DIARIZATION_REV: &str = "9096d41cb78bba7ac882b96d453e25239eac692b";
/// The revisions speech.cpp 0.10.0 and 0.11.0 both pin for irodori-tts, irodori-tts-large and
/// qwen3-tts-1.7b.
pub const IRODORI_SMALL_REV: &str = "66fe2cde1973fd44e7202fbe36df722103958188";
pub const IRODORI_LARGE_REV: &str = "79cae5947a97e941c62912749e1387c8b35ec16b";
pub const QWEN_17B_REV: &str = "a72e6c6575d67652488cdffc1c863215a9899978";
/// The revision speech.cpp 0.15.0 pins for irodori-tts-v5 (Irodori-TTS v5 Small).
pub const IRODORI_V5_REV: &str = "2ee8d8a2446038ea34ef09d55f5c0ad51251af33";
/// The revision speech.cpp 0.16.0 pins for irodori-tts-v5-mf (Irodori-TTS v5 Small MF).
pub const IRODORI_V5_MF_REV: &str = "6b7f6db8ff613a2c176af66abca74abef3164246";

// OCR (chat reading): official PaddleOCR ONNX exports, Apache-2.0. det and rec live in separate
// upstream repositories, so their files carry remote pins and are stored under local names.
// RapidOCR needs the recogniser's character list, which PaddleOCR ships in inference.yml.
// Changing any pin changes the files in <id>/<revision>/: change the id too.
pub const OCR_DET_REPO: &str = "PaddlePaddle/PP-OCRv6_small_det_onnx";
pub const OCR_DET_REV: &str = "28fe5895c24fd108c19eb3e8479f4ab385fbfc62";
pub const OCR_REC_REPO: &str = "PaddlePaddle/PP-OCRv6_small_rec_onnx";
pub const OCR_REC_REV: &str = "b8f84f0b80c529de40b4fbb3544b84fa7233a513";

// VRCT-VOX's own chatbox detector (YOLOX-Tiny, MIT), trained from VRCT-VOX's own frames with
// tools/chatbox_lab. It is not the upstream VRCT detector, which may never be offered here: the
// file name differs on purpose. A new upload needs a new revision, size and hash here, and a
// CATALOG_VERSION bump.
pub const DETECTOR_MODEL_ID: &str = "vrct-vox-chatbox-detector";
pub const DETECTOR_FILE_NAME: &str = "vrct_vox_chatbox_yolox_tiny.onnx";
pub const DETECTOR_REPO: &str = "kein5/vrct-vox-chatbox-detector";
pub const DETECTOR_REVISION: &str = "3febea9f3ad213738730177c7907cc434dca2267";
pub const DETECTOR_SIZE: u64 = 20184371;
pub const DETECTOR_SHA256: &str = "160c4a505bee87d101564c569dff7f0bacd416b9006ec5aa70f8c9d221470ffd";

/// The four Irodori-TTS v5 GGUF models supported by `irodori-cpu` (ADR-031).
pub const IRODORI_V5_MODEL_IDS: [&str; 4] = [
    "irodori-v5-q8",
    "irodori-v5-mf-q8",
    "irodori-v5-pdd4-q8",
    "irodori-v5-pdd2-q8",
];

/// Whether `id` is one of the Irodori-TTS v5 models supported by `irodori-cpu`.
pub fn is_irodori_v5_model(id: &str) -> bool {
    IRODORI_V5_MODEL_IDS.contains(&id)
}

// Semantic-DACVAE-Japanese-32dim Fast Decoder (`fast-24k`, MIT), used by `irodori-cpu` (ADR-031).
// ASTAROT downloads the pinned checkpoint after consent and extracts the verified `fast-24k.gguf`
// locally so `irodori-cpu` never auto-downloads weights at run time.
pub const IRODORI_FAST_24K_ID: &str = "irodori-fast-24k";
pub const IRODORI_FAST_24K_REPO: &str = "Aratako/Semantic-DACVAE-Japanese-32dim-Fast-Decoder";
pub const IRODORI_FAST_24K_REV: &str = "07a777cadedefe89c69a542abf3299b9f90e98c0";
pub const IRODORI_FAST_24K_FILE: &str = "weights.pth";
pub const IRODORI_FAST_24K_SIZE: u64 = 146_453_769;
pub const IRODORI_FAST_24K_SHA256: &str = "32a47bc08975f17a62d1b706f55b1d1971d0cd8df23670a16d12c76c07bce032";
