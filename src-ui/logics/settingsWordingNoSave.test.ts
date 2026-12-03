import assert from "node:assert/strict";
import { test } from "vitest";
import { branchAt, readLocale } from "./test/locales.ts";
import type { LocaleBranch } from "./test/locales.ts";

// Every setting saves by itself (#1111): what the app asks the user to do about a setting does not
// ask them to save it, or to save or discard it (#1266, C-2). A key or a secret is still saved on its
// own, and a failed save can still say so; those lists are not read here. The voice pages' texts are
// read whole (voice_ui), not only their errors, since a notice there asked to save or discard (#1787).
const ASKING = ["main_page.switch_blocked", "realtime_toggle", "voice_ui", "speech_servers.errors", "common_warning"];
const SAVE = { en: /\b(?:save|discard|unsaved)\b/i, ja: /保存して|保存し、|保存し直|保存するか|破棄|未保存/ };
// The notice #1787 found, which the patterns still catch.
const FOUND = { en: "Save or discard the direct input settings before starting.", ja: "直接入力の設定を保存するか、変更を破棄してから開始してください。" };
// The buttons and the leave dialog of the save bar the voice pages had before #1111. Only the kit's
// samples (kit_catalog, kit_lab) show them, and save_route nothing; whether they go is decided apart
// (#1787). Each must still have a text, so the list shrinks when one goes.
const OLD_SAVE_BAR = ["voice_ui.save_route", "voice_ui.save_changes", "voice_ui.discard", "voice_ui.leave_title", "voice_ui.leave_hint", "voice_ui.discard_leave"];
const strings = (branch: LocaleBranch, path: string): [string, string][] => Object.entries(branch).flatMap(([key, value]) =>
    typeof value === "string" ? [[`${path}.${key}`, value] as [string, string]] : value && typeof value === "object" ? strings(value as LocaleBranch, `${path}.${key}`) : []);

for (const language of ["en", "ja"] as const) test(`${language}: what the app asks of a setting does not ask to save or discard it`, () => {
    assert.match(FOUND[language], SAVE[language]);
    const locale = readLocale(language);
    const texts = ASKING.flatMap(path => strings(branchAt(locale, path), path));
    for (const key of OLD_SAVE_BAR) assert.ok(texts.some(([path]) => path === key), `${key} is gone; take it off OLD_SAVE_BAR`);
    const asks = texts.filter(([key]) => !OLD_SAVE_BAR.includes(key))
        // A save that could not be confirmed, or failed, is about the save itself.
        .filter(([key]) => !/save_unconfirmed|settings_invalid|config_save_failed/.test(key));
    assert.ok(asks.length > 50);
    assert.deepEqual(asks.filter(([, text]) => SAVE[language].test(text)).map(([key]) => key), []);
});
