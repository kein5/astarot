import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, stubGlobals, eventTarget, fieldOf, unchecked } from "../test/hookHarness.ts";
import { requestClock } from "../test/featureAnswers.ts";
import { rebaseDraft } from "./draftRebase.ts";
import type { DraftPatchWrite, DraftWrite, SettingsDraft } from "./useSettingsDraft.tsx";
import type { Answer } from "../common/ipcClient.ts";

// The form the tests edit: a vocabulary and a model.
interface Vocabulary {
    vocabulary: { terms: string[] };
    model: string;
}
interface Request {
    value: Vocabulary;
    resolve: (response: unknown) => void;
}

// A whole form as the tests write it.
const isVocabulary = (value: unknown): value is Vocabulary =>
    Array.isArray(fieldOf(value, "vocabulary", "terms")) && typeof fieldOf(value, "model") === "string";
// The form's draft; a form without one fails here, as reading a field of it would.
const draftOf = (form: SettingsDraft<Vocabulary>) => {
    assert.ok(form.draft);
    return form.draft;
};

const flush = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };
// The options a write was given, without the save's wait for its answer (`late`), and that wait's time.
const withoutLate = (options: unknown) => {
    const { late: _late, ...rest } = unchecked<Record<string, unknown>>(options);
    return rest;
};
const lateOf = (options: unknown) => unchecked<{ late?: { afterMs: number } }>(options).late?.afterMs;
// The body of the arrow function that starts at `start` in a source: its block, or its expression up
// to the end of the statement.
const arrowBody = (text: string, start: number) => {
    let depth = 0;
    for (let index = start; index < text.length; index++) {
        const character = text[index];
        if ("([{".includes(character)) depth++;
        else if (")]}".includes(character)) {
            if (depth === 0) return text.slice(start, index);
            depth--;
            if (depth === 0 && character === "}" && text[start] === "{") return text.slice(start, index + 1);
        } else if (depth === 0 && (character === ";" || (character === "," && text[start] !== "{"))) return text.slice(start, index);
    }
    return text.slice(start);
};
async function setup(context: TestContext, savedFromResponse?: (result: unknown) => Vocabulary) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), requests: Request[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const state: { saved: Vocabulary; error: string | null } = { saved: { vocabulary: { terms: [] }, model: "old" }, error: null };
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, 
    });
    // Without patch the form writes its whole draft. Its request keeps the clock the tracker would
    // (requestClock): the save's wait runs out unless the test answers first.
    const write: DraftWrite<Vocabulary> = (value, options) => {
        assert.ok(isVocabulary(value), "the form writes its whole draft");
        const clock = requestClock(options);
        // Test data: the tests answer with only what the draft reads of an answer (status and
        // result), or with false.
        return new Promise<Answer>(resolve => requests.push({ value, resolve: response => { clock.end(); resolve(unchecked<Answer>(response)); } }));
    };
    const updateError = (value: string | null) => { state.error = value; };
    const render = () => {
        runtime.render(() => useSettingsDraft(state.saved, state.error, updateError, { write, savedFromResponse }));
        return runtime.render(() => useSettingsDraft(state.saved, state.error, updateError, { write, savedFromResponse }));
    };
    const edit = () => { render().setDraft({ ...state.saved, vocabulary: { terms: ["VRChat = ブイアールチャット"] } }); render(); };
    const reply = async (index: number, value: Vocabulary) => {
        state.saved = value;
        render();
        requests[index].resolve({ status: 200, result: value });
        await flush();
        return render();
    };
    render();
    // The hook on a runtime of its own, drawn as the test asks: once is a first render.
    const fresh = async () => {
        const own = hooks();
        context.onTestFinished(() => own.unmount());
        const loaded = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), own, {
            "./draftRebase": { rebaseDraft },
        });
        return { runtime: own, useSettingsDraft: loaded.useSettingsDraft, write };
    };
    return { state, requests, render, runtime, edit, reply, write, fresh };
}

test("a successful write adopts canonical vocabulary and clears saving without a timeout", async context => {
    const s = await setup(context);
    s.edit(); s.render().submit(s.write); s.render();
    const canonical = { ...s.state.saved, vocabulary: { terms: ["VRChat=ブイアールチャット"] } };
    const form = await s.reply(0, canonical);
    assert.deepEqual(form.draft, canonical);
    assert.equal(form.dirty, false);
    assert.equal(form.saving, false);
    vi.advanceTimersByTime(5000);
    assert.equal(s.render().saveState, "saved");
});

test("a late owned acknowledgement clears uncertainty but discard revokes ownership", async context => {
    const s = await setup(context);
    s.edit(); s.render().submit(s.write); s.render();
    vi.advanceTimersByTime(5000); s.render();
    const canonical = { ...s.state.saved, vocabulary: { terms: ["VRChat=ブイアールチャット"] } };
    assert.equal((await s.reply(0, canonical)).saveState, "saved");
    s.edit(); s.render().submit(s.write); s.render();
    s.render().discard(); s.render();
    s.render().setDraft({ ...draftOf(s.render()), model: "newer" }); s.render();
    assert.equal(draftOf(await s.reply(1, canonical)).model, "newer");
    assert.equal(s.render().saveState, "unsaved");
});

