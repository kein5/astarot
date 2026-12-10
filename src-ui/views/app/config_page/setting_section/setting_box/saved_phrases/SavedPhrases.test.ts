import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { hooks, loadModule, find, findIn, nodesIn, componentName, componentOf } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import * as recordingShapes from "../../../../../../logics/savedPhrases/savedPhraseRecording.ts";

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
    // The requests of a slot's audio (#1746), and the reply each gets.
    const requests: unknown[][] = [];
    let reply: unknown = { ok: true, endpoint: "/run/import_saved_phrases_audio", status: 200, result: {} };
    // The field's own save, as the save logic reports it, and the recording the page shows (#1746).
    const state = { saveState: "saved" };
    const recorded: string[] = [];
    let stops = 0;
    const recordingState = { view: { phase: "idle", slot: null, stage: null, run: null, error: null, completed: 0 } as Record<string, unknown> };
    const phrases = { saved_phrase_1: { text: "こんにちは", audio: { file: "saved_phrase_1-0123456789abcdef.wav", source: "file", name: "hello.wav", ms: 1260 } },
        saved_phrase_2: { text: "" } };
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
        "../_components/field_problem/FieldProblem": { FieldProblem: "problem" },
        "../_components/form_row/FormRow": { FormRow: "row" },
        "../_components/path_field/PathField": { PathPickButton: "pick" },
        "../../../../../../logics/common/ipcClient.ts": {
            requestCommand: async (...args: unknown[]) => { requests.push(args); return reply; },
        },
        "../../../../../../logics/savedPhrases/savedPhraseRecording.ts": recordingShapes,
        "../../../../../../logics/savedPhrases/useSavedPhraseRecording.ts": {
            useSavedPhraseRecording: () => ({ recording: recordingState.view,
                record: async (slot: string) => { recorded.push(slot); return true; }, stop: async () => { stops++; return true; } }),
        },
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
    // A slot's audio row, drawn on its own.
    const audioRow = (index: number) => {
        const row = findIn(s.slot(index), node => componentName(node) === "SavedPhraseAudioRow");
        return runtime.render(componentOf(row), row.props);
    };
    const s = { runtime, page, slots, slot, calls, sets, writes, saves, state, requests, audioRow, recorded, recordingState, stops: () => stops,
        answer: (next: unknown) => { answer = next; }, reply: (next: unknown) => { reply = next; } };
    return s;
}

