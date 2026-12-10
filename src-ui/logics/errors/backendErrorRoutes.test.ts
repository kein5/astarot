import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import i18next from "i18next";
import { readLocale } from "../test/locales.ts";
import { switchOfToggleEndpoint } from "../catalog/index.ts";
import { planBackendError, sayerOf } from "./backendErrorRoutes.ts";
import type { BackendErrorReport, ErrorPlan, PlanContext } from "./backendErrorRoutes.ts";
import type { KeyExists, Translate } from "./errorText.ts";

// The core's English message: a notice says it only for a code the locale has no words for.
const MESSAGE = "The core's English message";

// What the plans read from the rest of the UI, as the hook gives it, without the window's state.
const context: PlanContext = {
    limits: { mic_threshold_min: 0, mic_threshold_max: 2000, speaker_threshold_min: 0, speaker_threshold_max: 2000, brand_color_hex: "#A47AF5" },
    cloudTranscriptionBase: key => key === "groq_whisper" ? "GroqWhisper" : undefined,
    translatorName: weight => weight,
    ocrStartErrorKey: () => null,
    ocrShouldRestoreSharedWindow: () => false,
    recognitionFixOf: () => null,
    switchTurnedOnBy: endpoint => { const toggled = switchOfToggleEndpoint(endpoint); return toggled?.on ? toggled.feature.id : null; },
};
const report = (error_code: string | undefined, endpoint = "/run/a_request", more: Partial<BackendErrorReport> = {}): BackendErrorReport =>
    ({ error_code, message: MESSAGE, data: null, endpoint, result: { error_code, message: MESSAGE }, ...more });

// The codes with a route of their own: the case labels of the routes, as the spec catalog reads
// them (tools/spec_catalog.py, the UI-specific handling of docs/spec/reference/error-codes.md).
const routed = [...readFileSync(new URL("./backendErrorRoutes.ts", import.meta.url), "utf8").matchAll(/case "([A-Z0-9_]+)"/g)].map(([, code]) => code);

const translator = async (language: string): Promise<{ t: Translate; exists: KeyExists }> => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, fallbackLng: false, resources: { [language]: { translation: readLocale(language) } } });
    return { t: (key, params) => i18n.t(key, params), exists: key => i18n.exists(key) };
};

// A key i18next gives back as it is, when the locale has no words under it.
const looksLikeKey = (text: string) => /^[a-z_]+(\.[A-Za-z0-9_]+)+$/.test(text);

// A notice that fell back to the core's message would show English in a Japanese UI (the GPU
// memory notices once did), and a key the locale does not have would show the key.
for (const language of ["en", "ja"]) test(`${language}: every code with a route is said in the locale's words`, async () => {
    const { t, exists } = await translator(language);
    assert.ok(routed.length > 100, "the routes are read");
    for (const code of ["TRANSLATION_VRAM_CHAT", "MESSAGE_OUTPUT_FAILED", "OCR_DISABLED_UNKNOWN", "SECRET_STORE_FAILED"]) assert.ok(routed.includes(code), code);
    const unsaid: string[] = [];
    for (const code of routed) {
        const { notice } = planBackendError(report(code), context);
        if (notice === null) {
            unsaid.push(code);
            continue;
        }
        const text = notice.words(t, exists);
        assert.equal(typeof text, "string", code);
        assert.ok(text !== MESSAGE && !looksLikeKey(String(text)), `${code}: ${text}`);
    }
    // Only an engine that is not chosen goes without a notice from any request: the choice says it.
    assert.deepEqual(unsaid, ["TRANSCRIPTION_ENGINE_NOT_SELECTED"]);
});

test("a refusal is said by the request's caller only when the caller said it would", () => {
    assert.equal(sayerOf("inline"), "caller");
    assert.equal(sayerOf("silent"), "caller");
    // A request that leaves it to the notice, and a line that answered no waiting request.
    for (const policy of ["notify", null, undefined] as const) assert.equal(sayerOf(policy), "notice", String(policy));
});