test("direct-voice responses acknowledge their nested settings without adopting runtime state", async context => {
    // The reply's settings, which this test sends as the form's value.
    const s = await setup(context, value => {
        const settings = fieldOf(value, "settings");
        assert.ok(isVocabulary(settings), "the reply carries the form's settings");
        return settings;
    });
    s.edit(); s.render().submit(s.write); s.render();
    const canonical = { ...s.state.saved, vocabulary: { terms: ["VRChat=ブイアールチャット"] } };
    s.state.saved = canonical;
    s.requests[0].resolve({ status: 200, result: { requested: false, generation: 3, settings: canonical } });
    await flush();
    assert.deepEqual(s.render().draft, canonical);
    assert.equal(s.render().saveState, "saved");
});

test("canonical acknowledgement preserves edits made after submission", async context => {
    const s = await setup(context);
    s.edit(); s.render().submit(s.write);
    s.render().setDraft({ ...draftOf(s.render()), model: "newer" }); s.render();
    const canonical = { ...s.state.saved, vocabulary: { terms: ["VRChat=ブイアールチャット"] } };
    const form = await s.reply(0, canonical);
    assert.deepEqual(form.draft, { ...canonical, model: "newer" });
    assert.equal(form.dirty, true);
    assert.equal(form.saving, false);
});

test("editing back to the old saved value while saving survives the response atom update", async context => {
    const s = await setup(context);
    s.edit(); s.render().submit(s.write); s.render();
    s.render().setDraft({ ...draftOf(s.render()), vocabulary: { terms: [] } }); s.render();
    const canonical = { ...s.state.saved, vocabulary: { terms: ["VRChat=ブイアールチャット"] } };
    const form = await s.reply(0, canonical);
    assert.deepEqual(draftOf(form).vocabulary.terms, []);
    assert.equal(form.dirty, true);
    assert.equal(form.saving, false);
});

test("an identical GET cannot acknowledge a write and an older response cannot confirm its retry", async context => {
    const s = await setup(context);
    s.edit(); s.render().submit(s.write); s.render();
    s.state.saved = structuredClone(s.requests[0].value); s.render();
    assert.equal(s.render().saving, true);
    vi.advanceTimersByTime(5000); s.render();
    assert.equal(s.state.error, "save_unconfirmed");
    s.state.error = null; s.render();
    assert.equal(s.render().saveState, "save_failed", "a refresh clearing the feature error still cannot confirm delivery");
    assert.equal(s.render().dirty, true);
    s.render().setDraft({ ...draftOf(s.render()), model: "newer" }); s.render();
    s.render().submit(s.write); s.render();
    await s.reply(0, s.requests[0].value);
    assert.equal(s.render().saving, true);
    await s.reply(1, s.requests[1].value);
    assert.equal(s.render().saveState, "saved");
});

test("another request's failure on the page neither marks an unedited form failed nor ends a save (#458)", async context => {
    const s = await setup(context);
    s.state.error = "voice_request_failed";
    assert.equal(s.render().saveState, "saved", "a failed mute is not a failed save");
    s.state.error = null;
    s.edit(); s.render().submit(s.write); s.render();
    s.state.error = "voice_request_failed"; s.render();
    assert.equal(s.render().saving, true, "the save stays in progress until its own reply");
    assert.equal(s.render().saveState, "saving");
    const canonical = { ...s.state.saved, vocabulary: { terms: ["VRChat=ブイアールチャット"] } };
    assert.equal((await s.reply(0, canonical)).saveState, "saved");
});

test("a write that throws stays failed until the next save or discard", async context => {
    const s = await setup(context);
    s.edit();
    await s.render().submit(() => Promise.reject(new Error("closed")));
    assert.equal(s.state.error, "save_unconfirmed");
    s.state.error = null;
    assert.equal(s.render().saveState, "save_failed");
    s.render().discard();
    assert.equal(s.render().saveState, "saved");
});

for (const response of [false, { status: 400 }]) test(`a rejected draft remains failed even after an identical refresh: ${JSON.stringify(response)}`, async context => {
    const s = await setup(context);
    s.edit();
    const saving = s.render().submit(s.write); s.render();
    s.state.saved = structuredClone(s.requests[0].value);
    s.state.error = "specific_backend_error";
    s.render();
    s.requests[0].resolve(response); await saving;
    assert.equal(s.render().dirty, true);
    assert.equal(s.render().saveState, "save_failed");
    assert.equal(s.state.error, "specific_backend_error");
    s.state.error = null;
    assert.equal(s.render().saveState, "save_failed");
    s.render().discard();
    assert.equal(s.render().saveState, "saved");
});

// CT-43 (docs/spec/contracts.md): leaving with a refused or unsaved value drops it without asking.
// A form drawn again from scratch, as leaving the page and coming back draws it, starts from the
// saved values with nothing to save, and leaving sent nothing.
for (const response of [false, { status: 400 }]) test(`a draft whose save failed is gone after leaving the page and coming back: ${JSON.stringify(response)}`, async context => {
    const s = await setup(context);
    s.edit();
    const saving = s.render().submit(s.write);
    s.render();
    s.requests[0].resolve(response); await saving;
    assert.equal(s.render().saveState, "save_failed");
    assert.notDeepEqual(draftOf(s.render()), s.state.saved);
    s.runtime.remount();
    s.render();
    assert.deepEqual([draftOf(s.render()), s.render().dirty, s.render().saveState], [s.state.saved, false, "saved"]);
    assert.equal(s.requests.length, 1, "leaving sends nothing");
});

