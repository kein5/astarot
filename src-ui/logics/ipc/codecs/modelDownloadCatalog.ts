import type { ModelDownloadCatalog } from "../../voice/useModelDownloads.ts";
import { anything, boolean, codec, listOf, nullable, number, object, optional, string } from "./decode.ts";

// /get/data/model_download_catalog (native/ops/src/downloads/catalog.rs): the fields the catalog
// pages, the chat reading page and the first-run setup read of each row (ModelCatalogRow).

const validation = object({ state: string, scope: optional(nullable(string)), device: optional(nullable(string)),
    sampled_peak_bytes: optional(nullable(number)) });

const row = object({
    id: string, target: string, name: string, total_bytes: number,
    provider: string, license: string, licenses: listOf(string), source: string, repo: string, destination: string, notice: string,
    sources: optional(listOf(string)),
    artifacts: listOf(object({ filename: string, size: number })),
    profile: optional(nullable(object({
        summary: string, languages: listOf(string), recommended_for: listOf(string),
        memory_bytes: nullable(number), memory_measured_on: nullable(string), tier: nullable(string), cpu: string, gpu: string,
    }))),
    speech: optional(nullable(object({
        name: string, label: string, type: string, default: boolean, languages: optional(listOf(string)), detects: optional(boolean),
    }))),
    guidance: optional(nullable(object({ tier: optional(string), reference_memory_bytes: nullable(number), validation }))),
    restrictions: anything,
});

export const modelDownloadCatalog = codec<ModelDownloadCatalog>(object({ catalog_version: string, models: listOf(row) }));
