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
    const voice = { ttsSwitchAtom: "tts-switch", voiceControls: { toggleTts: () => { done.push("tts"); } } };
    const switches = { translation: { state: "ok", data: false }, captions: { state: "ok", data: true } };
    // Who listens to the text to speech switch in the store.
    const listeners = new Set<() => void>();
    const { AvatarParametersController } = await loadModule<typeof import("./AvatarParametersController.tsx")>(new URL("./AvatarParametersController.tsx", import.meta.url), runtime, {
        "@logics_main": {
            useMainFunction: () => ({ switches: { translation: { current: switches.translation, toggle: () => done.push("translation") } } }),
            useLanguageSettings: () => ({ setSelectedYourLanguages: (value: unknown) => done.push(["yours", value]),
                setSelectedTargetLanguages: (value: unknown) => done.push(["theirs", value]) }),
        },
        "@logics_configs": { useVr: () => ({ currentIsEnabledOverlaySmallLog: switches.captions, toggleIsEnabledOverlaySmallLog: () => done.push("captions") }) },
        "../../../logics/voice/useVoiceControls.ts": voice,
        // The text to speech switch as the store holds it when the toggle comes, and as it changes.
        jotai: { getDefaultStore: () => ({ get: (atom: unknown) => atom === "tts-switch" ? tts : undefined,
            sub: (atom: unknown, listener: () => void) => {
                assert.equal(atom, "tts-switch");
                listeners.add(listener);
                return () => { listeners.delete(listener); };
            } }) },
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
    // The text to speech switch is read as it is when the toggle comes: pressed once to reach the
    // value, and not while it is changing.
    tts.on = true;
    run({ action: "toggle_tts", on: false });
    tts.pending = true;
    run({ action: "toggle_tts", on: false });
    assert.deepEqual(done, ["translation", "captions", "tts", ["yours", { language: "Japanese", country: "Japan" }],
        ["theirs", { language: "English", country: "United States", target_key: "1" }], "tts"]);
    // The toggle said off while the switch changed, and the switch settled on (its OFF was refused,
    // say): the value that waited is applied once, as the store says it settled.
    tts.pending = false;
    for (const listener of listeners) listener();
    for (const listener of listeners) listener();
    assert.deepEqual(done.slice(6), ["tts"]);
    // The same for a switch the window draws: the translation switch, changing when its toggle
    // turns on, gets the value once it is drawn settled.
    switches.translation = { state: "pending", data: false };
    runtime.render(AvatarParametersController);
    run({ action: "toggle_translation", on: true });
    assert.deepEqual(done.slice(7), [], "not while it changes");
    switches.translation = { state: "ok", data: false };
    runtime.render(AvatarParametersController);
    runtime.render(AvatarParametersController);
    assert.deepEqual(done.slice(7), ["translation"]);
    runtime.unmount();
    assert.equal(avatarControlActions.run, null, "the handler goes with the main window");
    assert.equal(listeners.size, 0, "and it no longer listens to the store");
});