// CT-43 (docs/spec/contracts.md): leaving is not guarded.
// #1111, decided 4: a form saves by itself, so leaving the page or the app with an edit drops it
// without asking first.
test("a draft with an edit does not guard leaving the page or the app", async context => {
    const runtime = hooks(), window = eventTarget();
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft },
    });
    const saved: Vocabulary = { vocabulary: { terms: [] }, model: "old" };
    const write: DraftWrite<Vocabulary> = () => new Promise<Answer>(() => {});
    const render = () => runtime.render(() => useSettingsDraft(saved, null, () => {}, { write }));
    render();
    render().setDraft({ ...saved, model: "new" });
    assert.equal(render().dirty, true);
    assert.deepEqual(window.added.filter(([type]) => type === "vrct:settings-leave" || type === "beforeunload"), []);
});

// CT-43 (docs/spec/contracts.md): a choice saves by itself, and a refused one is not sent.
// #1111, decided 3: a group that saves by itself. A choice saves at once, focus leaving the group
// saves it (not focus moving inside it), an edit made while a save waits is saved once that save
// ends, a refused draft is not sent, and Escape in a text field puts the saved values back.
test("a group that saves by itself saves a choice at once, on leaving, and after the save that waits", async context => {
    const runtime = hooks(), sent: Vocabulary[] = [], answers: ((response: unknown) => void)[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, 
    });
    let saved: Vocabulary = { vocabulary: { terms: [] }, model: "old" };
    const write: DraftWrite<Vocabulary> = value => {
        assert.ok(isVocabulary(value));
        sent.push(value);
        return new Promise<Answer>(resolve => answers.push(response => resolve(unchecked<Answer>(response))));
    };
    const canSave = (draft: Vocabulary) => draft.model !== "";
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, { write, canSave }));
        return runtime.render(() => useSettingsDraft(saved, null, () => {}, { write, canSave })); };
    const answer = async (value: Vocabulary) => { saved = value; render(); answers.shift()?.({ status: 200, result: value }); await flush(); return render(); };
    render();
    // A choice: saved at once.
    render().change(previous => previous && { ...previous, model: "new" });
    render();
    assert.deepEqual(sent.map(value => value.model), ["new"]);
    // Typed while that save waits, and focus leaves: saved once the first save ends.
    render().setDraft(previous => previous && { ...previous, vocabulary: { terms: ["VRChat"] } });
    render().leave({ relatedTarget: null });
    assert.equal(sent.length, 1);
    await answer({ vocabulary: { terms: [] }, model: "new" });
    assert.deepEqual(sent.at(-1)?.vocabulary.terms, ["VRChat"]);
    await answer({ vocabulary: { terms: ["VRChat"] }, model: "new" });
    // Focus moving inside the group saves nothing; leaving it saves.
    const form = render(), inside = unchecked<EventTarget>({});
    form.group({ contains: target => target === inside });
    form.setDraft(previous => previous && { ...previous, vocabulary: { terms: ["Quest"] } });
    render().leave({ relatedTarget: inside });
    assert.equal(sent.length, 2);
    // Escape in a checkbox does nothing; in a text field it puts the saved values back.
    let prevented = 0;
    render().escape({ key: "Escape", target: unchecked<EventTarget>({ tagName: "INPUT", type: "checkbox" }), preventDefault: () => { prevented++; } });
    assert.deepEqual(render().draft?.vocabulary.terms, ["Quest"]);
    render().escape({ key: "Escape", target: unchecked<EventTarget>({ tagName: "INPUT", type: "text" }), preventDefault: () => { prevented++; } });
    assert.deepEqual([render().draft?.vocabulary.terms, prevented], [["VRChat"], 1]);
    // A draft the form refuses is not sent.
    render().setDraft(previous => previous && { ...previous, model: "" });
    render().leave({ relatedTarget: null });
    render().commit();
    assert.equal(sent.length, 2);
});

// #1111: a blur that reaches two elements around the group (or the same leave twice) in one render
// sends the draft once.
test("leaving a group twice in one render saves once", async context => {
    const runtime = hooks(), sent: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, 
    });
    const saved: Vocabulary = { vocabulary: { terms: [] }, model: "old" };
    const write: DraftWrite<Vocabulary> = value => { sent.push(value); return new Promise<Answer>(() => {}); };
    const render = () => runtime.render(() => useSettingsDraft(saved, null, () => {}, { write }));
    render();
    render().setDraft(previous => previous && { ...previous, model: "new" });
    const form = render();
    const outside = { currentTarget: { contains: () => false }, relatedTarget: null };
    form.groupProps.onBlur(outside);
    form.groupProps.onBlur(outside);
    render();
    assert.equal(sent.length, 1);
});

