import { useEffect, useRef, useState } from "react";
import type { Dispatch, KeyboardEvent, SetStateAction } from "react";
import type { TargetHolder } from "../common/targetHolder.ts";
import { AWAIT_ANSWER } from "../common/ipcClient.ts";
import type { Answer, WriteOptions } from "../common/ipcClient.ts";
import { rebaseDraft } from "./draftRebase";
import { useSaveMachine } from "../configs/useSaveMachine.ts";
import type { SaveFailure, SavePhase } from "../configs/saveMachine.ts";

// A form's save: "saved" and "unsaved" by the draft, "saving" while a write runs and
// "save_failed" when it was refused or not confirmed (saveMachine.ts, the same for every form).
export type SaveState = SavePhase;

// The draft: null until the saved value first arrives (undefined while the saved value is undefined).
export type DraftState<T> = T | null | undefined;

// A write takes the whole draft. `write`: what the write says of itself (AWAIT_ANSWER, or the error
// policy of a form that says its own refusal, #1328), which the form passes on to the setter, so the
// setter gives the answer.
export type DraftWrite<T> = (value: T, write: WriteOptions) => Promise<Answer> | Answer;
// The draft's changed fields, which a form's `patch` writes to a setter that merges them
// (changedFields): the setter keeps what another window saved in the fields the patch leaves out
// (AR-07 in docs/spec/atomicity.md).
export type DraftPatch = Readonly<Record<string, unknown>>;
export type DraftPatchWrite = (value: DraftPatch, write: WriteOptions) => Promise<Answer> | Answer;

interface DraftOptions<T> {
    canSave?: boolean | ((draft: T) => unknown);
    // Turns the backend's answer to a write into the saved value; undefined for an answer that is
    // not of the saved shape (logics/ipc/codecs, #1334), which leaves the save unconfirmed.
    savedFromResponse?: (result: unknown) => T | undefined;
}

// The form's own write: `write` of the whole draft, or `patch` of its changed fields only.
// `patchDepth`: how many levels of objects the patch looks into, as deep as the setter merges
// them (changedFields); 0, the top-level fields, unless given. `together`: groups of fields saved
// as one (a model and its index, a source's input): a patch that gives one field of a group gives
// the others as the draft holds them, so the setter never keeps another window's value beside it.
// Moving the draft onto a newer saved value keeps a group the user changed whole, too (rebaseGroups).
// A field below the top level is named by its path, its levels joined by dots (`mic.endpoint`).
export type SettingsDraftOptions<T> = DraftOptions<T> & (
    | { write?: DraftWrite<T>; patch?: never; patchDepth?: never; together?: never }
    | { patch: DraftPatchWrite; patchDepth?: number; together?: readonly (readonly string[])[]; write?: never });

// A choice: it saves at once. A slider saves when it is let go.
const choosesAtOnce = (target: unknown): boolean => isRecord(target) &&
    (target.tagName === "SELECT" || (target.tagName === "INPUT" && ["checkbox", "radio"].includes(String(target.type))));
const slides = (target: unknown): boolean => isRecord(target) && target.tagName === "INPUT" && target.type === "range";

// The handlers of the element around a group (a form or a fieldset) that saves by itself.
export interface DraftGroupProps {
    onBlur: (event: { currentTarget: TargetHolder; relatedTarget: EventTarget | null }) => void;
    onKeyDown: (event: Pick<KeyboardEvent<HTMLElement>, "key" | "target" | "preventDefault">) => void;
    onChange: (event: { target: EventTarget }) => void;
    onPointerUp: (event: { target: EventTarget }) => void;
    onKeyUp: (event: { target: EventTarget }) => void;
}

// What takes typed text, where Escape puts the group's saved values back. The target of a key is
// an element of the group.
const typesText = (target: EventTarget): boolean => {
    const tagName: unknown = Reflect.get(target, "tagName");
    if (tagName === "TEXTAREA") return true;
    return tagName === "INPUT" && !["checkbox", "radio", "range", "button", "submit", "reset", "color", "file"].includes(String(Reflect.get(target, "type")));
};

