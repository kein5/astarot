// The runtimes the app fetches after the user's consent (/get/data/vc_runtime_catalog), by id,
// declared once (#1333). The core holds the same ids (native/voice-conversion/src/runtime.rs);
// catalog.test.ts keeps them equal.
//
// No imports and no hooks here, so every part of the UI, its tests and the test harness read the
// same table.

// The GPU builds of ONNX Runtime run the local translation (core-integration, decision 2 (c)); the
// DirectML one runs the voice changer's worker too. llama.cpp's Vulkan build runs a translation LLM
// (ADR-015).
export const RUNTIMES = Object.freeze({
    onnxCuda: "onnxruntime-cuda",
    onnxDirectml: "onnxruntime-directml",
    llamacppVulkan: "llamacpp-vulkan",
} as const);

// The runtimes the local translation's ONNX models run on a GPU with, CUDA first (#945).
export const TRANSLATION_GPU_RUNTIMES: readonly string[] = Object.freeze([RUNTIMES.onnxCuda, RUNTIMES.onnxDirectml]);
// The runtimes a translation LLM runs on (decision 5 of the LLM runtime plan).
export const TRANSLATION_LLM_RUNTIMES: readonly string[] = Object.freeze([RUNTIMES.llamacppVulkan]);
