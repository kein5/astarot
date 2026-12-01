import assert from "node:assert/strict";
import { test, vi } from "vitest";
import i18next from "i18next";
import type { Resource } from "i18next";
import { createElement, Fragment } from "react";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import * as cloudTranscription from "./configs/cloudTranscription.ts";
import * as uiConfigs from "./ui_configs.ts";
import { translatorName } from "./main/translatorLabel.ts";
import { flush, loadBridgeRoutes, noticeText, settingAtom } from "./test/bridgeHarness.ts";
import type { Notice } from "./test/bridgeHarness.ts";
import { hooks, loadModule } from "./test/hookHarness.ts";
import { recordedSwitches } from "./test/mainSwitches.ts";
import { branchAt, localeAt, readLocale, textAt } from "./test/locales.ts";
import type { AtomState, NotificationOptions } from "./store.ts";

test("credential reentry notices and field hints exist in every supported locale", () => {
    for (const language of ["en", "ja"]) {
        const locale = readLocale(language);
        assert.ok(localeAt(locale, "backend_errors.CREDENTIAL_REENTRY_REQUIRED"));
        assert.ok(localeAt(locale, "config_page.common.credential_reentry_required"));
    }
});

// That every code with a route is said in each locale's words is errors/backendErrorRoutes.test.ts's.

for (const [base, provider] of [["OpenAICompatible", "openai_compatible"], ["CustomWhisper", "custom_whisper"]] as const) {
    test(`${provider}: credential reentry settles only the URL and explains the rejection`, async () => {
        const s = await loadBridgeRoutes();
        const url = settingAtom(s.stores.dynamicStoreRegistry, `Atom_${base}URL`);
        const key = settingAtom(s.stores.dynamicStoreRegistry, `Atom_${base}AuthKey`);
        const savedURL = "https://previous.invalid/v1";
        const savedKey: AtomState<unknown> = { state: "pending", data: "synthetic-saved-key" };
        s.runtime.store.set(url, { state: "pending", data: savedURL });
        s.runtime.store.set(key, savedKey);
        s.receiveRoutes({ status: 400, endpoint: `/set/data/${provider}_url`, result: {
            error_code: "CREDENTIAL_REENTRY_REQUIRED", data: savedURL,
        } });
        assert.deepEqual(s.runtime.store.get(url), { state: "ok", data: savedURL });
        assert.strictEqual(s.runtime.store.get(key), savedKey);
        assert.equal(s.notices.length, 1);
        assert.equal(s.notices[0]?.options?.category_id, "CREDENTIAL_REENTRY_REQUIRED");
        assert.deepEqual(s.reads, []);
    });
}

test("compatible URL rejection restores the URL and settles only its pending request", async () => {
    const s = await loadBridgeRoutes();
    const url = settingAtom(s.stores.dynamicStoreRegistry, "Atom_OpenAICompatibleURL");
    const key = settingAtom(s.stores.dynamicStoreRegistry, "Atom_OpenAICompatibleAuthKey");
    const previousURL = "https://previous.invalid/v1";
    const previousKey: AtomState<unknown> = { state: "pending", data: "synthetic-saved-key" };
    s.runtime.store.set(url, { state: "pending", data: previousURL });
    s.runtime.store.set(key, previousKey);

    s.receiveRoutes({ status: 400, endpoint: "/set/data/openai_compatible_url", result: {
        error_code: "CONNECTION_OPENAI_COMPATIBLE_URL_INVALID",
        message: "The candidate has no supported models", data: previousURL,
    } });

    assert.deepEqual(s.runtime.store.get(url), { state: "ok", data: previousURL });
    assert.strictEqual(s.runtime.store.get(key), previousKey);
    assert.equal(s.notices.length, 1);
    assert.equal(s.notices[0]?.options?.category_id, "CONNECTION_OPENAI_COMPATIBLE_URL_INVALID");
    assert.deepEqual(s.reads, []);
});

test("compatible key rejection still settles the key without altering the URL", async () => {
    const s = await loadBridgeRoutes();
    const url = settingAtom(s.stores.dynamicStoreRegistry, "Atom_OpenAICompatibleURL");
    const key = settingAtom(s.stores.dynamicStoreRegistry, "Atom_OpenAICompatibleAuthKey");
    const previousURL: AtomState<unknown> = { state: "pending", data: "https://previous.invalid/v1" };
    s.runtime.store.set(url, previousURL);
    s.runtime.store.set(key, { state: "pending", data: "synthetic-saved-key" });

    s.receiveRoutes({ status: 400, endpoint: "/set/data/openai_compatible_auth_key", result: {
        error_code: "AUTH_OPENAI_COMPATIBLE_FAILED", data: "synthetic-saved-key",
    } });

    assert.deepEqual(s.runtime.store.get(key), { state: "ok", data: "synthetic-saved-key" });
    assert.strictEqual(s.runtime.store.get(url), previousURL);
});

for (const [field, code] of [
    ["lmstudio_url", "CONNECTION_LMSTUDIO_URL_INVALID"],
    ["ollama_url", "CONNECTION_OLLAMA_URL_INVALID"],
    ["openai_compatible_url", "CONNECTION_OPENAI_COMPATIBLE_URL_INVALID"],
    ["transcription_custom_url", "CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID"],
    ["openai_compatible_url", "CREDENTIAL_REENTRY_REQUIRED"],
    ["custom_whisper_url", "CREDENTIAL_REENTRY_REQUIRED"],
]) test(`${field}: ${code} renders in the saved UI language`, async () => {
    const resources = Object.fromEntries(["en", "ja"].map(language => [language, {
        translation: readLocale(language),
    }]));
    const i18n = i18next.createInstance();
    await i18n.init({ lng: "en", resources });
    const s = await loadBridgeRoutes(undefined, i18n);
    s.receiveRoutes({ status: 400, endpoint: `/set/data/${field}`, result: {
        error_code: code, message: "The saved URL was invalid", data: "",
    } });
    const notice = s.notices.at(-1);
    assert.ok(notice);
    assert.equal(notice.type, "error");
    assert.equal(notice.options?.category_id, code);
    assert.equal(renderToStaticMarkup(notice.key), branchAt(resources.en.translation, "backend_errors")[code]);

    // Settings finish applying after the IPC notice was already queued.
    await i18n.changeLanguage("ja");
    assert.equal(s.notices.length, 1);
    assert.equal(renderToStaticMarkup(notice.key), branchAt(resources.ja.translation, "backend_errors")[code]);
});

// #1111, #1328: the refusal of a field's own save is said under the field, so no notice is shown as
// well; the kept value is still put back. The field's save names itself (request_id) and says who
// says its refusal. The same refusal at start-up, or of another save, is a notice.
test("a field's own save says the refusal itself; any other refusal on the endpoint keeps its notice", async () => {
    const s = await loadBridgeRoutes();
    const endpoint = "/set/data/lmstudio_url";
    const refused = (request_id?: string) => s.receiveRoutes({ status: 400, endpoint, request_id, result: {
        error_code: "CONNECTION_LMSTUDIO_URL_INVALID", message: "The URL is invalid", data: "http://127.0.0.1:1234/v1",
    } });
    for (const errorPolicy of ["inline", "silent"] as const) {
        s.requests.begin(`field-${errorPolicy}`, endpoint, undefined, errorPolicy);
        const before = s.notices.length;
        refused(`field-${errorPolicy}`);
        assert.equal(s.notices.length, before, `no notice for a save that is ${errorPolicy}`);
    }
    s.requests.begin("notifies", endpoint);
    let before = s.notices.length;
    refused("notifies");
    assert.equal(s.notices.length, before + 1, "a save that leaves its refusal to the notice");
    s.requests.begin("waiting", endpoint, undefined, "inline");
    before = s.notices.length;
    refused();
    refused("another-save");
    assert.equal(s.notices.length, before + 2, "a refusal that names no waiting save keeps its notice");
    refused("waiting");
    assert.equal(s.notices.length, before + 2, "the field's save is still the field's to say");
});