export interface SettingsDraft<T> {
    draft: DraftState<T>;
    setDraft: Dispatch<SetStateAction<DraftState<T>>>;
    dirty: boolean;
    saving: boolean;
    discard: () => void;
    // Sends the whole draft through `send`. A form with `patch` saves through `commit`, whose own
    // write takes only the changed fields.
    submit: (send: DraftWrite<T>) => Promise<void>;
    saveState: SaveState;
    // Why the last save did not go through, for the form to say under its fields
    // (saveMachine.saveFailureText); null once it is edited, put back or saved.
    failure: SaveFailure | null;
    // The form saves by itself (#1111, decided 3). `commit` saves the draft if it is changed and accepted, or
    // once the save that waits ends. `change` edits the draft and saves it at once (a choice, a
    // switch, a word added to a list). `group` is the element around the group's fields: `leave`
    // (its blur, or a field's) saves when focus goes outside it, and Escape in a text field of the
    // group (`escape`, its key down) puts the saved values back.
    commit: (send?: DraftWrite<T>) => void;
    change: (update: SetStateAction<DraftState<T>>) => void;
    group: (element: TargetHolder | null) => void;
    leaves: (event?: { relatedTarget: EventTarget | null }) => boolean;
    leave: (event?: { relatedTarget: EventTarget | null }) => void;
    escape: (event: Pick<KeyboardEvent<HTMLElement>, "key" | "target" | "preventDefault">) => void;
    // Spread on the element around a group whose fields are drawn by other parts: focus leaving the
    // element saves, a choice in it (a list, a check box) saves at once, a slider when let go, and
    // Escape in its text fields puts the saved values back.
    groupProps: DraftGroupProps;
}

const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> => typeof value === "object" && value !== null;

// The saved value the backend answered a write with, or undefined when savedFromResponse finds the
// answer of another shape. Without savedFromResponse the answer is the saved value itself; like the
// atoms' values it is declared here, not checked.
function answeredValue<T>(result: unknown, savedFromResponse?: (result: unknown) => T | undefined): T | undefined;
function answeredValue(result: unknown, savedFromResponse?: (result: unknown) => unknown): unknown {
    return savedFromResponse ? savedFromResponse(result) : result;
}

// A plain object, whose fields a patch may compare one by one; a list is one value.
const isFields = (value: unknown): value is Readonly<Record<string, unknown>> => isRecord(value) && !Array.isArray(value);

// The fields of `value` that differ from `saved`. Down to `depth` levels, a field that is an object
// in both gives only its own fields that differ: the levels a setter merges field by field. Below
// them an object is one value, given whole (a device the setter takes whole, for one). A field the
// draft left out that `saved` has goes as null, which a merging setter takes for its default (the
// realtime captions' silence, for one): left out of the patch, it would keep the saved value.
export function changedFields(value: object, saved: unknown, depth = 0): DraftPatch {
    const changes: [string, unknown][] = [];
    const fields: [string, unknown][] = Object.entries(value).filter(([, field]) => field !== undefined);
    for (const [key, field] of fields) {
        const before = isFields(saved) ? saved[key] : undefined;
        if (JSON.stringify(field) === JSON.stringify(before)) continue;
        changes.push([key, depth > 0 && isFields(field) && isFields(before) ? changedFields(field, before, depth - 1) : field]);
    }
    const kept = new Set(fields.map(([key]) => key));
    if (isFields(saved)) for (const [key, before] of Object.entries(saved)) {
        if (!kept.has(key) && before !== undefined && before !== null) changes.push([key, null]);
    }
    return Object.fromEntries(changes);
}

// Two patches of the same draft as one: every field either gives, and of an object both look
// into, the fields of both.
function unitePatches(one: DraftPatch, other: DraftPatch): DraftPatch {
    const united: Record<string, unknown> = { ...one };
    for (const [key, field] of Object.entries(other)) {
        const mine = united[key];
        united[key] = isFields(mine) && isFields(field) ? unitePatches(mine, field) : field;
    }
    return united;
}

