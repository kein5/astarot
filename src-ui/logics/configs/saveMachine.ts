import { errorCodeOf, resolveErrorText } from "../errors/errorText.ts";
import type { TranslateKeys } from "../errors/errorText.ts";
import type { WriteOptions } from "../common/ipcClient.ts";

// The save of a form that saves by itself (#1111, #1332): one state machine for a single field
// (useSaveButtonLogic) and for a form of several fields (useSettingsDraft), so the edges behave
// the same in every form: a save is answered, refused, not sent, or not answered in time; an
// answer to an older save, or to one put back, changes nothing; and a save not answered in time
// leaves the form free to be edited and saved again.

// "saved" and "unsaved" by what the form holds, "saving" while a save waits for its answer, and
// "save_failed" when the last save was refused, not sent or not answered in time.
export type SavePhase = "saved" | "unsaved" | "saving" | "save_failed";

// Why the last save did not go through: the core refused it (with what it answered), it could not
// be sent or its answer could not be read, or no answer came in time.
export type SaveFailure =
    | { readonly reason: "refused"; readonly result: unknown }
    | { readonly reason: "unsent" }
    | { readonly reason: "unconfirmed" };

// One save that was sent: its number, and the value it sent.
export interface SentSave<V> { readonly id: number; readonly value: V }

export interface SaveMachine<V> {
    readonly phase: SavePhase;
    // The save that waits for its answer.
    readonly request: SentSave<V> | null;
    // A save whose answer did not come in time. It is no longer waited for, so the form can be
    // edited and saved again, but an answer that still comes says how it went, until the form is
    // edited, put back or saved again.
    readonly late: SentSave<V> | null;
    readonly failure: SaveFailure | null;
    // The form was edited while its save waited: once answered, it still has something to save.
    readonly editedSince: boolean;
    // The number of the last save sent.
    readonly sequence: number;
}

export type SaveEvent<V> =
    // What the form holds differs from what is saved now, or it is the same again.
    | { readonly type: "edited" }
    | { readonly type: "unchanged" }
    | { readonly type: "sent"; readonly value: V }
    // The core's answer to save `id`: taken (200), or refused with what it answered.
    | { readonly type: "answered"; readonly id: number; readonly taken: boolean; readonly result?: unknown }
    // Save `id` could not be sent, or its answer could not be read.
    | { readonly type: "unsent"; readonly id: number }
    | { readonly type: "timedOut"; readonly id: number }
    // The form was put back, its saved value went away, or the form was closed: nothing waits.
    | { readonly type: "reset" };

export const IDLE_SAVE: SaveMachine<never> = Object.freeze({
    phase: "saved", request: null, late: null, failure: null, editedSince: false, sequence: 0 });

// The answer of a save that is waited for, or of one that came late.
const answering = <V>(machine: SaveMachine<V>, id: number) => machine.request?.id === id || machine.late?.id === id;
// The form holds an edit, or what is saved, with no save behind it; the same machine when it did already.
const holding = <V>(machine: SaveMachine<V>, phase: "saved" | "unsaved"): SaveMachine<V> =>
    machine.phase === phase && !machine.late && !machine.failure ? machine : { ...machine, phase, late: null, failure: null };

