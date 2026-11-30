import assert from "node:assert/strict";
import { test } from "vitest";
import { localeAt, readLocale } from "../test/locales.ts";
import type { LocaleTree } from "../test/locales.ts";
import { DECLARED_SETTINGS, SETTINGS_PAGE_IDS } from "./index.ts";

// The settings the settings search finds (settings.ts, #1336) against the texts their keys name
// (locales/en.yml and ja.yml). Where each leads on its page, and that every setting a page shows is
// declared, are checked with the search (useConfigSearch.test.ts).

const locales = { en: readLocale("en"), ja: readLocale("ja") };
const texts = (value: LocaleTree | undefined): string[] => value === undefined ? [] : typeof value === "string" ? [value] : Object.values(value).flatMap(texts);

test("every key a setting names has its texts in both languages", () => {
    for (const setting of DECLARED_SETTINGS) {
        for (const [language, locale] of Object.entries(locales)) {
            assert.equal(typeof localeAt(locale, setting.label), "string", `${language} ${setting.label}`);
            if (setting.desc) assert.equal(typeof localeAt(locale, setting.desc), "string", `${language} ${setting.desc}`);
            for (const key of setting.texts) assert.ok(texts(localeAt(locale, key)).length > 0, `${language} ${key}`);
            for (const keys of Object.values(setting.values ?? {}))
                for (const key of keys) assert.equal(typeof localeAt(locale, key), "string", `${language} ${key}`);
        }
    }
});

test("each setting is on a page of the menu, once, and one it is shown under is on its page", () => {
    const seen = new Set<string>();
    for (const setting of DECLARED_SETTINGS) {
        assert.ok(SETTINGS_PAGE_IDS.includes(setting.page), setting.label);
        const key = `${setting.page} ${setting.label}`;
        assert.ok(!seen.has(key), `${key} is declared twice`);
        seen.add(key);
        if (setting.under) assert.ok(DECLARED_SETTINGS.some(other => other.id === setting.under && other.page === setting.page), `${setting.label} under ${setting.under}`);
    }
});

test("a setting with a group of texts is found by the group, and one named by a text by that text and its description", () => {
    const byLabel = (label: string) => DECLARED_SETTINGS.find(setting => setting.label === label);
    // A group: its label and description are two of its texts.
    assert.deepEqual(byLabel("config_page.device.mic_host_device.label"), { id: "mic_host_device", page: "device",
        label: "config_page.device.mic_host_device.label", desc: "config_page.device.mic_host_device.desc", texts: ["config_page.device.mic_host_device"] });
    // A group without a description, and one whose description is the automatic one.
    assert.equal(byLabel("config_page.translation.translation_compute_device.label")?.desc, null);
    assert.equal(byLabel("config_page.device.mic_dynamic_energy_threshold.label")?.desc, "config_page.device.mic_dynamic_energy_threshold.desc_for_automatic");
    // A heading, with its section's description.
    assert.deepEqual(byLabel("config_page.ocr.section_title"), { id: "section_title", page: "ocr", label: "config_page.ocr.section_title",
        desc: "config_page.ocr.section_desc", texts: ["config_page.ocr.section_title", "config_page.ocr.section_desc"] });
    // A text of the old 「その他」 page, on the page that draws it now, and a part of a larger setting
    // that leads to it.
    assert.deepEqual([byLabel("config_page.others.vrc_mic_mute_sync.label")?.page, byLabel("config_page.vr.x_position")?.id], ["vrchat", "vr_overlay"]);
    // The hexagram's edge and monitor are shown under its switch (#355).
    assert.equal(byLabel("config_page.appearance.tray_companion_edge.label")?.under, "tray_companion_hexagram");
});