// The fields earlier patches (`sent`) gave, as the draft holds them now, and as null those it no
// longer has (changedFields): down to `depth` levels, only those of an object's fields the patches
// gave. Each goes even with the value a patch sent: another save not answered may have sent
// another value, and be made after it.
function resentFields(value: unknown, sent: DraftPatch, depth: number): DraftPatch {
    const fields = isFields(value) ? value : {};
    const changes: [string, unknown][] = [];
    for (const [key, before] of Object.entries(sent)) {
        const field = fields[key];
        if (field === undefined) {
            changes.push([key, null]);
            continue;
        }
        if (depth > 0 && isFields(field) && isFields(before)) {
            const inner = resentFields(field, before, depth - 1);
            if (Object.keys(inner).length > 0) changes.push([key, inner]);
        } else {
            changes.push([key, field]);
        }
    }
    return Object.fromEntries(changes);
}

// The field at `path` of a value, or undefined where it has none.
const fieldAt = (value: unknown, path: readonly string[]): unknown =>
    path.reduce<unknown>((field, key) => isFields(field) ? field[key] : undefined, value);
// Whether a patch gives the field at `path`.
const gives = (patch: DraftPatch, path: readonly string[]): boolean =>
    path.every((key, level) => { const object = fieldAt(patch, path.slice(0, level)); return isFields(object) && key in object; });
// The patch with `field` at `path`, below the objects it gives; a level it gives whole (a value
// that is not an object) is left as it is.
function withField(patch: DraftPatch, path: readonly string[], field: unknown): DraftPatch {
    const [key, ...rest] = path;
    if (rest.length === 0) return { ...patch, [key]: field };
    const inner = patch[key];
    if (inner !== undefined && !isFields(inner)) return patch;
    return { ...patch, [key]: withField(inner ?? {}, rest, field) };
}

// A patch with the fields of each group in `together` it gives one of, as the draft holds them.
function withGroups(given: DraftPatch, value: object, together: readonly (readonly string[])[]): DraftPatch {
    let united = given;
    for (const group of together) {
        const paths = group.map(name => name.split("."));
        if (!paths.some(path => gives(given, path))) continue;
        for (const path of paths) {
            const field = fieldAt(value, path);
            if (field !== undefined && !gives(united, path)) united = withField(united, path, field);
        }
    }
    return united;
}

// The draft moved onto a newer saved value (rebaseDraft), with each group in `together` that the
// user changed from `base` kept whole as the draft holds it. The fields of a group make one choice,
// so none of them goes with the newer value apart from the rest: one the user did not change, or one
// the newer value leaves out (the core leaves out a realtime source's `follow_devices` where the
// device implies it), would otherwise make another choice with the fields the user chose.
function rebaseGroups<T>(base: unknown, draft: T, saved: T, together: readonly (readonly string[])[]): T {
    let rebased = rebaseDraft(base, draft, saved);
    if (!isFields(rebased)) return rebased;
    for (const group of together) {
        const paths = group.map(name => name.split("."));
        if (paths.every(path => JSON.stringify(fieldAt(draft, path)) === JSON.stringify(fieldAt(base, path)))) continue;
        for (const path of paths) {
            const field = fieldAt(draft, path);
            if (field !== undefined) rebased = withField(rebased as DraftPatch, path, field) as T;
        }
    }
    return rebased;
}

