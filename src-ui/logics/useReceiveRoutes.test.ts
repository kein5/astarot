import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { flush, loadBridgeRoutes, settingAtom } from "./test/bridgeHarness.ts";
import { expectBackendExit } from "./common/sidecarExitExpectation.ts";
import { createSidecarSessionOwner } from "./common/sidecarSession.ts";
import { loadModule, timerHandle, unchecked } from "./test/hookHarness.ts";
type MessageFormat = { message: { prefix: string }; translation: { suffix: string } };

test("blocked config loading shows the persistent load-failure notice", async () => {
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/run/config_save_failed", status: 200,
        result: { reason: "load_failed", path: "/settings/config.json" } });
    assert.deepEqual(s.notices, [{ type: "error", key: "common_error.config_save_failed.load_failed",
        options: { hide_duration: null, category_id: "config_save_failed" } }]);
});

// The answer to a request that says its own refusal (errorPolicy "inline", #1328): the line names
// the request by its request_id, as the core repeats it.
const answerInline = (s: Awaited<ReturnType<typeof loadBridgeRoutes>>, id: string, endpoint: string, status: number, result: unknown) => {
    s.requests.begin(id, endpoint, undefined, "inline");
    s.receiveRoutes({ endpoint, status, result, request_id: id });
};

// The harness answers the oldest request of an endpoint that still waits. A request that ended
// without its answer (the session stopped, or its wait ran out) is passed over: its answer would
// settle nothing, and the request after it would wait for good.
test("a test's answer goes to the request that still waits, past one that ended without an answer", async () => {
    const s = await loadBridgeRoutes();
    const ended = s.voice().send("/get/data/voice_status");
    s.requests.stop();
    await ended;
    const waiting = s.voice().send("/get/data/voice_status");
    s.answer("/get/data/voice_status", 500, { error_code: "voice_request_failed" });
    await flush();
    assert.deepEqual([s.voice().error, s.requests.waiting()], ["voice_request_failed", 0], "the request that waited took the answer");
    await waiting;
});

test("the dictionary written out, or not, is said by the button that asked, not by a notice", async () => {
    const s = await loadBridgeRoutes();
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
        answerInline(s, "export-1", "/run/export_vocabulary", 200, { file: "vocabulary-20261120-153000.txt" });
        answerInline(s, "export-2", "/run/export_vocabulary", 500, "Internal error");
        answerInline(s, "export-3", "/run/export_vocabulary", 400, { error_code: "realtime_vocabulary_invalid" });
        assert.deepEqual(s.notices, []);
        assert.ok(!error.mock.calls.some(call => String(call[0]).startsWith("Invalid endpoint")), "the reply has a route");
    } finally {
        error.mockRestore();
    }
});

// #1096, #1118: a log folder the core refused has already been reset to the default; the refusal
// carries the folder in effect and why, which the row applies and shows beside the field from its
// own save's answer (logDestination.test.ts, #1328). The routes raise no notice for it.
test("a refused log folder is the row's to say: the routes raise no notice and change nothing", async () => {
    const s = await loadBridgeRoutes();
    const logs = settingAtom(s.stores.dynamicStoreAtoms, "Atom_PathLogs");
    const before = s.runtime.store.get(logs);
    answerInline(s, "logs-1", "/set/data/path_logs", 400, { path: "/state/logs", error_code: "log_directory_unwritable" });
    assert.equal(s.runtime.store.get(logs), before);
    assert.deepEqual(s.notices, [], "the field says it; no notice");
});

test("skipped speech warns when the backend count rises, not for earlier counts", async () => {
    const s = await loadBridgeRoutes();
    const status = (expired: number) => s.receiveRoutes({ endpoint: "/get/data/voice_status", status: 200, result: { expired } });
    status(2);
    status(2);
    assert.deepEqual(s.notices, []);
    status(3);
    assert.deepEqual(s.notices, [{ type: "warning", key: "voice_ui.speech_expired", options: { category_id: "speech_expired" } }]);
    status(3);
    assert.equal(s.notices.length, 1);
    status(0); // a restarted backend counts from zero
    assert.equal(s.notices.length, 1);
    status(1);
    assert.equal(s.notices.length, 2);
});

test("saved speech settings ask for the TTS generation the save started, and a refused save does not", async () => {
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/set/data/voice_settings", status: 400, result: { error_code: "VOICE_SETTINGS_INVALID" } });
    assert.deepEqual(s.reads, []);
    s.receiveRoutes({ endpoint: "/set/data/voice_settings", status: 200, result: { mode: "original" } });
    // The save's own question, then the voice's poll, which asks at once now that the settings came.
    assert.deepEqual(s.reads, ["/get/data/voice_status", "/get/data/voice_status", "/get/data/voice_route", "/get/data/direct_voice_state"]);
});