// #1111: the element around a group whose fields other parts draw. A list or a check box saves at
// once, a slider when let go, Enter in a one-line text field saves, and typing or Enter in a
// multi-line field does not.
test("a group's element saves a choice at once, a slider when let go and a line on Enter", async context => {
    const runtime = hooks(), sent: Vocabulary[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, 
    });
    let saved: Vocabulary = { vocabulary: { terms: [] }, model: "old" };
    const answers: (() => void)[] = [];
    const write: DraftWrite<Vocabulary> = value => {
        assert.ok(isVocabulary(value));
        sent.push(value);
        return new Promise<Answer>(resolve => answers.push(() => resolve(unchecked<Answer>({ status: 200, result: value }))));
    };
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, { write }));
        return runtime.render(() => useSettingsDraft(saved, null, () => {}, { write })); };
    const answer = async () => { saved = sent[sent.length - 1]; render(); answers.shift()?.(); await flush(); render(); };
    const edit = (model: string) => render().setDraft(previous => previous && { ...previous, model });
    const target = (tagName: string, type?: string) => unchecked<EventTarget>({ tagName, type });
    render();
    const cases: [string, (props: ReturnType<typeof render>["groupProps"]) => void, boolean][] = [
        ["a list", props => props.onChange({ target: target("SELECT") }), true],
        ["a check box", props => props.onChange({ target: target("INPUT", "checkbox") }), true],
        ["typing in a line", props => props.onChange({ target: target("INPUT", "text") }), false],
        ["a slider moving", props => props.onChange({ target: target("INPUT", "range") }), false],
        ["a slider let go", props => props.onPointerUp({ target: target("INPUT", "range") }), true],
        ["a slider moved by keys", props => props.onKeyUp({ target: target("INPUT", "range") }), true],
        ["Enter in a line", props => props.onKeyDown({ key: "Enter", target: target("INPUT", "text"), preventDefault() {} }), true],
        ["Enter in a text area", props => props.onKeyDown({ key: "Enter", target: target("TEXTAREA"), preventDefault() {} }), false],
        // Focus moving from one of the group's fields to another stays in the group; leaving it saves.
        ["focus moving within the group", props => props.onBlur({ currentTarget: { contains: next => next !== null }, relatedTarget: target("INPUT", "text") }), false],
        ["focus leaving the group", props => props.onBlur({ currentTarget: { contains: next => next !== null }, relatedTarget: null }), true],
        // Letting go of anything but a slider saves nothing by itself.
        ["a press let go on a list", props => props.onPointerUp({ target: target("SELECT") }), false],
        ["a key let go in a line", props => props.onKeyUp({ target: target("INPUT", "text") }), false],
    ];
    for (const [what, act, saves] of cases) {
        const before = sent.length;
        edit(what);
        act(render().groupProps);
        render(); render();
        assert.equal(sent.length - before, saves ? 1 : 0, what);
        if (saves) await answer();
        else { render().discard(); render(); }
    }
});

// #1327: a form reads the answer to its save, so its write says it waits for the answer, and how long
// before the save is said to be unconfirmed (`late`, which the request's clock counts). Each form's
// own write function passes both on to the request. TypeScript accepts a write that drops them (a
// function with fewer parameters fits the type), so the forms' sources are read here.
test("a form's write waits for its answer, and every form passes that on", async context => {
    const runtime = hooks(), given: unknown[][] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const awaitAnswer = { awaited: true };
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, "../common/ipcClient.ts": { AWAIT_ANSWER: awaitAnswer },
    });
    const write: DraftWrite<{ a: number }> = async (...args) => { given.push(args); return unchecked<Answer>({ status: 200, result: { a: 2 } }); };
    const saved = { a: 1 };
    const render = () => runtime.render(() => useSettingsDraft(saved, null, () => {}, { write }));
    render();
    render().setDraft({ a: 2 });
    await render().submit(write);
    assert.deepEqual(given.map(([value, options]) => [value, withoutLate(options)]), [[{ a: 2 }, awaitAnswer]]);
    assert.equal(lateOf(given[0][1]), 5000, "the save's wait goes with its request");

    const { readdirSync, readFileSync } = await import("node:fs");
    const sources = (dir: URL): URL[] => readdirSync(dir, { withFileTypes: true }).flatMap(entry =>
        entry.isDirectory() ? sources(new URL(`${entry.name}/`, dir))
            : /\.tsx$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name) ? [new URL(entry.name, dir)] : []);
    const forms = sources(new URL("../../views/", import.meta.url)).map(file => ({ file: file.pathname, text: readFileSync(file, "utf8") }))
        .filter(({ text }) => text.includes("useSettingsDraft("));
    assert.ok(forms.length >= 10, String(forms.length));
    for (const { file, text } of forms) {
        // An arrow given as the form's write (or its patch), or a write function of the form's own.
        const writes = [...text.matchAll(/\b(?:write|patch): (?:\(([^)]*)\)|(\w+)) =>\s*/g), ...text.matchAll(/\bconst write = (?:async )?(?:\(([^)]*)\)|(\w+)) =>\s*/g)]
            .map(match => [match[1] ?? match[2], arrowBody(text, (match.index ?? 0) + match[0].length)]);
        assert.ok(writes.length > 0, file);
        for (const [params, body] of writes) {
            // The options are the write's second parameter, passed on whole: to the setter, to
            // saveInline (which makes them inline) or spread under INLINE.
            const options = params.split(",")[1]?.split(":")[0].trim();
            assert.ok(options && new RegExp(`(, ${options}\\)|\\.\\.\\.${options}\\b)`).test(body),
                `the write in ${file} passes on what its save waits for: ${body}`);
        }
    }
});

