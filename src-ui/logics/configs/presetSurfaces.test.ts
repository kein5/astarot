import assert from "node:assert/strict";
import { test } from "vitest";
import { readFileSync } from "node:fs";
import { configuredProviders, environmentSections, hasSavedKey, surfacedPages } from "./presetSurfaces.ts";
import { TUCKED_TABS, isSpecificPick, isTabShown, isTabTucked } from "./usagePresets.ts";

// #1570 (★1 (a), ★4 (a) of docs/design/information-architecture/usage-presets-review-2026-11-30.md, 3.4):
// what the user set up stays in sight whatever the purposes; nothing here changes a setting.

test("Advanced and Experimental are behind 「ほかのページ」 only while specific purposes are picked", () => {
    assert.deepEqual([...TUCKED_TABS], ["advanced_settings", "experimental_features"]);
    for (const picked of [["translation"], ["nonverbal", "voice_changer"], ["accessibility"]]) {
        assert.equal(isSpecificPick(picked), true);
        for (const tab of TUCKED_TABS) {
            assert.equal(isTabTucked(picked, tab), true, `${picked}: ${tab}`);
            assert.equal(isTabShown(picked, tab), false, `${picked}: ${tab}`);
            assert.equal(isTabShown(picked, tab, true), true, "kept: open, set up or shown by 「ほかのページ」");
        }
        // The other pages every purpose shows stay in the menu (★7 (a): Talk AI among them).
        for (const tab of ["updater", "about_vrct", "appearance", "hotkeys", "talk_ai"]) assert.equal(isTabShown(picked, tab), true, `${picked}: ${tab}`);
    }
    for (const picked of [["all"], null]) {
        assert.equal(isSpecificPick(picked), false);
        for (const tab of TUCKED_TABS) assert.deepEqual([isTabTucked(picked, tab), isTabShown(picked, tab)], [false, true], `${picked}: ${tab}`);
    }
});

test("a page holding a setting the user turned on or changed stays in the menu", () => {
    assert.deepEqual(surfacedPages({}), [], "nothing known: nothing set up");
    const defaults = { websocket: false, obsBrowserSource: false, autoExportLogs: false, oscIpAddress: "127.0.0.1", oscPort: 9000,
        oscQuery: true, rvcBlockMs: 0, experimentalFeatures: { saved_phrases: false }, vrPanel: false };
    assert.deepEqual(surfacedPages(defaults), [], "the defaults are not set up");
    for (const changed of [{ websocket: true }, { obsBrowserSource: true }, { autoExportLogs: true }, { oscIpAddress: "192.168.1.20" },
        { oscPort: 9001 }, { oscQuery: false }, { rvcBlockMs: 60 }]) {
        assert.deepEqual(surfacedPages({ ...defaults, ...changed }), ["advanced_settings"], JSON.stringify(changed));
    }
    assert.deepEqual(surfacedPages({ ...defaults, experimentalFeatures: { saved_phrases: true } }), ["experimental_features"]);
    // The VR UI is on the VR page since it left the experimental features (#1077, decision 9 (a)):
    // turned on, it keeps that page in the menu, also for the purposes without VR.
    assert.deepEqual(surfacedPages({ ...defaults, vrPanel: true }), ["vr"]);
    assert.equal(isTabShown(["voice_changer"], "vr"), false, "the voice changer alone leaves the VR page out");
    assert.deepEqual(surfacedPages({ ...defaults, websocket: true, vrPanel: true, experimentalFeatures: { saved_phrases: true } }),
        ["vr", "advanced_settings", "experimental_features"], "in the menu's order");
    // A value that has not arrived (null, "") is not a change.
    assert.deepEqual(surfacedPages({ ...defaults, oscIpAddress: "", oscPort: null, rvcBlockMs: undefined }), []);
});

test("an API's form stays in sight with a saved key or while its engine is chosen", () => {
    for (const value of ["key", " key "]) assert.equal(hasSavedKey(value), true);
    for (const value of ["", "   ", null, undefined, 1, {}]) assert.equal(hasSavedKey(value), false, String(value));
    const keys = { deepl: "deepl-key", gemini: "", openai: null, groq: "  " };
    assert.deepEqual(configuredProviders(keys), ["deepl"]);
    assert.deepEqual(configuredProviders(keys, ["groq", "not_a_provider"]), ["deepl", "groq"], "in the order of the keys");
});

test("each environment's sections are in sight where the app is used, and wherever their overlay is on", () => {
    const off = { smallLog: false, largeLog: false, desktop: false, hexagram: false };
    assert.deepEqual(environmentSections("both", off), { vr: true, desktop: true, hexagram: true });
    assert.deepEqual(environmentSections("vr", off), { vr: true, desktop: false, hexagram: false });
    assert.deepEqual(environmentSections("desktop", off), { vr: false, desktop: true, hexagram: true });
    // An overlay that is on keeps its section, so it can be turned off where it is set.
    assert.deepEqual(environmentSections("desktop", { ...off, smallLog: true }).vr, true);
    assert.deepEqual(environmentSections("desktop", { ...off, largeLog: true }).vr, true);
    assert.deepEqual(environmentSections("vr", { ...off, desktop: true }), { vr: true, desktop: true, hexagram: false });
    assert.deepEqual(environmentSections("vr", { ...off, hexagram: true }), { vr: true, desktop: false, hexagram: true });
});

test("the helpers only read: they import no store, hook or request", () => {
    const source = readFileSync(new URL("./presetSurfaces.ts", import.meta.url), "utf8");
    const imports = [...source.matchAll(/^import .* from "([^"]+)";$/gm)].map(match => match[1]);
    assert.deepEqual(imports, ["./usagePresets.ts"]);
});