test("failed required initialization maps and scalars retain renderable defaults and warn", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await loadBridgeRoutes();
    const fields = ["selected_your_languages", "selected_target_languages", "selected_tab_no",
        "selected_translation_engines", "ui_scaling", "auto_mic_select", "ui_language"];
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200,
        result: Object.fromEntries(fields.map(name => [`/get/data/${name}`, null])) });
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_UiScaling")).data, 100);
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_EnableAutoMicSelect")).data, true);
    assert.equal(s.runtime.store.get(s.stores.Atom_SelectedPresetTabNumber).data, "1");
    const { LanguageSelectorOpenButton } = await loadModule<typeof import("../views/app/main_page/sidebar_section/language_settings/language_selector_open_button/LanguageSelectorOpenButton.tsx")>(new URL("../views/app/main_page/sidebar_section/language_settings/language_selector_open_button/LanguageSelectorOpenButton.tsx", import.meta.url), s.runtime, {
        "@store": s.stores,
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: "en" } }) },
        "../../../../../../logics/common/languageNames.ts": { createLanguageNames: () => ({ name: (value: unknown) => value }) },
        "@logics_main": { useLanguageSettings: () => ({
            ...s.stores.useStore_SelectedPresetTabNumber(), ...s.stores.useStore_SelectedYourLanguages(), ...s.stores.useStore_SelectedTargetLanguages(),
        }), useIsMainPageCompactMode: () => ({ closeOverlay: () => {} }) },
    });
    for (const selector_key of ["your_language", "target_language"] as const) {
        assert.doesNotThrow(() => s.runtime.render(LanguageSelectorOpenButton,
            // Test data: the props the button is drawn with here: no is_turned_on, and a tag name for the icon.
            unchecked<Parameters<typeof LanguageSelectorOpenButton>[0]>({ selector_key, target_key: "1", TurnedOnSvgComponent: "svg" })));
    }
    assert.equal(s.notices.length, 1);
    assert.equal(s.notices[0].key, "common_warning.startup_degraded");
    assert.equal(errors.mock.calls.filter(call => call[0] === "Sidecar initialization field unavailable").length, fields.length);
});

test("malformed nested language maps and required scalar types cannot replace defaults", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await loadBridgeRoutes();
    const your = s.runtime.store.get(s.stores.Atom_SelectedYourLanguages);
    const target = s.runtime.store.get(s.stores.Atom_SelectedTargetLanguages);
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {
        "/get/data/selected_your_languages": { 1: null, 2: {}, 3: {} },
        "/get/data/selected_target_languages": { ...target.data, 2: { 1: target.data[2][1] } },
        "/get/data/selected_tab_no": "4", "/get/data/ui_scaling": "100", "/get/data/auto_mic_select": 1,
    } });
    assert.strictEqual(s.runtime.store.get(s.stores.Atom_SelectedYourLanguages), your);
    assert.strictEqual(s.runtime.store.get(s.stores.Atom_SelectedTargetLanguages), target);
    assert.equal(s.runtime.store.get(s.stores.Atom_SelectedPresetTabNumber).data, "1");
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_UiScaling")).data, 100);
    assert.equal(s.notices.length, 1);
});

test("valid language maps, compute-device objects, false and zero survive initialization", async () => {
    const s = await loadBridgeRoutes();
    const your = structuredClone(s.runtime.store.get(s.stores.Atom_SelectedYourLanguages).data);
    your["2"]["1"] = { language: "Japanese", country: "Japan", enable: true };
    const device = { device_name: "CPU", device: "cpu", device_index: 0, compute_types: ["int8"] };
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {
        "/get/data/selected_your_languages": your, "/get/data/selected_tab_no": "2",
        "/get/data/selected_translation_compute_device": device,
        "/get/data/selectable_language_list": [{ language: "Japanese", country: "Japan" }],
        "/get/data/auto_mic_select": false, "/get/data/mic_threshold": 0,
        "/get/data/custom_whisper_auth_key": null, "/get/data/selected_custom_whisper_model": null,
        "/get/data/selected_transcription_engine": null,
    } });
    assert.deepEqual(s.runtime.store.get(s.stores.Atom_SelectedYourLanguages).data, your);
    assert.deepEqual(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_SelectedTranslationComputeDevice")).data, device);
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_EnableAutoMicSelect")).data, false);
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_MicThreshold")).data, 0);
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_CustomWhisperAuthKey")).data, null);
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_SelectedCustomWhisperModel")).data, null);
    assert.deepEqual(s.notices, []);
});

