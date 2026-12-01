import assert from "node:assert/strict";
import { isDeepStrictEqual } from "node:util";
import { test, vi } from "vitest";
import { flush, loadBridgeRoutes, loadBridgeSettings, loadBridgeStore, settingAtom } from "./test/bridgeHarness.ts";
import { settingRoutes } from "./configs/config_page_setter/settingAnswers.ts";
import { unchecked } from "./test/hookHarness.ts";
import type { Atom } from "jotai/vanilla";
import type { MessageLogRow } from "./transcription/realtimeCaptionState.ts";
import { NONE, RECEIVE_ONLY, notices, receivers, requests, uiOnly } from "./test/ipcReference.ts";
import { loadRecordedRoutes } from "./test/routeRecorder.ts";
import { coreAnswerOf } from "./test/coreAnswers.ts";
import { ANSWER_CODECS } from "./ipc/codecs/index.ts";

test("the reference lists the requests, the notices and the UI's own routes", () => {
    // A heading or table that changes shape would empty a set and pass every route below.
    assert.ok(requests.size > 400 && notices.size > 50 && uiOnly.size > 20, `${requests.size} ${notices.size} ${uiOnly.size}`);
});

test("every route the UI listens on is an endpoint of the IPC reference", async () => {
    const { routeTable } = await loadBridgeRoutes();
    assert.ok(routeTable.length > 300, String(routeTable.length));
    const unknown = routeTable.map(route => route.endpoint)
        .filter(endpoint => !requests.has(endpoint) && !notices.has(endpoint) && !uiOnly.has(endpoint));
    assert.deepEqual(unknown, []);
});

test("every route of a setting's template reaches the setting's function, registered for its category", async () => {
    const { routeTable } = await loadBridgeRoutes();
    const { SETTINGS_ARRAY } = await loadBridgeSettings(await loadBridgeStore());
    const routed = new Map(routeTable.map(({ endpoint, hook_name, method_name }) => [endpoint, `${hook_name}.${method_name}`]));
    const routes = SETTINGS_ARRAY.flatMap(setting => settingRoutes(setting).map(([endpoint, name]) => [endpoint, `use${setting.Category}.${name}`]));
    // The settings take most answers; a template that lost its routes would pass below.
    assert.ok(routes.length > 400, String(routes.length));
    assert.deepEqual(routes.filter(([endpoint, receiver]) => routed.get(endpoint) !== receiver), []);
});

test("every endpoint of the reference is routed to the receiver the reference names, or not routed", async () => {
    // A row that changes shape would drop out of the map and pass below.
    assert.equal(receivers.size, new Set([...requests, ...notices]).size);
    const { routeTable } = await loadRecordedRoutes({ settings: true });
    const routed = new Map(routeTable.map(({ endpoint, hook_name, method_name }) =>
        [endpoint, hook_name === null ? RECEIVE_ONLY : `${hook_name}.${method_name}`]));
    const differing = [...receivers].filter(([endpoint, receiver]) => (routed.get(endpoint) ?? NONE) !== receiver)
        .map(([endpoint, receiver]) => `${endpoint}: ${routed.get(endpoint) ?? NONE}, the reference ${receiver}`);
    assert.deepEqual(differing, []);
    // The routes only the UI has (the flow panel's traces, the realtime captions and answers the settings take).
    assert.deepEqual([...uiOnly].filter(endpoint => !routed.has(endpoint)), []);
});

test("the route table lists each endpoint once", async () => {
    const { routeTable } = await loadRecordedRoutes({ settings: true });
    const endpoints = routeTable.map(route => route.endpoint);
    assert.deepEqual(endpoints.filter((endpoint, index) => endpoints.indexOf(endpoint) !== index), []);
});

test("an answer of 200 goes to its route's receiver with its result", async () => {
    const r = await loadRecordedRoutes({ settings: true });
    const missed: string[] = [];
    let routed = 0;
    for (const { endpoint, hook_name, method_name } of r.routeTable) {
        if (hook_name === null || method_name === null) continue;
        routed++;
        r.clear();
        // An answer the UI checks (logics/ipc/codecs) has the core's shape; any other is passed as it is.
        const result = Object.hasOwn(ANSWER_CODECS, endpoint) ? coreAnswerOf(endpoint) : { answer: endpoint };
        r.receive(endpoint, 200, result);
        // The receivers the domains registered (state/domainReceivers.ts) are told which request they answer.
        const expected = r.domainRoutes.has(endpoint) ? [result, endpoint] : [result];
        if (!isDeepStrictEqual(r.argsOf(`${hook_name}.${method_name}`), [expected])) missed.push(endpoint);
    }
    assert.ok(routed > 300, String(routed));
    assert.deepEqual(missed, []);
});