// What a plan puts back, reads again and opens is the same whoever says the error: the screen shows
// what the core kept either way. Only the notice depends on who says it (sayerOf, in the hook).
test("a plan does not depend on who says the error", () => {
    const shape = ({ notice, ...rest }: ErrorPlan) => ({ ...rest, notice: notice && { level: notice.level, live: notice.live, options: notice.options } });
    for (const code of routed) {
        const data = { kept: true };
        const asNotice = planBackendError(report(code, "/set/data/websocket_host", { data, errorPolicy: null }), context);
        for (const errorPolicy of ["inline", "silent", "notify"] as const) {
            assert.deepEqual(shape(planBackendError(report(code, "/set/data/websocket_host", { data, errorPolicy }), context)), shape(asNotice), `${code} ${errorPolicy}`);
        }
    }
});

test("a code the UI has no route for says what to do and its code, and logs the details", async () => {
    const { t, exists } = await translator("en");
    for (const [code, named] of [["AUDIO_OPEN_ERROR", "AUDIO_OPEN_ERROR"], ["GENERAL_EXCEPTION", "GENERAL_EXCEPTION"], [undefined, "/run/without_a_code"]] as const) {
        const plan = planBackendError(report(code, "/run/without_a_code"), context);
        // A general failure's details are logged whoever says it; a code with no route of its own
        // is logged with its notice, which a caller that says the refusal does not show (#1328).
        const general = code === "GENERAL_EXCEPTION";
        assert.ok((general ? plan.log : plan.notice?.log)?.includes(MESSAGE), String(code));
        assert.equal(general ? plan.notice?.log : plan.log, general ? undefined : null, String(code));
        assert.deepEqual([plan.notice?.level, plan.notice?.options], ["error", { category_id: code, hide_duration: null }]);
        assert.equal(plan.notice?.words(t, exists), t("common_error.unexpected_error", { code: named }));
        assert.deepEqual([plan.restore, plan.reads, plan.fix], [null, [], null]);
    }
});

