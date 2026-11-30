import assert from "node:assert/strict";
import { test } from "vitest";
import { ANSWER_CODECS, decodeAnswer } from "./index.ts";
import { CORE_ANSWERS, READ_OF, coreAnswerOf } from "../../test/coreAnswers.ts";

// The core's own answers on a fresh configuration (native/core/tests/ui_payloads.rs writes them,
// and fails when the committed file differs): each codec has to take the answer the core gives,
// so a change of shape on either side fails one of the two tests (decided as ★7 (a)).
for (const endpoint of Object.keys(ANSWER_CODECS)) {
    test(`the core's answer to ${endpoint} has the shape the UI decodes`, () => {
        const read = READ_OF[endpoint] ?? endpoint;
        assert.ok(Object.hasOwn(CORE_ANSWERS, read), `core_payloads.json has the answer to ${read}; add it to native/core/tests/ui_payloads.rs`);
        assert.deepEqual(decodeAnswer(endpoint, coreAnswerOf(endpoint)), { ok: true, value: CORE_ANSWERS[read] });
    });
}

test("every answer the core writes for the UI has a codec", () => {
    assert.deepEqual(Object.keys(CORE_ANSWERS).filter(endpoint => !Object.hasOwn(ANSWER_CODECS, endpoint)), []);
});

test("an endpoint without a codec passes its answer as it is", () => {
    const value = { anything: [1] };
    assert.deepEqual(decodeAnswer("/get/data/osc_port", value), { ok: true, value });
});

// The core's catalog with its first row changed, for the refusals of the parts of a row.
const catalogWith = (change: (row: Record<string, unknown>) => Record<string, unknown>) => {
    const catalog = coreAnswerOf("/get/data/model_download_catalog") as { models: Record<string, unknown>[] };
    return { ...catalog, models: [change(catalog.models[0]), ...catalog.models.slice(1)] };
};
const realtimeWith = (change: Record<string, unknown>) => ({ ...(coreAnswerOf("/get/data/realtime_asr_settings") as object), ...change });
// The core's route map with its lanes changed.
const flowWith = (change: (lane: { outputs: { id: string }[] }) => Record<string, unknown>) => {
    const flow = coreAnswerOf("/get/data/io_flow") as { voice: { outputs: { id: string }[] }; chat: { outputs: { id: string }[] } };
    return { ...flow, voice: change(flow.voice), chat: change(flow.chat) };
};
const languagesWith = (endpoint: string, change: Record<string, unknown>) => ({ ...(coreAnswerOf(endpoint) as object), ...change });
const text = { message: "a", transliteration: [] };

// The live voice's row may be missing: the flow panel stands in for it (flowGraph.ts), as the core
// sends it only in the voice lane.
test("/get/data/io_flow takes a map whose lanes list no live voice", () => {
    const map = flowWith(lane => ({ ...lane, outputs: lane.outputs.filter(row => row.id !== "live_voice") }));
    assert.deepEqual(decodeAnswer("/get/data/io_flow", map), { ok: true, value: map });
});

// The answers that may be null: the route map while the core has no voice to describe, and the
// answer to a typed message once the core is shutting down.
const MAY_BE_NULL: readonly string[] = ["/get/data/io_flow", "/run/send_message_box"];

