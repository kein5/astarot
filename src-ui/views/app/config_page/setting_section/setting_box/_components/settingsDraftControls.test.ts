import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import type { ReactNode } from "react";
import { hooks, loadModule, find, findIn, componentName, draw as drawElement, fieldOf, stubGlobals, eventTarget, unchecked, kitStandIns, refOf } from "../../../../../../logics/test/hookHarness.ts";
import { rebaseDraft } from "../../../../../../logics/voice/draftRebase.ts";
import type { Answer, WriteOptions } from "../../../../../../logics/common/ipcClient.ts";
import { requestClock } from "../../../../../../logics/test/featureAnswers.ts";

const draftPath = "../../../../../../logics/voice/useSettingsDraft.tsx";
const importsPath = "../../../../../../../logics/voice/useSettingsDraft";
const flush = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };

interface SentRequest {
    value: unknown;
    resolve: (result: Answer) => void;
}

async function setup(context: TestContext, kind: "word" | "message") {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), requests: SentRequest[] = [], window = eventTarget();
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window, document: { body: {} }, requestAnimationFrame: (fn: () => void) => fn() });
    // The save bar is gone (#1111): nothing registers in it.
    const entry: unknown = undefined;
    const { useSettingsDraft } = await loadModule<typeof import("../../../../../../logics/voice/useSettingsDraft.tsx")>(new URL(draftPath, import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, 
    });
    const defaults = { message: { prefix: "", suffix: "" }, translation: { prefix: "(", suffix: ")", separator: "/" }, separator: " ", translation_first: false };
    // The saved value of the form under test: the word list, or the message format.
    const words = { state: "ok", data: ["old"] };
    const format = { state: "ok", data: structuredClone(defaults) };
    const saved: { state: string; data: unknown } = kind === "word" ? words : format;
    // Each save's request keeps the clock the tracker would (requestClock): its wait runs out unless
    // the test answers first.
    const send = (value: unknown, write?: WriteOptions) => {
        const clock = requestClock(write);
        return new Promise<Answer>(resolve => { saved.state = "pending"; requests.push({ value, resolve: answer => { clock.end(); resolve(answer); } }); });
    };
    const Entry = () => null;
    const common = { [importsPath]: { useSettingsDraft }, "../_atoms/_entry/_Entry": { _Entry: Entry }, "../fold/Fold": { Fold: "fold" } };
    let draw: () => ReactNode;
    if (kind === "word") {
        const state = { currentMicWordFilterList: saved, setMicWordFilterList: send,
            updateMicWordFilterList: (fn: (current: typeof saved) => unknown) => { saved.data = fn(saved); saved.state = "ok"; } };
        const { WordFilter } = await loadModule<typeof import("./word_filter/WordFilter.tsx")>(new URL("./word_filter/WordFilter.tsx", import.meta.url), runtime, { "../field_problem/FieldProblem": { FieldProblem: "field-problem" },
            ...common, "@logics_configs": { useTranscription: () => state },
            "@store": { useStore_IsOpenedMicWordFilterList: () => ({ currentIsOpenedMicWordFilterList: { data: true }, updateIsOpenedMicWordFilterList() {} }) },
        });
        draw = () => runtime.render(WordFilter, {});
    } else {
        const { MessageFormat } = await loadModule<typeof import("./message_format/MessageFormat.tsx")>(new URL("./message_format/MessageFormat.tsx", import.meta.url), runtime, { "../field_problem/FieldProblem": { FieldProblem: "field-problem" },
            ...common, "react-i18next": { useTranslation: () => ({ t: (key: string) => key }) },
            "@store": { useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: false } }) },
            "@logics_configs": {}, "@common_components": { ResetButton: "reset" },
            "@ui_configs": { ui_configs: { send_message_format_parts: defaults, received_message_format_parts: defaults } },
        });
        const props = { variable: format, setFunction: send, format_id: "send" as const, label: "Send format" };
        draw = () => runtime.render(MessageFormat, props);
    }
    const render = () => { draw(); return draw(); };
    // InputComponent is intentionally private; exercise the component rendered by the parent.
    const input = () => {
        const node = find(render(), node => componentName(node) === "InputComponent");
        // A function component of MessageFormat.tsx, drawn with the props its parent gave it.
        return node ? drawElement(node) : null;
    };
    const reject = async () => {
        saved.state = "ok";
        const last = requests.at(-1);
        assert.ok(last);
        last.resolve(false); await flush(); render();
    };
    render();
    return { render, input, Entry, requests, saved, defaults, reject, window,
        // The save bar's entry for the form, which a form that saves by itself (#1111) does not have.
        get entry() { return entry; } };
}

