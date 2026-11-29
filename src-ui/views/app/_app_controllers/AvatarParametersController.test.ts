import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";
import { avatarControlActions } from "../../../logics/avatarParameters/avatarParameters.ts";

// #382: the main window sets its own switches to what a toggle of the avatar says, and chooses the
// languages it names.
test("a toggle of the avatar sets the main window's switches to its value and picks its languages", async () => {
    const runtime = hooks(), done: unknown[] = [];
    const tts = { on: false, pending: false };
    const voice = {
        voiceActions: { toggleTts: (() => done.push("tts")) as (() => unknown) | null },
        voiceSwitchStates: { get: () => ({ tts, rvc: { on: false, pending: false } }) },
    };
    const switches = { translation: { state: "ok", data: false }, captions: { state: "ok", data: true } };
    const { AvatarParametersController } = await loadModule<typeof import("./AvatarParametersController.tsx")>(new URL("./AvatarParametersController.tsx", import.meta.url), runtime, {
        "@logics_main": {
            useMainFunction: () => ({ currentTranslationStatus: switches.translation, toggleTranslation: () => done.push("translation") }),
            useLanguageSettings: () => ({ setSelectedYourLanguages: (value: unknown) => done.push(["yours", value]),
                setSelectedTargetLanguages: (value: unknown) => done.push(["theirs", value]) }),
        },
        "@logics_configs": { useVr: () => ({ currentIsEnabledOverlaySmallLog: switches.captions, toggleIsEnabledOverlaySmallLog: () => done.push("captions") }) },
        "../../../logics/voice/voiceActions.ts": voice,
    });
    runtime.render(AvatarParametersController); await flush();
    const run = avatarControlActions.run;
    assert.ok(run, "the main window publishes its handler");
    // Each switch is pressed only to reach the toggle's value.
    assert.equal(run({ action: "toggle_translation", on: true }), true);
    assert.equal(run({ action: "toggle_captions", on: true }), true, "already on");
    assert.equal(run({ action: "toggle_captions", on: false }), true);
    assert.equal(run({ action: "toggle_tts", on: false }), true, "already off");
    assert.equal(run({ action: "toggle_tts", on: true }), true);
    assert.equal(run({ action: "your_language", language: "ja-JP" }), true);
    assert.equal(run({ action: "target_language", language: "en-US" }), true);
    // The text to speech switch is the one the main page publishes when the toggle comes, as it is
    // then: nothing while it is changing, and nothing before the page has one.
    voice.voiceActions.toggleTts = () => done.push("tts again");
    tts.on = true;
    run({ action: "toggle_tts", on: false });
    tts.pending = true;
    run({ action: "toggle_tts", on: false });
    voice.voiceActions.toggleTts = null;
    assert.equal(run({ action: "toggle_tts", on: true }), false);
    assert.deepEqual(done, ["translation", "captions", "tts", ["yours", { language: "Japanese", country: "Japan" }],
        ["theirs", { language: "English", country: "United States", target_key: "1" }], "tts again"]);
    runtime.unmount();
    assert.equal(avatarControlActions.run, null, "the handler goes with the main window");
});