// The form's own write of a whole draft. With `patch` it passes the setter only the draft's fields
// that differ from the saved value (changedFields), with the rest of their groups (`together`),
// and tells `sent` the patch it gave.
// `uncertain`: the fields of earlier saves whose outcome is not known, which may still be saved
// before this one: they go too, as the draft holds them, so that an edit back to the saved value
// is not lost. A field none of them gave is not sent again: another window may have saved it since.
function formWrite<T extends object>({ write, patch, patchDepth = 0, together = [] }: SettingsDraftOptions<T>, saved: T | null | undefined,
    uncertain: () => DraftPatch | undefined, sent: (patch: DraftPatch) => void): DraftWrite<T> | undefined {
    if (!patch) return write;
    return (value, answer) => {
        const changes = changedFields(value, saved, patchDepth);
        const earlier = uncertain();
        const given = withGroups(earlier === undefined ? changes : unitePatches(changes, resentFields(value, earlier, patchDepth)), value, together);
        sent(given);
        return patch(given, answer);
    };
}

// A write is confirmed by its own response, including backend normalization.
// `write` sends a draft when the form saves itself (#1111): a choice at once, typed text when focus
// leaves the group or on Enter. `canSave` may be a function of the draft; a draft it refuses is
// not sent. `patch`, in place of `write`, is given only the changed fields, for setters that merge
// them.
// `_error` is the caller's error state, which the draft does not read: it reports through updateError.
// With a saved value that is always there the draft is too: the saved value until it is made.
export function useSettingsDraft<T extends object>(saved: T, _error: unknown, updateError: (code: string | null) => void,
    options?: SettingsDraftOptions<T>): SettingsDraft<T> & { draft: T };
export function useSettingsDraft<T extends object>(saved: T | null | undefined, _error: unknown, updateError: (code: string | null) => void,
    options?: SettingsDraftOptions<T>): SettingsDraft<T>;
