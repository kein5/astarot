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

// What each codec refuses, so a part of the shape the pages read is never let through unchecked.
for (const [endpoint, broken, error] of [
    ["/get/data/model_download_catalog", { catalog_version: "1", models: [{ id: "a" }] }, "answer.models[0].target is not a string"],
    ["/get/data/voice_settings", { routing: 1 }, "answer.routing is not a string"],
    ["/get/data/speech_server_settings", { profiles: { japanese: {}, multilingual: {}, asr: {} } }, "answer.profiles.japanese.model is not a string"],
    ["/get/data/direct_voice_state", { settings: { rvc_pitch: "12" } }, "answer.settings.rvc_pitch is not a number"],
    ["/get/data/realtime_asr_settings", { mic: { language: "ja", endpoint: "default" } }, "answer.mic.endpoint is not an endpoint"],
] as const) {
    test(`${endpoint} refuses an answer the pages could not read`, () => {
        assert.deepEqual(decodeAnswer(endpoint, broken), { ok: false, error });
        assert.equal(decodeAnswer(endpoint, null).ok, false);
    });
}
