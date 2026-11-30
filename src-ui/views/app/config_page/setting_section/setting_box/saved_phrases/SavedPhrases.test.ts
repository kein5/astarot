import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { hooks, loadModule, find, findIn, nodesIn, componentName, componentOf } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";

// What a slot gives the field's save logic (useSaveButtonLogic), as the page hands it over.
interface SaveOptions {
    variable: unknown;
    setFunction: (value: unknown, write: unknown) => Promise<unknown>;
    validate: (value: string) => string | null;
}

// #445: the saved phrases' page, with its slots' fields saving through the core's set of one slot.
// A refused pause or resume is what the main window answers when it cannot be reached.
async function setup(inSettingsWindow = false, refused = false) {
    const runtime = hooks(), calls: unknown[] = [], sets: unknown[] = [], writes: unknown[] = [], saves: SaveOptions[] = [];
    // The field's own save, as the save logic reports it.
    const state = { saveState: "saved" };
    const phrases = { saved_phrase_1: { text: "こんにちは" }, saved_phrase_2: { text: "" } };
    let answer: unknown = { status: 200, result: { ...phrases, saved_phrase_2: { text: "saved" } } };
    const { SavedPhrases } = await loadModule<typeof import("./SavedPhrases.tsx")>(new URL("./SavedPhrases.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, options?: Record<string, unknown>) => options ? `${key}:${JSON.stringify(options)}` : key }) },
        "@logics_configs": {
            useHotkeys: () => ({ currentHotkeys: { data: { saved_phrase_1: ["Ctrl", "1"] }, state: "ok" }, setHotkeys: async () => true }),
            useSavedPhrases: () => ({ currentSavedPhrases: { data: phrases, state: "ok" },
                setSavedPhrases: async (value: unknown, write?: unknown) => { sets.push(value); writes.push(write); return answer; } }),
            useSaveButtonLogic: (options: SaveOptions) => {
                saves.push(options);
                return { variable: options.variable, onChangeFunction() {}, saveFunction() {}, leaveFunction() {}, revert() {}, error: null, saveState: state.saveState };
            },
        },
        "../_components": { SectionLabelComponent: "heading" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_templates/Templates": { EntryWithSaveButtonContainer: "entry", HotkeysEntryContainer: "hotkey" },
        "../../../../../../logics/common/chatboxLength.ts": { CHATBOX_MAX_LENGTH: 144 },
        "../../../../../../logics/common/settingsWindow.ts": { isSettingsWindow: () => inSettingsWindow,
            showingHotkeysPage: async (shown: boolean) => {
                calls.push(["hotkeys page", shown]);
                if (refused) throw new Error("the main window did not answer");
            } },
    });
    const page = runtime.render(SavedPhrases);
    const slots = nodesIn(page).filter(node => componentName(node) === "SavedPhraseSlot");
    const slot = (index: number) => runtime.render(componentOf(slots[index]), slots[index].props);
    return { runtime, page, slots, slot, calls, sets, writes, saves, state, answer: (next: unknown) => { answer = next; } };
}

test("the page says once what a phrase does, that the hotkeys wait, and has the eight slots in order", async () => {
    const s = await setup();
    const lead = findIn(s.page, node => node.type === "lead");
    assert.equal(lead.props.text, "config_page.saved_phrases.lead");
    assert.equal(lead.props.details, "config_page.saved_phrases.lead_details:{\"max\":144}", "the chatbox's limit is said");
    const readout = findIn(s.page, node => node.type === "readout");
    assert.deepEqual([readout.props.live, readout.props.children.props.children], [false, "config_page.hotkeys.disabled_notice"]);
    assert.equal(findIn(s.page, node => node.type === "heading").props.label, "config_page.saved_phrases.section_label");
    assert.deepEqual(s.slots.map(node => node.props.id), Array.from({ length: 8 }, (_, index) => `saved_phrase_${index + 1}`));
    // Both rows of a slot are named by its number, so no two fields share a name.
    const first = s.slot(0);
    const entry = findIn(first, node => node.type === "entry");
    assert.deepEqual([entry.props.setting_id, entry.props.variable, entry.props.label],
        ["saved_phrase_1", "こんにちは", "config_page.saved_phrases.slot.label:{\"number\":1}"]);
    const hotkey = findIn(first, node => node.type === "hotkey");
    assert.deepEqual([hotkey.props.hotkey_id, hotkey.props.value, hotkey.props.label],
        ["saved_phrase_1", { saved_phrase_1: ["Ctrl", "1"] }, "config_page.saved_phrases.hotkey.label:{\"number\":1}"]);
    s.runtime.unmount();
});

test("a slot saves only its own phrase and keeps its own words from the core's answer", async () => {
    const s = await setup();
    s.slot(1);
    const options = s.saves.at(-1);
    assert.ok(options);
    assert.equal(options.variable, "");
    // The write the field gives goes on with the set, so the field alone says a refusal (#1328).
    const write = { errorPolicy: "inline" };
    assert.deepEqual(await options.setFunction("saved", write), { status: 200, result: "saved" });
    assert.deepEqual(s.sets, [{ saved_phrase_2: { text: "saved" } }]);
    assert.equal(s.writes[0], write);
    // A value that is not text is saved as an empty slot.
    await options.setFunction(null, write);
    assert.deepEqual(s.sets.at(-1), { saved_phrase_2: { text: "" } });
    s.sets.length = 1;
    // A refusal goes back to the field as it came, so the field says why under it.
    const refused = { status: 400, result: { error_code: "VALIDATION_CONFIG_VALUE_INVALID" } };
    s.answer(refused);
    assert.equal(await options.setFunction("x", write), refused);
    s.runtime.unmount();
});

test("a phrase the core would refuse is said under the field before it is sent", async () => {
    const s = await setup();
    s.slot(0);
    const options = s.saves.at(-1);
    assert.ok(options);
    assert.equal(options.validate("hello"), null);
    assert.equal(options.validate("x".repeat(501)), "config_page.saved_phrases.errors.too_long:{\"max\":500}");
    assert.equal(options.validate("a\tb"), "config_page.saved_phrases.errors.line_break:{\"max\":500}");
    s.runtime.unmount();
});

// The hotkeys wait while the page is shown, as on the Hotkeys page: in the settings window the main
// window pauses them until the page goes; in a page of the main window they wait while the
// settings are open, and the page asks nothing.
test("in the settings window the page pauses the hotkeys while it is shown", async () => {
    for (const inSettingsWindow of [true, false]) {
        const s = await setup(inSettingsWindow);
        await Promise.resolve();
        assert.deepEqual(s.calls, inSettingsWindow ? [["hotkeys page", true]] : []);
        s.runtime.unmount();
        await Promise.resolve();
        assert.deepEqual(s.calls, inSettingsWindow ? [["hotkeys page", true], ["hotkeys page", false]] : []);
    }
});

test("no slot is drawn twice and every slot has a phrase field and a hotkey", async () => {
    const s = await setup();
    for (let index = 0; index < s.slots.length; index++) {
        const tree = s.slot(index);
        assert.ok(find(tree, (node: TreeNode) => node.type === "entry"));
        assert.ok(find(tree, (node: TreeNode) => node.type === "hotkey"));
    }
    s.runtime.unmount();
});

test("a slot's field waits only while its own phrase is being saved", async () => {
    const s = await setup();
    const entry = () => findIn(s.slot(0), node => node.type === "entry");
    assert.equal(entry().props.state, undefined);
    s.state.saveState = "saving";
    assert.equal(entry().props.state, "pending");
    s.state.saveState = "save_failed";
    assert.equal(entry().props.state, undefined);
    s.runtime.unmount();
});

test("a pause or resume the main window refuses is logged, and the page stays usable", async () => {
    const errors: unknown[][] = [];
    vi.spyOn(console, "error").mockImplementation((...args: unknown[]) => { errors.push(args); });
    const s = await setup(true, true);
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(errors.map(([message, error]) => [message, error instanceof Error && error.message]),
        [["The hotkeys could not be paused", "the main window did not answer"]]);
    // The page is drawn whole: its slots still save and record hotkeys.
    assert.equal(s.slots.length, 8);
    assert.ok(find(s.slot(0), (node: TreeNode) => node.type === "entry"));
    s.runtime.unmount();
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(errors.map(([message]) => message), ["The hotkeys could not be paused", "The hotkeys could not be resumed"]);
    assert.deepEqual(s.calls, [["hotkeys page", true], ["hotkeys page", false]]);
});