// #1332: when the saved value goes away (the core stopped), the page stays drawn with its draft
// (#1334), but nothing in it counts as edited or is saved, and the form is made again from the next
// saved value.
test("a draft whose saved value went away is kept for the page but never saved, and made again from the next one", async context => {
    const s = await setup(context);
    s.edit();
    const edited = s.render().draft;
    const saving = s.render().submit(s.write); s.render();
    const saved = s.state.saved;
    Object.assign(s.state, { saved: null });
    s.render();
    const gone = s.render();
    assert.deepEqual([gone.draft, gone.dirty, gone.saving, gone.saveState], [edited, false, false, "saved"]);
    gone.commit();
    gone.setDraft({ vocabulary: { terms: ["typed meanwhile"] }, model: "x" });
    s.render().commit();
    assert.equal(s.requests.length, 1, "nothing is saved from a draft without its saved value");
    // The save that waited is answered after all: it changes nothing.
    s.requests[0].resolve({ status: 200, result: saved }); await saving;
    assert.equal(s.render().saving, false);
    const next = { vocabulary: { terms: ["Quest = クエスト"] }, model: "new" };
    s.state.saved = next;
    s.render();
    const made = s.render();
    assert.deepEqual([made.draft, made.dirty, made.saveState], [next, false, "saved"], "the edits made before are not kept");
    // Gone as undefined, too.
    s.edit();
    Object.assign(s.state, { saved: undefined });
    s.render(); s.render();
    s.state.saved = saved;
    s.render();
    assert.deepEqual([s.render().draft, s.render().dirty], [saved, false]);
});

test("after a failed save an edit is an edit again, and the failure is no longer said", async context => {
    const s = await setup(context);
    s.edit();
    const saving = s.render().submit(s.write); s.render();
    s.requests[0].resolve({ status: 400, result: { error_code: "vocabulary_invalid" } }); await saving;
    assert.deepEqual([s.render().saveState, s.render().failure], ["save_failed", { reason: "refused", result: { error_code: "vocabulary_invalid" } }]);
    s.edit();
    assert.deepEqual([s.render().saveState, s.render().failure], ["unsaved", null]);
});

test("a save not answered in time says so, and its late answer still confirms it", async context => {
    const s = await setup(context);
    s.edit();
    s.render().submit(s.write); s.render();
    vi.advanceTimersByTime(5000);
    assert.deepEqual([s.render().saveState, s.render().failure, s.state.error], ["save_failed", { reason: "unconfirmed" }, "save_unconfirmed"]);
    assert.equal(s.render().dirty, true, "what the form holds is not known to be saved");
    const canonical = { ...s.state.saved, vocabulary: { terms: ["VRChat=ブイアールチャット"] } };
    assert.deepEqual([(await s.reply(0, canonical)).saveState, s.render().failure], ["saved", null]);
});

test("the form shows the saved value until its draft is made, without a render of nothing", async context => {
    const s = await setup(context);
    const { runtime, useSettingsDraft, write } = await s.fresh();
    const first = runtime.render(() => useSettingsDraft(s.state.saved, null, () => {}, { write }));
    assert.equal(first.draft, s.state.saved);
    const other = await s.fresh();
    assert.equal(other.runtime.render(() => other.useSettingsDraft(null, null, () => {}, { write })).draft, null, "nothing before a saved value");
});

// #1650, decided 1: a write takes a draft. The first render shows the saved value but holds no
// draft yet; a save asked then writes nothing and says it is unconfirmed.
test("a save asked before the draft is made writes nothing", async context => {
    const s = await setup(context);
    const { runtime, useSettingsDraft } = await s.fresh();
    const written: unknown[] = [], errors: (string | null)[] = [];
    const write: DraftWrite<Vocabulary> = value => { written.push(value); return new Promise<Answer>(() => {}); };
    void runtime.render(() => useSettingsDraft(s.state.saved, null, code => { errors.push(code); }, { write })).submit(write);
    await flush();
    assert.deepEqual([written, errors], [[], [null, "save_unconfirmed"]]);
});

// A form's `patch`, in place of `write`, is given only the draft's fields that differ from the
// saved value, for a setter that merges them, and the answer it waits for.
test("a form's patch is given only the changed fields", async context => {
    const runtime = hooks(), given: unknown[][] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const awaitAnswer = { awaited: true };
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, "../common/ipcClient.ts": { AWAIT_ANSWER: awaitAnswer },
    });
    const saved: Vocabulary = { vocabulary: { terms: [] }, model: "old" };
    const patch: DraftPatchWrite = (...args) => { given.push(args); return new Promise<Answer>(() => {}); };
    const render = () => runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch }));
    render();
    render().setDraft({ ...saved, model: "new" });
    render().commit();
    assert.deepEqual(given.map(([value, options]) => [value, withoutLate(options)]), [[{ model: "new" }, awaitAnswer]]);
    assert.equal(lateOf(given[0][1]), 5000);
});

// A save whose answer did not come in time may still be made before the next one, so the next
// patch also has the fields that differ from what it sent: an edit back to the saved value goes.
test("a patch after a save not answered in time has an edit back to the saved value", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), given: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft },
    });
    const saved: Vocabulary = { vocabulary: { terms: [] }, model: "old" };
    const answers: ((answer: unknown) => void)[] = [];
    const patch: DraftPatchWrite = (value, options) => {
        given.push(value);
        const clock = requestClock(options);
        return new Promise<Answer>(resolve => answers.push(answer => { clock.end(); resolve(unchecked<Answer>(answer)); }));
    };
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); return runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); };
    render().setDraft({ ...saved, model: "new" });
    render().commit();
    // Back to the saved model while the first save waits: it is saved once that save ends.
    render().setDraft(saved);
    render().commit();
    assert.deepEqual(given, [{ model: "new" }]);
    vi.advanceTimersByTime(5000);
    render(); render();
    assert.deepEqual(given, [{ model: "new" }, { model: "old" }], "the first save may still be made: the model goes back with the next");
    // Once a save is answered the earlier one has been made or not, and a patch is the changed fields again.
    answers[1]({ status: 200, result: saved });
    await flush();
    render().setDraft({ ...saved, vocabulary: { terms: ["猫=ねこ"] } });
    render().commit();
    assert.deepEqual(given.at(-1), { vocabulary: { terms: ["猫=ねこ"] } });
});