// #1328: who says a refusal is the request's, whatever kind of notice its code has. A warning is not
// shown either when the caller says it; the kept value still goes back.
test("a caller that says its refusal gets no warning either, and the kept value still goes back", async () => {
    const s = await loadBridgeRoutes();
    const host = settingAtom(s.stores.dynamicStoreRegistry, "Atom_WebsocketHost");
    s.runtime.store.set(host, { state: "pending", data: "192.168.0.2" });
    s.requests.begin("host-field", "/set/data/websocket_host", undefined, "inline");
    s.receiveRoutes({ status: 400, endpoint: "/set/data/websocket_host", request_id: "host-field", result: {
        error_code: "WEBSOCKET_HOST_RESET_WITHOUT_TLS", message: "The host went back to this PC", data: "127.0.0.1",
    } });
    assert.deepEqual(s.notices, []);
    assert.deepEqual(s.runtime.store.get(host), { state: "ok", data: "127.0.0.1" });
});

// #1328: a code with no route of its own is logged with its notice. A caller that says the refusal
// has the code as its own (a feature's page), so nothing is logged as unrouted; a general failure's
// details are logged whoever says it. A line the other window says is not logged here either.
test("a code with no route is logged only with its notice; a general failure's details always", async () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await loadBridgeRoutes();
    const refuse = (error_code: string, request_id?: string) => s.receiveRoutes({ status: 400, endpoint: "/run/start_speech_server", request_id,
        result: { error_code, message: "private exception text" } });
    s.requests.begin("page", "/run/start_speech_server", undefined, "inline");
    refuse("speech_server_busy", "page");
    s.requests.begin("general", "/run/start_speech_server", undefined, "inline");
    refuse("GENERAL_EXCEPTION", "general");
    assert.deepEqual(s.notices, []);
    assert.deepEqual(logged.mock.calls.map(call => String(call[0]).split("\n")[0]), ["Error occurred at endpoint: /run/start_speech_server"]);
    logged.mockClear();
    // (The harness's notices do not keep quiet for the other window's lines; useNotificationStatus does.)
    s.receiveRoutes({ status: 400, endpoint: "/run/start_speech_server", origin: "settings", result: { error_code: "speech_server_busy" } });
    assert.deepEqual(logged.mock.calls, [], "the settings window says it, and logs it");
    const before = s.notices.length;
    refuse("speech_server_busy");
    assert.equal(s.notices.length, before + 1);
    assert.deepEqual(logged.mock.calls.map(call => String(call[0]).split("\n")[0]), ["Invalid error_code or message: speech_server_busy"]);
});

test("other backend notifications still resolve their message when received", async () => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: "en", resources: {
        en: { translation: { backend_errors: { CONNECTION_LMSTUDIO_FAILED: "Connection failed" } } },
        ja: { translation: { backend_errors: { CONNECTION_LMSTUDIO_FAILED: "接続できませんでした" } } },
    } });
    const s = await loadBridgeRoutes(undefined, i18n);
    s.receiveRoutes({ status: 400, endpoint: "/run/check_lmstudio_connection", result: {
        error_code: "CONNECTION_LMSTUDIO_FAILED", message: "Connection failed",
    } });
    await i18n.changeLanguage("ja");
    assert.equal(s.notices.at(-1)?.key, "Connection failed");
});

test("output failures have separate warnings per sink and never expose raw errors", async () => {
    const s = await loadBridgeRoutes();
    for (const output of ["osc", "logger", "tts", "raw private exception"]) {
        s.receiveRoutes({ status: 400, endpoint: "/run/message_output_error", result: {
            error_code: "MESSAGE_OUTPUT_FAILED", message: "raw private exception", data: { output },
        } });
    }
    assert.deepEqual(s.notices.map(notice => notice.options?.category_id), [
        "MESSAGE_OUTPUT_FAILED.osc", "MESSAGE_OUTPUT_FAILED.logger", "MESSAGE_OUTPUT_FAILED.tts", "MESSAGE_OUTPUT_FAILED.unknown",
    ]);
    assert.ok(s.notices.every(notice => notice.type === "warning" && notice.key === "backend_errors.MESSAGE_OUTPUT_FAILED"));
    assert.deepEqual(s.reads, []);
});

for (const language of ["en", "ja"]) test(`${language}: partial output warning names the output and explains duplicate risk`, async () => {
    const translation = readLocale(language);
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation } } });
    const s = await loadBridgeRoutes(undefined, i18n);
    for (const output of ["osc", "overlay_small", "overlay_large", "clipboard", "ui", "websocket", "logger", "history", "tts", "unknown"]) {
        assert.ok(i18n.exists(`message_outputs.${output}`));
        s.receiveRoutes({ status: 400, endpoint: "/run/message_output_error", result: {
            error_code: "MESSAGE_OUTPUT_FAILED", data: { output }, message: "raw error",
        } });
        const notice = s.notices.at(-1);
        assert.ok(notice);
        assert.ok(noticeText(notice).includes(i18n.t(`message_outputs.${output}`)));
        assert.match(noticeText(notice), language === "ja" ? /再送するとほかの出力先に同じメッセージが重ねて届く/ : /If you resend it, those outputs may receive it twice/);
        assert.equal(notice.type, "warning");
    }
});

for (const language of ["en", "ja"]) test(`${language}: overlay failure notifies and re-reads all output switches`, async () => {
    const translation = readLocale(language);
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation } } });
    const s = await loadBridgeRoutes(undefined, i18n);
    s.receiveRoutes({ status: 400, endpoint: "/run/message_output_error", result: {
        error_code: "OVERLAY_RUNTIME_FAILED", data: { reason: "runtime" }, message: "private native exception",
    } });
    assert.deepEqual(s.notices, [{ type: "error", key: branchAt(translation, "backend_errors").OVERLAY_RUNTIME_FAILED,
        options: { category_id: "OVERLAY_RUNTIME_FAILED" } }]);
    assert.deepEqual(s.reads, ["/get/data/overlay_small_log", "/get/data/overlay_large_log", "/get/data/overlay_vr_panel"]);
});

for (const language of ["en", "ja"]) test(`${language}: a VR UI that this system cannot show says so and re-reads only its own switch`, async () => {
    const translation = readLocale(language);
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation } } });
    const s = await loadBridgeRoutes(undefined, i18n);
    s.receiveRoutes({ status: 400, endpoint: "/set/enable/overlay_vr_panel", result: {
        error_code: "OVERLAY_VR_PANEL_UNSUPPORTED", data: false, message: "The VR UI is not available in this environment.",
    } });
    assert.deepEqual(s.notices, [{ type: "error", key: branchAt(translation, "backend_errors").OVERLAY_VR_PANEL_UNSUPPORTED,
        options: { category_id: "OVERLAY_VR_PANEL_UNSUPPORTED" } }]);
    assert.deepEqual(s.reads, ["/get/data/overlay_vr_panel"]);
});

