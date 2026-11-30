import type { VcRuntimeCatalog } from "../voice/useVcRuntimes.ts";
import { readFileSync } from "node:fs";
import type { ModelKinds } from "../voice/modelCatalog.ts";

// The core's own answers on a fresh configuration (src-ui/logics/ipc/codecs/core_payloads.json,
// written by native/core/tests/ui_payloads.rs), for the tests that need an answer of the core's
// shape (#1334).
const payloads: unknown = JSON.parse(readFileSync(new URL("../ipc/codecs/core_payloads.json", import.meta.url), "utf8"));
export const CORE_ANSWERS = (typeof payloads === "object" && payloads !== null && "answers" in payloads
    ? payloads.answers : {}) as Readonly<Record<string, unknown>>;

// A write that answers with what it saved, and a change the core sends itself, has its read's
// answer, which the core gives as well. A message the core sends for the log has the shape of its
// answer to a typed message.
export const READ_OF: Readonly<Record<string, string>> = {
    "/set/data/voice_settings": "/get/data/voice_settings",
    "/set/data/speech_server_settings": "/get/data/speech_server_settings",
    "/set/data/direct_voice_settings": "/get/data/direct_voice_state",
    "/set/data/realtime_asr_settings": "/get/data/realtime_asr_settings",
    "/set/data/selected_tab_no": "/get/data/selected_tab_no",
    "/set/data/selected_your_languages": "/get/data/selected_your_languages",
    "/run/selected_your_languages": "/get/data/selected_your_languages",
    "/set/data/selected_target_languages": "/get/data/selected_target_languages",
    "/run/selected_target_languages": "/get/data/selected_target_languages",
    "/set/data/selected_translation_engines": "/get/data/selected_translation_engines",
    "/run/selected_translation_engines": "/get/data/selected_translation_engines",
    "/run/translation_engines": "/get/data/selectable_translation_engines",
    "/run/selectable_language_list": "/get/data/selectable_language_list",
    "/run/vr_panel_layout": "/get/data/vr_panel_layout",
    "/run/transcription_send_mic_message": "/run/send_message_box",
    "/run/transcription_receive_speaker_message": "/run/send_message_box",
    "/run/transcription_ocr_message": "/run/send_message_box",
};

// The core's answer to an endpoint, or to the read whose answer a write gives; undefined without one.
export const coreAnswerOf = (endpoint: string): unknown => CORE_ANSWERS[READ_OF[endpoint] ?? endpoint];

// The kinds of model the core sends with its catalog (#1579), for a test's catalog of its own.
export const CORE_MODEL_KINDS = (coreAnswerOf("/get/data/model_download_catalog") as { kinds: ModelKinds }).kinds;

export const CORE_RUNTIME_ROLES = (coreAnswerOf("/get/data/vc_runtime_catalog") as VcRuntimeCatalog).roles;