// A save not answered in time is remembered by the fields it sent, not by its whole draft: a field it
// did not send, which another window saved meanwhile, is not sent with the next patch.
test("a patch after a save not answered in time leaves out a field that save did not send", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), given: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft },
    });
    let saved: Vocabulary = { vocabulary: { terms: [] }, model: "a" };
    const answers: ((answer: unknown) => void)[] = [];
    const patch: DraftPatchWrite = (value, options) => {
        given.push(value);
        const clock = requestClock(options);
        return new Promise<Answer>(resolve => answers.push(answer => { clock.end(); resolve(unchecked<Answer>(answer)); }));
    };
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); return runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); };
    render().setDraft({ ...saved, vocabulary: { terms: ["猫=ねこ"] } });
    render().commit();
    vi.advanceTimersByTime(5000);
    render(); render();
    // Another window puts in model b while that save's outcome is not known; the draft takes it.
    saved = { ...saved, model: "b" };
    assert.equal(render().draft?.model, "b");
    const draft = render().draft;
    assert.ok(draft);
    render().setDraft({ ...draft, vocabulary: { terms: ["猫=ねこ", "犬=いぬ"] } });
    render().commit();
    assert.deepEqual(given, [{ vocabulary: { terms: ["猫=ねこ"] } }, { vocabulary: { terms: ["猫=ねこ", "犬=いぬ"] } }],
        "the model, which the first save did not send, is left to the saved value");
});

// A field put back to its default after a save not answered in time, which the saved value does not
// have, still goes as null: that save may yet be made.
test("a field an unanswered save set and the draft then drops goes as null", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), given: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft },
    });
    const saved: { model: string; silence?: number } = { model: "a" };
    const patch: DraftPatchWrite = (value, options) => {
        given.push(value);
        requestClock(options);
        return new Promise<Answer>(() => {});
    };
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); return runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); };
    render().setDraft({ ...saved, silence: 600 });
    render().commit();
    vi.advanceTimersByTime(5000);
    render(); render();
    // The next save changes the model and puts the silence back to its default.
    render().setDraft({ model: "b" });
    render().commit();
    assert.deepEqual(given, [{ silence: 600 }, { model: "b", silence: null }]);
});

// Two saves not answered in time: either may still be made, the first after the second (a 423 for
// the second, which did not run). The next patch sends the fields of both as the draft holds them,
// even a field whose value the second sent.
test("a patch after two saves not answered in time sends the fields of both", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), given: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft },
    });
    const saved: Vocabulary = { vocabulary: { terms: [] }, model: "old" };
    const patch: DraftPatchWrite = (value, options) => {
        given.push(value);
        requestClock(options);
        return new Promise<Answer>(() => {});
    };
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); return runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); };
    render().setDraft({ ...saved, model: "new" });
    render().commit();
    render().setDraft(saved);
    render().commit();
    vi.advanceTimersByTime(5000);
    render(); render();
    vi.advanceTimersByTime(5000);
    render(); render();
    assert.deepEqual(given, [{ model: "new" }, { model: "old" }]);
    render().setDraft({ ...saved, vocabulary: { terms: ["猫=ねこ"] } });
    render().commit();
    assert.deepEqual(given.at(-1), { vocabulary: { terms: ["猫=ねこ"] }, model: "old" }, "the first save may still be made after the second");
});

// A 423 is answered without running: its lock stayed busy, or start-up had not ended. A save not
// answered in time before it may still be made, so the patch after it still sends what that save gave.
test("a save refused as busy keeps the fields of a save not answered in time before it", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), given: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft },
    });
    const saved: Vocabulary = { vocabulary: { terms: [] }, model: "old" };
    const answers: ((answer: unknown) => void)[] = [];
    const patch: DraftPatchWrite = (value, options) => {
        given.push(value);
        const clock = requestClock(options);
        return new Promise<Answer>(resolve => answers.push(answer => { clock.end(); resolve(unchecked<Answer>(answer)); }));
    };
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); return runtime.render(() => useSettingsDraft(saved, null, () => {}, { patch })); };
    render().setDraft({ ...saved, model: "new" });
    render().commit();
    // Back to the saved model while the first save waits: sent once that save is not answered in time.
    render().setDraft(saved);
    render().commit();
    vi.advanceTimersByTime(5000);
    render(); render();
    assert.deepEqual(given, [{ model: "new" }, { model: "old" }]);
    answers[1]({ status: 423, result: "Locked endpoint (busy)" });
    await flush();
    render().commit();
    assert.deepEqual(given.at(-1), { model: "old" }, "the first save may still be made: the model still goes back");
    // A refusal that ran came after the first save under the same lock: a patch is the changed fields again.
    answers[2]({ status: 400, result: { message: "Invalid" } });
    await flush();
    render().setDraft({ ...saved, vocabulary: { terms: ["猫=ねこ"] } });
    render().commit();
    assert.deepEqual(given.at(-1), { vocabulary: { terms: ["猫=ねこ"] } });
});

