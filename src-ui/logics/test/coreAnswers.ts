import type { VcRuntimeCatalog } from "../voice/useVcRuntimes.ts";
import { readFileSync } from "node:fs";
import type { ModelKinds } from "../voice/modelCatalog.ts";

// The core's own answers on a fresh configuration (src-ui/logics/ipc/codecs/core_payloads.json,
// written by native/core/tests/ui_payloads.rs), for the tests that need an answer of the core's
// shape (#1334).
const payloads: unknown = JSON.parse(readFileSync(new URL("../ipc/codecs/core_payloads.json", import.meta.url), "utf8"));
export const CORE_ANSWERS = (typeof payloads === "object" && payloads !== null && "answers" in payloads
    ? payloads.answers : {}) as Readonly<Record<string, unknown>>;

// A write that answers with what it saved has its read's answer, which the core gives as well.
export const READ_OF: Readonly<Record<string, string>> = {
    "/set/data/voice_settings": "/get/data/voice_settings",
    "/set/data/speech_server_settings": "/get/data/speech_server_settings",
    "/set/data/direct_voice_settings": "/get/data/direct_voice_state",
    "/set/data/realtime_asr_settings": "/get/data/realtime_asr_settings",
};

// The core's answer to an endpoint, or to the read whose answer a write gives; undefined without one.
export const coreAnswerOf = (endpoint: string): unknown => CORE_ANSWERS[READ_OF[endpoint] ?? endpoint];

// The kinds of model the core sends with its catalog (#1579), for a test's catalog of its own.
export const CORE_MODEL_KINDS = (coreAnswerOf("/get/data/model_download_catalog") as { kinds: ModelKinds }).kinds;

export const CORE_RUNTIME_ROLES = (coreAnswerOf("/get/data/vc_runtime_catalog") as VcRuntimeCatalog).roles;