test("the page says once what a phrase does, that the hotkeys wait, and has the eight slots in order", async () => {
    const s = await setup();
    const lead = findIn(s.page, node => node.type === "lead");
    assert.equal(lead.props.text, "config_page.saved_phrases.lead");
    assert.equal(lead.props.details, "config_page.saved_phrases.lead_details:{\"max\":144,\"seconds\":30}",
        "the chatbox's limit and the longest audio are said");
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
// CT-13 (docs/spec/contracts.md): the hotkeys are off while the settings window shows the saved
// phrases, whose keys are recorded there.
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

// #1746: each slot has a row for its audio, which says what is chosen and changes it through the core.
test("a slot's audio row names its slot and says which file plays, or that the phrase is read aloud", async () => {
    const s = await setup();
    const chosen = findIn(s.audioRow(0), node => node.type === "row");
    assert.deepEqual([chosen.props.label, chosen.props.status, chosen.props.group],
        ["config_page.saved_phrases.audio.label:{\"number\":1}", "config_page.saved_phrases.audio.chosen:{\"name\":\"hello.wav\",\"seconds\":\"1.3\"}", true]);
    const pick = findIn(chosen, node => node.type === "pick");
    assert.deepEqual([pick.props.pick, pick.props.label, pick.props.current], [{ kind: "file", extensions: ["wav"] }, chosen.props.label, null]);
    const remove = (tree: TreeNode) => find(tree, (node: TreeNode) => componentName(node) === "Button" && String(node.props["aria-label"]).startsWith("config_page.saved_phrases.audio.remove_for"));
    assert.equal(remove(chosen)?.props["aria-label"], "config_page.saved_phrases.audio.remove_for:{\"number\":1}");
    const none = findIn(s.audioRow(1), node => node.type === "row");
    assert.equal(none.props.status, "config_page.saved_phrases.audio.none");
    assert.equal(remove(none), null, "nothing to remove");
    s.runtime.unmount();
});

test("a chosen file and Remove go to the core for the slot, and a refusal is said under the row", async () => {
    const s = await setup();
    const row = () => findIn(s.audioRow(1), node => node.type === "row");
    findIn(row(), node => node.type === "pick").props.onPicked("/home/user/hello.wav");
    await Promise.resolve();
    assert.deepEqual(s.requests.at(-1)?.slice(0, 2), ["/run/import_saved_phrases_audio", { slot: "saved_phrase_2", path: "/home/user/hello.wav" }]);
    assert.equal((s.requests.at(-1)?.[2] as { errorPolicy?: string } | undefined)?.errorPolicy, "inline", "the row says a refusal itself");
    await Promise.resolve();
    assert.equal(row().props.actions, null, "nothing to say after a success");
    s.reply({ ok: false, reason: "refused", endpoint: "/run/import_saved_phrases_audio", status: 400, result: { error_code: "saved_phrase_audio_too_long" } });
    findIn(row(), node => node.type === "pick").props.onPicked("/home/user/long.wav");
    for (let turn = 0; turn < 4; turn++) await Promise.resolve();
    assert.equal(row().props.actions.props.text, "config_page.saved_phrases.audio.errors.saved_phrase_audio_too_long:{\"max\":30}");
    s.reply({ ok: false, reason: "refused", endpoint: "/run/import_saved_phrases_audio", status: 409, result: { error_code: "something_new" } });
    findIn(row(), node => node.type === "pick").props.onPicked("/home/user/x.wav");
    for (let turn = 0; turn < 4; turn++) await Promise.resolve();
    assert.equal(row().props.actions.props.text, "config_page.saved_phrases.audio.errors.failed:{\"max\":30}", "a code without words of its own");
    s.reply({ ok: false, reason: "not_sent" });
    findIn(row(), node => node.type === "pick").props.onPicked("/home/user/x.wav");
    for (let turn = 0; turn < 4; turn++) await Promise.resolve();
    assert.equal(row().props.actions.props.text, "config_page.saved_phrases.audio.errors.failed:{\"max\":30}");
    findIn(row(), node => node.type === "pick").props.onUnavailable("file_picker_unavailable");
    assert.equal(row().props.actions.props.text, "path_picker.file_picker_unavailable");

    s.reply({ ok: true, endpoint: "/run/remove_saved_phrases_audio", status: 200, result: {} });
    findIn(findIn(s.audioRow(0), node => node.type === "row"),
        node => componentName(node) === "Button" && String(node.props["aria-label"]).startsWith("config_page.saved_phrases.audio.remove_for")).props.onClick();
    assert.deepEqual(s.requests.at(-1)?.slice(0, 2), ["/run/remove_saved_phrases_audio", { slot: "saved_phrase_1" }]);
    s.runtime.unmount();
});

// #1746: a slot with words can be recorded into its audio; one recording runs at a time.
test("Record reads the slot's own words, and a recording shows its stage and a Stop on its slot only", async () => {
    const s = await setup();
    const row = (index: number) => findIn(s.audioRow(index), node => node.type === "row");
    const named = (tree: TreeNode, name: string) => findIn(tree, node => componentName(node) === "Button" && String(node.props["aria-label"]).startsWith(name));
    const record = (index: number) => named(row(index), "config_page.saved_phrases.audio.record_for");
    assert.equal(record(0).props.disabled, false);
    assert.equal(record(1).props.disabled, true, "a slot without words has nothing to record");
    record(0).props.onClick();
    assert.deepEqual(s.recorded, ["saved_phrase_1"]);

    s.recordingState.view = { phase: "recording", slot: "saved_phrase_1", stage: "converting", run: 1, error: null, completed: 0 };
    const recording = row(0);
    assert.equal(recording.props.status, "config_page.saved_phrases.audio.stages.converting");
    assert.equal(findIn(recording, node => node.type === "pick").props.disabled, true, "nothing else changes the slot meanwhile");
    named(recording, "config_page.saved_phrases.audio.stop_for").props.onClick();
    assert.equal(s.stops(), 1);
    assert.equal(record(2).props.disabled, true, "another slot waits for the recording to end");

    s.recordingState.view = { phase: "idle", slot: "saved_phrase_1", stage: null, run: 1, error: "saved_phrase_recording_conversion_running", completed: 0 };
    assert.equal(row(0).props.actions.props.text, 'config_page.saved_phrases.audio.recording_errors.saved_phrase_recording_conversion_running:{"code":"saved_phrase_recording_conversion_running","max":30}');
    assert.equal(row(1).props.actions, null, "the error is the slot's that was recorded");
    s.recordingState.view = { phase: "idle", slot: "saved_phrase_1", stage: null, run: 1, error: "tts_engine_voice_unset", completed: 0 };
    assert.equal(row(0).props.actions.props.text, 'config_page.saved_phrases.audio.recording_errors.failed:{"code":"tts_engine_voice_unset","max":30}');
    s.runtime.unmount();
});

test("a recorded voice says whether it was converted and when the words changed since", async () => {
    const s = await setup();
    const recordedAudio = (text: string, converted: boolean) => ({ file: "saved_phrase_1-0123456789abcdef.wav", source: "recording", text, converted, ms: 2000 });
    const status = async (audio: unknown) => {
        const phrases = { saved_phrase_1: { text: "こんにちは", audio } };
        const runtime = hooks();
        const { SavedPhrases } = await loadModule<typeof import("./SavedPhrases.tsx")>(new URL("./SavedPhrases.tsx", import.meta.url), runtime, {
            "@useI18n": { useI18n: () => ({ t: (key: string, options?: Record<string, unknown>) => options ? `${key}:${JSON.stringify(options)}` : key }) },
            "@logics_configs": {
                useHotkeys: () => ({ currentHotkeys: { data: {}, state: "ok" }, setHotkeys: async () => true }),
                useSavedPhrases: () => ({ currentSavedPhrases: { data: phrases, state: "ok" }, setSavedPhrases: async () => ({}) }),
                useSaveButtonLogic: (options: SaveOptions) => ({ variable: options.variable, onChangeFunction() {}, saveFunction() {}, leaveFunction() {}, revert() {}, error: null, saveState: "saved" }),
            },
            "../_components": { SectionLabelComponent: "heading" },
            "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
            "../_components/field_problem/FieldProblem": { FieldProblem: "problem" },
            "../_components/form_row/FormRow": { FormRow: "row" },
            "../_components/path_field/PathField": { PathPickButton: "pick" },
            "../_components/hint/Hint": { HintDescriptions: "hints" },
            "../_components/lead/Lead": { Lead: "lead" },
            "../_templates/Templates": { EntryWithSaveButtonContainer: "entry", HotkeysEntryContainer: "hotkey" },
            "../../../../../../logics/common/chatboxLength.ts": { CHATBOX_MAX_LENGTH: 144 },
            "../../../../../../logics/savedPhrases/savedPhraseRecording.ts": recordingShapes,
        "../../../../../../logics/savedPhrases/useSavedPhraseRecording.ts": { useSavedPhraseRecording: () => ({ recording: s.recordingState.view, record: async () => true, stop: async () => true }) },
            "../../../../../../logics/common/settingsWindow.ts": { isSettingsWindow: () => false, showingHotkeysPage: async () => {} },
        });
        const page = runtime.render(SavedPhrases);
        const slot = nodesIn(page).find(node => componentName(node) === "SavedPhraseSlot");
        assert.ok(slot);
        const audioRow = findIn(runtime.render(componentOf(slot), slot.props), node => componentName(node) === "SavedPhraseAudioRow");
        const shown = findIn(runtime.render(componentOf(audioRow), audioRow.props), node => node.type === "row").props.status;
        runtime.unmount();
        return shown;
    };
    assert.equal(await status(recordedAudio("こんにちは", true)), 'config_page.saved_phrases.audio.recorded_converted:{"seconds":"2.0"}');
    assert.equal(await status(recordedAudio("こんにちは", false)), 'config_page.saved_phrases.audio.recorded:{"seconds":"2.0"}');
    assert.equal(await status(recordedAudio("またね", false)), 'config_page.saved_phrases.audio.recorded:{"seconds":"2.0"} config_page.saved_phrases.audio.stale');
    s.runtime.unmount();
});