// What each codec refuses, so a part of the shape the pages read is never let through unchecked.
for (const [endpoint, broken, error] of [
    ["/get/data/model_download_catalog", catalogWith(row => ({ ...row, artifacts: [{ filename: "a" }] })), "answer.models[0].artifacts[0].size is not a number"],
    ["/get/data/model_download_catalog", catalogWith(row => ({ ...row, profile: { summary: "a" } })), "answer.models[0].profile.languages is not a list"],
    ["/get/data/model_download_catalog", catalogWith(row => ({ ...row, speech: { name: "a" } })), "answer.models[0].speech.label is not a string"],
    ["/get/data/model_download_catalog", catalogWith(row => ({ ...row, guidance: { reference_memory_bytes: 1 } })), "answer.models[0].guidance.validation is not an object"],
    ["/get/data/model_download_catalog", catalogWith(row => ({ ...row, guidance: { reference_memory_bytes: 1, validation: {} } })),
        "answer.models[0].guidance.validation.state is not a string"],
    ["/get/data/realtime_asr_settings", realtimeWith({ vocabulary: { terms: "a=b" } }), "answer.vocabulary.terms is not a list"],
    ["/get/data/model_download_catalog", { catalog_version: "1", models: [{ id: "a" }] }, "answer.models[0].target is not a string"],
    ["/get/data/vc_runtime_catalog", { runtimes: [], roles: {} }, "answer.roles.onnx_cuda is not a string"],
    ["/get/data/voice_settings", { routing: 1 }, "answer.routing is not a string"],
    ["/get/data/speech_server_settings", { profiles: { japanese: {}, multilingual: {}, asr: {} } }, "answer.profiles.japanese.model is not a string"],
    ["/get/data/speech_server_settings", { profiles: {}, profile_order: ["asr"] }, "answer.profile_order does not match the profiles"],
    ["/get/data/direct_voice_state", { settings: { rvc_pitch: "12" } }, "answer.settings.rvc_pitch is not a number"],
    ["/get/data/realtime_asr_settings", { mic: { language: "ja", endpoint: "default" } }, "answer.mic.endpoint is not an endpoint"],
    // The flow panel draws each output from its row in a lane (FlowGraph.tsx).
    ["/get/data/io_flow", flowWith(lane => ({ ...lane, outputs: lane.outputs.filter(row => row.id !== "clipboard") })),
        "answer has no row for the output clipboard"],
    ["/get/data/io_flow", flowWith(lane => ({ ...lane, outputs: [{ id: "chatbox" }] })), "answer.voice.outputs[0].on is not true or false"],
    ["/get/data/io_flow", flowWith(lane => ({ ...lane, translation: { on: true, targets: "English" } })), "answer.voice.translation.targets is not a list"],
    // The log draws each text and maps its readings (MessageContainer.tsx).
    ["/run/transcription_send_mic_message", { id: "a", original: { message: "a" } }, "answer.original.transliteration is not a list"],
    ["/run/transcription_receive_speaker_message", { original: text, translations: [{ message: "b", transliteration: [{ orig: 1 }] }] },
        "answer.translations[0].transliteration[0].orig is not a string"],
    ["/run/transcription_ocr_message", { translations: [] }, "answer.original is not an object"],
    ["/run/send_message_box", { id: "a", messages: { original: text, translations: "b" } }, "answer.messages.translations is not a list"],
    // The language settings are read by preset and slot.
    ["/get/data/selected_tab_no", "4", "answer is not a preset"],
    ["/get/data/selected_your_languages", languagesWith("/get/data/selected_your_languages", { 3: {} }), "answer.3.1 is not an object"],
    ["/get/data/selected_target_languages", languagesWith("/get/data/selected_target_languages", { 1: { 1: { language: "English", country: "US", enable: true } } }),
        "answer.1.2 is not an object"],
    ["/run/swap_your_language_and_target_language", { your: coreAnswerOf("/get/data/selected_your_languages") }, "answer.target is not an object"],
    ["/get/data/selected_translation_engines", { 1: "CTranslate2" }, "answer.2 is not a string"],
    ["/get/data/selectable_translation_engines", ["DeepL", 1], "answer[1] is not a string"],
    ["/get/data/selectable_language_list", [{ language: "Japanese" }], "answer[0].country is not a string"],
    // The VR panel takes its layout apart as it draws (VrApp.tsx).
    ["/get/data/vr_panel_layout", { atlas: [1628, 880], regions: { panel: [0, 0, 900] } }, "answer.regions.panel is not 4 numbers"],
] as const) {
    test(`${endpoint} refuses an answer the pages could not read`, () => {
        assert.deepEqual(decodeAnswer(endpoint, broken), { ok: false, error });
        assert.equal(decodeAnswer(endpoint, null).ok, MAY_BE_NULL.includes(endpoint));
    });
}

test("runtime roles identify builds even when the catalog does not offer them", () => {
    const catalog = coreAnswerOf("/get/data/vc_runtime_catalog") as import("../../voice/useVcRuntimes.ts").VcRuntimeCatalog;
    assert.deepEqual(catalog.runtimes.map(row => row.id), [catalog.roles.translation_llm]);
    assert.equal(catalog.roles.onnx_cuda, "onnxruntime-cuda");
    assert.equal(catalog.roles.onnx_directml, "onnxruntime-directml");
});