// #1334: an answer the UI checks reaches its receiver only in its shape. One of another shape is
// not applied, and the log says only where it differs, never the value.
test("an answer of another shape is not handed to its receiver", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const r = await loadRecordedRoutes({ settings: true });
    r.receive("/get/data/speech_server_settings", 200, { profiles: { japanese: { model: "secret-path" } } });
    assert.deepEqual(r.argsOf("useSpeechServers.updateSettings"), []);
    assert.deepEqual(errors.mock.calls, [["An answer of another shape was not applied", "/get/data/speech_server_settings",
        "answer.profiles.japanese.vad_model is not a string"]]);
    r.receive("/get/data/speech_server_settings", 200, coreAnswerOf("/get/data/speech_server_settings"));
    // A domain's receiver is told the endpoint it answers (state/domainReceivers.ts).
    assert.deepEqual(r.argsOf("useSpeechServers.updateSettings"), [[coreAnswerOf("/get/data/speech_server_settings"), "/get/data/speech_server_settings"]]);
});

test("a route that only takes its answer hands the result to no hook and logs nothing", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const r = await loadRecordedRoutes({ settings: true });
    const receiveOnly = r.routeTable.filter(route => route.hook_name === null).map(route => route.endpoint);
    assert.ok(receiveOnly.length > 20, String(receiveOnly.length));
    const handed: string[] = [];
    for (const endpoint of receiveOnly) {
        r.clear();
        const result = { answer: endpoint };
        r.receive(endpoint, 200, result);
        handed.push(...r.calls.filter(call => call.args.includes(result)).map(call => `${endpoint}: ${call.name}`));
    }
    assert.deepEqual(handed, []);
    assert.deepEqual(errors.mock.calls, []);
});

// The two answers that save an auth key with its URL (#413): the URL and the key go to their
// settings, which the translation and transcription pages show.
for (const [endpoint, url, key] of [
    ["/set/data/openai_compatible_auth_key_and_url", "Atom_OpenAICompatibleURL", "Atom_OpenAICompatibleAuthKey"],
    ["/set/data/custom_whisper_auth_key_and_url", "Atom_CustomWhisperURL", "Atom_CustomWhisperAuthKey"],
]) test(`${endpoint} stores the URL and the auth key it saved`, async () => {
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint, status: 200, result: { url: "http://127.0.0.1:1234/v1", auth_key: "sk-test" } });
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreRegistry, url)).data, "http://127.0.0.1:1234/v1");
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreRegistry, key)).data, "sk-test");
});

// The hotkeys take the keys the core keeps and the ones it saved (#1326).
test("the hotkeys' answers reach the hotkeys", async () => {
    const s = await loadBridgeRoutes();
    const keys = s.runtime.store.get(s.stores.Atom_Hotkeys).data;
    // Before the core's answer every action is listed, with no key.
    assert.ok(Object.keys(keys).length > 10 && Object.values(keys).every(key => key === null), JSON.stringify(keys));
    for (const [endpoint, quickChat] of [["/get/data/hotkeys", ["Ctrl", "Q"]], ["/set/data/hotkeys", ["Ctrl", "Shift", "Q"]]] as const) {
        s.receiveRoutes({ endpoint, status: 200, result: { ...keys, open_quick_chat: quickChat } });
        assert.deepEqual(s.runtime.store.get(s.stores.Atom_Hotkeys), { state: "ok", data: { ...keys, open_quick_chat: quickChat } }, endpoint);
    }
});

// An answer of the pair that is not a record leaves both settings without a value, as before.
test("an answer of an auth key and its URL that is not a record leaves both without a value", async () => {
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/set/data/openai_compatible_auth_key_and_url", status: 200, result: { url: "http://127.0.0.1:1234/v1", auth_key: "sk-test" } });
    s.receiveRoutes({ endpoint: "/set/data/openai_compatible_auth_key_and_url", status: 200, result: null });
    for (const name of ["Atom_OpenAICompatibleURL", "Atom_OpenAICompatibleAuthKey"]) {
        assert.deepEqual(s.runtime.store.get(settingAtom(s.stores.dynamicStoreRegistry, name)), { state: "ok", data: undefined }, name);
    }
});