// The errors the core sends with no request (docs/spec/reference/ipc-endpoints.md, notifications):
// where they go. The core sends them from native/core/src/controller: the /run/ notifications
// (audio_devices.rs, messages.rs, overlay.rs, translation.rs, realtime_asr.rs, languages.rs,
// lifecycle.rs, ocr.rs, updates.rs) and, at start-up or when a switch stopped, the /set/ endpoint of
// what changed (lifecycle.rs, adapters/servers.rs, adapters/osc.rs, transcription.rs, realtime_asr.rs).
const PUSHED: readonly (readonly [endpoint: string, code: string, data?: unknown])[] = [
    ["/run/error_device", "DEVICE_NO_MIC"],
    ["/run/error_device", "DEVICE_NO_SPEAKER"],
    ["/run/error_translation_engine", "TRANSLATION_ENGINE_LIMIT"],
    ["/run/error_translation_enable_vram_overflow", "TRANSLATION_VRAM_ENABLE"],
    ["/run/error_translation_chat_vram_overflow", "TRANSLATION_VRAM_CHAT"],
    ["/run/error_translation_mic_vram_overflow", "TRANSLATION_VRAM_MIC"],
    ["/run/error_translation_speaker_vram_overflow", "TRANSLATION_VRAM_SPEAKER"],
    ["/run/enable_translation", "TRANSLATION_DISABLED_VRAM", false],
    ["/run/message_output_error", "MESSAGE_OUTPUT_FAILED", { output: "osc" }],
    ["/run/message_output_error", "OVERLAY_RUNTIME_FAILED", { reason: "runtime" }],
    ["/run/vad_unavailable", "VAD_UNAVAILABLE", { source: "mic" }],
    ["/run/translation_language_unsupported", "TRANSLATION_LANGUAGE_UNSUPPORTED", { languages: ["Japanese"] }],
    ["/run/ctranslate2_license_notice", "WEIGHT_CTRANSLATE2_NON_COMMERCIAL_NOTICE", { weight_type: "nllb_600M", license: "CC-BY-NC-4.0" }],
    ["/run/translation_model_retired", "WEIGHT_CTRANSLATE2_RETIRED", { weight_type: "old", selected: "m2m100_418M" }],
    ["/run/secret_store_failed", "SECRET_STORE_FAILED", { operation: "write", reason: "write_failed" }],
    ["/run/update_software", "UPDATE_SOFTWARE_DOWNLOAD"],
    ["/run/update_software", "UPDATE_SOFTWARE_VERIFY"],
    ...["ENGINE_UNAVAILABLE", "MODEL_LOAD_FAILED", "UNSUPPORTED_LANGUAGE", "WINDOW_NOT_FOUND", "CAPTURE_UNAVAILABLE", "UNKNOWN"]
        .map(reason => ["/run/enable_ocr_capture", `OCR_DISABLED_${reason}`, false] as const),
    ["/set/enable/transcription_send", "TRANSCRIPTION_SEND_NOT_READY", false],
    ["/set/enable/transcription_receive", "TRANSCRIPTION_RECEIVE_NOT_READY", false],
    ["/set/enable/transcription_send", "TRANSCRIPTION_ENGINE_UNAVAILABLE", false],
    ["/set/data/lmstudio_url", "CONNECTION_LMSTUDIO_URL_INVALID", ""],
    ["/set/data/ollama_url", "CONNECTION_OLLAMA_URL_INVALID", ""],
    ["/set/data/openai_compatible_url", "CONNECTION_OPENAI_COMPATIBLE_URL_INVALID", ""],
    ["/set/data/custom_whisper_url", "CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID", ""],
    ["/set/data/websocket_host", "WEBSOCKET_HOST_RESET_WITHOUT_TLS", "127.0.0.1"],
    ["/set/data/osc_ip_address", "VALIDATION_CANNOT_SET_IP", "127.0.0.1"],
    ["/set/enable/obs_browser_source", "OBS_BROWSER_SOURCE_PORT_UNAVAILABLE", false],
    ["/set/enable/obs_browser_source", "OBS_BROWSER_SOURCE_SERVER_UNAVAILABLE", false],
];
test("every error the core sends with no request has a route of its own and is said in a notice", () => {
    for (const [endpoint, code, data = null] of PUSHED) {
        assert.ok(routed.includes(code), `${code} has a route`);
        const plan = planBackendError(report(code, endpoint, { data, errorPolicy: null }), context);
        assert.equal(plan.log, null, `${code} is not the unrouted failure`);
        assert.equal(plan.notice?.log, undefined, `${code} is not the unrouted failure`);
        assert.ok(plan.notice !== null, `${endpoint} ${code} is said`);
    }
    // Chat reading without its models, from its own push: the models' section opens instead.
    assert.deepEqual(planBackendError(report("OCR_DISABLED_MODEL_MISSING", "/run/enable_ocr_capture", { data: false }), context),
        { notice: null, restore: { shown: "OcrCaptureStatus", value: false }, reads: [], fix: { kind: "ocr_setup" }, log: null });
});

// The saved addresses the core repaired at start-up come before the saved language applies: their
// notices find their words when drawn, and the field shows the address the core kept.
test("a saved address repaired at start-up goes back and is said in the language of when it is drawn", () => {
    for (const [endpoint, code, shown] of [["/set/data/lmstudio_url", "CONNECTION_LMSTUDIO_URL_INVALID", "LMStudioURL"],
        ["/set/data/custom_whisper_url", "CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID", "CustomWhisperURL"],
        ["/set/data/openai_compatible_url", "CREDENTIAL_REENTRY_REQUIRED", "OpenAICompatibleURL"]] as const) {
        const plan = planBackendError(report(code, endpoint, { data: "http://127.0.0.1:1234/v1" }), context);
        assert.deepEqual([plan.restore, plan.notice?.live], [{ shown, value: "http://127.0.0.1:1234/v1" }, true], code);
    }
    // The custom server's address the core no longer holds comes back empty.
    assert.deepEqual(planBackendError(report("CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID", "/set/data/custom_whisper_url"), context).restore,
        { shown: "CustomWhisperURL", value: "" });
});

