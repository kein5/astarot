import assert from "node:assert/strict";
import { afterEach, beforeEach, test, vi } from "vitest";
import { createSaveTracker, IDLE_SAVE, SAVE_ANSWER_MS, saveFailureText, saveStep } from "./saveMachine.ts";
import { hooks, loadModule } from "../test/hookHarness.ts";
import type { SaveEvent, SaveMachine } from "./saveMachine.ts";

// #1332: one save machine for every form that saves by itself, single fields and forms of several.
beforeEach(() => { vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] }); });
afterEach(() => { vi.useRealTimers(); });

const START: SaveMachine<string> = IDLE_SAVE;
const run = (...events: SaveEvent<string>[]): SaveMachine<string> => events.reduce((machine, event) => saveStep(machine, event), START);

test("an edit is unsaved, an edit back is saved, and a save waits for its own answer", () => {
    assert.equal(run({ type: "edited" }).phase, "unsaved");
    assert.equal(run({ type: "edited" }, { type: "unchanged" }).phase, "saved");
    const saving = run({ type: "edited" }, { type: "sent", value: "a" });
    assert.deepEqual([saving.phase, saving.request, saving.sequence], ["saving", { id: 1, value: "a" }, 1]);
    assert.equal(saveStep(saving, { type: "answered", id: 2, taken: true }), saving, "another save's answer changes nothing");
    const saved = saveStep(saving, { type: "answered", id: 1, taken: true });
    assert.deepEqual([saved.phase, saved.request, saved.failure], ["saved", null, null]);
});

test("a save is refused with what the core answered, or fails when it is not sent", () => {
    const refused = run({ type: "sent", value: "a" }, { type: "answered", id: 1, taken: false, result: { error_code: "x" } });
    assert.deepEqual([refused.phase, refused.failure, refused.request], ["save_failed", { reason: "refused", result: { error_code: "x" } }, null]);
    const unsent = run({ type: "sent", value: "a" }, { type: "unsent", id: 1 });
    assert.deepEqual([unsent.phase, unsent.failure], ["save_failed", { reason: "unsent" }]);
    assert.equal(saveStep(unsent, { type: "unsent", id: 1 }), unsent, "a save already ended is not ended again");
    // An edit after a failed save is an edit: the failure is no longer said.
    assert.deepEqual([saveStep(refused, { type: "edited" }).phase, saveStep(refused, { type: "edited" }).failure], ["unsaved", null]);
    assert.equal(saveStep(refused, { type: "unchanged" }).phase, "saved");
});

test("an edit while the save waits leaves the form unsaved once it is answered", () => {
    for (const edit of ["edited", "unchanged"] as const) {
        const waiting = run({ type: "sent", value: "a" }, { type: edit });
        assert.deepEqual([waiting.phase, waiting.editedSince], ["saving", true], edit);
        assert.equal(saveStep(waiting, { type: "answered", id: 1, taken: true }).phase, "unsaved", edit);
    }
    // Sent again, the form holds what it sent.
    const again = run({ type: "sent", value: "a" }, { type: "edited" }, { type: "answered", id: 1, taken: true }, { type: "sent", value: "b" });
    assert.equal(again.editedSince, false);
    assert.equal(saveStep(again, { type: "answered", id: 2, taken: true }).phase, "saved");
});