// The weight list takes the core's answers on its two routes only: the list of the weights on the
// PC, and one weight that came (#1052). Its old download's routes are gone.
test("the weight list's answers reach its settings hook, and only those", async () => {
    const s = await loadBridgeRoutes();
    const weights = settingAtom(s.stores.dynamicStoreRegistry, "Atom_CTranslate2WeightTypeStatus");
    for (const [endpoint, result] of [["/get/data/selectable_ctranslate2_weight_type_dict", { "m2m100_418M-ct2-int8": true }],
        ["/run/downloaded_ctranslate2_weight", { weight_type: "m2m100_1.2B-ct2-int8", downloaded: true }]] as const) {
        const before = s.runtime.store.get(weights);
        s.receiveRoutes({ endpoint, status: 200, result });
        assert.notStrictEqual(s.runtime.store.get(weights), before, endpoint);
    }
    const routes = new Set(s.routeTable.map(route => route.endpoint));
    for (const endpoint of ["/get/data/ctranslate2_weight", "/set/data/ctranslate2_weight", "/run/download_ctranslate2_weight",
        "/run/download_progress_ctranslate2_weight", "/run/pending_ctranslate2_weight"]) assert.equal(routes.has(endpoint), false, endpoint);
});

// The routes only the UI has, through their real hooks: the flow panel's traces and the realtime
// captions in the message log.
// The parts of every window that take the core's answers on their own (#1326), through the real
// routes: each answer becomes the state the pages read.
test("the answers of the start, the version, the LLM servers and the VR panel become their state", async () => {
    const s = await loadBridgeRoutes();
    const cases: [string, unknown, Atom<{ data: unknown }>, unknown][] = [
        ["/run/initialization_progress", 50, s.stores.Atom_InitProgress, 50],
        ["/run/enable_ai_models", false, s.stores.Atom_IsVrctAvailable, false],
        ["/get/data/compute_mode", "cuda", s.stores.Atom_ComputeMode, "cuda"],
        ["/get/data/connected_lmstudio", true, s.stores.Atom_IsLMStudioConnected, true],
        ["/run/ollama_connection", true, s.stores.Atom_IsOllamaConnected, true],
        ["/get/data/version", "9.0.0", s.stores.Atom_SoftwareVersion, "9.0.0"],
        ["/run/software_update_info", { is_update_available: true, new_version: "9.1.0" }, s.stores.Atom_LatestSoftwareVersionInfo,
            { is_update_available: true, new_version: "9.1.0" }],
        // A notice without a version keeps the one known.
        ["/run/software_update_info", { is_update_available: false }, s.stores.Atom_LatestSoftwareVersionInfo,
            { is_update_available: false, new_version: "9.1.0" }],
        ["/run/vr_panel_log_out_of_view", true, s.stores.Atom_VrPanelLogOutOfView, true],
        ["/run/vr_panel_launcher_intro", "playing", s.stores.Atom_VrPanelLauncherIntro, "playing"],
    ];
    for (const [endpoint, result, target, expected] of cases) {
        s.receiveRoutes({ endpoint, status: 200, result });
        assert.deepEqual(s.runtime.store.get(target), { state: "ok", data: expected }, endpoint);
    }
});

test("the flow panel's map and the GPUs' memory are kept, and an unchanged one is not set again", async () => {
    const s = await loadBridgeRoutes();
    vi.spyOn(console, "error").mockImplementation(() => {});
    const flow = coreAnswerOf("/get/data/io_flow") as { voice: unknown };
    s.receiveRoutes({ endpoint: "/get/data/io_flow", status: 200, result: flow });
    const kept = s.runtime.store.get(s.stores.Atom_IoFlow);
    assert.deepEqual(kept, { state: "ok", data: flow });
    s.receiveRoutes({ endpoint: "/get/data/io_flow", status: 200, result: structuredClone(flow) });
    assert.equal(s.runtime.store.get(s.stores.Atom_IoFlow), kept);
    // A map without both lanes is not one.
    s.receiveRoutes({ endpoint: "/get/data/io_flow", status: 200, result: { voice: flow.voice } });
    assert.equal(s.runtime.store.get(s.stores.Atom_IoFlow), kept);

    const gpu = { name: "Test GPU", total: 8 * 1024 ** 3, used: 3 * 1024 ** 3, app: { speech: 1024 ** 3, conversion: 0, other: 0 }, app_shared: 0 };
    s.receiveRoutes({ endpoint: "/get/data/gpu_memory", status: 200, result: { state: "ready", gpus: [gpu], age_ms: 300 } });
    const memory = s.runtime.store.get(s.stores.Atom_GpuMemory);
    assert.deepEqual(memory, { state: "ok", data: { state: "ready", gpus: [gpu], age_ms: 300 } });
    // Only the state and the numbers decide: a newer age alone sets nothing.
    s.receiveRoutes({ endpoint: "/get/data/gpu_memory", status: 200, result: { state: "ready", gpus: [gpu], age_ms: 900 } });
    assert.equal(s.runtime.store.get(s.stores.Atom_GpuMemory), memory);
    s.receiveRoutes({ endpoint: "/get/data/gpu_memory", status: 200, result: { state: "busy" } });
    assert.equal(s.runtime.store.get(s.stores.Atom_GpuMemory), memory);
    s.receiveRoutes({ endpoint: "/get/data/gpu_memory", status: 200, result: { state: "ready", gpus: [{ ...gpu, used: 4 * 1024 ** 3 }], age_ms: 900 } });
    assert.equal(s.runtime.store.get(s.stores.Atom_GpuMemory).data?.gpus[0].used, 4 * 1024 ** 3);
});

