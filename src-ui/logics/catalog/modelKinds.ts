// The kinds of model the app downloads or takes from the user, and the runtimes it fetches for
// them, declared once (#1333). The model downloads, the speech servers' page, the first-run setup
// and the translation and voice changer pages take their lists from here.
//
// A kind is a catalog row's `target` (/get/data/model_download_catalog). The core holds the same
// kinds (TARGETS in native/model-catalog/src/lib.rs, the targets a model of one's own may be
// registered for in native/ops/src/downloads/user_models.rs, the profiles of the speech servers in
// native/speech-server/src/settings.rs) and the runtimes (native/voice-conversion/src/runtime.rs);
// catalog.test.ts keeps them equal.
//
// No imports and no hooks here, so every part of the UI, its tests and the test harness read the
// same table.

export interface ModelKind {
    readonly id: string;
    // A voice of text to speech, read through the speech server of the same name.
    readonly speech: boolean;
    // The files a model of one's own takes, the model file first (required), then the RVC index
    // (optional); empty when the kind takes none.
    readonly userFiles: readonly (readonly [role: string, suffix: string])[];
    // Its downloads hold no path in the settings: the core finds a verified download by its catalog
    // id, and the local translation marks its model downloaded when it is applied.
    readonly pathless: boolean;
}

const GGUF = [["model", ".gguf"]] as const;

export const MODEL_KINDS = Object.freeze([
    { id: "japanese", speech: true, userFiles: GGUF, pathless: false },
    { id: "multilingual", speech: true, userFiles: GGUF, pathless: false },
    { id: "asr", speech: false, userFiles: GGUF, pathless: false },
    { id: "vad", speech: false, userFiles: GGUF, pathless: false },
    { id: "diarization", speech: false, userFiles: GGUF, pathless: false },
    { id: "rvc", speech: false, userFiles: [["model", ".pth"], ["index", ".index"]], pathless: false },
    { id: "ocr", speech: false, userFiles: [], pathless: true },
    { id: "translation", speech: false, userFiles: [], pathless: true },
    // The voice models of in-app VOICEVOX (ADR-019): the worker finds a download by its catalog id.
    { id: "voicevox", speech: false, userFiles: [], pathless: true },
] as const satisfies readonly ModelKind[]);

export type ModelKindId = (typeof MODEL_KINDS)[number]["id"];

export const MODEL_KIND_IDS: readonly ModelKindId[] = Object.freeze(MODEL_KINDS.map(kind => kind.id));

// The voices of text to speech, Japanese first: the speech servers of the same names read them.
export const SPEECH_KINDS = Object.freeze(MODEL_KINDS.filter(kind => kind.speech).map(kind => kind.id)) as readonly ("japanese" | "multilingual")[];

// The kinds a model of one's own may be registered for, with the files each takes.
export const USER_MODEL_KINDS: Readonly<Record<string, ModelKind["userFiles"]>> = Object.freeze(Object.fromEntries(
    MODEL_KINDS.filter(kind => kind.userFiles.length > 0).map(kind => [kind.id, kind.userFiles])));

// The kinds whose downloads hold no path in the settings.
export const PATHLESS_KINDS: readonly ModelKindId[] = Object.freeze(MODEL_KINDS.filter(kind => kind.pathless).map(kind => kind.id));

// The servers the speech settings configure, one per profile, the two voices first
// (native/speech-server/src/settings.rs). The speech recognition server may also run Listening's own
// model on a server of its own (asr_listening, #1242), which has no profile of its own.
export const SPEECH_SERVER_PROFILES = Object.freeze(["japanese", "multilingual", "asr"] as const);
export type SpeechServerProfile = (typeof SPEECH_SERVER_PROFILES)[number];

// The runtimes the app fetches after the user's consent (/get/data/vc_runtime_catalog), by id. The
// GPU builds of ONNX Runtime run the local translation (core-integration, decision 2 (c)); the
// DirectML one runs the voice changer's worker too. llama.cpp's Vulkan build runs a translation LLM
// (ADR-015). VOICEVOX CORE runs in-app VOICEVOX (ADR-019).
export const RUNTIMES = Object.freeze({
    onnxCuda: "onnxruntime-cuda",
    onnxDirectml: "onnxruntime-directml",
    llamacppVulkan: "llamacpp-vulkan",
    voicevox: "voicevox",
} as const);

// The runtimes the local translation's ONNX models run on a GPU with, CUDA first (#945).
export const TRANSLATION_GPU_RUNTIMES: readonly string[] = Object.freeze([RUNTIMES.onnxCuda, RUNTIMES.onnxDirectml]);
// The runtimes a translation LLM runs on (decision 5 of the LLM runtime plan).
export const TRANSLATION_LLM_RUNTIMES: readonly string[] = Object.freeze([RUNTIMES.llamacppVulkan]);