test("a save not answered in time is free to be edited and sent again, and its late answer still counts until then", () => {
    const late = run({ type: "sent", value: "a" }, { type: "timedOut", id: 1 });
    assert.deepEqual([late.phase, late.request, late.late, late.failure], ["save_failed", null, { id: 1, value: "a" }, { reason: "unconfirmed" }]);
    assert.equal(saveStep(late, { type: "timedOut", id: 1 }), late, "only the save that waits times out");
    // Its answer comes after all: saved, or refused.
    const confirmed = saveStep(late, { type: "answered", id: 1, taken: true });
    assert.deepEqual([confirmed.phase, confirmed.late, confirmed.failure], ["saved", null, null]);
    assert.deepEqual(saveStep(late, { type: "answered", id: 1, taken: false, result: "no" }).failure, { reason: "refused", result: "no" });
    assert.deepEqual(saveStep(late, { type: "unsent", id: 1 }).failure, { reason: "unsent" });
    // Edited, put back or sent again: its answer says nothing of what the form holds now.
    for (const event of [{ type: "edited" }, { type: "unchanged" }, { type: "reset" }, { type: "sent", value: "b" }] as const) {
        const moved = saveStep(late, event);
        assert.equal(moved.late, null, event.type);
        assert.equal(saveStep(moved, { type: "answered", id: 1, taken: true }), moved, event.type);
    }
});

test("putting the form back forgets the save and keeps counting", () => {
    const reset = run({ type: "sent", value: "a" }, { type: "reset" });
    assert.deepEqual(reset, { ...IDLE_SAVE, sequence: 1 });
    assert.equal(saveStep(reset, { type: "answered", id: 1, taken: true }), reset);
    assert.equal(saveStep(reset, { type: "sent", value: "b" }).request?.id, 2);
});

test("the tracker waits for each save's answer, says every step, and leaves no wait when the form goes", () => {
    const steps: [string, string][] = [];
    const tracker = createSaveTracker<string>((machine, event) => steps.push([event.type, machine.phase]));
    tracker.edited();
    const first = tracker.sent("a");
    assert.equal(first, 1);
    assert.equal(tracker.get().request?.value, "a");
    vi.advanceTimersByTime(SAVE_ANSWER_MS - 1);
    assert.equal(tracker.get().phase, "saving");
    vi.advanceTimersByTime(1);
    assert.deepEqual(tracker.get().failure, { reason: "unconfirmed" });
    tracker.answered(first, true);
    assert.equal(tracker.get().phase, "saved");
    // An answer in time stops the wait: nothing times out later.
    const second = tracker.sent("b");
    tracker.answered(second, true);
    vi.advanceTimersByTime(SAVE_ANSWER_MS);
    assert.deepEqual(steps, [["edited", "unsaved"], ["sent", "saving"], ["timedOut", "save_failed"], ["answered", "saved"],
        ["sent", "saving"], ["answered", "saved"]]);
    // A step that changes nothing is not said.
    tracker.answered(second, true);
    tracker.unchanged();
    assert.equal(steps.length, 6);
    // A second save replaces the first one's wait.
    tracker.sent("c");
    vi.advanceTimersByTime(SAVE_ANSWER_MS / 2);
    const fourth = tracker.sent("d");
    vi.advanceTimersByTime(SAVE_ANSWER_MS / 2);
    assert.equal(tracker.get().request?.id, fourth, "the first wait does not end the second save");
    vi.advanceTimersByTime(SAVE_ANSWER_MS / 2);
    assert.equal(tracker.get().failure?.reason, "unconfirmed");
    // Gone: the wait is stopped and no answer is waited for.
    tracker.sent("e");
    tracker.dispose();
    assert.equal(tracker.get().request, null);
    const said = steps.length;
    vi.advanceTimersByTime(SAVE_ANSWER_MS);
    assert.equal(steps.length, said);
});