test("the names the core accepted for a session's voices become the session's names", async () => {
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/set/data/speaker_names", status: 200, result: { namespace: "session", names: { A: "Alice", B: "" } } });
    assert.deepEqual(s.runtime.store.get(s.stores.Atom_SpeakerNames), { state: "ok", data: { session: { A: "Alice" } } });
});

test("the meters' levels and checks become their state, and a stopped check empties its meter", async () => {
    const s = await loadBridgeRoutes();
    const mic = () => s.runtime.store.get(s.stores.Atom_MicVolume).data, speaker = () => s.runtime.store.get(s.stores.Atom_SpeakerVolume).data;
    s.receiveRoutes({ endpoint: "/run/check_mic_volume", status: 200, result: 30 });
    s.receiveRoutes({ endpoint: "/run/check_speaker_volume", status: 200, result: 40 });
    // A check that started leaves its meter as it is.
    s.receiveRoutes({ endpoint: "/set/enable/check_mic_threshold", status: 200, result: true });
    s.receiveRoutes({ endpoint: "/set/enable/check_speaker_threshold", status: 200, result: true });
    assert.deepEqual([s.runtime.store.get(s.stores.Atom_MicThresholdCheckStatus).data, s.runtime.store.get(s.stores.Atom_SpeakerThresholdCheckStatus).data,
        mic(), speaker()], [true, true, 30, 40]);
    s.receiveRoutes({ endpoint: "/set/disable/check_mic_threshold", status: 200, result: false });
    assert.deepEqual([s.runtime.store.get(s.stores.Atom_MicThresholdCheckStatus).data, mic(), speaker()], [false, "0", 40]);
    s.receiveRoutes({ endpoint: "/set/disable/check_speaker_threshold", status: 200, result: false });
    assert.deepEqual([s.runtime.store.get(s.stores.Atom_SpeakerThresholdCheckStatus).data, speaker()], [false, "0"]);
});

test("a filtered word is a system row of the log, and a stopped core leaves the rows that wait for nothing", async () => {
    const s = await loadBridgeRoutes();
    const received = { id: "heard", category: "received", status: "pending", created_at: "10:00", messages: { original: { message: "hi", transliteration: [] }, translations: [] } };
    s.runtime.store.set(s.stores.Atom_MessageLogs, { state: "ok", data: unchecked<MessageLogRow[]>([received]) });
    s.receiveRoutes({ endpoint: "/run/word_filter", status: 200, result: { message: "A word was filtered." } });
    const rows = s.runtime.store.get(s.stores.Atom_MessageLogs).data;
    assert.deepEqual(rows.slice(1).map(row => [row.category, row.status, row.messages.original?.message]), [["system", "system", "A word was filtered."]]);
    s.backendStopped();
    assert.deepEqual(s.runtime.store.get(s.stores.Atom_MessageLogs).data[0], received);
});