test("message format objects from the backend survive initialization", async () => {
    const s = await loadBridgeRoutes();
    const format = { message: { prefix: "[", suffix: "]" }, separator: " / ",
        translation: { prefix: "", separator: "\n", suffix: "" }, translation_first: true };
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {
        "/get/data/send_message_format_parts": format,
        "/get/data/received_message_format_parts": format,
    } });
    assert.deepEqual(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_SendMessageFormatParts")).data, format);
    assert.deepEqual(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_ReceivedMessageFormatParts")).data, format);
    assert.deepEqual(s.notices, []);
});

test("a failed message format getter keeps a format the settings page can render", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {
        "/get/data/send_message_format_parts": null,
    } });
    const { message, translation } = s.runtime.store.get(settingAtom<MessageFormat>(s.stores.dynamicStoreAtoms, "Atom_SendMessageFormatParts")).data;
    assert.equal(message.prefix, "");
    assert.equal(translation.suffix, "");
    assert.equal(s.notices.length, 1);
});

test("null init getter retains its real default, applies later fields, reaches ready and warns once", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await loadBridgeRoutes();
    const hostAtom = settingAtom(s.stores.dynamicStoreAtoms, "Atom_MicHostList");
    const before = s.runtime.store.get(hostAtom);
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {
        "/get/data/selectable_mic_host_list": null,
        "/get/data/selectable_mic_device_list": ["Microphone"],
        "/get/data/selected_mic_host": "System",
    } });
    assert.strictEqual(s.runtime.store.get(hostAtom), before);
    assert.deepEqual(before.data, []);
    assert.deepEqual(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_MicDeviceList")).data, { Microphone: "Microphone" });
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_SelectedMicHost")).data, "System");
    assert.equal(s.runtime.store.get(s.stores.Atom_IsBackendReady).data, true);
    assert.deepEqual(s.notices, [{ type: "warning", key: "common_warning.startup_degraded",
        options: { hide_duration: null, category_id: "startup_degraded" } }]);
    const fieldErrors = errors.mock.calls.filter(call => call[0] === "Sidecar initialization field unavailable");
    assert.equal(fieldErrors.length, 1);
    assert.equal(fieldErrors[0][1], "/get/data/selectable_mic_host_list");
});

test("malformed arrays and individual handler errors do not abort remaining initialization", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {
        "/get/data/selectable_mic_host_list": {},
        // A malformed member throws in the real arrayToObject transform.
        "/get/data/selectable_mic_device_list": [{ toString: null }],
        "/get/data/selected_mic_host": "System",
    } });
    assert.deepEqual(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_MicDeviceList")).data, []);
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_SelectedMicHost")).data, "System");
    assert.equal(s.runtime.store.get(s.stores.Atom_IsBackendReady).data, true);
    assert.equal(s.notices.length, 1);
    assert.equal(errors.mock.calls.filter(call => call[0] === "Sidecar initialization field unavailable").length, 2);
});

test("a valid initialization finishes without a degraded notice", async () => {
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {
        "/get/data/selectable_mic_host_list": [], "/get/data/auto_mic_select": false,
    } });
    assert.equal(s.runtime.store.get(s.stores.Atom_IsBackendReady).data, true);
    assert.equal(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, "Atom_EnableAutoMicSelect")).data, false);
    assert.deepEqual(s.notices, []);
});

test("unset scalar values (no API key, no model) are applied and do not warn", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await loadBridgeRoutes();
    s.receiveRoutes({ endpoint: "/run/initialization_complete", status: 200, result: {
        "/get/data/deepl_auth_key": null, "/get/data/selected_openai_model": null,
        "/get/data/selectable_mic_host_list": [],
    } });
    assert.equal(s.runtime.store.get(s.stores.Atom_IsBackendReady).data, true);
    assert.deepEqual(s.notices, []);
    assert.equal(errors.mock.calls.filter(call => call[0] === "Sidecar initialization field unavailable").length, 0);
});

