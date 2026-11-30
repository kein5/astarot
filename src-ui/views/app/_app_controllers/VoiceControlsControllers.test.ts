import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";

// #1329: the main window says the voice switches' refusals for as long as it runs, however they
// were pressed, and puts what the VR panel's launcher shows of them where the panel reads it.

test("the main window watches the voice switches' refusals once, from its first frame until it closes", async () => {
    const runtime = hooks(), calls: string[] = [];
    const { VoiceSwitchNoticesController } = await loadModule<typeof import("./VoiceSwitchNoticesController.tsx")>(
        new URL("./VoiceSwitchNoticesController.tsx", import.meta.url), runtime, {
            "../../../logics/voice/useVoiceControls.ts": { watchVoiceSwitchErrors: () => { calls.push("watch"); return () => calls.push("stop"); } },
        });
    assert.equal(runtime.render(VoiceSwitchNoticesController), null);
    runtime.render(VoiceSwitchNoticesController);
    assert.deepEqual(calls, ["watch"], "drawn again, it keeps the one watch");
    runtime.unmount();
    assert.deepEqual(calls, ["watch", "stop"]);
});

test("the launcher's text to speech switch and stop follow the logic's, and only when they change", async () => {
    const runtime = hooks(), updates: unknown[] = [];
    const off = { tts: { on: false, pending: false }, stop: { offered: false, phase: "idle" } };
    const controls = runtime.jotai.atom<object>(off);
    const { VrVoiceControlsController } = await loadModule<typeof import("./VrVoiceControlsController.tsx")>(
        new URL("./VrVoiceControlsController.tsx", import.meta.url), runtime, {
            "@store": { useStore_VrVoiceControls: () => ({ updateVrVoiceControls: (value: unknown) => updates.push(value) }) },
            "../../../logics/voice/useVoiceControls.ts": { vrVoiceControlsAtom: controls },
        });
    runtime.render(VrVoiceControlsController);
    runtime.render(VrVoiceControlsController);
    assert.deepEqual(updates, [off]);
    const speaking = { tts: { on: true, pending: false }, stop: { offered: true, phase: "idle" } };
    runtime.store.set(controls, speaking);
    runtime.render(VrVoiceControlsController);
    assert.deepEqual(updates, [off, speaking]);
    runtime.unmount();
});