// #1111, decided 3: a word added or taken out saves at once. A refused save puts the saved list
// back and says so under the field.
test("word filter saves each addition and deletion at once, and a refused save puts the saved list back", async context => {
    const s = await setup(context, "word");
    findIn(s.render(), node => node.type === s.Entry).props.onChange({ target: { value: "new" } });
    findIn(s.render(), node => node.type === s.Entry).props.onEnterPressed();
    s.render(); s.render();
    assert.equal(s.entry, undefined, "not in the save bar");
    assert.equal(s.saved.state, "pending");
    assert.deepEqual(s.requests.map(request => request.value), [["old", "new"]]);
    await s.reject(); s.render();
    assert.ok(!find(s.render(), node => node.props?.value === "new"), "the saved list is back");
    assert.ok(find(s.render(), node => node.type === "field-problem"), "and the refusal is said");
    const row = findIn(s.render(), node => node.props?.value === "old");
    row.props.deleteAction("old", {}); s.render(); s.render();
    assert.deepEqual(s.requests.at(-1)?.value, []);
    s.requests.at(-1)?.resolve(unchecked<Answer>({ status: 200, result: [] })); s.saved.data = []; s.saved.state = "ok";
    await flush(); s.render();
    assert.ok(!find(s.render(), node => node.type === "field-problem"), "a save takes the problem away");
});

// #1111, decided 3: the format's texts save on Enter or when focus leaves the format, and the reset
// and the order at once, with the texts typed so far. Leaving the page asks nothing first, and
// Escape in a text puts the saved format back.
for (const action of ["reset", "swap"]) test(`message format ${action} saves at once with the draft, and Escape puts the saved format back`, async context => {
    const s = await setup(context, "message");
    const prefix = () => findIn(s.input(), node => node.props?.["aria-label"]?.endsWith("before_original"));
    const group = () => findIn(s.render(), node => node.props?.role === "group");
    // A saved format other than the default, so the reset changes it.
    s.saved.data = { ...s.defaults, separator: " | " }; s.render();
    prefix().props.onChange({ target: { value: "draft" } }); s.render();
    assert.equal(s.entry, undefined, "not in the save bar");
    assert.equal(s.requests.length, 0);
    const leave = { defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, detail: { proceed() {} } };
    s.window.dispatch("vrct:settings-leave", leave);
    assert.equal(leave.defaultPrevented, false, "leaving the page asks nothing first");
    if (action === "reset") findIn(s.input(), node => node.type === "reset").props.onClickFunction();
    else findIn(s.input(), node => node.props?.className === "swap_button").props.onClick();
    s.render(); s.render();
    assert.equal(s.requests.length, 1);
    assert.equal(fieldOf(s.requests[0].value, "translation_first"), action === "swap");
    assert.equal(fieldOf(s.requests[0].value, "message", "prefix"), action === "reset" ? "" : "draft");
    await s.reject();
    assert.equal(prefix().props.ui_variable, action === "reset" ? "" : "draft");
    assert.ok(find(s.render(), node => node.type === "field-problem"), "the refusal is said under the format");
    prefix().props.onChange({ target: { value: "retry" } }); s.render();
    group().props.onKeyDown({ key: "Escape", target: { tagName: "INPUT", type: "text" }, preventDefault() {} }); s.render();
    assert.equal(prefix().props.ui_variable, "");
    prefix().props.onChange({ target: { value: "typed" } }); s.render();
    prefix().props.onEnterPressed(); s.render();
    assert.equal(s.requests.length, 2);
    assert.equal(fieldOf(s.requests[1].value, "message", "prefix"), "typed");
});