// Fields saved as one (a model and its index): a patch with one of them gives the others as the
// draft holds them, so the setter never keeps another window's value beside the one changed here.
test("a patch with one field of a group gives the rest of the group", async context => {
    const runtime = hooks(), given: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft },
    });
    let saved = { model: "a.pth", index: "a.index", pitch: 0 };
    const answers: ((answer: unknown) => void)[] = [];
    const patch: DraftPatchWrite = (value, options) => {
        given.push(value);
        const clock = requestClock(options);
        return new Promise<Answer>(resolve => answers.push(answer => { clock.end(); resolve(unchecked<Answer>(answer)); }));
    };
    const options = { patch, together: [["model", "index"]] as const };
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, options)); return runtime.render(() => useSettingsDraft(saved, null, () => {}, options)); };
    render().setDraft({ ...saved, model: "b.pth" });
    render().commit();
    assert.deepEqual(given, [{ model: "b.pth", index: "a.index" }], "the index as the form holds it goes with the model");
    saved = { ...saved, model: "b.pth" };
    answers[0]({ status: 200, result: saved });
    await flush();
    render().setDraft({ ...saved, pitch: 2 });
    render().commit();
    assert.deepEqual(given.at(-1), { pitch: 2 }, "a field of no group goes alone");
});

// The core leaves out a realtime source's follow_devices where the device implies it, so the
// answer to a save of the language has none. A device chosen while that save waited keeps the
// follow_devices it came with, and the next patch gives it: without it, the core would keep the
// source following the Device page beside the device.
test("a field added while a save waits stays in the next patch though the answer leaves it out", async context => {
    const runtime = hooks(), given: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft },
    });
    let saved: Record<string, unknown> = { mic: { language: "ja", endpoint: null, follow_default: true } };
    const answers: ((answer: unknown) => void)[] = [];
    const patch: DraftPatchWrite = (value, options) => {
        given.push(value);
        const clock = requestClock(options);
        return new Promise<Answer>(resolve => answers.push(answer => { clock.end(); resolve(unchecked<Answer>(answer)); }));
    };
    const options = { patch, patchDepth: 1, together: [["mic.endpoint", "mic.follow_default", "mic.follow_devices"]] as const };
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, options)); return runtime.render(() => useSettingsDraft(saved, null, () => {}, options)); };
    render().setDraft({ mic: { language: "en", endpoint: null, follow_default: true } });
    render().commit();
    assert.deepEqual(given, [{ mic: { language: "en" } }]);
    render().setDraft({ mic: { language: "en", endpoint: "D", follow_default: false, follow_devices: false } });
    saved = { mic: { language: "en", endpoint: null, follow_default: true } };
    answers[0]({ status: 200, result: saved });
    await flush();
    render().commit();
    assert.deepEqual(given.at(-1), { mic: { endpoint: "D", follow_default: false, follow_devices: false } });
});

// A source's input is one choice of three fields. A device pinned while a save of the language
// waits keeps the whole choice when the answer comes, though another window made the source follow
// the Device page meanwhile and the answer leaves out follow_devices: the false the device came
// with is the same as when the save was sent, yet it goes with the device and not with the answer.
test("a group the user changed while a save waits stays whole when the answer leaves one of its fields out", async context => {
    const runtime = hooks(), given: unknown[] = [];
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window: eventTarget() });
    const { useSettingsDraft } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft },
    });
    let saved: Record<string, unknown> = { mic: { language: "ja", endpoint: null, follow_default: true, follow_devices: false } };
    const answers: ((answer: unknown) => void)[] = [];
    const patch: DraftPatchWrite = (value, options) => {
        given.push(value);
        const clock = requestClock(options);
        return new Promise<Answer>(resolve => answers.push(answer => { clock.end(); resolve(unchecked<Answer>(answer)); }));
    };
    const options = { patch, patchDepth: 1, together: [["mic.endpoint", "mic.follow_default", "mic.follow_devices"]] as const };
    const render = () => { runtime.render(() => useSettingsDraft(saved, null, () => {}, options)); return runtime.render(() => useSettingsDraft(saved, null, () => {}, options)); };
    render().setDraft({ mic: { language: "en", endpoint: null, follow_default: true, follow_devices: false } });
    render().commit();
    assert.deepEqual(given, [{ mic: { language: "en" } }]);
    render().setDraft({ mic: { language: "en", endpoint: "D", follow_default: false, follow_devices: false } });
    saved = { mic: { language: "en", endpoint: null, follow_default: true } };
    answers[0]({ status: 200, result: saved });
    await flush();
    render().commit();
    assert.deepEqual(given.at(-1), { mic: { endpoint: "D", follow_default: false, follow_devices: false } });
    // A group the user did not change goes with the newer saved value.
    saved = { mic: { language: "en", endpoint: "D", follow_default: false, follow_devices: false } };
    answers[1]({ status: 200, result: saved });
    await flush();
    render().setDraft({ mic: { language: "fr", endpoint: "D", follow_default: false, follow_devices: false } });
    saved = { mic: { language: "en", endpoint: null, follow_default: true } };
    render(); render();
    assert.deepEqual(render().draft, { mic: { language: "fr", endpoint: null, follow_default: true } });
});

