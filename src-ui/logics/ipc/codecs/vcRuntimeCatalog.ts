import type { VcRuntimeCatalog, VcRuntimeState } from "../../voice/useVcRuntimes.ts";
import { boolean, codec, count, listOf, mapOf, nullable, number, object, optional, string } from "./decode.ts";

// The voice conversion and translation runtimes (native/voice-conversion/src/runtime.rs).

// /get/data/vc_runtime_catalog: the runtimes this PC can set up, and the ids of each role's build.
export const vcRuntimeCatalog = codec<VcRuntimeCatalog>(object({
    roles: object({ onnx_cuda: string, onnx_directml: string, translation_llm: string }),
    runtimes: listOf(object({
        id: string, name: string, version: string, license: string, licenses: listOf(string), notice: string,
        download_bytes: number, disk_bytes: number, destination: string, gpu_ready: boolean, requires_gpu: boolean, device: string,
    })),
}));

// One setup (RuntimeSetup::start): its phase, its steps and the bytes of the step that downloads.
const job = object({
    job_id: string, phase: string, step: count, steps: count, received_bytes: number, total_bytes: number,
    error_code: optional(nullable(string)), warning_code: optional(nullable(string)),
});

// /get/data/vc_runtime_state, polled, and the answers to a setup's start and cancel: the setups by
// runtime, and the folder of each runtime that is ready. The setup pages draw each setup's progress
// and the folder.
export const vcRuntimeState = codec<VcRuntimeState>(object({ observation_id: string, jobs: mapOf(job), installed: mapOf(string) }));
