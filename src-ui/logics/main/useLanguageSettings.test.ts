import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { loadBridgeStore, flush } from "../test/bridgeHarness.ts";
import { hooks, loadModule, windowState } from "../test/hookHarness.ts";

// The language settings' writes (the tabs, your language, the target languages, the translator and
// the swap): each is sent once with its own request id, the window it came from and the settings it
// expects to change, and leaves the settings as they are until the core answers (languageMutations.ts).
const language = (name: string, country: string, enable = true) => ({ language: name, country, enable });
const YOUR = { 1: { 1: language("Japanese", "Japan") }, 2: { 1: language("English", "United States") } };
const TARGET = {
    1: { 1: language("English", "United States"), 2: language("Korean", "South Korea", false), 3: language("French", "France", false) },
    2: { 1: language("Japanese", "Japan"), 2: language("German", "Germany"), 3: language("Spanish", "Spain", false) },
};
const ENGINES = { 1: "CTranslate2", 2: "DeepL", 3: "Google" };

async function setup({ reject = false } = {}) {
    const { runtime, stores } = await loadBridgeStore();
    const sent: [string, unknown, unknown][] = [];
    let requests = 0;
    const subject = await loadModule<typeof import("./useLanguageSettings.ts")>(new URL("./useLanguageSettings.ts", import.meta.url), runtime, {
        "@store": stores, "@ui_configs": { translator_status: [] },
        "./languageMutations": { canChangeLanguageSettings: () => true, createLanguageRequestId: () => `request-${++requests}` },
        "../common/ipcClient.ts": { sendCommand: async (endpoint: string, value: unknown, options: { language?: unknown } = {}) => {
            sent.push([endpoint, value, options.language]);
            if (reject) throw new Error("not sent");
            return true;
        } },
    });
    stores.updateStore_SelectedPresetTabNumber("2");
    stores.updateStore_SelectedYourLanguages(YOUR);
    stores.updateStore_SelectedTargetLanguages(TARGET);
    stores.updateStore_SelectedTranslationEngines(ENGINES);
    const settings = () => runtime.render(subject.useLanguageSettings);
    // What the settings hold now: the writes do not change them.
    const held = () => [runtime.store.get(stores.Atom_SelectedPresetTabNumber).data, runtime.store.get(stores.Atom_SelectedYourLanguages).data,
        runtime.store.get(stores.Atom_SelectedTargetLanguages).data, runtime.store.get(stores.Atom_SelectedTranslationEngines).data];
    return { stores, settings, sent, held };
}

const expected = { tab: "2", your: YOUR, target: TARGET, selectedEngines: ENGINES };
const request = (requestId: string, source = "pc") => ({ requestId, source, expectedSnapshot: expected });

test("a tab, a translator and a swap are sent with the request's id, its window and what it expects to change", async () => {
    const s = await setup();
    assert.equal(s.settings().setSelectedPresetTabNumber("3"), "request-1");
    assert.equal(s.settings().setSelectedTranslationEngines("DeepL_API"), "request-2");
    assert.equal(s.settings().swapSelectedLanguages(), "request-3");
    assert.deepEqual(s.sent, [
        ["/set/data/selected_tab_no", "3", request("request-1")],
        // Only the selected tab's translator is sent: the core keeps the other tabs' as saved (AR-07).
        ["/set/data/selected_translation_engines", { 2: "DeepL_API" }, request("request-2")],
        ["/run/swap_your_language_and_target_language", undefined, request("request-3")],
    ]);
    assert.deepEqual(s.held(), ["2", YOUR, TARGET, ENGINES], "the settings wait for the core's answer");
});

test("a write from the VR panel says it came from there", async () => {
    const s = await setup();
    s.stores.windowContext.is_vr_panel = true;
    s.settings().setSelectedPresetTabNumber("1");
    assert.deepEqual(s.sent, [["/set/data/selected_tab_no", "1", request("request-1", "vr")]]);
});

test("a write that could not be sent is logged, and its id is still the caller's", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await setup({ reject: true });
    assert.equal(s.settings().swapSelectedLanguages(), "request-1");
    await flush();
    assert.equal(String(errors.mock.calls[0]?.[0]), "Error: not sent");
});

// A language write names only the tab and the slots it changes; the core keeps the other tabs and
// slots as they are saved, not as this window last saw them (AR-07 in docs/spec/atomicity.md).
test("your language is the selected tab's first, turned on, sent alone", async () => {
    const s = await setup();
    s.settings().setSelectedYourLanguages({ language: "Chinese Simplified", country: "China" });
    assert.deepEqual(s.sent[0]?.slice(0, 2), ["/set/data/selected_your_languages",
        { 2: { 1: language("Chinese Simplified", "China") } }]);
});

test("a target language sends its own slot of the selected tab alone, which stays on or off as it was", async () => {
    const s = await setup();
    s.settings().setSelectedTargetLanguages({ target_key: "3", language: "Italian", country: "Italy" });
    assert.deepEqual(s.sent[0]?.slice(0, 2), ["/set/data/selected_target_languages",
        { 2: { 3: language("Italian", "Italy", false) } }]);
});

test("target languages in order fill the selected tab's slots from the first and turn the rest off, keeping their languages", async () => {
    const s = await setup();
    s.settings().setTargetLanguagesInOrder([{ language: "French", country: "France" }, { language: "Korean", country: "South Korea" }]);
    assert.deepEqual(s.sent[0]?.slice(0, 2), ["/set/data/selected_target_languages",
        { 2: { 1: language("French", "France"), 2: language("Korean", "South Korea"), 3: language("Spanish", "Spain", false) } }]);
    s.settings().setTargetLanguagesInOrder([{ language: "French", country: "France" }]);
    assert.deepEqual(s.sent[1]?.[1], {
        2: { 1: language("French", "France"), 2: language("German", "Germany", false), 3: language("Spanish", "Spain", false) } });
    // None, or more than the three slots: nothing is sent.
    const many = ["English", "German", "French", "Korean"].map(name => ({ language: name, country: "" }));
    assert.equal(s.settings().setTargetLanguagesInOrder([]), undefined);
    assert.equal(s.settings().setTargetLanguagesInOrder(many), undefined);
    assert.equal(s.sent.length, 2);
});

test("adding turns on the second slot, then the third; removing turns off the third, then the second", async () => {
    const s = await setup();
    // Only the slot that turns is sent, in the selected tab.
    const tab = (slots: Record<string, ReturnType<typeof language>>) => ({ 2: slots });
    // The second slot is on: adding turns on the third, removing finds it off and turns off the second.
    s.settings().addTargetLanguage();
    s.settings().removeTargetLanguage();
    assert.deepEqual(s.sent.map(([endpoint, value]) => [endpoint, value]), [
        ["/set/data/selected_target_languages", tab({ 3: language("Spanish", "Spain") })],
        ["/set/data/selected_target_languages", tab({ 2: language("German", "Germany", false) })],
    ]);
    // Only the first on: adding turns on the second.
    s.stores.updateStore_SelectedTargetLanguages({ ...TARGET, 2: { ...TARGET[2], 2: language("German", "Germany", false) } });
    s.settings().addTargetLanguage();
    assert.deepEqual(s.sent[2]?.[1], tab({ 2: language("German", "Germany") }));
    // All three on: removing turns off the third.
    s.stores.updateStore_SelectedTargetLanguages({ ...TARGET, 2: { ...TARGET[2], 3: language("Spanish", "Spain") } });
    s.settings().removeTargetLanguage();
    assert.deepEqual(s.sent[3]?.[1], tab({ 3: language("Spanish", "Spain", false) }));
});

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