// Down to the levels a setter merges field by field, a patch has only an object's changed fields
// (AR-07 in docs/spec/atomicity.md): the setter keeps what another window saved in the others.
// Below them, and for a list, a changed value is given whole.
test("a patch looks into objects as deep as it is asked, gives a list whole and a field left out as null", async context => {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const { changedFields } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, "../common/ipcClient.ts": { AWAIT_ANSWER: {} },
    });
    const row = { model: "a.gguf", vad_model: "v.gguf", device: "auto" };
    const saved = { version: 1, profiles: { japanese: row, asr: row }, profile_order: ["japanese", "asr"] };
    const edited = { ...saved, profiles: { ...saved.profiles, asr: { ...row, model: "b.gguf", device: "cpu" } } };
    assert.deepEqual(changedFields(saved, saved, 2), {});
    assert.deepEqual(changedFields(edited, saved, 2), { profiles: { asr: { model: "b.gguf", device: "cpu" } } });
    assert.deepEqual(changedFields(edited, saved, 1), { profiles: { asr: edited.profiles.asr } });
    assert.deepEqual(changedFields(edited, saved), { profiles: edited.profiles }, "the top-level fields, unless asked");
    // A list is one value: a changed list is given whole.
    assert.deepEqual(changedFields({ ...saved, profile_order: ["asr"] }, saved, 2), { profile_order: ["asr"] });
    // A field that is not an object in the saved value is given whole.
    assert.deepEqual(changedFields({ profiles: { asr: row } }, { profiles: null }, 2), { profiles: { asr: row } });
    assert.deepEqual(changedFields({ terms: ["a"] }, null, 2), { terms: ["a"] });
    // A field the draft left out goes as null, which the setter takes for its default, in a row
    // too; a field that is null or missing in the saved value is not sent.
    const realtime = { server: "bundled", silence_duration_ms: 600, mic: { language: "ja", endpoint: null } };
    const { silence_duration_ms: _, ...defaulted } = realtime;
    assert.deepEqual(changedFields(defaulted, realtime, 1), { silence_duration_ms: null });
    assert.deepEqual(changedFields({ ...realtime, mic: { endpoint: null } }, realtime, 1), { mic: { language: null } });
    assert.deepEqual(changedFields({ ...defaulted, vad_threshold: undefined }, defaulted, 1), {});
    assert.deepEqual(changedFields({ server: "bundled" }, { server: "bundled", model: null }), {});
});

test("one save at a time, and a new save clears the page's error", async context => {
    const s = await setup(context);
    s.edit();
    s.state.error = "voice_request_failed";
    const form = s.render();
    void form.submit(s.write); void form.submit(s.write);
    assert.equal(s.requests.length, 1, "a second submit while one waits sends nothing");
    assert.equal(s.state.error, null);
    // An answer of no shape ends the request, so nothing is left to wait for: the save is not
    // confirmed (#1327).
    s.requests[0].resolve(true); await flush();
    assert.deepEqual([s.render().saveState, s.render().failure, s.state.error], ["save_failed", { reason: "unsent" }, "save_unconfirmed"]);
});

test("after a save put back or one not answered in time, the form saves again", async context => {
    for (const end of ["discard", "timeout", "gone"] as const) {
        const s = await setup(context);
        s.edit();
        s.render().commit(); s.render();
        assert.equal(s.requests.length, 1, end);
        if (end === "discard") s.render().discard();
        if (end === "timeout") vi.advanceTimersByTime(5000);
        if (end === "gone") { const saved = s.state.saved; Object.assign(s.state, { saved: null }); s.render(); s.state.saved = saved; s.render(); }
        s.render();
        s.edit();
        s.render().commit(); s.render();
        assert.equal(s.requests.length, 2, `${end}: the next leave saves`);
    }
});

test("a save put back says nothing of its answer, nor of its failure", async context => {
    for (const answer of ["taken", "thrown"] as const) {
        const s = await setup(context);
        s.edit();
        const saving = s.render().submit(answer === "taken" ? s.write : () => Promise.reject(new Error("closed"))); s.render();
        s.state.error = "save_unconfirmed";
        s.render().discard();
        assert.equal(s.state.error, null, "putting back clears the page's error");
        if (answer === "taken") s.requests[0].resolve({ status: 200, result: { vocabulary: { terms: ["other"] }, model: "other" } });
        await saving; await flush();
        assert.deepEqual([s.render().draft, s.render().saveState, s.state.error], [s.state.saved, "saved", null], answer);
    }
});

// #1655 ★4: the updater for `change` and `setDraft` hands the edit the draft that is there, and
// leaves a missing one (not made yet, or without a saved value) as it is, without the edit.
test("ifDrafted edits the draft that is there and leaves a missing one as it is", async () => {
    const { ifDrafted } = await loadModule<typeof import("./useSettingsDraft.tsx")>(new URL("./useSettingsDraft.tsx", import.meta.url), hooks(), {
        "./draftRebase": { rebaseDraft },
    });
    const given: Vocabulary[] = [];
    const rename = ifDrafted<Vocabulary>(draft => { given.push(draft); return { ...draft, model: "new" }; });
    const draft: Vocabulary = { vocabulary: { terms: ["Quest = クエスト"] }, model: "old" };
    assert.deepEqual(rename(draft), { vocabulary: { terms: ["Quest = クエスト"] }, model: "new" });
    assert.equal(rename(null), null);
    assert.equal(rename(undefined), undefined);
    assert.deepEqual(given, [draft], "the edit runs only on a draft that is there");
});
