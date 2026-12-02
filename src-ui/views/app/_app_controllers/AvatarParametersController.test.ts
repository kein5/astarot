import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";
import { avatarControlActions } from "../../../logics/avatarParameters/avatarParameters.ts";
import * as experimentalFeatures from "../../../logics/configs/experimentalFeatures.ts";

type Status = { state: string; data: boolean };

// The main window with its switches as the test sets them. `switches` is what the window drew;
// `stored` is what the store holds now, when a press since the last drawing has changed it (the
// drawn value otherwise). `link` is the avatar link's experimental feature and its controls.
async function controller() {
    const runtime = hooks(), done: unknown[] = [];
    const tts = { on: false, pending: false };
    const voice = { ttsSwitchAtom: "tts-switch", voiceControls: { toggleTts: () => { done.push("tts"); } } };
    const switches: { translation: Status; captions: Status } = { translation: { state: "ok", data: false }, captions: { state: "ok", data: true } };
    const stored: { translation?: Status; captions?: Status } = {};
    const link = { on: true, controls: true };
    // Who listens to the text to speech switch in the store, and to the link's settings there.
    const listeners = new Set<() => void>(), settingListeners = new Map<string, () => void>();
    // The settings as the store holds them now; the window draws them through useExperimentalFeature
    // and useOthers, which read `link` when it draws.
    const storedLink: { on?: boolean; controls?: boolean } = {};
    const read = (atom: unknown) => atom === "tts-switch" ? tts
        : atom === "switch-states" ? { translation: stored.translation ?? switches.translation }
        : atom === "small-log" ? stored.captions ?? switches.captions
        : atom === "features" ? { state: "ok", data: { avatar_parameters: storedLink.on ?? link.on } }
        : atom === "avatar-parameters" ? { state: "ok", data: { controls: storedLink.controls ?? link.controls } } : undefined;
    const { AvatarParametersController } = await loadModule<typeof import("./AvatarParametersController.tsx")>(new URL("./AvatarParametersController.tsx", import.meta.url), runtime, {
        "@store": { Atom_SwitchStates: "switch-states", dynamicStoreAtoms: { Atom_IsEnabledOverlaySmallLog: "small-log",
            Atom_ExperimentalFeatures: "features", Atom_AvatarParameters: "avatar-parameters" } },
        "../../../logics/configs/experimentalFeatures.ts": experimentalFeatures,
        "@logics_main": {
            useMainFunction: () => ({ switches: { translation: { current: switches.translation, toggle: () => done.push("translation") } } }),
            useLanguageSettings: () => ({ setSelectedYourLanguages: (value: unknown) => done.push(["yours", value]),
                setSelectedTargetLanguages: (value: unknown) => done.push(["theirs", value]) }),
        },
        "@logics_configs": {
            useVr: () => ({ currentIsEnabledOverlaySmallLog: switches.captions, toggleIsEnabledOverlaySmallLog: () => done.push("captions") }),
            useExperimentalFeature: (id: string) => link.on && id === "avatar_parameters",
            useOthers: () => ({ currentAvatarParameters: { state: "ok", data: { controls: link.controls } } }),
        },
        "../../../logics/voice/useVoiceControls.ts": voice,
        // The switches as the store holds them when the toggle comes, and the text to speech switch as
        // it changes.
        jotai: { getDefaultStore: () => ({ get: read,
            sub: (atom: unknown, listener: () => void) => {
                if (atom === "tts-switch") {
                    listeners.add(listener);
                    return () => { listeners.delete(listener); };
                }
                assert.ok(atom === "features" || atom === "avatar-parameters", String(atom));
                settingListeners.set(atom, listener);
                return () => { settingListeners.delete(atom); };
            } }) },
    });
    const draw = () => runtime.render(AvatarParametersController);
    draw(); await flush();
    const run = avatarControlActions.run;
    assert.ok(run, "the main window publishes its handler");
    // The link's settings change in the store, as a save's answer writes them.
    const settingsChange = () => { for (const listener of settingListeners.values()) listener(); };
    return { runtime, done, tts, switches, stored, link, storedLink, listeners, settingListeners, settingsChange, draw, run };
}

// #382: the main window sets its own switches to what a toggle of the avatar says, and chooses the
// languages it names.
test("a toggle of the avatar sets the main window's switches to its value and picks its languages", async () => {
    const { runtime, done, tts, switches, listeners, draw, run } = await controller();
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
    draw();
    run({ action: "toggle_translation", on: true });
    assert.deepEqual(done.slice(7), [], "not while it changes");
    switches.translation = { state: "ok", data: false };
    draw();
    draw();
    assert.deepEqual(done.slice(7), ["translation"]);
    runtime.unmount();
    assert.equal(avatarControlActions.run, null, "the handler goes with the main window");
    assert.equal(listeners.size, 0, "and it no longer listens to the store");
});