// #1384: SteamVR keeps the auto-launch flag. A change it did not take reads SteamVR again, so the
// switch shows what SteamVR holds and why it cannot be pressed.
for (const language of ["en", "ja"]) test(`${language}: a SteamVR auto-launch change that did not reach SteamVR reads SteamVR again`, async () => {
    const translation = readLocale(language);
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation } } });
    const s = await loadBridgeRoutes(undefined, i18n);
    const errors = branchAt(translation, "backend_errors");
    s.receiveRoutes({ status: 400, endpoint: "/set/enable/steamvr_auto_launch", result: {
        error_code: "STEAMVR_AUTO_LAUNCH_UNAVAILABLE", data: { available: false, reason: "steamvr_not_running", enabled: null },
        message: "Starting with SteamVR can be changed only while SteamVR is running, in the installed app.",
    } });
    s.receiveRoutes({ status: 400, endpoint: "/set/disable/steamvr_auto_launch", result: {
        error_code: "STEAMVR_AUTO_LAUNCH_FAILED", data: { available: false, reason: "steamvr_unreachable", enabled: null },
        message: "SteamVR did not accept the change to starting with SteamVR.",
    } });
    assert.deepEqual(s.notices, [
        { type: "warning", key: errors.STEAMVR_AUTO_LAUNCH_UNAVAILABLE, options: { category_id: "STEAMVR_AUTO_LAUNCH_UNAVAILABLE" } },
        { type: "error", key: errors.STEAMVR_AUTO_LAUNCH_FAILED, options: { category_id: "STEAMVR_AUTO_LAUNCH_FAILED" } },
    ]);
    assert.deepEqual(s.reads, ["/get/data/steamvr_auto_launch", "/get/data/steamvr_auto_launch"]);
});

// Decision 13 of #278: the VAD runs on the speech.cpp server, and details.reason names the next step.
for (const language of ["en", "ja"]) test(`${language}: a VAD that cannot use its server says why and re-reads only a refused switch`, async () => {
    const translation = readLocale(language);
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation } } });
    const s = await loadBridgeRoutes(undefined, i18n);
    const vad = (endpoint: string, data: unknown, reason: string) => s.receiveRoutes({ status: 400, endpoint, result: {
        error_code: "VAD_UNAVAILABLE", data, details: { reason }, message: "Voice activity detection needs the speech.cpp server",
    } });
    // Turning a switch on is refused while the server is not set up.
    vad("/set/enable/speaker_vad_filter", false, "realtime_vad_model_missing");
    // A recording that cannot use the server cuts by volume; a reason with no text adds nothing.
    vad("/run/vad_unavailable", { source: "mic" }, "speech_server_not_ready");
    vad("/run/vad_unavailable", { source: "mic" }, "realtime_session_failed");
    const errors = branchAt(translation, "backend_errors"), next = branchAt(translation, "realtime_toggle");
    assert.deepEqual(s.notices.map(notice => [notice.type, notice.key]), [
        ["warning", `${errors.VAD_UNAVAILABLE} ${next.realtime_vad_model_missing}`],
        ["warning", `${errors.VAD_UNAVAILABLE_recording} ${next.speech_server_not_ready}`],
        ["warning", errors.VAD_UNAVAILABLE_recording],
    ]);
    assert.deepEqual(s.reads, ["/get/data/speaker_vad_filter"]);
});

for (const language of ["en", "ja"]) test(`${language}: a key store failure stays on screen and changes no setting`, async () => {
    const translation = readLocale(language);
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation } } });
    const s = await loadBridgeRoutes(undefined, i18n);
    s.receiveRoutes({ status: 400, endpoint: "/run/secret_store_failed", result: {
        error_code: "SECRET_STORE_FAILED", data: { operation: "write", entries: ["AUTH_KEYS/DeepL_API"], reason: "write_failed", store: "file" },
        message: "The API keys could not be kept in their secure storage.",
    } });
    assert.deepEqual(s.notices, [{ type: "error", key: branchAt(translation, "backend_errors").SECRET_STORE_FAILED,
        options: { hide_duration: null, category_id: "SECRET_STORE_FAILED" } }]);
    assert.deepEqual(s.reads, []);
});

for (const language of ["en", "ja"]) test(`${language}: a key store failure says what the user can do about it`, async () => {
    const translation = readLocale(language);
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation } } });
    const s = await loadBridgeRoutes(undefined, i18n);
    const failed = (data: Record<string, unknown>) => s.receiveRoutes({ status: 400, endpoint: "/run/secret_store_failed", result: {
        error_code: "SECRET_STORE_FAILED", data: { entries: ["AUTH_KEYS/DeepL_API"], store: "secret_service", ...data },
        message: "The API keys could not be kept in their secure storage.",
    } });
    // A key that did not move keeps working where it was, whatever the reason.
    failed({ operation: "migrate", reason: "locked" });
    // A store that is locked or not running: the keyring is the user's to open.
    failed({ operation: "read", reason: "locked" });
    failed({ operation: "write", reason: "unavailable" });
    const errors = branchAt(translation, "backend_errors");
    assert.deepEqual(s.notices.map(notice => notice.key),
        [errors.SECRET_STORE_FAILED_moving, errors.SECRET_STORE_FAILED_os_store, errors.SECRET_STORE_FAILED_os_store]);
    assert.ok(s.notices.every(notice => typeof notice.key === "string" && !Object.is(notice.key, errors.SECRET_STORE_FAILED)));
    assert.ok(s.notices.every(notice => !noticeText(notice).includes("AUTH_KEYS")), "no entry names or keys on screen");
});

// The routes as the app's main window runs them, with the English texts, the real cloud speech
// recognition engines and the UI's limits. The main switches, the meters' checks and the LLM
// connections are recorded: the routes hand them to their own hooks.
const loadEnglishRoutes = async (resources: Resource = { en: { translation: readLocale("en") } }) => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: "en", resources });
    const calls: [string, unknown][] = [];
    const recorder = (...names: string[]) => () => Object.fromEntries(names.map(name => [name, (value: unknown) => calls.push([name, value])]));
    const s = await loadBridgeRoutes(async () => ({
        useVolume: recorder("updateMicThresholdCheckStatus", "updateSpeakerThresholdCheckStatus"),
        useLLMConnection: recorder("updateIsLMStudioConnected", "updateIsOllamaConnected"),
    }), i18n, {
        // The main switches by the catalog's id (#1580), each press noted under its atom's name.
        main: { useMainFunction: () => ({ switches: recordedSwitches((name, value) => calls.push([name, value])) }) },
        errors: { "./configs/cloudTranscription": cloudTranscription, "./ui_configs": uiConfigs },
    });
    // A 400 answer: the code, the core's English message (never shown where the UI has its own words)
    // and `data`, the value the refused request leaves in place.
    const refuse = (endpoint: string, error_code: string | undefined, data: unknown, more: Record<string, unknown> = {}) =>
        s.receiveRoutes({ status: 400, endpoint, result: { error_code, message: "The core's English message", data, ...more } });
    const t = i18n.t.bind(i18n);
    return { s, i18n, t, calls, refuse, setting: (name: string) => settingAtom(s.stores.dynamicStoreRegistry, `Atom_${name}`) };
};
// What a notice says, as the page draws it: a text, or an element that finds its words when drawn.
const drawn = (node: ReactNode) => renderToStaticMarkup(createElement(Fragment, null, node));