test("a failed save is said in its code's words, else as a save that could not be made", () => {
    const t = (keys: string | string[], params?: Record<string, unknown>) => `${[keys].flat().join("|")}${params ? JSON.stringify(params) : ""}`;
    assert.equal(saveFailureText(t, null), null);
    assert.equal(saveFailureText(t, { reason: "refused", result: { error_code: "value_out_of_range" } }),
        "backend_errors.value_out_of_range|config_page.auto_save.save_failed");
    for (const failure of [{ reason: "unsent" }, { reason: "unconfirmed" }, { reason: "refused", result: "plain" }] as const)
        assert.equal(saveFailureText(t, failure), "config_page.auto_save.save_failed", failure.reason);
    // A field's own words for a code that several settings share come first.
    assert.equal(saveFailureText(t, { reason: "refused", result: { error_code: "talk_settings_invalid" } }, ["talk_ai.proxy.model.errors"]),
        "talk_ai.proxy.model.errors.talk_settings_invalid|backend_errors.talk_settings_invalid|config_page.auto_save.save_failed");
    assert.equal(saveFailureText(t, { reason: "unsent" }, ["talk_ai.proxy.model.errors"]), "config_page.auto_save.save_failed");
});

test("each step leaves the whole machine as it says, and one that changes nothing keeps it", () => {
    const waiting = run({ type: "sent", value: "a" });
    assert.equal(saveStep(START, { type: "reset" }), START, "nothing to put back");
    assert.equal(saveStep(START, { type: "unchanged" }), START);
    const edited = saveStep(waiting, { type: "edited" });
    assert.equal(saveStep(edited, { type: "edited" }), edited, "an edit while it waits is told once");
    assert.equal(saveStep(edited, { type: "unchanged" }), edited);
    const done = { request: null, late: null, editedSince: false, sequence: 1 };
    assert.deepEqual(saveStep(edited, { type: "answered", id: 1, taken: true }), { ...done, phase: "unsaved", failure: null });
    assert.deepEqual(saveStep(edited, { type: "answered", id: 1, taken: false, result: "r" }),
        { ...done, phase: "save_failed", failure: { reason: "refused", result: "r" } });
    assert.deepEqual(saveStep(edited, { type: "unsent", id: 1 }), { ...done, phase: "save_failed", failure: { reason: "unsent" } });
    assert.deepEqual(saveStep(edited, { type: "timedOut", id: 1 }),
        { ...done, phase: "save_failed", late: { id: 1, value: "a" }, failure: { reason: "unconfirmed" } });
    assert.deepEqual(saveStep(edited, { type: "reset" }), { ...IDLE_SAVE, sequence: 1 });
});

test("no wait is left running once a save is answered, replaced, or the form goes", () => {
    const tracker = createSaveTracker<string>(() => {});
    tracker.edited();
    tracker.unchanged();
    assert.equal(tracker.get().phase, "saved", "an edit back is saved");
    tracker.answered(tracker.sent("a"), true);
    assert.equal(vi.getTimerCount(), 0, "answered: its wait is stopped");
    tracker.sent("b");
    tracker.sent("c");
    assert.equal(vi.getTimerCount(), 1, "a new save replaces the wait of the one before");
    tracker.unsent(tracker.get().sequence);
    assert.equal(vi.getTimerCount(), 0);
    tracker.sent("d");
    tracker.dispose();
    assert.equal(vi.getTimerCount(), 0, "gone: no wait is left");
    assert.deepEqual(tracker.get(), { ...IDLE_SAVE, sequence: 4 });
});

test("a form's save machine keeps one tracker for its life, says each step, and leaves no wait when the form goes", async () => {
    const runtime = hooks(), steps: string[] = [];
    const { useSaveMachine } = await loadModule<typeof import("./useSaveMachine.ts")>(new URL("./useSaveMachine.ts", import.meta.url), runtime);
    const draw = () => runtime.render(() => useSaveMachine<string>((_machine, event) => steps.push(event.type)));
    const { tracker } = draw();
    tracker.sent("a");
    const drawn = draw();
    assert.equal(drawn.tracker, tracker, "the same tracker on every render");
    assert.deepEqual([drawn.machine.phase, steps], ["saving", ["sent"]]);
    runtime.unmount();
    assert.equal(vi.getTimerCount(), 0, "gone: its wait is stopped");
    vi.advanceTimersByTime(SAVE_ANSWER_MS);
    assert.deepEqual(steps, ["sent"]);
});
