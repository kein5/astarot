import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";
import { savedPhraseActions } from "../../../logics/savedPhrases/savedPhrases.ts";

// #445: the main window publishes how it sends a saved phrase, for the hotkeys and the control panel.
async function setup(context: TestContext) {
    const runtime = hooks(), sent: string[] = [], named: unknown[] = [], warnings: [string, unknown][] = [], requests: unknown[][] = [];
    const state = { phrases: { saved_phrase_1: { text: "こんにちは" }, saved_phrase_2: { text: "" } } as unknown,
        ready: true, updating: false, settingsOpen: false, on: true,
        reply: { ok: true, endpoint: "/run/play_saved_phrases_audio", status: 200, result: {} } as unknown };
    const { SavedPhrasesController } = await loadModule<typeof import("./SavedPhrasesController.tsx")>(new URL("./SavedPhrasesController.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, options?: Record<string, unknown>) => `${key}:${JSON.stringify(options ?? {})}` }) },
        "../../../logics/common/useMessage": { useMessage: () => ({ sendMessage: async (text: string, _id?: string, savedPhrase?: unknown) => {
            sent.push(text); named.push(savedPhrase ?? null); return true;
        } }) },
        "../../../logics/common/ipcClient.ts": { requestCommand: async (...args: unknown[]) => { requests.push(args); return state.reply; } },
        "@logics_configs": { useSavedPhrases: () => ({ currentSavedPhrases: { state: "ok", data: state.phrases } }),
            useExperimentalFeature: (id: string) => id === "saved_phrases" && state.on },
        "@logics_common": {
            useIsBackendReady: () => ({ currentIsBackendReady: { data: state.ready } }),
            useIsSoftwareUpdating: () => ({ currentIsSoftwareUpdating: { data: state.updating } }),
            useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: state.settingsOpen } }),
            useNotificationStatus: () => ({ showNotification_Warning: (message: string, options: unknown) => warnings.push([message, options]) }),
        },
    });
    const render = async () => { runtime.render(SavedPhrasesController); await flush(); };
    await render();
    context.onTestFinished(() => { runtime.unmount(); savedPhraseActions.send = null; });
    const send = (id: string) => {
        assert.ok(savedPhraseActions.send, "the main window publishes its sender");
        return savedPhraseActions.send(id as "saved_phrase_1");
    };
    return { runtime, state, sent, named, warnings, requests, render, send };
}

test("a slot's phrase is sent as typed text, with the phrases of the moment it is asked for", async context => {
    const s = await setup(context);
    assert.equal(s.send("saved_phrase_1"), true);
    s.state.phrases = { saved_phrase_1: { text: "また明日" } };
    await s.render();
    assert.equal(s.send("saved_phrase_1"), true);
    assert.deepEqual(s.sent, ["こんにちは", "また明日"]);
    assert.deepEqual(s.warnings, []);
});

test("an empty slot is not sent, and the user is told which one and where to write it", async context => {
    const s = await setup(context);
    assert.equal(s.send("saved_phrase_2"), false);
    assert.equal(s.send("saved_phrase_9"), false);
    assert.deepEqual(s.sent, []);
    assert.deepEqual(s.warnings, [["config_page.saved_phrases.empty_notice:{\"number\":2}", { category_id: "saved_phrase_empty" }]],
        "only a known slot is named");
});

test("nothing is sent while the main window could not send typed text or the feature is off, and nothing is said", async context => {
    const s = await setup(context);
    for (const change of [() => { s.state.ready = false; }, () => { s.state.updating = true; }, () => { s.state.settingsOpen = true; },
        () => { s.state.on = false; }]) {
        s.state.ready = true; s.state.updating = false; s.state.settingsOpen = false; s.state.on = true;
        change();
        await s.render();
        assert.equal(s.send("saved_phrase_1"), false);
    }
    assert.deepEqual([s.sent, s.warnings], [[], []]);
});

test("the sender goes with the main window", async context => {
    const s = await setup(context);
    assert.ok(savedPhraseActions.send);
    s.runtime.unmount();
    assert.equal(savedPhraseActions.send, null);
});

// #1746: a slot with audio plays it in place of reading its words aloud.
const AUDIO = { file: "saved_phrase_1-0123456789abcdef.wav", source: "file", name: "hi.wav", ms: 900 };

test("a slot with audio names itself as its words are sent, and one with only audio asks the core to play it", async context => {
    const s = await setup(context);
    s.state.phrases = { saved_phrase_1: { text: "こんにちは", audio: AUDIO }, saved_phrase_2: { text: "", audio: { ...AUDIO, file: "saved_phrase_2-0123456789abcdef.wav" } },
        saved_phrase_3: { text: "words" } };
    await s.render();
    assert.equal(s.send("saved_phrase_1"), true);
    assert.equal(s.send("saved_phrase_3"), true);
    assert.deepEqual([s.sent, s.named], [["こんにちは", "words"], ["saved_phrase_1", null]]);
    assert.equal(s.send("saved_phrase_2"), true);
    await flush();
    assert.deepEqual(s.requests.map(([endpoint, body]) => [endpoint, body]), [["/run/play_saved_phrases_audio", { slot: "saved_phrase_2" }]]);
    assert.equal((s.requests[0][2] as { errorPolicy?: string }).errorPolicy, "inline", "the sender says a refusal itself");
    assert.deepEqual(s.warnings, []);
});

test("audio that did not play says which phrase and why", async context => {
    const s = await setup(context);
    s.state.phrases = { saved_phrase_2: { text: "", audio: { ...AUDIO, file: "saved_phrase_2-0123456789abcdef.wav" } } };
    await s.render();
    for (const code of ["saved_phrase_audio_speech_off", "saved_phrase_audio_stopped", "something_new"]) {
        s.state.reply = { ok: false, reason: "refused", endpoint: "/run/play_saved_phrases_audio", status: 409, result: { error_code: code } };
        assert.equal(s.send("saved_phrase_2"), true);
        await flush();
    }
    const reason = (code: string) => `config_page.saved_phrases.audio.errors.${code}:{"max":30}`;
    assert.deepEqual(s.warnings, [
        [`config_page.saved_phrases.audio.play_notice:${JSON.stringify({ number: 2, reason: reason("saved_phrase_audio_speech_off") })}`, { category_id: "saved_phrase_audio" }],
        [`config_page.saved_phrases.audio.play_notice:${JSON.stringify({ number: 2, reason: reason("failed") })}`, { category_id: "saved_phrase_audio" }],
    ]);
});