// The refusals that put a setting back to the value the core kept, and say why. The words are the
// code's own (backend_errors) unless the row names others; every row is an error notice that names
// its code, and none of them makes the UI read anything again.
type Words = string | readonly [string, Record<string, unknown>?];
const keptSettings: readonly (readonly [code: string, endpoint: string, setting: string, kept: unknown, words?: Words])[] = [
    ["VALIDATION_MIC_RECORD_TIMEOUT", "/set/data/mic_record_timeout", "MicRecordTimeout", 3,
        ["common_error.invalid_value_mic_record_timeout", { mic_phrase_timeout_label: "config_page.transcription.mic_phrase_timeout.label" }]],
    ["VALIDATION_MIC_PHRASE_TIMEOUT", "/set/data/mic_phrase_timeout", "MicPhraseTimeout", 3,
        ["common_error.invalid_value_mic_phrase_timeout", { mic_record_timeout_label: "config_page.transcription.mic_record_timeout.label" }]],
    ["VALIDATION_MIC_MAX_PHRASES", "/set/data/mic_max_phrases", "MicMaxWords", 10, ["common_error.invalid_value_mic_max_phrase"]],
    ["VALIDATION_SPEAKER_RECORD_TIMEOUT", "/set/data/speaker_record_timeout", "SpeakerRecordTimeout", 5,
        ["common_error.invalid_value_speaker_record_timeout", { speaker_phrase_timeout_label: "config_page.transcription.speaker_phrase_timeout.label" }]],
    ["VALIDATION_SPEAKER_PHRASE_TIMEOUT", "/set/data/speaker_phrase_timeout", "SpeakerPhraseTimeout", 5,
        ["common_error.invalid_value_speaker_phrase_timeout", { speaker_record_timeout_label: "config_page.transcription.speaker_record_timeout.label" }]],
    ["VALIDATION_SPEAKER_MAX_PHRASES", "/set/data/speaker_max_phrases", "SpeakerMaxWords", 10, ["common_error.invalid_value_speaker_max_phrase"]],
    ["VALIDATION_RVC_BLOCK_MS", "/set/data/rvc_block_ms", "RvcBlockMs", 0],
    ["VALIDATION_INVALID_IP", "/set/data/websocket_host", "WebsocketHost", "127.0.0.1"],
    ["VALIDATION_CANNOT_SET_IP", "/set/data/osc_ip_address", "OscIpAddress", "127.0.0.1"],
    ["VALIDATION_OSC_PORT_INVALID", "/set/data/osc_port", "OscPort", 9000],
    ["AUTH_DEEPL_LENGTH", "/set/data/deepl_auth_key", "DeepLAuthKey", "saved-key", ["common_error.deepl_auth_key_invalid_length"]],
    ["AUTH_DEEPL_FAILED", "/set/data/deepl_auth_key", "DeepLAuthKey", "saved-key", ["common_error.deepl_auth_key_failed_authentication"]],
    ["AUTH_GOOGLE_CLOUD_INVALID", "/set/data/google_cloud_auth_key", "GoogleCloudAuthKey", "saved-key"],
    ["AUTH_GOOGLE_CLOUD_FAILED", "/set/data/google_cloud_auth_key", "GoogleCloudAuthKey", "saved-key"],
    // The Client ID and the secret share their codes: the endpoint says which field goes back.
    ["AUTH_PAPAGO_INVALID", "/set/data/papago_auth_key", "PapagoAuthKey", "saved-secret"],
    ["AUTH_PAPAGO_FAILED", "/set/data/papago_client_id", "PapagoClientID", "saved-id"],
    ["AUTH_PLAMO_LENGTH", "/set/data/plamo_auth_key", "PlamoAuthKey", "saved-key"],
    ["AUTH_PLAMO_FAILED", "/set/data/plamo_auth_key", "PlamoAuthKey", "saved-key"],
    ["AUTH_GEMINI_LENGTH", "/set/data/gemini_auth_key", "GeminiAuthKey", "saved-key"],
    ["AUTH_GEMINI_FAILED", "/set/data/gemini_auth_key", "GeminiAuthKey", "saved-key"],
    ["AUTH_OPENAI_INVALID", "/set/data/openai_auth_key", "OpenAIAuthKey", "saved-key"],
    ["AUTH_OPENAI_FAILED", "/set/data/openai_auth_key", "OpenAIAuthKey", "saved-key"],
    ["AUTH_GROQ_INVALID", "/set/data/groq_auth_key", "GroqAuthKey", "saved-key"],
    ["AUTH_GROQ_FAILED", "/set/data/groq_auth_key", "GroqAuthKey", "saved-key"],
    ["AUTH_OPENROUTER_INVALID", "/set/data/openrouter_auth_key", "OpenRouterAuthKey", "saved-key"],
    ["AUTH_OPENROUTER_FAILED", "/set/data/openrouter_auth_key", "OpenRouterAuthKey", "saved-key"],
    ["AUTH_OPENAI_COMPATIBLE_INVALID", "/set/data/openai_compatible_auth_key", "OpenAICompatibleAuthKey", "saved-key"],
    ["MODEL_PLAMO_INVALID", "/set/data/selected_plamo_model", "SelectedPlamoModel", "plamo-saved"],
    ["MODEL_GEMINI_INVALID", "/set/data/selected_gemini_model", "SelectedGeminiModel", "gemini-saved"],
    ["MODEL_OPENAI_INVALID", "/set/data/selected_openai_model", "SelectedOpenAIModel", "openai-saved"],
    ["MODEL_GROQ_INVALID", "/set/data/selected_groq_model", "SelectedGroqModel", "groq-saved"],
    ["MODEL_OPENROUTER_INVALID", "/set/data/selected_openrouter_model", "SelectedOpenRouterModel", "openrouter-saved"],
    ["MODEL_LMSTUDIO_INVALID", "/set/data/selected_lmstudio_model", "SelectedLMStudioModel", "lmstudio-saved"],
    ["MODEL_OPENAI_COMPATIBLE_INVALID", "/set/data/selected_openai_compatible_model", "SelectedOpenAICompatibleModel", "compatible-saved"],
    ["MODEL_OLLAMA_INVALID", "/set/data/selected_ollama_model", "SelectedOllamaModel", "ollama-saved"],
    // The cloud speech recognition engines: the endpoint names the engine, and the key or the model
    // of that engine goes back (a key the core does not hold comes back empty).
    ["TRANSCRIPTION_API_AUTH_FAILED", "/set/data/groq_whisper_auth_key", "GroqWhisperAuthKey", "saved-key", ["common_error.transcription_api_auth_failed"]],
    ["TRANSCRIPTION_API_AUTH_FAILED", "/set/data/custom_whisper_auth_key_and_url", "CustomWhisperAuthKey", "saved-key", ["common_error.transcription_api_auth_failed"]],
    ["MODEL_TRANSCRIPTION_INVALID", "/set/data/selected_groq_whisper_model", "SelectedGroqWhisperModel", "whisper-saved", ["common_error.transcription_model_invalid"]],
    ["MODEL_TRANSCRIPTION_INVALID", "/set/data/selected_deepgram_model", "SelectedDeepgramModel", "nova-saved", ["common_error.transcription_model_invalid"]],
    ["CONNECTION_OLLAMA_URL_INVALID", "/set/data/ollama_url", "OllamaURL", "http://127.0.0.1:11434"],
    ["CONNECTION_LMSTUDIO_URL_INVALID", "/set/data/lmstudio_url", "LMStudioURL", "http://127.0.0.1:1234/v1"],
    // A new Client ID needs the secret again: the URL's words would not fit.
    ["CREDENTIAL_REENTRY_REQUIRED", "/set/data/papago_client_id", "PapagoClientID", "saved-id", ["config_page.translation.papago_client_id.reentry_required"]],
    ["OBS_BROWSER_SOURCE_MAX_MESSAGES_INVALID", "/set/data/obs_browser_source_max_messages", "ObsBrowserSourceMaxMessages", 5],
    ["OBS_BROWSER_SOURCE_DISPLAY_DURATION_INVALID", "/set/data/obs_browser_source_display_duration", "ObsBrowserSourceDisplayDuration", 10],
    ["OBS_BROWSER_SOURCE_FADEOUT_DURATION_INVALID", "/set/data/obs_browser_source_fadeout_duration", "ObsBrowserSourceFadeoutDuration", 1],
    ["OBS_BROWSER_SOURCE_FONT_SIZE_INVALID", "/set/data/obs_browser_source_font_size", "ObsBrowserSourceFontSize", 24],
    ["OBS_BROWSER_SOURCE_FONT_COLOR_INVALID", "/set/data/obs_browser_source_font_color", "ObsBrowserSourceFontColor", "#FFFFFF",
        ["common_error.invalid_hex_color", { brand_color_hex: "#A47AF5" }]],
    ["OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS_INVALID", "/set/data/obs_browser_source_font_outline_thickness", "ObsBrowserSourceFontOutlineThickness", 2],
    ["OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR_INVALID", "/set/data/obs_browser_source_font_outline_color", "ObsBrowserSourceFontOutlineColor", "#000000",
        ["common_error.invalid_hex_color", { brand_color_hex: "#A47AF5" }]],
    // Beyond this PC only over TLS: the field that asked goes back.
    ["WEBSOCKET_HOST_NEEDS_TLS", "/set/data/websocket_host", "WebsocketHost", "127.0.0.1"],
    ["WEBSOCKET_HOST_NEEDS_TLS", "/set/data/websocket_tls", "WebsocketTls", { cert: "", key: "" }],
    ["WEBSOCKET_TLS_INVALID", "/set/data/websocket_tls", "WebsocketTls", { cert: "saved.pem", key: "saved.key" }],
    ["VRC_MIC_MUTE_SYNC_OSC_DISABLED", "/set/enable/vrc_mic_mute_sync", "EnableVrcMicMuteSync", false],
    // A language chat reading cannot read with: the language goes back, and the notice says why.
    ["OCR_DISABLED_UNSUPPORTED_LANGUAGE", "/set/data/ocr_source_language", "OcrSourceLanguage", "Japanese", ["common_error.ocr_unsupported_language"]],
    ["OCR_DISABLED_MODEL_MISSING", "/set/data/ocr_source_language", "OcrSourceLanguage", "Japanese", ["common_error.ocr_model_missing"]],
];
for (const [code, endpoint, name, kept, words] of keptSettings) test(`${endpoint}: ${code} puts the kept value back and says why`, async () => {
    const { s, t, refuse, setting } = await loadEnglishRoutes();
    s.runtime.store.set(setting(name), { state: "pending", data: "the value the user typed" });
    refuse(endpoint, code, kept);
    assert.deepEqual(s.runtime.store.get(setting(name)), { state: "ok", data: kept });
    // A label named in the words is itself a text of the locale.
    const [key, values = {}] = typeof words === "string" || words === undefined ? [`backend_errors.${code}`] : words;
    const named = Object.fromEntries(Object.entries(values).map(([field, value]) => [field, typeof value === "string" && value.includes(".") ? t(value) : value]));
    assert.ok(t(key, named) !== key, `${key} has words`);
    assert.equal(s.notices.length, 1);
    assert.equal(s.notices[0]?.type, "error");
    assert.equal(drawn(s.notices[0]?.key), drawn(t(key, named)));
    assert.deepEqual(s.notices[0]?.options, { category_id: code });
    assert.deepEqual(s.reads, []);
});

