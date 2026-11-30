import assert from "node:assert/strict";
import { test } from "vitest";
import { readFileSync } from "node:fs";
import {
    USAGE_PRESETS, USAGE_PRESET_IDS, USAGE_ENVIRONMENTS, MAIN_SWITCHES, ALWAYS_SHOWN_TABS,
    pickedPresets, pickedEnvironment, isSwitchShown, isTabShown, togglePreset, usagePresetLabelKey, usagePresetDescKey,
} from "./usagePresets.ts";
import { SETTINGS_MENU_TABS, isTabAvailable, visibleMenuGroups } from "./settingsMenu.ts";
import { FEATURE_SWITCHES } from "../catalog/index.ts";
import { localeAt, readLocale } from "../test/locales.ts";

const root = new URL("../../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");
const shown = (picked: string[], list: readonly string[], isShown: (picked: string[], id: string) => boolean) => list.filter(id => isShown(picked, id));

test("the presets are the ones the engine keeps, in the same order", () => {
    const schema = read("native/core/src/config/schema.rs");
    const match = schema.match(/pub const USAGE_PRESET_IDS: &\[&str\] = &(\[[^\]]*\]);/);
    assert.ok(match);
    const ids = JSON.parse(match[1]);
    assert.deepEqual([...USAGE_PRESET_IDS], ids);
    assert.match(schema, /\("USAGE_PRESETS", json!\(\["translation"\]\)\)/, "a new install starts with translation (#1569, ★6)");
});

test("the environments are the ones the engine keeps, and one not known counts as both", () => {
    const schema = read("native/core/src/config/schema.rs");
    const match = schema.match(/pub const USAGE_ENVIRONMENT_IDS: &\[&str\] = &(\[[^\]]*\]);/);
    assert.ok(match);
    assert.deepEqual([...USAGE_ENVIRONMENTS], JSON.parse(match[1]));
    assert.match(schema, /\("USAGE_ENVIRONMENT", json!\("both"\)\)/, "a new install starts with both");
    for (const environment of USAGE_ENVIRONMENTS) assert.equal(pickedEnvironment(environment), environment);
    for (const unknown of [null, undefined, "", "headset", ["vr"], 1]) assert.equal(pickedEnvironment(unknown), "both", String(unknown));
});

