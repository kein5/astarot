import assert from "node:assert/strict";
import { test } from "vitest";
import i18next from "i18next";
import { branchAt, readLocale } from "../test/locales.ts";
import type { LocaleBranch } from "../test/locales.ts";
import { errorCodeOf, errorTextKeys, isErrorCode, resolveErrorText, voiceErrorText } from "./errorText.ts";
import type { Translate } from "./errorText.ts";

test("a field's refusal is said in its code's words, or as could not be saved", () => {
    assert.deepEqual(errorTextKeys("AUTH_DEEPL_LENGTH", "setting"),
        ["common_error.deepl_auth_key_invalid_length", "backend_errors.AUTH_DEEPL_LENGTH", "config_page.auto_save.save_failed"]);
    assert.deepEqual(errorTextKeys("AUTH_OPENAI_FAILED", "setting"), ["backend_errors.AUTH_OPENAI_FAILED", "config_page.auto_save.save_failed"]);
    // Every code whose words are outside backend_errors.
    for (const [code, key] of [["AUTH_DEEPL_FAILED", "common_error.deepl_auth_key_failed_authentication"],
        ["TRANSCRIPTION_API_AUTH_FAILED", "common_error.transcription_api_auth_failed"]]) {
        assert.equal(errorTextKeys(code, "setting")[0], key, code);
    }
    assert.deepEqual(errorTextKeys(undefined, "setting"), ["config_page.auto_save.save_failed"]);
    assert.equal(errorCodeOf({ error_code: "X" }), "X");
    assert.equal(errorCodeOf({ error_code: 1 }), undefined);
    assert.equal(errorCodeOf({ data: "old" }), undefined);
    assert.equal(errorCodeOf(null), undefined);
});

// One order for every context: the caller's lists, the context's, then its general words.
test("each context looks in its own lists, then says its general words", () => {
    assert.deepEqual(errorTextKeys("hash_mismatch", "model_download"), ["model_downloads.errors.hash_mismatch", "model_downloads.errors.download_failed"]);
    assert.deepEqual(errorTextKeys("not_found", "user_model"),
        ["user_models.errors.not_found", "model_downloads.errors.not_found", "model_downloads.errors.download_failed"]);
    assert.deepEqual(errorTextKeys("entry_exists", "translation_catalog"), ["translation_catalog.errors.entry_exists", "translation_catalog.errors.other"]);
    assert.deepEqual(errorTextKeys("tts_busy", "voice", { first: ["voice_setup_errors"] }),
        ["voice_setup_errors.tts_busy", "voice_ui.errors.tts_busy", "voice.input_errors.tts_busy"]);
    assert.deepEqual(errorTextKeys("failed", "model_download", { fallback: "first_run_setup.recognition.state_failed" }),
        ["model_downloads.errors.failed", "first_run_setup.recognition.state_failed"]);
    // The words outside backend_errors are a field's only.
    assert.deepEqual(errorTextKeys("AUTH_DEEPL_LENGTH", "model_download"), ["model_downloads.errors.AUTH_DEEPL_LENGTH", "model_downloads.errors.download_failed"]);
});

test("text that is not a code is never made into a key", () => {
    for (const text of ["could not reach the server", "C:/models/a.gguf", "", "a.b"]) {
        assert.equal(isErrorCode(text), false, text);
        assert.deepEqual(errorTextKeys(text, "model_download"), ["model_downloads.errors.download_failed"], text);
    }
    assert.deepEqual(errorTextKeys("not a code", "voice"), []);
    assert.equal(isErrorCode("VOICE_SETTINGS_INVALID"), true);
});