test("a cloud speech recognition refusal changes only the engine its endpoint names", async () => {
    const { s, t, refuse, setting } = await loadEnglishRoutes();
    const keys = ["GroqWhisperAuthKey", "OpenAIWhisperAuthKey", "DeepgramAuthKey", "CustomWhisperAuthKey"];
    const before = keys.map(name => s.runtime.store.get(setting(name)));
    // An engine the UI does not list, a request that names none, and a key the core no longer holds.
    refuse("/set/data/unknown_engine_auth_key", "TRANSCRIPTION_API_AUTH_FAILED", "saved-key");
    refuse("/run/transcription_check", "TRANSCRIPTION_API_AUTH_FAILED", "saved-key");
    refuse("/set/data/selected_unknown_engine_model", "MODEL_TRANSCRIPTION_INVALID", "saved-model");
    assert.deepEqual(keys.map(name => s.runtime.store.get(setting(name))), before);
    refuse("/set/data/openai_whisper_auth_key", "TRANSCRIPTION_API_AUTH_FAILED", null);
    assert.deepEqual(s.runtime.store.get(setting("OpenAIWhisperAuthKey")), { state: "ok", data: "" });
    assert.deepEqual(s.notices.map(notice => [notice.type, notice.key]), [
        ["error", t("common_error.transcription_api_auth_failed")], ["error", t("common_error.transcription_api_auth_failed")],
        ["error", t("common_error.transcription_model_invalid")], ["error", t("common_error.transcription_api_auth_failed")],
    ]);
});

test("a refused Client ID or server URL that the core kept empty comes back empty", async () => {
    const { s, refuse, setting } = await loadEnglishRoutes();
    s.runtime.store.set(setting("PapagoClientID"), { state: "pending", data: "typed-id" });
    s.runtime.store.set(setting("CustomWhisperURL"), { state: "pending", data: "https://typed.invalid" });
    refuse("/set/data/papago_client_id", "AUTH_PAPAGO_INVALID", null);
    refuse("/set/data/custom_whisper_url", "CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID", null);
    assert.deepEqual(s.runtime.store.get(setting("PapagoClientID")), { state: "ok", data: "" });
    assert.deepEqual(s.runtime.store.get(setting("CustomWhisperURL")), { state: "ok", data: "" });
});

test("credential re-entry on a request that names no field changes no setting and says the URL's words", async () => {
    const { s, refuse, setting } = await loadEnglishRoutes();
    const fields = ["OpenAICompatibleURL", "CustomWhisperURL", "PapagoClientID"];
    const before = fields.map(name => s.runtime.store.get(setting(name)));
    refuse("/set/data/lmstudio_url", "CREDENTIAL_REENTRY_REQUIRED", "http://127.0.0.1:1234/v1");
    assert.deepEqual(fields.map(name => s.runtime.store.get(setting(name))), before);
    assert.equal(drawn(s.notices[0]?.key), drawn(textAt(readLocale("en"), "backend_errors.CREDENTIAL_REENTRY_REQUIRED")));
});

