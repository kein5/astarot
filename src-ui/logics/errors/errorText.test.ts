import assert from "node:assert/strict";
import { test } from "vitest";
import i18next from "i18next";
import { branchAt, readLocale, textAt } from "../test/locales.ts";
import type { LocaleBranch } from "../test/locales.ts";
import { errorCodeOf, errorTextKeys, isErrorCode, logNoticeWords, noticeWords, resolveErrorText, voiceErrorText } from "./errorText.ts";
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

// The message log's notices (useMessage.ts): a failed recognition and a word the filter caught.
test("the log says the first code with backend_errors words, for the side that failed, or the core's message", () => {
    const have = new Set(["ASR_ERROR", "AUDIO_OPEN_ERROR", "TRANSCRIPTION_API_TIMEOUT", "TRANSCRIPTION_API_AUTH_FAILED"].map(code => `backend_errors.${code}`));
    const asked: unknown[][] = [], checked: string[] = [];
    const t: Translate = (key, params) => { asked.push([key, params]); return key; };
    const exists = (key: string) => { checked.push(key); return have.has(key); };
    const said = (codes: unknown[], source: unknown, message?: string) => logNoticeWords(codes, source, message)(t, exists);
    // The engine's reason comes before the failure's code.
    assert.equal(said(["TRANSCRIPTION_API_TIMEOUT", "ASR_ERROR"], "mic", "English"), "backend_errors.TRANSCRIPTION_API_TIMEOUT");
    // A reason the locale has no words for gives way to the failure's code, said for the side that failed.
    assert.equal(said(["TRANSCRIPTION_API_SOMETHING_NEW", "AUDIO_OPEN_ERROR"], "speaker", "English"), "backend_errors.AUDIO_OPEN_ERROR");
    // A code's words outside backend_errors are a notice's (noticeWords), not the log's.
    assert.equal(said(["TRANSCRIPTION_API_AUTH_FAILED", "ASR_ERROR"], "mic"), "backend_errors.TRANSCRIPTION_API_AUTH_FAILED");
    assert.deepEqual(asked, [
        ["backend_errors.TRANSCRIPTION_API_TIMEOUT", { context: "mic" }],
        ["backend_errors.AUDIO_OPEN_ERROR", { context: "speaker" }],
        ["backend_errors.TRANSCRIPTION_API_AUTH_FAILED", { context: "mic" }],
    ]);
    // With no code the locale has words for, the core's message. Only capitals, digits and "_" make a
    // code: other text is never made into a key, not even a key the locale has (AUDIO_OPEN_ERROR_mic).
    checked.length = 0;
    have.add("backend_errors.AUDIO_OPEN_ERROR_mic");
    assert.equal(said([undefined, "NOT_A_CODE"], "mic", "English default"), "English default");
    assert.equal(said([undefined, undefined], undefined, "Detected by word filter: hello"), "Detected by word filter: hello");
    assert.equal(said(["Detected by word filter: hello", "AUDIO_OPEN_ERROR_mic", "asr_error", 7], undefined), undefined);
    assert.deepEqual(checked, ["backend_errors.NOT_A_CODE"]);
    assert.equal(asked.length, 3);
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

// An engine that refused the key stops recognition. The log says so; the notice's words for the
// same code (a field's) say only that the key was refused.
for (const language of ["en", "ja"]) test(`${language}: the log says an engine's refused key in its own words, not the notice's`, async () => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, fallbackLng: false, resources });
    const t: Translate = (key, params) => i18n.t(key, params), exists = (key: string) => i18n.exists(key);
    const logged = logNoticeWords(["TRANSCRIPTION_API_AUTH_FAILED", "ASR_ERROR"], "mic", "English default")(t, exists);
    assert.equal(logged, textAt(locales[language], "backend_errors.TRANSCRIPTION_API_AUTH_FAILED"));
    assert.notEqual(logged, noticeWords("TRANSCRIPTION_API_AUTH_FAILED", "English default")(t, exists));
});

test("an unknown code is shown as it is, with where to look", () => {
    const t: Translate = (key, values) => `${key}:${String(values?.page ?? "")}`;
    assert.equal(voiceErrorText("vc_new_failure", "RVC", t, () => false), "vc_new_failure · voice_ui.check_settings:RVC");
    // Free text is never looked up as a key.
    assert.equal(voiceErrorText("Some message.", "TTS", t, () => true), "Some message. · voice_ui.check_settings:TTS");
});
