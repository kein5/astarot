import { test } from "vitest";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { endpointDescription, endpointNotices, isNetworkDisconnected } from "./endpointPrivacy.ts";
import { planBackendError } from "../errors/backendErrorRoutes.ts";
import type { PlanContext } from "../errors/backendErrorRoutes.ts";

const t = (key: string) => key;
const cases: [boolean, string[]][] = [
    [true, [
        "http://10.0.0.1/v1", "http://172.16.0.1/v1", "http://172.31.255.254/v1",
        "http://192.168.1.1/v1", "http://169.254.1.1/v1",
        "http://[fc00::1]/v1", "http://[fdff::1]/v1", "http://[fe80::1]/v1", "http://[febf::1]/v1",
        "http://studio.local:1234/v1", "http://Gaming-PC.local:11434",
    ]],
    [false, [
        "http://127.0.0.1:1234/v1", "http://127.255.255.254/v1", "http://localhost:1234/v1",
        "http://LOCALHOST./v1", "http://[::1]/v1", "http://[0:0:0:0:0:0:0:1]/v1",
        "https://example.com/v1", "https://192.168.1.1/v1", "https://[fd00::1]/v1",
        "http://example.com/v1", "http://172.15.255.255/v1", "http://172.32.0.1/v1",
        "http://[fec0::1]/v1", "http://[2001:db8::1]/v1", "unfinished", "",
        "https://studio.local/v1", "http://studio.local.example.com/v1",
    ]],
];
for (const [warning, urls] of cases) for (const url of urls) test(`${url || "empty draft"}: LAN warning ${warning}, save notice retained`, () => {
    const description = endpointDescription(url, "models", t);
    assert.equal(description.includes("network_privacy.http_warning"), warning);
    assert.match(description, /network_privacy.save_notice/);
    assert.match(description, /^models /);
    // Split for a page that keeps descriptions out of sight (#614): the warning is its own part.
    const notices = endpointNotices(url, "models", t);
    assert.equal(notices.description, "models network_privacy.save_notice");
    assert.equal(notices.warning, warning ? "network_privacy.http_warning" : null);
});

test("unknown connectivity does not incorrectly show the offline error", () => {
    for (const value of [null, undefined, true]) assert.equal(isNetworkDisconnected(value), false);
    assert.equal(isNetworkDisconnected(false), true);
});

test("all three URL settings use the draft warning and save bar", () => {
    const root = new URL("../../views/app/config_page/setting_section/setting_box/", import.meta.url);
    for (const file of ["translation/Translation.tsx"]) {
        const source = readFileSync(new URL(file, root), "utf8");
        // The row's words are its label's hint there (#614); the warning stays in sight, as a warning.
        assert.equal([...source.matchAll(/const notices = endpointNotices\(variable,/g)].length, 2, "the LM Studio and the Ollama URL");
        assert.equal([...source.matchAll(/desc=\{notices\.description\}\s*add_warnings=\{notices\.warning \? \[\{ label: notices\.warning \}\] : undefined\}/g)].length, 2);
        assert.match(source, /saveFunction=\{saveFunction\}/);
        assert.match(source, /onChangeFunction=\{onChangeFunction\}/);
    }
    const pair = readFileSync(new URL("_components/credential_pair/CredentialPair.tsx", root), "utf8");
    // The warning stays in sight where the description is a hint (#614).
    assert.match(pair, /endpointNotices\(form.draft.url,/);
    assert.match(pair, /endpointDescription\(form.draft.url,/);
    assert.match(pair, /useSettingsDraft\(saved,/);
    for (const file of ["translation/Translation.tsx", "transcription/Transcription.tsx"]) {
        assert.match(readFileSync(new URL(file, root), "utf8"), /<CredentialPair /);
    }
});

test("URL errors restore the correct field and have actionable text in both locales", () => {
    // The routes of the core's errors (errors/backendErrorRoutes.ts) read nothing else for these codes.
    const context: PlanContext = { limits: { mic_threshold_min: 0, mic_threshold_max: 0, speaker_threshold_min: 0, speaker_threshold_max: 0, brand_color_hex: "" },
        cloudTranscriptionBase: () => undefined, translatorName: () => "", ocrStartErrorKey: () => null, ocrShouldRestoreSharedWindow: () => false,
        recognitionFixOf: () => null, switchTurnedOnBy: () => null };
    for (const [code, shown] of [
        ["CONNECTION_LMSTUDIO_URL_INVALID", "LMStudioURL"],
        ["CONNECTION_OLLAMA_URL_INVALID", "OllamaURL"],
        ["CONNECTION_OPENAI_COMPATIBLE_URL_INVALID", "OpenAICompatibleURL"],
        ["CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID", "CustomWhisperURL"],
    ]) {
        const kept = "https://kept.invalid/v1";
        const plan = planBackendError({ error_code: code, message: "The URL is invalid", data: kept, endpoint: "/set/data/a_url", result: null }, context);
        assert.deepEqual(plan.restore, { shown, value: kept }, code);
        // An error notice in the code's own words (backend_errors), found when it is drawn.
        assert.deepEqual([plan.notice?.level, plan.notice?.live], ["error", true], code);
        for (const lang of ["en", "ja"]) {
            const locale = readFileSync(new URL(`../../../locales/${lang}.yml`, import.meta.url), "utf8");
            assert.match(locale, new RegExp(`${code}: .*HTTPS`));
            assert.match(locale, /http_warning:/);
            assert.match(locale, /save_notice:/);
        }
    }
});