// The refusals that change no setting of their own: what the user sees, and what the UI reads again
// or hands to the main switches and the connections.
const otherRefusals: readonly {
    code: string; endpoint: string; data?: unknown; more?: Record<string, unknown>; type: "error" | "warning";
    words?: readonly [string, Record<string, unknown>?]; reads?: readonly string[]; calls?: readonly [string, unknown][];
}[] = [
    { code: "TRANSLATION_ENGINE_LIMIT", endpoint: "/run/error_translation_engine", type: "error", words: ["common_error.translation_limit"] },
    // The GPU memory ran out: the words say where it ran out; the switch is the core's to report.
    { code: "TRANSLATION_VRAM_CHAT", endpoint: "/run/error_translation_chat_vram_overflow", type: "error" },
    { code: "TRANSLATION_VRAM_MIC", endpoint: "/run/error_translation_mic_vram_overflow", type: "error" },
    { code: "TRANSLATION_VRAM_SPEAKER", endpoint: "/run/error_translation_speaker_vram_overflow", type: "error" },
    { code: "TRANSLATION_VRAM_ENABLE", endpoint: "/set/enable/translation", type: "error" },
    // Translation could not stay on or start: its switch shows what the core kept.
    { code: "TRANSLATION_DISABLED_VRAM", endpoint: "/run/enable_translation", data: false, type: "error", calls: [["updateTranslationStatus", false]] },
    { code: "TRANSLATION_MODEL_LOAD_FAILED", endpoint: "/set/enable/translation", data: false, type: "error", calls: [["updateTranslationStatus", false]] },
    // The saved font stays: the list reads it again.
    { code: "OVERLAY_FONT_NOT_FOUND", endpoint: "/set/data/overlay_font_family", type: "warning", reads: ["/get/data/overlay_font_family"] },
    { code: "CONNECTION_OLLAMA_FAILED", endpoint: "/run/ollama_connection", data: false, type: "error", calls: [["updateIsOllamaConnected", false]] },
    { code: "CONNECTION_LMSTUDIO_FAILED", endpoint: "/run/lmstudio_connection", data: false, type: "error", calls: [["updateIsLMStudioConnected", false]] },
    // No device to measure: the meter's check stops.
    { code: "DEVICE_NO_MIC", endpoint: "/run/error_device", type: "error", words: ["common_error.no_device_mic"], calls: [["updateMicThresholdCheckStatus", false]] },
    { code: "DEVICE_NO_SPEAKER", endpoint: "/run/error_device", type: "error", words: ["common_error.no_device_speaker"],
        calls: [["updateSpeakerThresholdCheckStatus", false]] },
    // Chat reading could not start: its switch goes back, and the notice says what is wrong.
    { code: "OCR_DISABLED_ENGINE_UNAVAILABLE", endpoint: "/run/enable_ocr_capture", data: false, type: "error",
        words: ["common_error.ocr_engine_unavailable"], calls: [["updateOcrCaptureStatus", false]] },
    { code: "OCR_DISABLED_MODEL_LOAD_FAILED", endpoint: "/run/enable_ocr_capture", data: false, type: "error",
        words: ["common_error.ocr_model_load_failed"], calls: [["updateOcrCaptureStatus", false]] },
    { code: "OCR_DISABLED_UNKNOWN", endpoint: "/run/enable_ocr_capture", data: false, type: "error",
        words: ["common_error.ocr_unknown"], calls: [["updateOcrCaptureStatus", false]] },
    { code: "VALIDATION_MIC_THRESHOLD", endpoint: "/set/data/mic_threshold", type: "error", words: ["common_error.threshold_invalid_value", { min: 0, max: 2000 }] },
    { code: "VALIDATION_SPEAKER_THRESHOLD", endpoint: "/set/data/speaker_threshold", type: "error", words: ["common_error.threshold_invalid_value", { min: 0, max: 2000 }] },
    // A value the config refused: the setting is read again, except what the window itself sets.
    { code: "VALIDATION_CONFIG_VALUE_INVALID", endpoint: "/set/data/mic_threshold", type: "error", words: ["common_error.invalid_config_value"],
        reads: ["/get/data/mic_threshold"] },
    { code: "VALIDATION_CONFIG_VALUE_INVALID", endpoint: "/set/data/main_window_geometry", type: "error", words: ["common_error.invalid_config_value"] },
    { code: "VALIDATION_CONFIG_VALUE_INVALID", endpoint: "/set/data/settings_window_geometry", type: "error", words: ["common_error.invalid_config_value"] },
    { code: "VALIDATION_CONFIG_VALUE_INVALID", endpoint: "/set/data/message_box_ratio", type: "error", words: ["common_error.invalid_config_value"] },
    { code: "VALIDATION_CONFIG_VALUE_INVALID", endpoint: "/run/open_filepath_logs", type: "error", words: ["common_error.invalid_config_value"] },
    // A recognition switch with no reason to name: the general words. Realtime recognition reads its
    // own state again, as for every refusal of its switches.
    { code: "TRANSCRIPTION_SEND_NOT_READY", endpoint: "/set/enable/transcription_send", data: false, type: "error",
        words: ["realtime_toggle.generic", { reason: "" }], calls: [["updateTranscriptionSendStatus", false]],
        reads: ["/get/data/speech_server_state", "/get/data/realtime_asr_state"] },
    // A reason with words of its own says them; one the UI has no words for is named in the general words.
    { code: "TRANSCRIPTION_SEND_NOT_READY", endpoint: "/set/enable/transcription_send", data: false, type: "error",
        more: { details: { reason: "realtime_platform_unsupported" } },
        words: ["realtime_toggle.realtime_platform_unsupported", { reason: "realtime_platform_unsupported" }],
        calls: [["updateTranscriptionSendStatus", false]], reads: ["/get/data/speech_server_state", "/get/data/realtime_asr_state"] },
    { code: "TRANSCRIPTION_RECEIVE_NOT_READY", endpoint: "/set/enable/transcription_receive", data: false, type: "error",
        more: { details: { reason: "a_reason_with_no_words" } }, words: ["realtime_toggle.generic", { reason: "a_reason_with_no_words" }],
        calls: [["updateTranscriptionReceiveStatus", false]], reads: ["/get/data/speech_server_state", "/get/data/realtime_asr_state"] },
    // A recognition engine that could not start: the switch that asked goes back, and the notice says so.
    { code: "TRANSCRIPTION_ENGINE_UNAVAILABLE", endpoint: "/set/enable/transcription_receive", data: false, type: "error",
        calls: [["updateTranscriptionReceiveStatus", false]], reads: ["/get/data/speech_server_state", "/get/data/realtime_asr_state"] },
    // A refused VAD switch is read again; the warning names no next step when the answer gives none.
    { code: "VAD_UNAVAILABLE", endpoint: "/set/enable/mic_vad_filter", data: false, type: "warning", reads: ["/get/data/mic_vad_filter"] },
];
for (const { code, endpoint, data = null, more, type, words, reads = [], calls = [] } of otherRefusals) {
    test(`${endpoint}: ${code} says why and leaves the settings as they are`, async () => {
        const { s, t, refuse, calls: called } = await loadEnglishRoutes();
        refuse(endpoint, code, data, more);
        const [key, values = {}]: readonly [string, Record<string, unknown>?] = words ?? [`backend_errors.${code}`];
        assert.ok(t(key, values) !== key, `${key} has words`);
        assert.deepEqual(s.notices.map(notice => [notice.type, drawn(notice.key), notice.options]), [[type, drawn(t(key, values)), { category_id: code }]]);
        assert.deepEqual(s.reads, reads);
        assert.deepEqual(called, calls);
    });
}

test("a recognition switch with no engine chosen goes back without a notice: the engine choice opens instead", async () => {
    const { s, refuse, calls } = await loadEnglishRoutes();
    refuse("/set/enable/transcription_send", "TRANSCRIPTION_ENGINE_NOT_SELECTED", false);
    assert.deepEqual(calls, [["updateTranscriptionSendStatus", false]]);
    assert.deepEqual(s.notices, []);
});

test("chat reading's own switch without its models opens the models' guide, from either request", async () => {
    for (const endpoint of ["/set/enable/ocr_capture", "/run/enable_ocr_capture"]) {
        const { s, refuse, calls } = await loadEnglishRoutes();
        refuse(endpoint, "OCR_DISABLED_MODEL_MISSING", false);
        assert.equal(s.ocrSetup().open, true, endpoint);
        assert.deepEqual(s.notices, [], endpoint);
        assert.deepEqual(calls, [["updateOcrCaptureStatus", false]], endpoint);
    }
});