// A save the core does not answer in time (saveMachine.ts, SAVE_ANSWER_MS) has said no refusal of
// its own: the saved list comes back, and the field says the list was not saved.
test("a word list save not answered in time puts the saved list back and says the list was not saved", async context => {
    const s = await setup(context, "word");
    const entry = () => findIn(s.render(), node => node.type === s.Entry);
    entry().props.onChange({ target: { value: "new" } });
    entry().props.onEnterPressed();
    s.render(); s.render();
    assert.deepEqual(s.requests.map(request => request.value), [["old", "new"]]);
    vi.advanceTimersByTime(5000);
    s.render(); s.render();
    assert.ok(!find(s.render(), node => node.props?.value === "new"), "the saved list is back");
    assert.deepEqual(findIn(s.render(), node => node.type === "field-problem").props.text, ["config_page.auto_save.list_save_failed"]);
    assert.equal(entry().props["aria-invalid"], true);
});

test("the word filter adds nothing for an empty entry, and no word twice", async context => {
    const s = await setup(context, "word");
    const entry = () => findIn(s.render(), node => node.type === s.Entry);
    const add = () => findIn(s.render(), node => node.type === kitStandIns.Button && node.props.tone === "primary");
    entry().props.onChange({ target: { value: "   " } });
    entry().props.onEnterPressed();
    s.render(); s.render();
    assert.deepEqual([s.requests.length, entry().props.ui_variable], [0, "   "], "Enter on nothing keeps what is typed and adds nothing");
    // A word already listed, and nothing between two commas: no change to save, and the entry is emptied.
    entry().props.onChange({ target: { value: "old, ,old" } });
    add().props.onClick();
    s.render(); s.render();
    assert.deepEqual([s.requests.length, entry().props.ui_variable], [0, ""]);
    entry().props.onChange({ target: { value: "old, new , new" } });
    add().props.onClick();
    s.render(); s.render();
    assert.deepEqual(s.requests.map(request => request.value), [["old", "new"]]);
});

test("the list of words scrolls to its end when it is drawn and after words are added", async context => {
    const s = await setup(context, "word");
    const frames: (() => void)[] = [];
    stubGlobals(context, { requestAnimationFrame: (fn: () => void) => { frames.push(fn); return frames.length; } });
    const runFrames = () => { for (const frame of frames.splice(0)) frame(); };
    const list = { scrollTop: 0, scrollHeight: 300 };
    const attach = (node: typeof list | null) => {
        const ref = refOf(findIn(s.render(), node => node.props?.className === "list_section_wrapper"));
        assert.ok(typeof ref === "function");
        ref(node);
    };
    // Drawn: at its end at once, and again once its words are laid out.
    attach(list);
    assert.equal(list.scrollTop, 300);
    list.scrollHeight = 320;
    runFrames();
    assert.equal(list.scrollTop, 320);
    // Taken away before the frame: nothing is scrolled.
    attach(list);
    attach(null);
    list.scrollHeight = 400;
    runFrames();
    assert.equal(list.scrollTop, 320);
    // A word added: the list goes to its new end in the next frame.
    attach(list);
    runFrames();
    const entry = () => findIn(s.render(), node => node.type === s.Entry);
    entry().props.onChange({ target: { value: "new" } });
    entry().props.onEnterPressed();
    s.render(); s.render();
    list.scrollHeight = 440;
    runFrames();
    assert.equal(list.scrollTop, 440);
});