test("the main page's answers become its state", async () => {
    const s = await loadBridgeRoutes();
    const languages = coreAnswerOf("/get/data/selected_your_languages");
    const cases: [string, unknown, Atom<{ data: unknown }>, unknown][] = [
        ["/set/enable/translation", true, s.stores.SWITCH_STATES.translation.atomInstance, true],
        ["/set/disable/translation", false, s.stores.SWITCH_STATES.translation.atomInstance, false],
        ["/set/enable/transcription_send", true, s.stores.SWITCH_STATES.transcription_send.atomInstance, true],
        ["/set/enable/transcription_receive", true, s.stores.SWITCH_STATES.transcription_receive.atomInstance, true],
        ["/set/enable/ocr_capture", true, s.stores.SWITCH_STATES.ocr.atomInstance, true],
        ["/set/enable/foreground", true, s.stores.Atom_ForegroundStatus, true],
        ["/set/disable/main_window_sidebar_compact_mode", false, s.stores.Atom_IsMainPageCompactMode, false],
        ["/get/data/main_window_sidebar_compact_mode", true, s.stores.Atom_IsMainPageCompactMode, true],
        ["/set/data/message_box_ratio", 25, s.stores.Atom_MessageInputBoxRatio, 25],
        ["/set/data/selected_tab_no", "2", s.stores.Atom_SelectedPresetTabNumber, "2"],
        ["/run/selected_your_languages", languages, s.stores.Atom_SelectedYourLanguages, languages],
        ["/run/selected_translation_engines", { 1: "DeepL", 2: "", 3: "" }, s.stores.Atom_SelectedTranslationEngines, { 1: "DeepL", 2: "", 3: "" }],
        ["/run/selectable_language_list", [{ language: "Japanese", country: "Japan" }], s.stores.Atom_SelectableLanguageList,
            [{ language: "Japanese", country: "Japan" }]],
    ];
    for (const [endpoint, result, target, expected] of cases) {
        s.receiveRoutes({ endpoint, status: 200, result });
        assert.deepEqual(s.runtime.store.get(target), { state: "ok", data: expected }, endpoint);
    }
    // A swap answers both sides at once.
    const swapped = coreAnswerOf("/run/swap_your_language_and_target_language") as { your: unknown; target: unknown };
    s.receiveRoutes({ endpoint: "/run/swap_your_language_and_target_language", status: 200, result: swapped });
    assert.deepEqual([s.runtime.store.get(s.stores.Atom_SelectedYourLanguages).data, s.runtime.store.get(s.stores.Atom_SelectedTargetLanguages).data],
        [swapped.your, swapped.target]);
});

test("the saved choice to keep the window on top puts it back on top, and a failure leaves it off", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await loadBridgeRoutes();
    const asked: boolean[] = [];
    let fails = false;
    s.stores.windowContext.appWindow = unchecked({ setAlwaysOnTop: async (on: boolean) => { asked.push(on); if (fails) throw new Error("refused"); } });
    const foreground = () => s.runtime.store.get(s.stores.Atom_ForegroundStatus);
    s.receiveRoutes({ endpoint: "/get/data/foreground", status: 200, result: true });
    await flush();
    assert.deepEqual([asked, foreground()], [[true], { state: "ok", data: true }]);
    fails = true;
    s.receiveRoutes({ endpoint: "/get/data/foreground", status: 200, result: true });
    await flush();
    assert.deepEqual([asked, foreground()], [[true, true], { state: "ok", data: false }]);
    // Not saved on: the window is left as it is.
    s.receiveRoutes({ endpoint: "/get/data/foreground", status: 200, result: false });
    await flush();
    assert.deepEqual([asked, foreground()], [[true, true], { state: "ok", data: false }]);
});

test("a lost network and a folder the core opened are said as notices", async () => {
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/run/connected_network", status: 200, result: false });
    for (const endpoint of ["/run/open_filepath_logs", "/run/open_filepath_vocabulary_exports", "/run/open_filepath_config_file"]) {
        s.receiveRoutes({ endpoint, status: 200, result: true });
    }
    const opened = { type: "success", key: "config_page.notifications.opened_folder",
        options: { category_id: "opened_folder", hide_duration: 2000, to_hide_progress_bar: true } };
    assert.deepEqual(s.notices, [{ type: "error", key: "network_privacy.disconnected", options: { hide_duration: 8000 } }, opened, opened, opened]);
});

test("a trace of the flow panel reaches the panel's traces", async () => {
    const s = await loadBridgeRoutes();
    const trace = { id: "trace-1", input: "voice", text: "hello", stages: {}, outputs: {} };
    s.receiveRoutes({ endpoint: "/run/io_trace", status: 200, result: trace });
    assert.deepEqual(s.runtime.store.get(s.stores.Atom_IoTraces).data, [trace]);
});

test("a realtime caption reaches the message log", async () => {
    const s = await loadBridgeRoutes();
    // The caption's session is the one the microphone's recognition runs (useRealtimeASR's state).
    const state = s.runtime.store.get(s.realtimeStateAtom);
    s.runtime.store.set(s.realtimeStateAtom, { ...state, mic: { ...state.mic, generation: 4, requested: true, state: "ready", namespace: "session" } });
    s.receiveRoutes({ endpoint: "/run/realtime_caption", status: 200,
        result: { source: "mic", namespace: "session", generation: 4, item_id: "one", revision: 1, state: "partial", text: "hello" } });
    assert.equal(s.runtime.store.get(s.stores.Atom_MessageLogs).data.length, 1);
});