test("a failed update takes the updating screen down and says whether the download or its check failed", async () => {
    const { s, t, refuse } = await loadEnglishRoutes();
    for (const code of ["UPDATE_SOFTWARE_DOWNLOAD", "UPDATE_SOFTWARE_VERIFY"]) {
        s.runtime.store.set(s.stores.Atom_IsSoftwareUpdating, { state: "ok", data: true });
        refuse("/run/update_software", code, null);
        assert.equal(s.runtime.store.get(s.stores.Atom_IsSoftwareUpdating).data, false, code);
    }
    assert.deepEqual(s.notices, [
        { type: "error", key: t("common_error.failed_update_software"), options: { category_id: "UPDATE_SOFTWARE_DOWNLOAD" } },
        { type: "error", key: t("common_error.failed_update_software_verify"), options: { category_id: "UPDATE_SOFTWARE_VERIFY" } },
    ]);
});

test("a WebSocket host refused, or a certificate the servers could not take, reads both servers again", async () => {
    const { s, refuse, setting } = await loadEnglishRoutes();
    refuse("/set/data/websocket_host", "WEBSOCKET_HOST_INVALID", "127.0.0.1");
    assert.deepEqual(s.runtime.store.get(setting("WebsocketHost")), { state: "ok", data: "127.0.0.1" });
    refuse("/set/data/websocket_port", "WEBSOCKET_PORT_UNAVAILABLE", 2231);
    assert.deepEqual(s.runtime.store.get(setting("WebsocketPort")), { state: "ok", data: 2231 });
    const tls = { cert: "saved.pem", key: "saved.key" };
    refuse("/set/data/websocket_tls", "WEBSOCKET_SERVER_UNAVAILABLE", tls);
    assert.deepEqual(s.runtime.store.get(setting("WebsocketTls")), { state: "ok", data: tls });
    assert.deepEqual(s.reads, Array(3).fill(["/get/data/websocket_server", "/get/data/obs_browser_source"]).flat());
    assert.deepEqual(s.notices.map(notice => notice.options?.category_id), ["WEBSOCKET_HOST_INVALID", "WEBSOCKET_PORT_UNAVAILABLE", "WEBSOCKET_SERVER_UNAVAILABLE"]);
});

test("a LAN host that went back to this PC at start-up stays on screen as a warning", async () => {
    const { s, refuse, setting } = await loadEnglishRoutes();
    refuse("/set/data/websocket_host", "WEBSOCKET_HOST_RESET_WITHOUT_TLS", "127.0.0.1");
    assert.deepEqual(s.runtime.store.get(setting("WebsocketHost")), { state: "ok", data: "127.0.0.1" });
    assert.deepEqual(s.notices, [{ type: "warning", key: textAt(readLocale("en"), "backend_errors.WEBSOCKET_HOST_RESET_WITHOUT_TLS"),
        options: { category_id: "WEBSOCKET_HOST_RESET_WITHOUT_TLS", hide_duration: null } }]);
});

test("the OBS source's switch goes back to what the core kept, and both servers are read again", async () => {
    const { s, refuse, setting } = await loadEnglishRoutes();
    s.runtime.store.set(setting("EnableObsBrowserSource"), { state: "pending", data: true });
    refuse("/set/enable/obs_browser_source", "OBS_BROWSER_SOURCE_SERVER_UNAVAILABLE", false);
    assert.deepEqual(s.runtime.store.get(setting("EnableObsBrowserSource")), { state: "ok", data: false });
    assert.deepEqual(s.reads, ["/get/data/websocket_server", "/get/data/obs_browser_source"]);
    s.reads.length = 0;
    // A port refused: the port goes back, and the switch stays as the core reported it.
    const before = s.runtime.store.get(setting("EnableObsBrowserSource"));
    refuse("/set/data/obs_browser_source_port", "OBS_BROWSER_SOURCE_PORT_UNAVAILABLE", 8080);
    assert.deepEqual(s.runtime.store.get(setting("ObsBrowserSourcePort")), { state: "ok", data: 8080 });
    assert.strictEqual(s.runtime.store.get(setting("EnableObsBrowserSource")), before);
    assert.deepEqual(s.reads, ["/get/data/websocket_server", "/get/data/obs_browser_source"]);
    assert.deepEqual(s.notices.map(notice => notice.options?.category_id), ["OBS_BROWSER_SOURCE_SERVER_UNAVAILABLE", "OBS_BROWSER_SOURCE_PORT_UNAVAILABLE"]);
});

test("a model whose language was reset names the model and the languages, and stays on screen", async () => {
    const { s, t, refuse } = await loadEnglishRoutes();
    refuse("/set/data/selected_your_languages", "TRANSLATION_LANGUAGE_UNSUPPORTED",
        { weight_type: "m2m100_418M", engine: "CTranslate2", languages: ["Japanese", "Korean"] });
    refuse("/set/data/selected_your_languages", "TRANSLATION_LANGUAGE_UNSUPPORTED", { engine: "DeepL", languages: "Japanese" });
    refuse("/set/data/selected_your_languages", "TRANSLATION_LANGUAGE_UNSUPPORTED", null);
    assert.deepEqual(s.notices, [
        { type: "warning", key: t("common_error.translation_language_unsupported", {
            model: translatorName("m2m100_418M", "CTranslate2", t), languages: "Japanese, Korean" }),
        options: { category_id: "TRANSLATION_LANGUAGE_UNSUPPORTED", hide_duration: null } },
        // Languages that are not a list are not named; neither is a model the answer does not give.
        { type: "warning", key: t("common_error.translation_language_unsupported", { model: "DeepL", languages: "" }),
            options: { category_id: "TRANSLATION_LANGUAGE_UNSUPPORTED", hide_duration: null } },
        { type: "warning", key: t("common_error.translation_language_unsupported", { model: undefined, languages: "" }),
            options: { category_id: "TRANSLATION_LANGUAGE_UNSUPPORTED", hide_duration: null } },
    ]);
    assert.match(String(s.notices[0]?.key), /Japanese, Korean/);
});

test("a local translation model's license: the refused choice goes back, and the notices name the model", async () => {
    const { s, t, refuse, setting } = await loadEnglishRoutes();
    // The weights have no download of their own to undo since #1052: their list stays as it was.
    const weights = [{ id: "nllb_600M", is_downloaded: false }, { id: "m2m100_1_2B", is_downloaded: true }];
    s.runtime.store.set(setting("CTranslate2WeightTypeStatus"), { state: "ok", data: weights });
    s.runtime.store.set(setting("SelectedCTranslate2WeightType"), { state: "pending", data: "nllb_600M" });
    refuse("/set/data/selected_ctranslate2_weight_type", "WEIGHT_CTRANSLATE2_LICENSE_CONSENT_REQUIRED", { weight_type: "nllb_600M", selected: "m2m100_418M" });
    assert.deepEqual(s.runtime.store.get(setting("SelectedCTranslate2WeightType")), { state: "ok", data: "m2m100_418M" });
    assert.deepEqual(s.runtime.store.get(setting("CTranslate2WeightTypeStatus")), { state: "ok", data: weights });
    refuse("/run/ctranslate2_license_notice", "WEIGHT_CTRANSLATE2_NON_COMMERCIAL_NOTICE", { weight_type: "nllb_600M", license: "CC-BY-NC-4.0" });
    const name = translatorName("nllb_600M", null, t);
    assert.deepEqual(s.notices, [
        { type: "warning", key: t("common_error.ctranslate2_license_consent_required", { weight_type: name }), options: { category_id: "WEIGHT_CTRANSLATE2_LICENSE_CONSENT_REQUIRED" } },
        { type: "warning", key: t("config_page.translation.ctranslate2_weight_type.non_commercial_notice", { weight_type: name, license: "CC-BY-NC-4.0" }),
            options: { category_id: "WEIGHT_CTRANSLATE2_NON_COMMERCIAL_NOTICE", hide_duration: null } },
    ]);
    assert.match(String(s.notices[1]?.key), /CC-BY-NC-4\.0/);
});

