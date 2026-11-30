import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import * as features from "./experimentalFeatures.ts";

// Whether an experimental feature is on (experimentalFeatures.ts, useExperimentalFeature.ts): only
// a listed feature the backend confirmed as true. None is listed now (#355 and #388 graduated), so
// the check is also tried with a made-up list.
const MADE_UP: ReadonlySet<string> = new Set(["first_trial"]);

test("a feature is on only where it is listed and the backend's object says true for it", () => {
    const enabled = (values: unknown, id: string) => features.isFeatureEnabledAmong(MADE_UP, values, id);
    assert.equal(enabled({ first_trial: true }, "first_trial"), true);
    for (const values of [null, undefined, { first_trial: "true" }, { first_trial: 1 }, "first_trial", true,
        // A value of the wrong shape, given on purpose: a function that has the feature's field.
        Object.assign(() => {}, { first_trial: true })]) {
        assert.equal(enabled(values, "first_trial"), false, String(typeof values === "function" ? "a function" : JSON.stringify(values)));
    }
    assert.equal(enabled({ unknown: true }, "unknown"), false, "a feature that is not listed is never on");
    // The real list: the saved phrases (#445), the proxy conversation (#1563) and the avatar link
    // (#382) are on trial; the graduated features are not features here any more. The tray companion
    // (#355) is always on, with its hexagram as the setting TRAY_COMPANION_HEXAGRAM; Talk AI (#388) has
    // no switch.
    assert.deepEqual(features.EXPERIMENTAL_FEATURES, [{ id: "saved_phrases" }, { id: "talk_ai_proxy" }, { id: "avatar_parameters" }]);
    for (const id of ["tray_companion", "talk_ai"]) {
        assert.equal(features.isExperimentalFeatureEnabled({ [id]: true }, id), false, id);
        assert.equal(features.isExperimentalFeatureId(id), false, id);
    }
});

test("the hook reads the experimental features setting and answers for the feature it is asked about", async () => {
    const read: string[] = [];
    let data: unknown = { first_trial: true };
    const runtime = hooks();
    const madeUp = { ...features, isExperimentalFeatureEnabled: (values: unknown, id: string) => features.isFeatureEnabledAmong(MADE_UP, values, id) };
    const { useExperimentalFeature } = await loadModule<typeof import("./useExperimentalFeature.ts")>(new URL("./useExperimentalFeature.ts", import.meta.url), runtime, {
        "./config_page_setter/ui_config_setter": { useSettingValue: (name: string) => { read.push(name); return { state: "ok", data }; } },
        "./experimentalFeatures.ts": madeUp,
    });
    assert.equal(runtime.render(() => useExperimentalFeature("first_trial")), true);
    assert.equal(runtime.render(() => useExperimentalFeature("other")), false);
    data = null;
    assert.equal(runtime.render(() => useExperimentalFeature("first_trial")), false);
    assert.deepEqual(read, ["ExperimentalFeatures", "ExperimentalFeatures", "ExperimentalFeatures"]);
});

// The UI and the core list the same experimental features, in the same order (the Python backend's
// third list went with it in 0.6.0).
test("the UI's experimental features are the core's", async () => {
    const { readFileSync } = await import("node:fs");
    const schema = readFileSync(new URL("../../../native/core/src/config/schema.rs", import.meta.url), "utf8");
    const listed = schema.match(/pub const EXPERIMENTAL_FEATURE_IDS: &\[&str\] = &\[([^\]]*)\];/);
    assert.ok(listed, "the core's list is where it was");
    const core = [...listed[1].matchAll(/"(\w+)"/g)].map(match => match[1]);
    assert.deepEqual(features.EXPERIMENTAL_FEATURES.map(feature => feature.id), core);
    assert.ok(core.includes("avatar_parameters"), "#382 is an experimental feature");
    assert.ok(core.includes("saved_phrases"), "#445 is an experimental feature");
    assert.ok(core.includes("talk_ai_proxy"), "#1563 is an experimental feature");
});
