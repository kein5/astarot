import assert from "node:assert/strict";
import { test } from "vitest";
import { errorCodeOf, errorTextKeys, isErrorCode, resolveErrorText } from "./errorText.ts";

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