// The core reads the setting, then sends the toggle's notification: one sent just before the toggles
// were turned off arrives after, and does nothing.
test("a toggle's notification that comes after the toggles were turned off does nothing", async context => {
    const { runtime, done, storedLink, run } = await controller();
    context.onTestFinished(() => runtime.unmount());
    storedLink.controls = false;
    assert.equal(run({ action: "toggle_translation", on: true }), false);
    assert.equal(run({ action: "toggle_tts", on: true }), false);
    assert.equal(run({ action: "your_language", language: "ja-JP" }), false);
    assert.deepEqual(done, []);
    storedLink.controls = true;
    assert.equal(run({ action: "toggle_translation", on: true }), true);
    assert.deepEqual(done, ["translation"]);
});

// The toggles turned off and on again before the window draws either: the core forgot what they
// said, and the value that waited goes with the turning off, as the store says it.
test("a value that waits is dropped when the toggles turn off, even if they turn on again before a drawing", async context => {
    const { runtime, done, tts, storedLink, listeners, settingListeners, settingsChange, draw, run } = await controller();
    context.onTestFinished(() => runtime.unmount());
    assert.deepEqual([...settingListeners.keys()].sort(), ["avatar-parameters", "features"], "the feature and the link's setting");
    tts.pending = true;
    draw();
    run({ action: "toggle_tts", on: true });
    storedLink.controls = false;
    settingsChange();
    storedLink.controls = true;
    settingsChange();
    tts.pending = false;
    for (const listener of listeners) listener();
    assert.deepEqual(done, []);
    runtime.unmount();
    assert.equal(settingListeners.size, 0);
});

// A press since the window last drew the switch has made it pending in the store already: a toggle
// that comes before the next drawing waits for it, and is not taken as reached.
test("a toggle that comes before the window draws a press waits for that press", async context => {
    const { runtime, done, switches, stored, draw, run } = await controller();
    context.onTestFinished(() => runtime.unmount());
    // Translation was turned on, and the switch is still drawn off. The toggle says off.
    stored.translation = { state: "pending", data: false };
    stored.captions = { state: "pending", data: true };
    run({ action: "toggle_translation", on: false });
    run({ action: "toggle_captions", on: true });
    assert.deepEqual(done, [], "both wait");
    // The ON came: translation is on, and the toggle's off is applied. The captions stayed on.
    switches.translation = stored.translation = { state: "ok", data: true };
    switches.captions = stored.captions = { state: "ok", data: true };
    draw();
    assert.deepEqual(done, ["translation"]);
});

// The link or its controls turned off: the toggles no longer work the app, and a value that waited
// is not applied when its switch settles.
test("a value that waits is dropped when the avatar's toggles stop working", async context => {
    const { runtime, done, tts, switches, link, listeners, draw, run } = await controller();
    context.onTestFinished(() => runtime.unmount());
    switches.translation = { state: "pending", data: false };
    tts.pending = true;
    draw();
    run({ action: "toggle_translation", on: true });
    run({ action: "toggle_tts", on: true });
    link.controls = false;
    draw();
    switches.translation = { state: "ok", data: false };
    tts.pending = false;
    draw();
    for (const listener of listeners) listener();
    assert.deepEqual(done, []);
    // On again, a new value of the toggle works as before.
    link.controls = true;
    draw();
    run({ action: "toggle_translation", on: true });
    assert.deepEqual(done, ["translation"]);
});

// The text to speech switch settles as the store says, which may be before the window draws the
// toggles turned off: the store's settings say so then.
test("text to speech settling before the window draws the toggles off applies nothing", async context => {
    const { runtime, done, tts, storedLink, listeners, draw, run } = await controller();
    context.onTestFinished(() => runtime.unmount());
    tts.pending = true;
    draw();
    run({ action: "toggle_tts", on: true });
    storedLink.controls = false;
    tts.pending = false;
    for (const listener of listeners) listener();
    assert.deepEqual(done, []);
    // The toggles work again: the value that waited was dropped, and nothing is applied later.
    storedLink.controls = true;
    for (const listener of listeners) listener();
    assert.deepEqual(done, []);
});

// The avatar changed while switches were changing: the core says so before the new avatar's
// toggles, and what the old avatar's toggles asked is not applied when the switches settle, as the
// new avatar may have no such toggle. A toggle of the new avatar that comes while its switch still
// changes waits as before.
test("a value that waits is dropped when the avatar changes", async context => {
    const { runtime, done, tts, switches, stored, listeners, draw, run } = await controller();
    context.onTestFinished(() => runtime.unmount());
    switches.translation = { state: "pending", data: false };
    stored.captions = { state: "pending", data: true };
    tts.pending = true;
    draw();
    run({ action: "toggle_translation", on: true });
    run({ action: "toggle_tts", on: true });
    run({ action: "toggle_captions", on: false });
    assert.equal(run({ action: "avatar_changed" }), true);
    run({ action: "toggle_translation", on: true });
    switches.translation = { state: "ok", data: false };
    switches.captions = stored.captions = { state: "ok", data: true };
    tts.pending = false;
    draw();
    for (const listener of listeners) listener();
    assert.deepEqual(done, ["translation"], "only the new avatar's toggle");
});
