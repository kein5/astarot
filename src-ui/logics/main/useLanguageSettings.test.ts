import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, windowState } from "../test/hookHarness.ts";

// #1327: a language write goes out through sendCommand with what the main window knows of it (its
// requestId becomes the line's request_id, ipcClient.ts), and the reads go out bare, each after its
// setting is marked as waiting.
test("a language write is sent with its language request, and the reads without one", async () => {
    const runtime = hooks(), sent: unknown[][] = [], waits: string[] = [];
    const setting = (name: string, data: unknown) => () => ({
        [`current${name}`]: { state: "ok", data }, [`update${name}`]: () => {}, [`pending${name}`]: () => { waits.push(name); },
    });
    const your = { 1: { 1: { language: "Japanese", country: "Japan", enable: true } } };
    const target = { 1: { 1: { language: "English", country: "United States", enable: true } } };
    const engines = { 1: "CTranslate2" };
    const module = await loadModule<typeof import("./useLanguageSettings.ts")>(new URL("./useLanguageSettings.ts", import.meta.url), runtime, {
        "@store": {
            ...windowState({ is_vr_panel: false }),
            useStore_LanguageMutation: () => ({ currentLanguageMutation: { data: { inFlight: null, isResyncing: false } } }),
            useStore_SelectedPresetTabNumber: setting("SelectedPresetTabNumber", "1"),
            useStore_SelectedYourLanguages: setting("SelectedYourLanguages", your),
            useStore_SelectedTargetLanguages: setting("SelectedTargetLanguages", target),
            useStore_TranslationEngines: setting("TranslationEngines", []),
            useStore_SelectedTranslationEngines: setting("SelectedTranslationEngines", engines),
            useStore_SelectableLanguageList: setting("SelectableLanguageList", []),
        },
        "@ui_configs": { translator_status: [] },
        "./languageMutations": { canChangeLanguageSettings: () => true, createLanguageRequestId: () => "language-1" },
        "../common/ipcClient.ts": { sendCommand: async (...args: unknown[]) => { sent.push(args); return true; } },
    });
    const settings = runtime.render(module.useLanguageSettings);
    assert.equal(settings.setSelectedPresetTabNumber("2"), "language-1");
    assert.deepEqual(sent, [["/set/data/selected_tab_no", "2", { language: { requestId: "language-1", source: "pc",
        expectedSnapshot: { tab: "1", your, target, selectedEngines: engines } } }]]);
    sent.length = 0;
    settings.refreshLanguageSettings();
    assert.deepEqual(sent, [["/get/data/selected_tab_no"], ["/get/data/selected_your_languages"], ["/get/data/selected_target_languages"],
        ["/get/data/selected_translation_engines"], ["/get/data/selectable_translation_engines"]]);
    assert.deepEqual(waits, ["SelectedPresetTabNumber", "SelectedYourLanguages", "SelectedTargetLanguages",
        "SelectedTranslationEngines", "TranslationEngines"]);
    runtime.unmount();
});
