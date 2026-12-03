import assert from "node:assert/strict";
import { test } from "vitest";
import { ANSWER_CODECS, answerCodecs, decodeAnswer } from "./index.ts";
import { CORE_ANSWERS, READ_OF, coreAnswerOf } from "../../test/coreAnswers.ts";
import { loadSettingsList } from "../../test/settingsHarness.ts";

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

// The settings whose value is an object (settings.ts) have their codecs from the settings list.
const settingsCodecs = async () => {
    const { list } = await loadSettingsList();
    const codecs = answerCodecs(list.SETTINGS_ARRAY);
    return Object.fromEntries(Object.entries(codecs).filter(([endpoint]) => !Object.hasOwn(ANSWER_CODECS, endpoint)));
};

test("the core's answers to the settings whose value is an object have the shape the UI decodes", async () => {
    const codecs = await settingsCodecs();
    // The hotkeys, the theme, the overlays, the regions of chat reading and the other settings
    // whose value is an object: each read, write and change the core sends.
    assert.ok(Object.keys(codecs).length >= 35, String(Object.keys(codecs).length));
    for (const [endpoint, codec] of Object.entries(codecs)) {
        const read = READ_OF[endpoint] ?? endpoint;
        assert.ok(Object.hasOwn(CORE_ANSWERS, read), `core_payloads.json has the answer to ${read}; add the setting to native/core/tests/ui_payloads.rs`);
        assert.deepEqual(codec.decode(coreAnswerOf(endpoint)), { ok: true, value: CORE_ANSWERS[read] }, endpoint);
    }
});

// What a setting whose value is an object refuses: its own rule, or a field of its default of
// another kind. The page takes the value apart as it draws.
test("the settings whose value is an object refuse an answer their pages could not read", async () => {
    const codecs = await settingsCodecs();
    const settingWith = (name: string, change: Record<string, unknown>) => ({ ...(coreAnswerOf(`/get/data/${name}`) as object), ...change });
    for (const [endpoint, broken, error] of [
        ["/set/data/hotkeys", settingWith("hotkeys", { toggle_tts: "Control+T" }), "answer.toggle_tts is not a list"],
        ["/get/data/hotkeys", settingWith("hotkeys", { saved_phrase_1: [84] }), "answer.saved_phrase_1[0] is not a string"],
        ["/get/data/theme", { preset: "dark_plum", custom: { base: "#26163", accent: "#a47af5" } }, "answer.custom.base is not a colour"],
        ["/get/data/theme", { preset: "dark_plum", custom: { base: "#2616330", accent: "#a47af5" } }, "answer.custom.base is not a colour"],
        ["/set/data/theme", { preset: "dark_plum", custom: { base: "#261633", accent: "x#a47af5" } }, "answer.custom.accent is not a colour"],
        ["/set/data/overlay_desktop_placement", { x: 1.5, y: 2 }, "answer.x is not a whole number"],
        ["/get/data/overlay_desktop_placement", { x: null, y: 2 }, "answer.x is not a whole number"],
        ["/get/data/path_logs", { path: "<state>/logs", error_code: 1 }, "answer.error_code is not a string"],
        ["/run/overlay_small_log_settings", settingWith("overlay_small_log_settings", { opacity: "1" }), "answer.opacity is not a number"],
        ["/set/data/talk_ai_proxy_options", settingWith("talk_ai_proxy_options", { chatbox: "false" }), "answer.chatbox is not a boolean"],
        ["/get/data/send_message_format_parts", settingWith("send_message_format_parts", { message: null }), "answer.message is not an object"],
        ["/get/data/saved_phrases", settingWith("saved_phrases", { saved_phrase_2: { text: 2 } }), "answer.saved_phrase_2.text is not a string"],
    ] as const) {
        assert.deepEqual(codecs[endpoint].decode(broken), { ok: false, error }, endpoint);
    }
    // A field whose default is an object takes only an object: a list is not one.
    assert.deepEqual(codecs["/get/data/avatar_parameters"].decode(settingWith("avatar_parameters", { names: [] })),
        { ok: false, error: "answer.names is not an object" });
});

