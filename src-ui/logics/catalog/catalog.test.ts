import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { localeAt, readLocale } from "../test/locales.ts";
import {
    FEATURE_SWITCHES, FEATURE_SWITCH_IDS, SETTINGS_PAGES, SETTINGS_PAGE_GROUPS, SETTINGS_PAGE_IDS,
    featureHotkeyLabel, featureLabelKey, featureOfHotkey, featureSwitch, isFeatureSwitchId,
    isSettingsPageId, settingsPageLabelKey,
} from "./index.ts";

// The catalog (#1333) against what it is declared for: the core's lists, read from its sources, and
// the texts (locales/en.yml and ja.yml) its keys name. The kinds of model are the core's alone: it
// sends them with the catalog (#1579), and the contract test holds the codec to its answer.

const source = (path: string) => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");
const locales = { en: readLocale("en"), ja: readLocale("ja") };
const hasText = (key: string) => Object.values(locales).every(locale => typeof localeAt(locale, key) === "string");

test("the switches are the core's, in the main window's order, each with its name and its hotkey's", () => {
    const readiness = source("native/core/src/controller/readiness.rs");
    const core = [...(readiness.match(/pub const ALL: \[Feature; 6\] =\s*\[([^\]]*)\]/)?.[1] ?? "").matchAll(/Feature::(\w+)/g)]
        .map(([, name]) => name.replace(/(?<=.)([A-Z])/g, "_$1").toLowerCase());
    assert.deepEqual(FEATURE_SWITCH_IDS, core);
    assert.deepEqual(FEATURE_SWITCH_IDS, ["translation", "transcription_send", "transcription_receive", "ocr", "tts", "rvc"]);
    for (const feature of FEATURE_SWITCHES) {
        assert.ok(hasText(featureLabelKey(feature.id)), feature.id);
        assert.equal(featureSwitch(feature.id), feature);
        assert.ok(isFeatureSwitchId(feature.id));
        if (!feature.hotkey) continue;
        const label = featureHotkeyLabel(feature.hotkey, feature.id);
        assert.ok(hasText(label.key), label.key);
        for (const locale of Object.values(locales))
            assert.match(String(localeAt(locale, label.key)), new RegExp(`\\{\\{${label.name}\\}\\}`), label.key);
        assert.equal(featureOfHotkey(feature.hotkey.id), feature);
    }
    assert.equal(isFeatureSwitchId("toggle_translation"), false);
    assert.equal(featureOfHotkey("stop_voice"), undefined);
    assert.throws(() => featureSwitch("listening" as never), /is not a feature switch/);
    // Every switch is one of the tray companion's, which the shell lists too.
    const shell = source("src-tauri/src/companion.rs");
    for (const feature of FEATURE_SWITCHES) assert.ok(shell.includes(`"toggle_${feature.companion}"`), feature.companion);
    assert.equal(new Set(FEATURE_SWITCHES.map(feature => feature.companion)).size, FEATURE_SWITCHES.length);
});

test("each settings page has its name, its group's heading and a group in the menu's order", () => {
    for (const page of SETTINGS_PAGES) {
        assert.ok(hasText(settingsPageLabelKey(page.id)), page.id);
        assert.ok(isSettingsPageId(page.id));
    }
    for (const group of SETTINGS_PAGE_GROUPS) assert.ok(hasText(`config_page.side_menu_groups.${group}`), group);
    // A group's pages are together: the menu draws each group once.
    const groups = SETTINGS_PAGES.map(page => page.group).filter((group, index, all) => index === 0 || all[index - 1] !== group);
    assert.deepEqual(groups, SETTINGS_PAGE_GROUPS);
    assert.equal(new Set(SETTINGS_PAGE_IDS).size, SETTINGS_PAGE_IDS.length);
    assert.equal(isSettingsPageId("others"), false);
    // The pages of the app itself are always there; a page that exists only with its experimental
    // feature is too while it exists.
    assert.ok(SETTINGS_PAGES.filter(page => page.group === "app").every(page => page.always));
    assert.ok(SETTINGS_PAGES.filter(page => "feature" in page).every(page => page.always));
});