test("the resolver asks for the keys in order, with the code only for the words that say it", () => {
    const asked: unknown[][] = [];
    const t = (keys: string | string[], ...params: unknown[]) => { asked.push([keys, ...params]); return typeof keys === "string" ? keys : keys[0]; };
    assert.equal(resolveErrorText(t, "entry_exists", "translation_catalog"), "translation_catalog.errors.entry_exists");
    assert.equal(resolveErrorText(t, "disk_full", "model_download"), "model_downloads.errors.disk_full");
    assert.equal(resolveErrorText(t, undefined, "setting"), "config_page.auto_save.save_failed");
    assert.deepEqual(asked, [
        [["translation_catalog.errors.entry_exists", "translation_catalog.errors.other"], { code: "entry_exists" }],
        [["model_downloads.errors.disk_full", "model_downloads.errors.download_failed"]],
        ["config_page.auto_save.save_failed"],
    ]);
});

// The voice codes: the voice pages and the main screen's notices (voiceErrorText).
const locales: Record<string, LocaleBranch> = Object.fromEntries(["en", "ja"].map(language => [language, readLocale(language)]));
const resources = Object.fromEntries(Object.entries(locales).map(([language, translation]) => [language, { translation }]));

for (const language of ["en", "ja"]) test(`${language}: every code the voice pages explain is explained on the main screen too`, async () => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, fallbackLng: false, resources });
    const t: Translate = (key, params) => i18n.t(key, params), exists = (key: string) => i18n.exists(key);
    const codes = Object.keys(branchAt(locales[language], "voice.input_errors"));
    assert.ok(codes.includes("vc_gpu_unavailable"));
    for (const code of codes) {
        const text = voiceErrorText(code, "RVC", t, exists);
        const key = exists(`voice_ui.errors.${code}`) ? `voice_ui.errors.${code}` : `voice.input_errors.${code}`;
        // The sentence alone: a code is never shown as it is (#1266).
        assert.equal(text, t(key), code);
    }
    // voice_ui.errors wins where both have the code.
    assert.equal(voiceErrorText("voice_route_muted", "TTS", t, exists), t("voice_ui.errors.voice_route_muted"));
});

// The TTS settings page shows why a save was refused. The core refuses with these codes
// (native/core/src/controller/voice/mod.rs, set_settings and output_devices).
for (const language of ["en", "ja"]) test(`${language}: a refused TTS settings save is explained, not shown as a code`, async () => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, fallbackLng: false, resources });
    const t: Translate = (key, params) => i18n.t(key, params), exists = (key: string) => i18n.exists(key);
    for (const code of ["VOICE_SETTINGS_INVALID", "direct_voice_stop_required", "voice_route_closed", "voice_request_failed",
        "audio_devices_unavailable", "backend_unavailable"]) {
        const text = voiceErrorText(code, "TTS", t, exists);
        assert.ok(!text.includes(code), `${code}: ${text}`);
    }
});

// The codes the UI itself writes into the voice pages' alert lines (#460).
for (const language of ["en", "ja"]) test(`${language}: the codes the UI makes are explained on the route and input lines`, async () => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, fallbackLng: false, resources });
    const t: Translate = (key, params) => i18n.t(key, params), exists = (key: string) => i18n.exists(key);
    for (const code of ["save_unconfirmed", "source_bridge_request_failed", "voice_request_failed", "voice_request_unconfirmed", "backend_unavailable"]) {
        const text = voiceErrorText(code, "RVC", t, exists, ["voice_setup_errors"]);
        assert.ok(!text.includes(code), `${code}: ${text}`);
    }
    // The route's own setup codes come from voice_setup_errors.
    assert.equal(voiceErrorText("managed_setup_timeout", "RVC", t, exists, ["voice_setup_errors"]),
        t("voice_setup_errors.managed_setup_timeout"));
});

test("an unknown code is shown as it is, with where to look", () => {
    const t: Translate = (key, values) => `${key}:${String(values?.page ?? "")}`;
    assert.equal(voiceErrorText("vc_new_failure", "RVC", t, () => false), "vc_new_failure · voice_ui.check_settings:RVC");
    // Free text is never looked up as a key.
    assert.equal(voiceErrorText("Some message.", "TTS", t, () => true), "Some message. · voice_ui.check_settings:TTS");
});
