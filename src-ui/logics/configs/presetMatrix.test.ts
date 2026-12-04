import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import {
    ALWAYS_SHOWN_TABS, MAIN_SWITCHES, TUCKED_TABS, USAGE_ENVIRONMENTS, USAGE_PRESET_IDS,
    isSwitchShown, isTabShown, isTabTucked, pickedPresets, togglePreset,
} from "./usagePresets.ts";
import { SETTINGS_MENU_TABS } from "./settingsMenu.ts";
import { EVERYTHING_SCOPE, presetScope, surfacedPages } from "./presetSurfaces.ts";
import { setupFocus } from "../setup/setupUses.ts";
import { BOTH_SOURCES, setupSources } from "../setup/firstRunSetup.ts";

// #1573: every combination of the two axes (#1569 to #1572; docs/design/information-architecture/
// usage-presets-review-2026-11-30.md, decisions ★1 to ★7) agrees with itself: the switches, the
// menu's pages, what the pages fold and what the first-run setup prepares.

const SPECIFIC = USAGE_PRESET_IDS.filter(id => id !== "all");
// Every non-empty set of specific purposes, in the table's order, then "all" and not known.
const COMBINATIONS: (string[] | null)[] = [
    ...Array.from({ length: (1 << SPECIFIC.length) - 1 }, (_, bits) => SPECIFIC.filter((_, index) => ((bits + 1) >> index) & 1)),
    ["all"], null,
];
// The page each switch is set on.
const PAGE_OF: Readonly<Record<string, string>> = {
    translation: "translation", transcription_send: "transcription", transcription_receive: "transcription", ocr: "ocr", tts: "tts", rvc: "rvc",
};
const HEARS = ["transcription_send", "transcription_receive", "rvc"];
const label = (picked: string[] | null, environment = "") => `${JSON.stringify(picked)} ${environment}`.trim();

test("there are 15 sets of specific purposes, then Everything and not known", () => {
    assert.equal(COMBINATIONS.length, 17);
    assert.equal(new Set(COMBINATIONS.map(item => JSON.stringify(item))).size, 17);
});

test("no combination shows a switch without its page, or a microphone or the speaker without the Device page", () => {
    assert.deepEqual(Object.keys(PAGE_OF), [...MAIN_SWITCHES]);
    for (const picked of COMBINATIONS) {
        const shown = MAIN_SWITCHES.filter(id => isSwitchShown(picked, id));
        for (const id of shown) assert.ok(isTabShown(picked, PAGE_OF[id]), `${label(picked)}: ${id} without ${PAGE_OF[id]}`);
        if (shown.some(id => HEARS.includes(id))) assert.ok(isTabShown(picked, "device"), `${label(picked)}: no device`);
        // Something is always shown: a picked purpose shows at least one switch.
        assert.ok(shown.length > 0, label(picked));
    }
});

test("several purposes show the union of what each shows, and Everything and not known show everything", () => {
    for (const picked of COMBINATIONS) {
        if (picked === null || picked.includes("all")) {
            assert.deepEqual(MAIN_SWITCHES.filter(id => isSwitchShown(picked, id)), [...MAIN_SWITCHES], label(picked));
            assert.deepEqual(SETTINGS_MENU_TABS.filter(tab => isTabShown(picked, tab)), [...SETTINGS_MENU_TABS], label(picked));
            continue;
        }
        for (const id of MAIN_SWITCHES) assert.equal(isSwitchShown(picked, id), picked.some(one => isSwitchShown([one], id)), `${label(picked)}: ${id}`);
        for (const tab of SETTINGS_MENU_TABS) assert.equal(isTabShown(picked, tab), picked.some(one => isTabShown([one], tab)), `${label(picked)}: ${tab}`);
    }
});

test("every page every purpose shows stays, Advanced and Experimental are tucked only for specific purposes, and Talk AI stays in every case", () => {
    for (const picked of COMBINATIONS) {
        const specific = picked !== null && !picked.includes("all");
        for (const tab of ALWAYS_SHOWN_TABS) {
            if (TUCKED_TABS.includes(tab)) {
                assert.equal(isTabTucked(picked, tab), specific, `${label(picked)}: ${tab}`);
                assert.equal(isTabShown(picked, tab), !specific, `${label(picked)}: ${tab}`);
            } else {
                assert.ok(isTabShown(picked, tab), `${label(picked)}: ${tab}`);
            }
        }
        assert.ok(isTabShown(picked, "talk_ai"), label(picked));
        // A page open now, set up or shown by 「ほかのページ」, is in the menu whatever is picked.
        for (const tab of SETTINGS_MENU_TABS) assert.ok(isTabShown(picked, tab, true), `${label(picked)}: ${tab}`);
    }
});

test("a switch that is on, or a set-up page, is never hidden by any combination", () => {
    for (const picked of COMBINATIONS) {
        for (const id of MAIN_SWITCHES) assert.ok(isSwitchShown(picked, id, true), `${label(picked)}: ${id}`);
    }
    // What keeps a page in sight does not depend on the purposes: the tucked pages, and the VR page
    // while the VR UI is on (#1077, decision 9 (a)).
    assert.deepEqual(surfacedPages({ websocket: true, experimentalFeatures: { saved_phrases: true }, vrPanel: true }), ["vr", ...TUCKED_TABS]);
});