test("each preset names main switches and settings pages that exist", () => {
    // The main page draws the catalog's switches in its order (#1580), as the presets name them.
    const view = read("src-ui/views/app/main_page/sidebar_section/main_function_switch/MainFunctionSwitch.tsx");
    assert.match(view, /const switch_items: SwitchItem\[\] = FEATURE_SWITCHES\.map\(feature => \(\{\s*switch_id: feature\.id,/, "the rows are the catalog's");
    assert.deepEqual([...MAIN_SWITCHES], FEATURE_SWITCHES.map(feature => feature.id), "the switches in the main page's order");
    for (const preset of USAGE_PRESETS) {
        for (const id of preset.switches) assert.ok(MAIN_SWITCHES.includes(id), `${preset.id}: ${id}`);
        for (const tab of preset.tabs) assert.ok(SETTINGS_MENU_TABS.includes(tab), `${preset.id}: ${tab}`);
    }
    for (const tab of ALWAYS_SHOWN_TABS) assert.ok(SETTINGS_MENU_TABS.includes(tab), tab);
});

test("the table follows the design: what each purpose shows", () => {
    // docs/design/information-architecture/usage-presets-review-2026-11-30.md, 3.3 (★3 (a)).
    // The switches in the main page's order, the pages in the menu's.
    const expected = {
        translation: [["translation", "transcription_send", "transcription_receive"], ["translation", "transcription", "vrchat", "vr", "device"]],
        nonverbal: [["transcription_receive", "ocr", "tts"], ["transcription", "vrchat", "vr", "device", "tts", "ocr"]],
        voice_changer: [["rvc"], ["device", "rvc"]],
        accessibility: [["transcription_receive", "ocr"], ["transcription", "vr", "device", "ocr"]],
        all: [[...MAIN_SWITCHES], [...SETTINGS_MENU_TABS]],
    };
    assert.deepEqual(Object.keys(expected), [...USAGE_PRESET_IDS]);
    for (const [id, [switches, tabs]] of Object.entries(expected)) {
        assert.deepEqual(shown([id], MAIN_SWITCHES, (picked, item) => isSwitchShown(picked, item)), switches, id);
        assert.deepEqual(shown([id], SETTINGS_MENU_TABS, (picked, item) => isTabShown(picked, item)).filter(tab => !ALWAYS_SHOWN_TABS.includes(tab)),
            SETTINGS_MENU_TABS.filter(tab => tabs.includes(tab) && !ALWAYS_SHOWN_TABS.includes(tab)), id);
    }
    // Design, hotkeys and the app's own pages are in every preset.
    // In the menu's order (the catalog, #1333).
    assert.deepEqual([...ALWAYS_SHOWN_TABS], ["talk_ai", "saved_phrases", "appearance", "hotkeys", "updater", "advanced_settings", "experimental_features", "about_vrct"]);
});

// #1539 (U-26): Talk AI is shown for every preset, at the end of the conversation's group, and the
// saved phrases (#445) follow it there while their experimental feature is on (decided on
// 2026-11-30, ★2 (b)). No preset leaves either alone under "Voice and reading", as the translation
// preset did. The menu as the sidebar makes it, with the experimental features off as they start
// and with the saved phrases turned on.
test("Talk AI and the saved phrases end the conversation's group with every preset and are never alone under Voice and reading", () => {
    const menu = (picked: string[], phrases = false) =>
        visibleMenuGroups(tab => isTabAvailable(tab, feature => phrases && feature === "saved_phrases") && isTabShown(picked, tab));
    for (const phrases of [false, true]) {
        const end = phrases ? ["talk_ai", "saved_phrases"] : ["talk_ai"];
        for (const id of USAGE_PRESET_IDS) {
            const groups = menu([id], phrases);
            const conversation = groups.find(group => group.id === "conversation")?.tabs ?? [];
            assert.deepEqual(conversation.slice(-end.length), end, `${id}, saved phrases ${phrases ? "on" : "off"}`);
            assert.ok(!groups.some(group => group.id !== "conversation" && end.some(tab => group.tabs.includes(tab))), id);
            assert.ok(groups.every(group => group.tabs.length > 0), id);
        }
        assert.deepEqual(menu(["translation"], phrases).map(group => group.id), ["conversation", "comfort", "app"],
            "with translation, the voice and reading group has no page and is left out");
        // With the voice changer alone, Talk AI (and the saved phrases) are the only pages under
        // "Conversation", a heading that names what they are.
        assert.deepEqual(menu(["voice_changer"], phrases).find(group => group.id === "conversation")?.tabs, end);
    }
});

test("no purpose shows a switch without its settings page, and each that hears has the device page", () => {
    // The gaps the review found in the presets of #554 (2.4): a switch whose page was hidden, and a
    // microphone or Listening without the device page, where their devices are chosen.
    const pageOf: Readonly<Record<string, string>> = {
        translation: "translation", transcription_send: "transcription", transcription_receive: "transcription",
        ocr: "ocr", tts: "tts", rvc: "rvc",
    };
    assert.deepEqual(Object.keys(pageOf), [...MAIN_SWITCHES]);
    for (const preset of USAGE_PRESETS) {
        for (const id of preset.switches) assert.ok(preset.tabs.includes(pageOf[id]), `${preset.id}: ${id}`);
        const hears = ["transcription_send", "transcription_receive", "rvc"].some(id => preset.switches.includes(id));
        if (hears) assert.ok(preset.tabs.includes("device"), preset.id);
    }
});

test("several presets show what any of them shows (Q-09)", () => {
    assert.deepEqual(shown(["nonverbal", "voice_changer"], MAIN_SWITCHES, (picked, item) => isSwitchShown(picked, item)),
        ["transcription_receive", "ocr", "tts", "rvc"]);
    assert.deepEqual(shown(["translation", "nonverbal"], MAIN_SWITCHES, (picked, item) => isSwitchShown(picked, item)),
        ["translation", "transcription_send", "transcription_receive", "ocr", "tts"]);
    assert.ok(isTabShown(["translation", "voice_changer"], "rvc"));
    assert.ok(!isTabShown(["translation"], "rvc"));
});

test("nothing that runs is hidden, and nothing is hidden before the presets are known", () => {
    assert.equal(isSwitchShown(["translation"], "rvc"), false);
    assert.equal(isSwitchShown(["translation"], "rvc", true), true, "a switch that is on or changing stays in sight");
    assert.equal(isTabShown(["translation"], "tts", true), true, "the page open now stays in the menu");
    // The presets of #554 that no purpose took over are not known here any more: the core maps a
    // saved one when it loads the file (#1569).
    for (const unknown of [null, undefined, "translation", [], ["a_later_one"], ["basic", "multilingual"], { translation: true }]) {
        assert.equal(pickedPresets(unknown), null);
        assert.equal(isSwitchShown(pickedPresets(unknown), "rvc"), true);
        assert.equal(isTabShown(pickedPresets(unknown), "ocr"), true);
    }
    assert.deepEqual(pickedPresets(["accessibility", "a_later_one", "translation"]), ["translation", "accessibility"]);
    assert.deepEqual(pickedPresets(["translation", "all"]), ["all"], "a saved mix of specific and all collapses to all (#1107)");
});

test("picking and unpicking keeps the table's order, keeps all mutually exclusive with specific uses, and never leaves nothing picked", () => {
    assert.deepEqual(togglePreset(["translation"], "voice_changer"), ["translation", "voice_changer"]);
    assert.deepEqual(togglePreset(["voice_changer"], "translation"), ["translation", "voice_changer"]);
    assert.deepEqual(togglePreset(["translation", "voice_changer"], "translation"), ["voice_changer"]);
    assert.deepEqual(togglePreset(["translation"], "translation"), ["translation"], "the last one stays picked");
    // "all" and specific presets are mutually exclusive in both directions (#1107).
    assert.deepEqual(togglePreset(["all"], "translation"), ["translation"], "picking a specific use leaves show-all mode");
    assert.deepEqual(togglePreset(null, "translation"), ["translation"], "unknown counts as show-all, so picking a specific use leaves it");
    assert.deepEqual(togglePreset(["translation"], "all"), ["all"], "picking all clears a specific use");
    assert.deepEqual(togglePreset(["translation", "voice_changer"], "all"), ["all"], "picking all clears every specific use");
    assert.deepEqual(togglePreset(["all"], "all"), ["all"], "all stays picked when it is the only choice");
    assert.deepEqual(togglePreset(["translation", "all"], "translation"), ["translation"], "mixed state resolves to the chosen specific use");
});

test("every preset has a name and a description in both languages", () => {
    for (const language of ["en", "ja"]) {
        const strings = readLocale(language);
        const lookup = (key: string) => localeAt(strings, key);
        for (const id of USAGE_PRESET_IDS) {
            assert.equal(typeof lookup(usagePresetLabelKey(id)), "string", `${language}: ${id}`);
            assert.equal(typeof lookup(usagePresetDescKey(id)), "string", `${language}: ${id}`);
        }
    }
});

test("an id that is not a preset changes nothing, and with the presets not known all stays picked", () => {
    assert.deepEqual(togglePreset(null, "no_such_preset"), ["all"]);
    assert.deepEqual(togglePreset(["translation"], "no_such_preset"), ["translation"]);
});