// The chat reading words where the desktop's sharing has its own are read when the notice is said:
// sharing the window again, or failing to, may change them meanwhile.
test("chat reading's notice finds its words when it is said, and the main window may share the window first", async () => {
    const { t, exists } = await translator("en");
    let sharing = false;
    const withSharing: PlanContext = { ...context, ocrStartErrorKey: () => sharing ? "common_error.ocr_capture_unavailable" : null,
        ocrShouldRestoreSharedWindow: code => code === "OCR_DISABLED_WINDOW_NOT_FOUND" };
    const plan = planBackendError(report("OCR_DISABLED_WINDOW_NOT_FOUND", "/set/enable/ocr_capture", { data: false }), withSharing);
    assert.deepEqual([plan.fix, plan.restore], [{ kind: "ocr_shared_window" }, { shown: "OcrCaptureStatus", value: false }]);
    assert.equal(plan.notice?.words(t, exists), t("common_error.ocr_window_not_found"));
    sharing = true;
    assert.equal(plan.notice?.words(t, exists), t("common_error.ocr_capture_unavailable"));
    // A language change made in the settings is not shared again: its notice is enough.
    const language = planBackendError(report("OCR_DISABLED_WINDOW_NOT_FOUND", "/set/data/ocr_source_language", { data: "Japanese" }), withSharing);
    assert.deepEqual([language.fix, language.restore], [null, { shown: "OcrSourceLanguage", value: "Japanese" }]);
});

// What a plan puts back depends on the endpoint for the codes several fields share.
test("a code several fields share puts back only the field its endpoint names", () => {
    const restoreOf = (code: string, endpoint: string) => planBackendError(report(code, endpoint, { data: "kept" }), context).restore;
    // The OBS source's switch, turned on or off; a request that names no field changes none.
    for (const endpoint of ["/set/enable/obs_browser_source", "/set/disable/obs_browser_source"]) {
        assert.deepEqual(restoreOf("OBS_BROWSER_SOURCE_SERVER_UNAVAILABLE", endpoint), { shown: "EnableObsBrowserSource", value: "kept" }, endpoint);
    }
    assert.equal(restoreOf("OBS_BROWSER_SOURCE_SERVER_UNAVAILABLE", "/run/a_request"), null);
    assert.deepEqual(restoreOf("VALIDATION_CANNOT_SET_IP", "/set/data/osc_ip_address"), { shown: "OscIpAddress", value: "kept" });
    assert.equal(restoreOf("VALIDATION_CANNOT_SET_IP", "/run/a_request"), null);
    // A recognition engine that could not start: the switch that asked goes back.
    assert.deepEqual(restoreOf("TRANSCRIPTION_ENGINE_UNAVAILABLE", "/set/enable/transcription_receive"), { switch: "transcription_receive", value: false });
    assert.deepEqual(restoreOf("TRANSCRIPTION_ENGINE_NOT_SELECTED", "/set/enable/transcription_send"), { switch: "transcription_send", value: false });
    assert.equal(restoreOf("TRANSCRIPTION_ENGINE_UNAVAILABLE", "/set/disable/transcription_receive"), null);
    assert.equal(restoreOf("TRANSCRIPTION_ENGINE_UNAVAILABLE", "/run/a_request"), null);
    // Only a setting's own write names the setting to read again, the key, or the model.
    const reads = (endpoint: string) => planBackendError(report("VALIDATION_CONFIG_VALUE_INVALID", endpoint), context).reads;
    assert.deepEqual(reads("/set/data/mic_threshold"), ["/get/data/mic_threshold"]);
    for (const endpoint of ["/run/set/data/mic_threshold", "/set/data/mic_threshold-x"]) assert.deepEqual(reads(endpoint), [], endpoint);
    // A change made against a list that is no longer saved reads the saved one, and warns.
    const changed = (endpoint: string) => planBackendError(report("VALIDATION_CONFIG_VALUE_CHANGED", endpoint), context);
    assert.deepEqual(changed("/set/data/usage_presets").reads, ["/get/data/usage_presets"]);
    assert.equal(changed("/set/data/usage_presets").notice?.level, "warning");
    assert.deepEqual(changed("/run/set/data/usage_presets").reads, []);
    assert.deepEqual(restoreOf("TRANSCRIPTION_API_AUTH_FAILED", "/set/data/groq_whisper_auth_key"), { engine: "GroqWhisper", field: "AuthKey", value: "kept" });
    assert.deepEqual(restoreOf("MODEL_TRANSCRIPTION_INVALID", "/set/data/selected_groq_whisper_model"), { engine: "GroqWhisper", field: "Model", value: "kept" });
    for (const endpoint of ["/run/set/data/groq_whisper_auth_key", "/set/data/groq_whisper_auth_key-x"]) {
        assert.equal(restoreOf("TRANSCRIPTION_API_AUTH_FAILED", endpoint), null, endpoint);
    }
    for (const endpoint of ["/run/set/data/selected_groq_whisper_model", "/set/data/selected_groq_whisper_model-x"]) {
        assert.equal(restoreOf("MODEL_TRANSCRIPTION_INVALID", endpoint), null, endpoint);
    }
});