export const saveStep = <V>(machine: SaveMachine<V>, event: SaveEvent<V>): SaveMachine<V> => {
    switch (event.type) {
    // While a save waits, an edit (back to the saved value too) is not what it sent. Otherwise a
    // late answer no longer says how what the form holds was saved.
    case "edited":
    case "unchanged":
        if (machine.request) return machine.editedSince ? machine : { ...machine, editedSince: true };
        return holding(machine, event.type === "edited" ? "unsaved" : "saved");
    case "sent": {
        const id = machine.sequence + 1;
        return { phase: "saving", request: { id, value: event.value }, late: null, failure: null, editedSince: false, sequence: id };
    }
    // A save that came late waits no more (it has no request) and was not edited since: either way
    // the answer leaves nothing waiting.
    case "answered":
        if (!answering(machine, event.id)) return machine;
        if (!event.taken) return { ...machine, phase: "save_failed", request: null, late: null, failure: { reason: "refused", result: event.result }, editedSince: false };
        return { ...machine, phase: machine.editedSince ? "unsaved" : "saved", request: null, late: null, failure: null, editedSince: false };
    case "unsent":
        if (!answering(machine, event.id)) return machine;
        return { ...machine, phase: "save_failed", request: null, late: null, failure: { reason: "unsent" }, editedSince: false };
    case "timedOut":
        if (machine.request?.id !== event.id) return machine;
        return { ...machine, phase: "save_failed", request: null, late: machine.request, failure: { reason: "unconfirmed" }, editedSince: false };
    case "reset":
        return machine.request ? { ...IDLE_SAVE, sequence: machine.sequence } : holding(machine, "saved");
    }
};

// What a field says when its save did not go through: a refusal in the words its code has (the
// notice it no longer raises, #1328), or "could not be saved" without one, also when the save could
// not be sent or no answer came in time. `first` names the field's own lists, looked in before
// backend_errors, for a code whose general words do not fit the field.
export const saveFailureText = (t: TranslateKeys, failure: SaveFailure | null, first?: readonly string[]): string | null =>
    failure ? resolveErrorText(t, errorCodeOf(failure.reason === "refused" ? failure.result : undefined), "setting", first && { first }) : null;

// How long a save waits for its answer before it says it could not be confirmed.
export const SAVE_ANSWER_MS = 5000;

// A form's save as it runs: the machine, what each save's request is sent with (writeOf), and a way
// to tell the form after every step (a React hook sets its state there and draws again). The
// machine is read with `get` between renders too: a second leave before the next render reads the
// save the first one sent.
export interface SaveTracker<V> {
    get(): SaveMachine<V>;
    edited(): void;
    unchanged(): void;
    // Sends nothing itself: it gives the number of the save, which its answer names.
    sent(value: V): number;
    // What save `id`'s request is sent with: `given`, and the save's wait for its answer. The
    // request's clock in the tracker counts that wait (ipcClient.ts, RequestOptions.late, #1327),
    // and says when it ran out with the request still waiting; the answer that still comes is taken
    // as the machine says (`late`).
    writeOf(id: number, given: WriteOptions): WriteOptions;
    answered(id: number, taken: boolean, result?: unknown): void;
    unsent(id: number): void;
    reset(): void;
    // Nothing more is taken (the form is gone): a wait that runs out later changes nothing.
    dispose(): void;
}

export const createSaveTracker = <V>(onStep: (machine: SaveMachine<V>, event: SaveEvent<V>) => void,
    timeoutMs: number = SAVE_ANSWER_MS): SaveTracker<V> => {
    let machine: SaveMachine<V> = IDLE_SAVE;
    const step = (event: SaveEvent<V>) => {
        const next = saveStep(machine, event);
        if (next === machine) return;
        machine = next;
        onStep(machine, event);
    };
    return {
        get: () => machine,
        edited: () => step({ type: "edited" }),
        unchanged: () => step({ type: "unchanged" }),
        sent: value => {
            step({ type: "sent", value });
            return machine.sequence;
        },
        // A save that is no longer the one waiting (answered, put back, or followed by another)
        // does not time out: saveStep leaves the machine as it is.
        writeOf: (id, given) => ({ ...given, late: { afterMs: timeoutMs, run: () => { step({ type: "timedOut", id }); } } }),
        answered: (id, taken, result) => step({ type: "answered", id, taken, result }),
        unsent: id => step({ type: "unsent", id }),
        reset: () => step({ type: "reset" }),
        dispose: () => { machine = { ...IDLE_SAVE, sequence: machine.sequence }; },
    };
};