for (const language of ["en", "ja"]) test(`${language}: a retired translation model names the old and the new model when the notice is drawn`, async () => {
    const resources = Object.fromEntries(["en", "ja"].map(code => [code, { translation: readLocale(code) }]));
    const { s, t, i18n, refuse } = await loadEnglishRoutes(resources);
    refuse("/run/translation_model_retired", "WEIGHT_CTRANSLATE2_RETIRED", { weight_type: "opus_mt_retired", selected: "m2m100_418M" });
    refuse("/run/translation_model_retired", "WEIGHT_CTRANSLATE2_RETIRED", { selected: "m2m100_418M" });
    assert.deepEqual(s.notices.map(notice => notice.options), [
        { category_id: "WEIGHT_CTRANSLATE2_RETIRED", hide_duration: null }, { category_id: "WEIGHT_CTRANSLATE2_RETIRED", hide_duration: null }]);
    // Sent at start-up, before the saved language applies: the words come when the notice is drawn.
    await i18n.changeLanguage(language);
    const words = (retired: string) => t("config_page.translation.ctranslate2_weight_type.retired_reset",
        { weight_type: translatorName(retired, null, t), selected: translatorName("m2m100_418M", null, t) });
    assert.deepEqual(s.notices.map(notice => drawn(notice.key)), [drawn(words("opus_mt_retired")), drawn(words(""))]);
});

test("an unexpected failure says only what to do and its code; the details go to the log", async () => {
    const { s, t, refuse } = await loadEnglishRoutes();
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    refuse("/set/data/mic_threshold", "GENERAL_EXCEPTION", null, { message: "private exception text" });
    refuse("/run/anything", "GENERAL_UNKNOWN", null, { message: "private exception text" });
    // An answer with no code names the endpoint instead.
    refuse("/run/without_a_code", undefined, null, { message: "private exception text" });
    assert.deepEqual(s.notices.map(notice => [notice.type, notice.key, notice.options]), [
        ["error", t("common_error.unexpected_error", { code: "GENERAL_EXCEPTION" }), { hide_duration: null, category_id: "GENERAL_EXCEPTION" }],
        ["error", t("common_error.unexpected_error", { code: "GENERAL_UNKNOWN" }), { hide_duration: null, category_id: "GENERAL_UNKNOWN" }],
        ["error", t("common_error.unexpected_error", { code: "/run/without_a_code" }), { hide_duration: null, category_id: undefined }],
    ]);
    assert.ok(s.notices.every(notice => !noticeText(notice).includes("private exception text")));
    // The log keeps the details: a failure the core names as general, or a code the UI does not know.
    assert.deepEqual(logged.mock.calls.map(call => String(call[0]).split("\n")[0]), [
        "Error occurred at endpoint: /set/data/mic_threshold", "Error occurred at endpoint: /run/anything",
        "Invalid error_code or message: undefined"]);
    assert.ok(logged.mock.calls.every(call => String(call[0]).includes("private exception text")));
    assert.deepEqual(s.reads, []);
});

test("a refusal the locale has no words for shows the core's message", async () => {
    const { s, refuse } = await loadEnglishRoutes({ en: { translation: {} } });
    refuse("/set/data/ollama_url", "CONNECTION_OLLAMA_URL_INVALID", "http://127.0.0.1:11434", { message: "The saved Ollama URL was invalid" });
    refuse("/set/data/rvc_block_ms", "VALIDATION_RVC_BLOCK_MS", 0, { message: "RVC block length must be automatic" });
    assert.deepEqual(s.notices.map(notice => drawn(notice.key)), ["The saved Ollama URL was invalid", "RVC block length must be automatic"]);
});

// The settings window's error handling (#1325): it says what its own requests met, and leaves the
// reads that follow and sharing the window again to the main window, which hears the same lines.
const loadWindowErrors = async (view: boolean | undefined) => {
    const sent: string[] = [], notices: Notice[] = [], calls: [string, unknown][] = [];
    const hook = (values: Record<string, unknown> = {}) => () => values;
    const record = (name: string) => (value: unknown) => calls.push([name, value]);
    const module = await loadModule<typeof import("./_useBackendErrorHandling.ts")>(new URL("./_useBackendErrorHandling.ts", import.meta.url), hooks(), {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { exists: () => true } }) },
        "./common/ipcClient.ts": { sendCommand: async (endpoint: string) => { sent.push(endpoint); return true; } },
        "@logics_common": { useNotificationStatus: hook({
            showNotification_Error: (key: ReactNode, options?: NotificationOptions) => notices.push({ type: "error", key, options }),
            showNotification_Warning: (key: ReactNode, options?: NotificationOptions) => notices.push({ type: "warning", key, options }) }),
            useVolume: hook(), useLLMConnection: hook(), useIsSoftwareUpdating: hook() },
        "@logics_main": { useMainFunction: hook({ switches: recordedSwitches((name, value) => record(name)(value)) }) },
        "@logics_configs": { useTranscription: hook(), useTranslation: hook(), useOthers: hook(), useOcr: hook(), useAdvancedSettings: hook(),
            useOcrSharedWindow: hook({ restore: async () => { calls.push(["restore", null]); return true; } }),
            ocrStartErrorKey: () => null, ocrShouldRestoreSharedWindow: (code: unknown) => code === "OCR_DISABLED_WINDOW_NOT_FOUND" },
        "./transcription/useTranscriptionConsent": { useTranscriptionConsent: hook() },
        "./transcription/useRecognitionFix": { useRecognitionFix: hook() },
        "./transcription/recognitionFix": { recognitionFixOf: () => null },
        "./translation/useTranslationSetup": { useTranslationSetup: hook() },
        "./ocr/useOcrSetup": { useOcrSetup: hook() },
        "./main/translatorLabel": { translatorName },
        "./ui_configs": uiConfigs, "./configs/cloudTranscription": cloudTranscription,
    });
    const { errorHandling_Backend } = view === undefined ? module._useBackendErrorHandling() : module._useBackendErrorHandling({ view });
    const refuse = (endpoint: string, error_code: string, data: unknown) =>
        errorHandling_Backend({ error_code, message: "The core's English message", data, endpoint, result: { error_code, data } });
    return { sent, notices, calls, refuse };
};

test("the settings window says a refused value without reading it again; the main window reads it", async () => {
    // Called with no options, it is the main window's.
    for (const view of [undefined, false, true]) {
        const subject = await loadWindowErrors(view);
        subject.refuse("/set/data/mic_threshold", "VALIDATION_CONFIG_VALUE_INVALID", 99999);
        assert.deepEqual(subject.sent, view ? [] : ["/get/data/mic_threshold"], `view: ${view}`);
        assert.deepEqual(subject.notices, [{ type: "error", key: "common_error.invalid_config_value", options: { category_id: "VALIDATION_CONFIG_VALUE_INVALID" } }]);
    }
});

test("chat reading that could not find its window is shared again by the main window only", async () => {
    const main = await loadWindowErrors(false), settings = await loadWindowErrors(true);
    for (const subject of [main, settings]) subject.refuse("/set/enable/ocr_capture", "OCR_DISABLED_WINDOW_NOT_FOUND", false);
    await flush();
    // Both put the switch back; only the main window shares the window again and turns reading on.
    assert.deepEqual(main.calls, [["updateOcrCaptureStatus", false], ["restore", null], ["setOcrCapture", true]]);
    assert.deepEqual(settings.calls, [["updateOcrCaptureStatus", false]]);
    assert.deepEqual([main.notices, settings.notices], [[], []]);
});
