import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "vitest";
import { isAwaitedSettingsWrite } from "./settingsWriteResponses.ts";

const TEXT_NAMES = ["deepl_auth_key", "plamo_auth_key", "gemini_auth_key", "openai_auth_key", "groq_auth_key", "openrouter_auth_key",
    "lmstudio_url", "openai_compatible_url", "openai_compatible_auth_key", "ollama_url", "groq_whisper_auth_key",
    "google_cloud_auth_key", "papago_client_id", "papago_auth_key",
    "openai_whisper_auth_key", "custom_whisper_url", "custom_whisper_auth_key", "deepgram_auth_key"];

for (const name of ["voice_settings", "direct_voice_settings", "speech_server_settings", "realtime_asr_settings", "hotkeys",
    "openai_compatible_auth_key_and_url", "custom_whisper_auth_key_and_url",
    "mic_word_filter", "send_message_format_parts", "received_message_format_parts", "overlay_small_log_settings", "overlay_large_log_settings",
    "osc_ip_address", "osc_port", "websocket_host", "websocket_port", "websocket_tls", "ocr_window_title", "obs_browser_source_port",
    "obs_browser_source_max_messages", "obs_browser_source_display_duration", "obs_browser_source_fadeout_duration",
    "obs_browser_source_font_size", "obs_browser_source_font_color", "obs_browser_source_font_outline_thickness", "obs_browser_source_font_outline_color",
    "rvc_block_ms", "path_logs", ...TEXT_NAMES,
    "llm_translation_temperature", "llm_translation_instructions", "talk_ai_local_url"]) {
    test(`a write to ${name} waits for its answer, and its read does not`, () => {
        assert.equal(isAwaitedSettingsWrite(`/set/data/${name}`), true);
        assert.equal(isAwaitedSettingsWrite(`/get/data/${name}`), false);
        assert.equal(isAwaitedSettingsWrite(`/delete/data/${name}`), TEXT_NAMES.includes(name));
    });
}

test("the two runs whose button says the answer wait for it, and other runs do not", () => {
    assert.equal(isAwaitedSettingsWrite("/run/regenerate_websocket_auth_token"), true);
    assert.equal(isAwaitedSettingsWrite("/run/export_vocabulary"), true);
    assert.equal(isAwaitedSettingsWrite("/run/send_message_box"), false);
    assert.equal(isAwaitedSettingsWrite("/set/enable/translation"), false);
});

// The UI's own code, tests left out.
const sources = (dir: URL): URL[] => readdirSync(dir, { withFileTypes: true }).flatMap(entry =>
    entry.isDirectory() ? sources(new URL(`${entry.name}/`, dir))
        : /\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name) ? [new URL(entry.name, dir)] : []);
// The object that starts at `start` (an opening brace), up to the brace that closes it.
const objectAt = (text: string, start: number) => {
    let depth = 0;
    for (let index = start; index < text.length; index++) {
        if (text[index] === "{") depth++;
        else if (text[index] === "}" && --depth === 0) return text.slice(start, index + 1);
    }
    assert.fail(`no end to the object at ${start}`);
};

test("every field that saves by itself names an endpoint whose answer it waits for (#1323)", () => {
    // The field's endpoint is typed as one of the writes answered here (AwaitedSettingsWrite), so
    // naming another one fails the type check. A field that names none would escape that, so each
    // one has to; a plain name is checked here as well.
    const fields = sources(new URL("../../", import.meta.url)).flatMap(file => {
        const text = readFileSync(file, "utf8");
        return [...text.matchAll(/useSaveButtonLogic\(\{/g)].map(match => ({ file: file.pathname, options: objectAt(text, (match.index ?? 0) + match[0].length - 1) }));
    });
    assert.ok(fields.length > 0, "the fields are found");
    for (const { file, options } of fields) {
        const endpoint = /\bendpoint:\s*(?:"([^"]+)"|`)/.exec(options);
        assert.ok(endpoint, `a field in ${file} names no endpoint`);
        if (endpoint[1]) assert.ok(isAwaitedSettingsWrite(endpoint[1]), `${endpoint[1]} (${file}) is answered`);
    }
});
