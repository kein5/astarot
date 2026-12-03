import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { branchAt, localeAt, readLocale } from "../test/locales.ts";
import type { LocaleTree } from "../test/locales.ts";

// Codes the servers report as a notice, not a failure (native/speech-server/src/code.rs).
const NOTICES: Record<string, boolean> = { speech_server_cpu_fallback: true };

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

// The codes the bundled speech servers can report (the rows of native/speech-server/src/code.rs,
// `Variant = "wire";`) and those the core's start and stop add (the rows of the core's table,
// native/error-codes/src/codes.rs, that native/core/src/controller/speech.rs names), plus the UI's
// own.
const serverCodes = () => {
    const table = read("../../../native/speech-server/src/code.rs");
    const coreTable = read("../../../native/error-codes/src/codes.rs");
    const core = read("../../../native/core/src/controller/speech.rs");
    const codes = new Set([...table.matchAll(/\w+ = "((?:speech_server|speech_bundle)_[a-z_]+)";/g)].map(([, code]) => code));
    const wire = new Map([...coreTable.matchAll(/^\s*(\w+) = "([a-z_]+)" =>/gm)].map(([, variant, code]) => [variant, code]));
    const added = [...core.matchAll(/UiErrorCode::(\w+)/g)]
        .map(([, variant]) => wire.get(variant))
        .filter((code): code is string => code?.startsWith("speech_server_") ?? false);
    assert.ok(added.length > 0, "the core's own codes in speech.rs");
    for (const code of added) codes.add(code);
    codes.add("speech_server_request_failed"); // src-ui/logics/useReceiveRoutes.ts, when a reply has no code
    // Standby has its own line on the page (speech_servers.low_latency_failed).
    codes.delete("speech_server_low_latency_failed");
    return codes;
};

// The speech server section of a locale file. A file without one fails here, as reading
// its errors would have.
const speechServers = (language: string) => {
    const section = branchAt(readLocale(language), "speech_servers");
    const errors = branchAt(section, "errors");
    const notices: LocaleTree = localeAt(section, "notices") ?? {};
    assert.ok(typeof notices !== "string", `${language}: speech_servers.errors and notices`);
    return { errors, notices };
};

// The server page shared by speech recognition and TTS falls back to voice_ui.errors, whose
// texts send the user to the TTS switch. A server code must have its own text here.
test("every speech server code has its own text on the server page in English and Japanese", () => {
    const codes = serverCodes();
    assert.ok(codes.size > 15, `found ${codes.size} codes`);
    for (const language of ["en", "ja"]) {
        const { errors, notices } = speechServers(language);
        for (const code of codes) {
            // A notice (the CPU fallback) is shown from speech_servers.notices, not as an error.
            const text = code in NOTICES ? notices[code] : errors[code];
            const section = code in NOTICES ? "notices" : "errors";
            assert.equal(typeof text, "string", `${language}: speech_servers.${section}.${code}`);
            assert.ok(typeof text === "string");
            // The model name Irodori-TTS (#1227) does not send the user to the TTS switch.
            assert.doesNotMatch(text.replaceAll("Irodori-TTS", ""), /TTS/, `${language}: ${code} names TTS`);
        }
    }
});