// The words as the plans ask i18next for them: the key and what it puts in.
const asked = () => {
    const calls: [string, Record<string, unknown>?][] = [];
    const t: Translate = (key, params) => {
        calls.push(params === undefined ? [key] : [key, params]);
        return key;
    };
    return { calls, t };
};

test("the words of the notices that put in what the core sent", () => {
    const say = (code: string, endpoint: string, more: Partial<BackendErrorReport>, exists: KeyExists = () => true) => {
        const { calls, t } = asked();
        const plan = planBackendError(report(code, endpoint, more), context);
        return { plan, text: plan.notice?.words(t, exists), calls };
    };
    // A recognition switch with no reason named: the general words, which name none either.
    assert.deepEqual(say("TRANSCRIPTION_SEND_NOT_READY", "/set/enable/transcription_send", {}).calls,
        [["realtime_toggle.generic", { reason: "" }], ["realtime_toggle.generic", { reason: "", defaultValue: "realtime_toggle.generic" }]]);
    // Chat reading's own words, or the core's message when the locale has none; the same for the
    // words the desktop's window sharing has of its own.
    assert.deepEqual(say("OCR_DISABLED_UNKNOWN", "/run/enable_ocr_capture", { data: false }).calls, [["common_error.ocr_unknown", { defaultValue: MESSAGE }]]);
    const sharing: PlanContext = { ...context, ocrStartErrorKey: () => "common_error.ocr_capture_unavailable" };
    const shared = asked();
    planBackendError(report("OCR_DISABLED_WINDOW_NOT_FOUND", "/run/enable_ocr_capture", { data: false }), sharing).notice?.words(shared.t, () => true);
    assert.deepEqual(shared.calls, [["common_error.ocr_capture_unavailable", { defaultValue: MESSAGE }]]);
    // A retired model without a name is named as no model, not as what the core sent.
    const retired: unknown[] = [];
    const naming: PlanContext = { ...context, translatorName: weight => { retired.push(weight); return weight; } };
    planBackendError(report("WEIGHT_CTRANSLATE2_RETIRED", "/run/translation_model_retired", { data: { weight_type: 7, selected: "m2m100_418M" } }), naming)
        .notice?.words(asked().t, () => true);
    assert.deepEqual(retired, ["", "m2m100_418M"]);
});

test("a key store failure says what the user can do only where the locale has words for it", () => {
    const key = "backend_errors.SECRET_STORE_FAILED";
    const say = (data: unknown, has: readonly string[]) => {
        const { calls, t } = asked();
        const text = planBackendError(report("SECRET_STORE_FAILED", "/run/secret_store_failed", { data }), context).notice?.words(t, name => has.includes(name));
        return { text, calls };
    };
    assert.deepEqual(say({ operation: "read", reason: "locked" }, [key, `${key}_os_store`]).calls, [[key, { context: "os_store" }]]);
    // No words for the situation: the code's own words; none at all: the core's message.
    assert.deepEqual(say({ operation: "read", reason: "locked" }, [key]).calls, [[key]]);
    assert.deepEqual(say({ operation: "write", reason: "write_failed" }, [`${key}_undefined`]), { text: MESSAGE, calls: [] });
});