export function useSettingsDraft<T extends object>(saved: T | null | undefined, _error: unknown, updateError: (code: string | null) => void,
    options: SettingsDraftOptions<T> = {}): SettingsDraft<T> {
    const { canSave = true, savedFromResponse } = options;
    // The groups of fields that make one choice (`together`), for moving the draft onto a newer
    // saved value as well as for the patch. A ref: the effect below reads the latest.
    const groups = useRef<readonly (readonly string[])[]>([]);
    groups.current = options.together ?? [];
    // The fields of the saves whose outcome is not known (their answer did not come in time, or did
    // not say what was saved): any of them may still be saved before the next save. Until a save is
    // answered, a patch also sends these fields as the draft holds them (formWrite). `lastPatch`:
    // the patch of the last save sent; one save is sent at a time.
    const uncertain = useRef<DraftPatch | undefined>(undefined);
    const lastPatch = useRef<DraftPatch | undefined>(undefined);
    // The last save's outcome is not known either: its fields join those of the earlier ones.
    const unsure = () => {
        const sent = lastPatch.current;
        if (sent) uncertain.current = uncertain.current ? unitePatches(uncertain.current, sent) : sent;
    };
    const write = formWrite(options, saved, () => uncertain.current, given => { lastPatch.current = given; });
    const [draft, setDraft] = useState<DraftState<T>>(null);
    // #1111, decided 3. `committing`: a save started and not ended, even before a render shows
    // `saving`, so a second blur from an element around the first (or the same leave twice) waits
    // for it instead of sending again. `again`: an edit asked to be saved meanwhile, saved once the
    // save ends, through a render that has it (changeCount).
    const committing = useRef(false);
    const again = useRef(false);
    const [changeCount, setChangeCount] = useState(0);
    const settled = () => {
        committing.current = false;
        if (again.current) { again.current = false; setChangeCount(count => count + 1); }
    };
    // Only this form's own write decides its save state (saveMachine.ts). `error` is shared with
    // other requests (mute, status polls) on the same page, so it never ends saving or marks a
    // failure (#458). A save not answered in time says so in the page's error.
    const { machine, tracker } = useSaveMachine<DraftState<T>>((next, event) => {
        if (event.type !== "timedOut") return;
        if (next.late) unsure();
        updateError("save_unconfirmed");
        settled();
    });
    const saving = machine.request !== null;
    // A save not confirmed yet: it waits, its answer did not come in time, or it was refused. The
    // form keeps what it holds as changed, even if a refresh has the same value.
    const awaitingResponse = saving || machine.late !== null || machine.failure?.reason === "refused";
    const savedKey = JSON.stringify(saved);
    const previousSavedKey = useRef(savedKey);
    // Without a saved value nothing is edited: its draft goes (below) and nothing it held is saved.
    const dirty = saved != null && draft !== null && (JSON.stringify(draft) !== savedKey || awaitingResponse);
    const current = useRef({ draft, dirty });
    current.current = { draft, dirty };
    // The saved value went away under the draft (the core stopped, or its settings are read again).
    // The page stays drawn with the draft (#1334), but nothing in it counts as edited or is saved
    // (dirty above), and the form is made again from the next saved value (#1332).
    useEffect(() => {
        const previousKey = previousSavedKey.current;
        previousSavedKey.current = savedKey;
        if (saved == null) {
            tracker.reset();
            uncertain.current = undefined;
            committing.current = false;
            again.current = false;
            return;
        }
        // The first saved value, or one after it went away: the draft is made from it.
        if (current.current.draft === null || previousKey === undefined || previousKey === "null") { setDraft(saved); return; }
        const previous: unknown = JSON.parse(previousKey);
        const rebased = rebaseGroups(previous, current.current.draft, saved, groups.current);
        // Even a newer edit back to the old saved value must survive the
        // atom update that arrives just before this write's response.
        const sent = tracker.get().request ?? tracker.get().late;
        setDraft(sent ? rebaseGroups(sent.value, current.current.draft, rebased, groups.current) : rebased);
    }, [savedKey, saved, tracker]);
    const discard = () => { setDraft(saved); tracker.reset(); updateError(null); committing.current = false; again.current = false; };
    // The save may or may not have been made: the write failed on its way, or the answer was not
    // of the saved shape. The form keeps the draft and says so.
    const unconfirmed = (id: number) => {
        const sent = tracker.get().request ?? tracker.get().late;
        if (sent?.id === id) unsure();
        tracker.unsent(id);
        updateError("save_unconfirmed");
        settled();
    };
    const submit = async (send: DraftWrite<T>): Promise<void> => {
        if (tracker.get().request) return;
        updateError(null);
        const sent = draft;
        const id = tracker.sent(sent);
        // Whether this save's answer is still taken: an older save's, or one put back, is not.
        const answering = () => tracker.get().request?.id === id || tracker.get().late?.id === id;
        try {
            // A write takes a draft, never the null of a form not made yet (#1650, decided 1).
            if (sent === null || sent === undefined) throw new TypeError("There is no draft to save.");
            // The draft reads the answer: the write waits for it. A write other than the form's own
            // gives no patch to keep.
            lastPatch.current = undefined;
            const response = await send(sent, tracker.writeOf(id, AWAIT_ANSWER));
            if (!answering()) return;
            const reply = typeof response === "object" ? response : null;
            if (reply?.status === 200) {
                const canonical = answeredValue(reply.result, savedFromResponse);
                // An answer that is not of the saved shape: what was saved is not known.
                if (canonical === undefined && savedFromResponse) {
                    unconfirmed(id);
                    return;
                }
                setDraft(value => rebaseGroups(sent, value, canonical, groups.current));
                previousSavedKey.current = JSON.stringify(canonical);
                // The core answers in order: a save sent before this one has been made, or not.
                uncertain.current = undefined;
                tracker.answered(id, true);
                updateError(null);
                settled();
            } else if (response === false || reply?.status) {
                // Keep failed writes dirty even if a refresh has the same value. A refusal that ran
                // came after the earlier save under the same lock, which has been made or not. A 423
                // did not run (its lock stayed busy, or start-up had not ended): the earlier save
                // may still be made, and the next patch still sends what it gave.
                if (reply?.status && reply.status !== 423) uncertain.current = undefined;
                tracker.answered(id, false, reply?.result);
                settled();
            } else {
                // An answer without a status (a write of another shape): its request has ended, so no
                // answer is left to wait for (#1327). Whether it was saved is not known.
                unconfirmed(id);
            }
        } catch {
            if (!answering()) return;
            unconfirmed(id);
        }
    };
    // #1111, decided 3: the group saves when focus leaves it, a choice at once, and an edit made
    // while a save waits once that save ends.
    const accepted = (value: DraftState<T>) => value !== null && value !== undefined && !!(typeof canSave === "function" ? canSave(value) : canSave);
    const commit = (send: DraftWrite<T> | undefined = write) => {
        if (!send || !dirty) return;
        if (saving || committing.current) { again.current = true; return; }
        if (!accepted(draft)) return;
        committing.current = true;
        void submit(send);
    };
    // An edit of the form: after a failed save, the form is edited again, not failed (saveMachine.ts).
    const edit = (update: SetStateAction<DraftState<T>>) => { setDraft(update); tracker.edited(); };
    const change = (update: SetStateAction<DraftState<T>>) => { edit(update); setChangeCount(count => count + 1); };
    // The render after a change has the changed draft, which this render's commit reads.
    const latestCommit = useRef(commit);
    latestCommit.current = commit;
    useEffect(() => { if (changeCount) latestCommit.current(); }, [changeCount]);
    const groupElement = useRef<TargetHolder | null>(null);
    const group = (element: TargetHolder | null) => { groupElement.current = element; };
    // Whether a blur takes focus outside the group (not from one of its fields to another).
    const leaves = (event?: { relatedTarget: EventTarget | null }) => {
        const next = event?.relatedTarget ?? null;
        return !(next && groupElement.current?.contains(next));
    };
    const leave = (event?: { relatedTarget: EventTarget | null }) => { if (leaves(event)) commit(); };
    const escapeKey = (event: Pick<KeyboardEvent<HTMLElement>, "key" | "target" | "preventDefault">) => {
        if (event.key !== "Escape" || !dirty || saving || !typesText(event.target)) return;
        event.preventDefault();
        discard();
    };
    // In a group around fields drawn by other parts, Enter in a one-line text field saves too (#1111,
    // decided 1): a form with several fields and no submit button does not submit on Enter itself.
    const groupKeyDown = (event: Pick<KeyboardEvent<HTMLElement>, "key" | "target" | "preventDefault">) => {
        if (event.key === "Enter" && typesText(event.target) && isRecord(event.target) && event.target.tagName === "INPUT") {
            event.preventDefault();
            commit();
            return;
        }
        escapeKey(event);
    };
    const saveSoon = () => setChangeCount(count => count + 1);
    const groupProps: DraftGroupProps = {
        onBlur: event => { if (!event.currentTarget.contains(event.relatedTarget)) commit(); },
        onKeyDown: groupKeyDown,
        // The field's own handler has changed the draft; the render after both has the choice.
        onChange: event => { if (choosesAtOnce(event.target)) saveSoon(); },
        onPointerUp: event => { if (slides(event.target)) saveSoon(); },
        onKeyUp: event => { if (slides(event.target)) saveSoon(); },
    };
    const saveState: SaveState = machine.failure ? "save_failed" : saving ? "saving" : dirty ? "unsaved" : "saved";
    return {
        // The saved value until the draft is made from it, a render later: a form does not flash
        // its loading state when the value is already known (#912).
        draft: draft ?? saved ?? null,
        setDraft: edit, dirty, saving, discard, submit, saveState, failure: machine.failure, commit, change, group, leaves, leave,
        escape: escapeKey, groupProps,
    };
}

// An edit of the draft that is there, for `change` and `setDraft` (#1655 ★4): the edit gets the
// draft, never a missing one. A missing draft is left as it is: null until the hook makes it from
// the first saved value, a render after the form starts showing that value, and undefined while
// the saved value is. An edit made before the draft is made is dropped, as the forms' own checks
// dropped it.
export function ifDrafted<T>(edit: (draft: T) => T): (previous: DraftState<T>) => DraftState<T> {
    return previous => previous === null || previous === undefined ? previous : edit(previous);
}
