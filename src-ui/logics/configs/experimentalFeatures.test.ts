import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import * as features from "./experimentalFeatures.ts";

// Whether an experimental feature is on (experimentalFeatures.ts, useExperimentalFeature.ts): only
// a listed feature the backend confirmed as true.
test("a feature is on only where the backend's object says true for it", () => {
    const { isExperimentalFeatureEnabled: enabled } = features;
    assert.equal(enabled({ talk_ai: true }, "talk_ai"), true);
    for (const values of [null, undefined, { talk_ai: "true" }, { talk_ai: 1 }, "talk_ai", true,
        // A value of the wrong shape, given on purpose: a function that has the feature's field.
        Object.assign(() => {}, { talk_ai: true })]) {
        assert.equal(enabled(values, "talk_ai"), false, String(typeof values === "function" ? "a function" : JSON.stringify(values)));
    }
    assert.equal(enabled({ unknown: true }, "unknown"), false, "a feature that is not listed is never on");
    // The tray companion graduated (#355): it is always on, and its hexagram is the setting
    // TRAY_COMPANION_HEXAGRAM, not a feature here.
    assert.equal(enabled({ tray_companion: true }, "tray_companion"), false);
});

test("the hook reads the experimental features setting and answers for the feature it is asked about", async () => {
    const read: string[] = [];
    let data: unknown = { talk_ai: true };
    const runtime = hooks();
    const { useExperimentalFeature } = await loadModule<typeof import("./useExperimentalFeature.ts")>(new URL("./useExperimentalFeature.ts", import.meta.url), runtime, {
        "./config_page_setter/ui_config_setter": { useSettingValue: (name: string) => { read.push(name); return { state: "ok", data }; } },
        "./experimentalFeatures.ts": features,
    });
    assert.equal(runtime.render(() => useExperimentalFeature("talk_ai")), true);
    assert.equal(runtime.render(() => useExperimentalFeature("other")), false);
    data = null;
    assert.equal(runtime.render(() => useExperimentalFeature("talk_ai")), false);
    assert.deepEqual(read, ["ExperimentalFeatures", "ExperimentalFeatures", "ExperimentalFeatures"]);
});
