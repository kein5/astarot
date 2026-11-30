import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { loadBridgeStore, flush } from "../test/bridgeHarness.ts";
import { loadModule, unchecked } from "../test/hookHarness.ts";
import { receiverOf } from "../state/domainReceivers.ts";

// The main page's parts take their own answers (#1326): the receivers their modules register,
// called as the receive routes call them, with the value and the endpoint.
test("the translators that can be used are marked so, in the order the list has", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const translators = [{ id: "CTranslate2", label: "local", is_available: false }, { id: "DeepL_API", label: "DeepL API", is_available: true }];
    const subject = await loadModule<typeof import("./useLanguageSettings.ts")>(new URL("./useLanguageSettings.ts", import.meta.url), runtime, {
        "@store": stores, "@ui_configs": { translator_status: translators },
        "./languageMutations": { canChangeLanguageSettings: () => true, createLanguageRequestId: () => "test" },
    });
    receiverOf(runtime.store, "/run/translation_engines")?.receive(["CTranslate2"], "/run/translation_engines");
    assert.deepEqual(runtime.store.get(stores.Atom_TranslationEngines), { state: "ok", data: [
        { id: "CTranslate2", label: "local", is_available: true }, { id: "DeepL_API", label: "DeepL API", is_available: false }] });
    const targets = { 1: { 1: { language: "English", country: "US", enable: true } } };
    receiverOf(runtime.store, "/run/selected_target_languages")?.receive(targets, "/run/selected_target_languages");
    assert.deepEqual(runtime.store.get(stores.Atom_SelectedTargetLanguages), { state: "ok", data: targets });
    assert.equal(receiverOf(runtime.store, "/get/data/selectable_translation_engines")?.handler, runtime.render(subject.useLanguageSettings).updateTranslatorAvailability);
});

test("the window is not put back on top without its handle, and the switch puts it on top and saves it", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const { runtime, stores } = await loadBridgeStore();
    const sent: string[] = [];
    const subject = await loadModule<typeof import("./useMainFunction.ts")>(new URL("./useMainFunction.ts", import.meta.url), runtime, {
        "@store": stores, "@useStdoutToPython": { useStdoutToPython: () => ({ asyncStdoutToPython: (endpoint: string) => { sent.push(endpoint); } }) },
    });
    stores.windowContext.appWindow = undefined;
    receiverOf(runtime.store, "/get/data/foreground")?.receive(true, "/get/data/foreground");
    await flush();
    assert.deepEqual(runtime.store.get(stores.Atom_ForegroundStatus), { state: "ok", data: false });
    assert.equal(String(errors.mock.calls[0]?.[0]), "TypeError: This window's handle is not set");
    const onTop: boolean[] = [];
    stores.windowContext.appWindow = unchecked({ setAlwaysOnTop: async (on: boolean) => { onTop.push(on); } });
    await runtime.render(subject.useMainFunction).toggleForeground();
    assert.deepEqual([onTop, sent, runtime.store.get(stores.Atom_ForegroundStatus)], [[true], ["/set/enable/foreground"], { state: "ok", data: true }]);
});
