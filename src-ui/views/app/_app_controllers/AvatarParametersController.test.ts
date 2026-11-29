import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";
import { avatarControlActions } from "../../../logics/avatarParameters/avatarParameters.ts";

// #382: the main window runs what a button of the avatar asks for, with its own switches.
test("a button of the avatar works the main window's switches and language choices", async () => {
    const runtime = hooks(), done: unknown[] = [];
    const voice = { voiceActions: { toggleTts: () => done.push("tts") as unknown } };
    const { AvatarParametersController } = await loadModule<typeof import("./AvatarParametersController.tsx")>(new URL("./AvatarParametersController.tsx", import.meta.url), runtime, {
        "@logics_main": {
            useMainFunction: () => ({ toggleTranslation: () => done.push("translation") }),
            useLanguageSettings: () => ({ setSelectedYourLanguages: (value: unknown) => done.push(["yours", value]),
                setSelectedTargetLanguages: (value: unknown) => done.push(["theirs", value]) }),
        },
        "@logics_configs": { useVr: () => ({ toggleIsEnabledOverlaySmallLog: () => done.push("captions") }) },
        "../../../logics/voice/voiceActions.ts": voice,
    });
    runtime.render(AvatarParametersController); await flush();
    const run = avatarControlActions.run;
    assert.ok(run, "the main window publishes its handler");
    for (const action of ["toggle_translation", "toggle_tts", "toggle_captions"]) assert.equal(run({ action }), true);
    assert.equal(run({ action: "your_language", language: "ja-JP" }), true);
    assert.equal(run({ action: "target_language", language: "en-US" }), true);
    // The text to speech switch is the one the main page publishes when the button comes.
    voice.voiceActions.toggleTts = () => done.push("tts again");
    run({ action: "toggle_tts" });
    assert.deepEqual(done, ["translation", "tts", "captions", ["yours", { language: "Japanese", country: "Japan" }],
        ["theirs", { language: "English", country: "United States", target_key: "1" }], "tts again"]);
    runtime.unmount();
    assert.equal(avatarControlActions.run, null, "the handler goes with the main window");
});
