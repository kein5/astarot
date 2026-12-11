import type { ModelDownloadCatalog, ModelDownloadHardware, ModelDownloadState, UserModels } from "../../voice/useModelDownloads.ts";
import { anything, boolean, codec, listOf, mapOf, nullable, number, object, oneOf, optional, string } from "./decode.ts";

// /get/data/model_download_catalog (native/ops/src/downloads/catalog.rs): the fields the catalog
// pages, the chat reading page and the first-run setup read of each row (ModelCatalogRow), and the
// kinds of model (native/model-catalog's KINDS).

const validation = object({ state: string, scope: optional(nullable(string)), device: optional(nullable(string)),
    sampled_peak_bytes: optional(nullable(number)) });

const row = object({
    id: string, target: string, name: string, total_bytes: number,
    provider: string, license: string, licenses: listOf(string), source: string, repo: string, destination: string, notice: string,
    sources: optional(listOf(string)),
    artifacts: listOf(object({ filename: string, size: number })),
    profile: optional(nullable(object({
        name: optional(string), summary: string, languages: listOf(string), recommended_for: listOf(string), stronger: optional(listOf(string)),
        talk_ai: optional(listOf(string)),
        memory_bytes: nullable(number), memory_measured_on: nullable(string), tier: nullable(string), cpu: string, gpu: string,
    }))),
    speech: optional(nullable(object({
        name: string, label: string, type: string, default: boolean, languages: listOf(string), detects: boolean,
    }))),
    guidance: optional(nullable(object({ tier: optional(string), reference_memory_bytes: nullable(number), validation }))),
    restrictions: anything,
});

// What the app does with the models of each target (#1579): the UI declares no kind of its own.
const kind = object({ id: string, speech: boolean, user_files: listOf(object({ role: string, suffix: string })), pathless: boolean });

export const modelDownloadCatalog = codec<ModelDownloadCatalog>(object({ catalog_version: string, models: listOf(row), kinds: listOf(kind) }));

// One download (Job::to_json in native/ops/src/downloads/manager.rs): what it does, its phase, its
// bytes, and where an applied download put its files, by role.
const job = object({
    job_id: string, action: optional(string), phase: string, received_bytes: number, total_bytes: number,
    paths: optional(mapOf(string)), error_code: optional(nullable(string)),
});

// /get/data/model_download_state, polled, and the answers to a download's start, check, verification,
// cancel and apply (Downloads::state): the downloads by model, the files of each model on disk, by role, and
// the models on the PC a speech server could not use in this run (#517), which the catalogs mark.
export const modelDownloadState = codec<ModelDownloadState>(object({
    observation_id: string, jobs: mapOf(job), downloaded: optional(mapOf(mapOf(string))), unreadable: optional(listOf(string)),
}));

// /get/data/model_download_hardware, polled while it probes, and the answer to a probe
// (HardwareProbe::state in native/ops/src/downloads/hardware.rs): what each device has, in bytes.
const device = object({
    name: optional(string), description: optional(string), kind: oneOf(["cpu", "gpu", "igpu"], "a kind of device"),
    memory_total: nullable(number), memory_free: nullable(number),
});
export const modelDownloadHardware = codec<ModelDownloadHardware>(object({
    observation_id: string, phase: oneOf(["unknown", "probing", "ready", "failed", "closed"], "a phase of the probe"),
    devices: listOf(device), measured_at_ms: optional(nullable(number)), error_code: optional(nullable(string)),
}));

// /get/data/user_models, and the answers to a registration, a removal and a switch
// (UserModels::state in native/ops/src/downloads/user_models.rs): each model the user registered
// under a name, with its files by role and whether they are as they were.
const userModel = object({
    id: string, target: string, name: string, paths: mapOf(string), total_bytes: number, registered_at: nullable(string),
    status: oneOf(["ok", "missing", "changed"], "the state of a model's files"),
});
export const userModels = codec<UserModels>(object({ models: listOf(userModel), error_code: optional(string) }));