test("what the pages fold follows the switches each combination shows, and the environment", () => {
    for (const picked of COMBINATIONS) {
        for (const environment of USAGE_ENVIRONMENTS) {
            const scope = presetScope(picked, environment, {});
            if (picked === null || picked.includes("all")) {
                assert.equal(scope, EVERYTHING_SCOPE, label(picked, environment));
                continue;
            }
            const shown = (id: string) => isSwitchShown(picked, id);
            assert.equal(scope.micRecognition, shown("transcription_send"), label(picked, environment));
            assert.equal(scope.listening, shown("transcription_receive"), label(picked, environment));
            assert.equal(scope.microphone, shown("transcription_send") || shown("rvc"), label(picked, environment));
            assert.equal(scope.accessibility, picked.includes("accessibility"), label(picked, environment));
            assert.deepEqual([scope.vr, scope.desktop, scope.hexagram], [environment !== "desktop", environment !== "vr", environment !== "vr"], label(picked, environment));
            // A switch that is on keeps its parts; an overlay that is on keeps its environment's.
            const on = presetScope(picked, environment, { transcriptionSend: true, transcriptionReceive: true, rvc: true, smallLog: true, desktop: true, hexagram: true });
            assert.deepEqual([on.micRecognition, on.listening, on.microphone, on.vr, on.desktop, on.hexagram], [true, true, true, true, true, true], label(picked, environment));
        }
    }
});

test("what the first-run setup prepares follows the switches each combination shows", () => {
    for (const picked of COMBINATIONS) {
        const focus = setupFocus(picked);
        const sources = setupSources(picked);
        const shown = (id: string) => isSwitchShown(picked, id);
        assert.equal(focus.recognition, shown("transcription_send") || shown("transcription_receive"), label(picked));
        assert.equal(focus.translation, shown("translation"), label(picked));
        assert.equal(focus.speech, shown("tts"), label(picked));
        assert.equal(focus.mic, shown("transcription_send") || shown("rvc"), label(picked));
        // The inputs prepared for: those shown, or both when neither is (setupSources).
        const either = shown("transcription_send") || shown("transcription_receive");
        assert.deepEqual(sources, either ? { mic: shown("transcription_send"), speaker: shown("transcription_receive") } : BOTH_SOURCES, label(picked));
    }
});

test("picking and unpicking from any combination keeps the canonical order, keeps Everything alone, and never leaves nothing", () => {
    for (const picked of COMBINATIONS) {
        for (const id of USAGE_PRESET_IDS) {
            const next = togglePreset(picked, id);
            assert.deepEqual(pickedPresets(next), next, `${label(picked)} + ${id}`);
            assert.ok(next.length > 0);
            if (next.includes("all")) assert.deepEqual(next, ["all"]);
        }
    }
});

// The presets of #554 (2026-11-30), as the review found them (2.1), and what the core maps each to
// (#1569, native/core/src/config/persistence.rs, FIRST_USAGE_PRESETS; ★5 (a)).
const FIRST_PRESETS: Readonly<Record<string, { switches: string[]; tabs: string[]; now: string[] }>> = {
    basic: { switches: ["translation", "transcription_send", "transcription_receive"], tabs: ["translation", "transcription", "vrchat", "vr", "device"], now: ["translation"] },
    nonverbal: { switches: ["translation", "transcription_receive", "tts", "ocr"], tabs: ["translation", "transcription", "vrchat", "vr", "tts", "ocr"], now: ["translation", "nonverbal"] },
    multilingual: { switches: ["translation", "transcription_send", "transcription_receive", "tts"], tabs: ["translation", "transcription", "vrchat", "vr", "tts"], now: ["translation", "nonverbal"] },
    voice_changer: { switches: ["rvc", "translation", "transcription_send"], tabs: ["rvc", "device", "vrchat", "translation"], now: ["translation", "voice_changer"] },
};

test("each preset of #554 maps to purposes that show every switch and page it showed", () => {
    for (const [id, { switches, tabs, now }] of Object.entries(FIRST_PRESETS)) {
        for (const switchId of switches) assert.ok(isSwitchShown(now, switchId), `${id}: ${switchId}`);
        for (const tab of tabs) assert.ok(isTabShown(now, tab), `${id}: ${tab}`);
    }
    // The same mapping the core keeps.
    const persistence = readFileSync(new URL("../../../native/core/src/config/persistence.rs", import.meta.url), "utf8");
    for (const [id, { now }] of Object.entries(FIRST_PRESETS)) {
        const row = persistence.match(new RegExp(`\\("${id}", &\\[([^\\]]*)\\]\\)`));
        assert.ok(row, id);
        const mapped = JSON.parse(`[${row[1]}]`) as string[];
        assert.deepEqual(USAGE_PRESET_IDS.filter(item => mapped.includes(item)), now, id);
    }
});