for (const endpoint of ["/run/update_software", "/run/update_cuda_software"]) {
    for (const status of [400, 404, 409, 423, 500]) test(`${endpoint} ${status} clears expected exit and a later crash is reported`, async () => {
        vi.spyOn(console, "error").mockImplementation(() => {});
        const s = await loadBridgeRoutes(), events: Record<string, (value: unknown) => void> = {}, crashes: unknown[] = [];
        const owner = createSidecarSessionOwner({ store: s.stores.sessionRegistry,
            // Test data: a command with only what the owner uses here.
            createCommand: () => unchecked({ on: (name: string, fn: (value: unknown) => void) => { events[name] = fn; },
                stdout: { on: (_: string, fn: (value: unknown) => void) => { events.stdout = fn; } }, stderr: { on: () => {} }, spawn: async () => ({}) }),
            setInterval: () => timerHandle(1), clearInterval: () => {},
        });
        // Test data: handlers with only what this run calls.
        const detach = owner.attach(() => unchecked({ setStartupState: () => {}, beginStartup: () => {}, started: () => {},
            receiveRoutes: s.receiveRoutes, backendStopped: s.backendStopped, unexpectedExit: (event: unknown) => crashes.push(event) }));
        await s.stores.sessionRegistry.backend_session?.completion;
        events.stdout(JSON.stringify({ endpoint: "/run/initialization_complete", status: 200, result: {} }));
        const session = s.stores.sessionRegistry.backend_session;
        expectBackendExit(session, endpoint);
        s.runtime.store.set(s.stores.Atom_IsSoftwareUpdating, { state: "ok", data: true });
        s.receiveRoutes({ endpoint, status, result: { error_code: "UPDATE_SOFTWARE_DOWNLOAD" } });
        assert.equal(session?.expectedExits.size, 0);
        assert.equal(s.runtime.store.get(s.stores.Atom_IsSoftwareUpdating).data, false);
        events.close({ code: 1 });
        assert.equal(crashes.length, 1);
        detach();
    });
}

test("settings routes update state without raising the saved notice (only explicit save-bar saves notify)", async () => {
    let saveNotices = 0;
    const s = await loadBridgeRoutes(async () => ({
        useNotificationStatus: () => ({
            showNotification_Error() {},
            showNotification_Warning() {},
            showNotification_Success() {},
            showNotification_SaveSuccess: () => { saveNotices += 1; },
            dismissNotification() {},
        }),
    }));
    const silentCases: readonly [string, string, unknown][] = [
        // View preferences, direct manipulation, and internal flags
        ["/set/data/ocr_portal_restore_token", "Atom_OcrPortalRestoreToken", "tok-1"],
        ["/set/data/catalog_layout", "Atom_CatalogLayout", "list"],
        ["/set/data/usage_presets", "Atom_UsagePresets", ["translation"]],
        ["/set/data/tray_companion_wheel_hint_shown", "Atom_TrayCompanionWheelHintShown", true],
        ["/set/data/overlay_desktop_placement", "Atom_OverlayDesktopPlacement", { x: 120, y: 80 }],
        ["/set/data/overlay_vr_panel_anchor", "Atom_OverlayVrPanelAnchor", "HMD"],
        ["/set/enable/overlay_vr_panel_locked", "Atom_OverlayVrPanelLocked", true],
        ["/set/disable/overlay_vr_panel_locked", "Atom_OverlayVrPanelLocked", false],
        ["/set/data/overlay_vr_panel_font_size", "Atom_OverlayVrPanelFontSize", 20],
        // Immediate settings controls and shared endpoints
        ["/set/data/theme", "Atom_Theme", { preset: "custom", custom: { base: "#112233", accent: "#445566" } }],
        ["/set/enable/osc_query", "Atom_EnableOscQuery", true],
        ["/set/disable/vrc_mic_mute_sync", "Atom_EnableVrcMicMuteSync", false],
        ["/set/data/overlay_vr_panel_opacity", "Atom_OverlayVrPanelOpacity", 0.8],
        ["/set/data/tray_companion_edge", "Atom_TrayCompanionEdge", "left"],
        ["/set/data/telemetry_notice", "Atom_TelemetryNotice", { pending: false, enabled: false }],
    ];
    for (const [endpoint, atomName, result] of silentCases) {
        s.receiveRoutes({ endpoint, status: 200, result });
        assert.deepEqual(s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, atomName)).data, result, endpoint);
    }
    assert.equal(saveNotices, 0);
});

// #1327: the session's stop ends every request in flight from the routes, the caller's and a command
// something waits on alike; none of them waits on for its wait to run out.
test("a stopped session ends every request in flight", async () => {
    const s = await loadBridgeRoutes();
    const asked = s.requests.begin("asked", "/set/data/hotkeys", undefined, "notify");
    const held = s.requests.begin("held", "/set/data/osc_port", undefined, null);
    assert.equal(s.requests.waiting(), 2);
    s.backendStopped();
    assert.equal(s.requests.waiting(), 0);
    assert.deepEqual(await Promise.all([asked.reply, held.reply]), [{ ok: false, reason: "stopped" }, { ok: false, reason: "stopped" }]);
});
