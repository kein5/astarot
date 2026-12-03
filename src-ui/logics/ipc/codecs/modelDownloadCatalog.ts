import type { ModelDownloadCatalog } from "../../voice/useModelDownloads.ts";
import { anything, boolean, codec, listOf, nullable, number, object, optional, string } from "./decode.ts";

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
        summary: string, languages: listOf(string), recommended_for: listOf(string), stronger: optional(listOf(string)),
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