test("every answer the core writes for the UI has a codec", async () => {
    const codecs = { ...ANSWER_CODECS, ...await settingsCodecs() };
    assert.deepEqual(Object.keys(CORE_ANSWERS).filter(endpoint => !Object.hasOwn(codecs, endpoint)), []);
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
// The core's answer with some of its fields changed.
const answerWith = (endpoint: string, change: Record<string, unknown>) => ({ ...(coreAnswerOf(endpoint) as object), ...change });
// A runtime setup under way, as RuntimeSetup::start makes it (native/voice-conversion/src/runtime.rs).
const job = (change: Record<string, unknown>) => ({ job_id: "j", phase: "engine", step: 1, steps: 9, received_bytes: 0, total_bytes: 0,
    error_code: null, warning_code: null, path: null, ...change });
// A model the user registered, as UserModels::view makes it (native/ops/src/downloads/user_models.rs).
const userModel = (change: Record<string, unknown>) => ({ id: "u", target: "japanese", name: "My voice", paths: { model: "<state>/a.gguf" },
    total_bytes: 1, registered_at: null, status: "ok", ...change });
// The core's translation catalog with the first entry of a group changed.
const catalogEntry = (group: "engine" | "api", change: Record<string, unknown>) => {
    const catalog = coreAnswerOf("/get/data/translation_catalog") as Record<"engine" | "api", Record<string, unknown>[]>;
    return { ...catalog, [group]: [{ ...catalog[group][0], ...change }, ...catalog[group].slice(1)] };
};
// A speech recognition API the user added, as transcription_catalog_view makes it.
const asrEntry = (change: Record<string, unknown>) => ({ id: "a", origin: "user", name: "Home", protocol: "openai_compatible",
    url: "http://127.0.0.1:8000/v1", model: "", has_key: false, status: "ok", ...change });
// The core's speech server state with one server's row changed.
const serversWith = (server: string, change: Record<string, unknown>) => {
    const state = coreAnswerOf("/get/data/speech_server_state") as Record<string, Record<string, unknown>>;
    return { ...state, [server]: { ...state[server], ...change } };
};
const text = { message: "a", transliteration: [] };

// The live voice's row may be missing: the flow panel stands in for it (flowGraph.ts), as the core
// sends it only in the voice lane.
test("/get/data/io_flow takes a map whose lanes list no live voice", () => {
    const map = flowWith(lane => ({ ...lane, outputs: lane.outputs.filter(row => row.id !== "live_voice") }));
    assert.deepEqual(decodeAnswer("/get/data/io_flow", map), { ok: true, value: map });
});

// Each word a codec takes passes: the states, phases, kinds, roles and sources the core sends.
test("every word a codec allows passes", () => {
    const hardware = "/get/data/model_download_hardware", endpoints = "/get/data/realtime_asr_endpoints", options = "/get/data/tts_model_options";
    const cases: [string, unknown][] = [
        ...["ok", "missing", "unsupported"].map((status): [string, unknown] => ["/get/data/translation_catalog", catalogEntry("engine", { status })]),
        ...["builtin", "user"].map((origin): [string, unknown] => ["/get/data/translation_catalog", catalogEntry("api", { origin, status: "ok" })]),
        ...["ok", "unsupported"].map((status): [string, unknown] => ["/get/data/transcription_catalog", { api: [asrEntry({ status })], protocols: [] }]),
        ...["cpu", "gpu", "igpu"].map((kind): [string, unknown] => [hardware,
            answerWith(hardware, { devices: [{ name: "Vulkan0", description: "a", kind, memory_total: 1, memory_free: null }] })]),
        ...["unknown", "probing", "ready", "failed", "closed"].map((phase): [string, unknown] => [hardware, answerWith(hardware, { phase })]),
        ...["ok", "missing", "changed"].map((status): [string, unknown] => ["/get/data/user_models", { models: [userModel({ status })] }]),
        ...["mic", "speaker"].map((source): [string, unknown] => [endpoints, answerWith(endpoints, { source })]),
        ...["stopped", "preparing", "ready", "stopping", "failed"].map((state): [string, unknown] => ["/get/data/speech_server_state",
            serversWith("asr", { state, low_latency: { state: "ready", error_code: null }, notice: "speech_server_cpu_fallback" })]),
        ...["japanese", "multilingual"].map((role): [string, unknown] => [options, answerWith(options, { role })]),
    ];
    for (const [endpoint, value] of cases) assert.deepEqual(decodeAnswer(endpoint, value), { ok: true, value }, JSON.stringify(value).slice(0, 120));
});

// The start-up snapshot reads every value with nothing (lifecycle.rs, snapshot_of): a read that
// takes what it is asked about holds the core's refusal there, which its receiver passes over.
test("a read that takes what it asks about takes the core's refusal of a read without it", () => {
    for (const [endpoint, code] of [["/get/data/realtime_asr_endpoints", "realtime_source_invalid"], ["/get/data/tts_model_options", "tts_role_invalid"]]) {
        const refusal = { error_code: code, message: "Invalid request", data: null };
        assert.deepEqual(decodeAnswer(endpoint, refusal), { ok: true, value: refusal }, endpoint);
    }
});

// A server a newer core adds is passed over; the pages know the four.
test("/get/data/speech_server_state takes a server the pages do not know", () => {
    const state = { ...(coreAnswerOf("/get/data/speech_server_state") as object), tts_cloud: { state: "booting" } };
    assert.deepEqual(decodeAnswer("/get/data/speech_server_state", state), { ok: true, value: state });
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
    // Realtime recognition lists each model by its id and languages, and each input by its endpoint.
    ["/get/data/realtime_asr_models", answerWith("/get/data/realtime_asr_models", { models: [{ id: 1 }] }), "answer.models[0].id is not a string"],
    ["/get/data/realtime_asr_models", answerWith("/get/data/realtime_asr_models", { models: [{ id: "a", languages: "ja" }] }),
        "answer.models[0].languages is not a list"],
    ["/get/data/realtime_asr_models", answerWith("/get/data/realtime_asr_models", { base_url: 1 }), "answer.base_url is not a string"],
    ["/get/data/realtime_asr_endpoints", answerWith("/get/data/realtime_asr_endpoints", { endpoints: [{ endpoint: null, label: "a" }] }),
        "answer.endpoints[0].endpoint is not an endpoint"],
    ["/get/data/realtime_asr_endpoints", answerWith("/get/data/realtime_asr_endpoints", { source: "game" }), "answer.source is not a caption source"],
    ["/get/data/realtime_asr_endpoints", { message: "no source" }, "answer.error_code is not a string"],
    // The runtime setups draw each setup's steps and the folder of each runtime that is ready.
    ["/get/data/vc_runtime_state", answerWith("/get/data/vc_runtime_state", { jobs: { a: job({ step: "1" }) } }), "answer.jobs.a.step is not a count"],
    ["/get/data/vc_runtime_state", answerWith("/get/data/vc_runtime_state", { installed: { a: 1 } }), "answer.installed.a is not a string"],
    // The model downloads, the probe of the PC and the user's models.
    ["/get/data/model_download_state", answerWith("/get/data/model_download_state", { jobs: { m: { job_id: "j", received_bytes: 0, total_bytes: 0 } } }),
        "answer.jobs.m.phase is not a string"],
    // What a job does (#517): a verification's readout and failure are said in their own words.
    ["/get/data/model_download_state", answerWith("/get/data/model_download_state",
        { jobs: { m: { job_id: "j", action: 1, phase: "verified", received_bytes: 0, total_bytes: 0 } } }), "answer.jobs.m.action is not a string"],
    ["/get/data/model_download_state", answerWith("/get/data/model_download_state", { downloaded: { m: { model: 1 } } }),
        "answer.downloaded.m.model is not a string"],
    ["/get/data/model_download_state", answerWith("/get/data/model_download_state", { unreadable: "parakeet" }), "answer.unreadable is not a list"],
    ["/get/data/model_download_hardware", answerWith("/get/data/model_download_hardware", { devices: [{ kind: "npu", memory_total: null, memory_free: null }] }),
        "answer.devices[0].kind is not a kind of device"],
    ["/get/data/model_download_hardware", answerWith("/get/data/model_download_hardware", { phase: "done" }), "answer.phase is not a phase of the probe"],
    ["/get/data/user_models", { models: [userModel({ status: "gone" })] }, "answer.models[0].status is not the state of a model's files"],
    ["/get/data/user_models", { models: [userModel({ paths: { model: 1 } })] }, "answer.models[0].paths.model is not a string"],
    // The catalogs draw each entry by its name and say where it comes from.
    ["/get/data/translation_catalog", catalogEntry("engine", { name: 1 }), "answer.engine[0].name is not a string"],
    ["/get/data/translation_catalog", catalogEntry("engine", { origin: "shared" }), "answer.engine[0].origin is not an entry's origin"],
    ["/get/data/translation_catalog", catalogEntry("api", { kind: "remote" }), "answer.api[0].kind is not a kind of API"],
    ["/get/data/translation_catalog", catalogEntry("engine", { languages: "ja" }), "answer.engine[0].languages is not a list"],
    ["/get/data/transcription_catalog", { api: [{ id: "a", origin: "user", name: "a", protocol: "openai_compatible", model: "" }], protocols: [] },
        "answer.api[0].url is not a string"],
    ["/get/data/transcription_catalog", { api: [], protocols: "openai_compatible" }, "answer.protocols is not a list"],
    // The voice: the switch's generation and the sentences counted, the route's phase, the devices
    // and inputs the pages list, what a speech model takes and an engine's voices.
    ["/get/data/voice_status", answerWith("/get/data/voice_status", { queued: -1 }), "answer.queued is not a count"],
    ["/get/data/voice_status", answerWith("/get/data/voice_status", { tts_generation: "1" }), "answer.tts_generation is not a count"],
    ["/get/data/voice_route", answerWith("/get/data/voice_route", { observation_id: 1 }), "answer.observation_id is not a string"],
    ["/get/data/voice_route", answerWith("/get/data/voice_route", { phase: 1 }), "answer.phase is not a string"],
    ["/get/data/voice_output_devices", { devices: [{ id: "a" }], error: null }, "answer.devices[0].label is not a string"],
    ["/get/data/voice_output_devices", { devices: [] }, "answer.error is not a string"],
    ["/get/data/direct_voice_sources", { sources: [{ id: null, label: "a" }], error: null }, "answer.sources[0].id is not an input"],
    ["/get/data/direct_voice_sources", { sources: [], error: null, preferred: "a" }, "answer.preferred is not an input"],
    ["/get/data/tts_model_options", answerWith("/get/data/tts_model_options", { options: { voices: [{ language: "ja" }] } }),
        "answer.options.voices[0].name is not a string"],
    ["/get/data/tts_model_options", answerWith("/get/data/tts_model_options", { options: { seed: { minimum: 0 } } }),
        "answer.options.seed.maximum is not a number"],
    ["/get/data/tts_model_options", answerWith("/get/data/tts_model_options", { role: "english" }), "answer.role is not a role of a speech model"],
    ["/get/data/tts_model_options", {}, "answer.error_code is not a string"],
    ["/get/data/tts_engine_voices", answerWith("/get/data/tts_engine_voices", { voices: [{ id: "1", speaker: "a", style: 1 }] }),
        "answer.voices[0].style is not a string"],
    ["/get/data/tts_engine_voices", answerWith("/get/data/tts_engine_voices", { version: { tag: "1" } }), "answer.version is not a string"],
    // The speech servers: each server's phase and the count of its starts, and the GPUs offered.
    ["/get/data/speech_server_state", serversWith("asr", { state: "waiting" }), "answer.asr.state is not a phase of a server"],
    ["/get/data/speech_server_state", serversWith("japanese", { generation: -1 }), "answer.japanese.generation is not a count"],
    ["/get/data/speech_server_state", serversWith("asr_listening", { low_latency: "on" }), "answer.asr_listening.low_latency is not an object"],
    ["/get/data/speech_server_state", serversWith("japanese", { low_latency: { state: 1 } }), "answer.japanese.low_latency.state is not a string"],
    ["/get/data/speech_server_state", serversWith("japanese", { low_latency: { state: "ready", error_code: 1 } }),
        "answer.japanese.low_latency.error_code is not a string"],
    ["/get/data/speech_server_state", serversWith("multilingual", { generation: "1" }), "answer.multilingual.generation is not a count"],
    ["/get/data/translation_catalog", catalogEntry("engine", { status: "gone" }), "answer.engine[0].status is not an entry's state"],
    ["/get/data/transcription_catalog", { api: [asrEntry({ status: "missing" })], protocols: [] }, "answer.api[0].status is not an entry's state"],
    ["/get/data/transcription_catalog", { api: [asrEntry({ origin: "builtin" })], protocols: [] }, "answer.api[0].origin is not an entry the user added"],
    ["/get/data/speech_server_devices", { devices: [{ kind: "gpu", name: "Vulkan0" }] }, "answer.devices[0].label is not a string"],
    // The log says a notice's code for its source, or its message.
    ["/run/word_filter", { message: 1 }, "answer.message is not a string"],
    ["/run/transcription_recognition_error", answerWith("/run/transcription_recognition_error", { source: 1 }), "answer.source is not a string"],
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
