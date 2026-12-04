import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import type { TestContext } from "vitest";
import type { ReactNode } from "react";
import clsx from "clsx";
import { rebaseDraft } from "../../../../../../logics/voice/draftRebase.ts";
import { hooks, loadModule, findIn, nodesIn, draw, drawWith, componentNamed, refOf, setRef, stubGlobals, eventTarget, kitStandIns, fieldOf } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import { styleOf } from "../../../../../../logics/test/styleSource.ts";

// The nodes of a tree the predicate picks, in the order find visits them.
const all = (tree: unknown, predicate: (node: TreeNode) => unknown) => nodesIn(tree).filter(predicate);
const key = (name?: string) => ({ key: name, nativeEvent: {}, defaultPrevented: false,
    preventDefault() { this.defaultPrevented = true; }, stopPropagation() {} });
interface FakeDocument {
    body: object;
    activeElement?: unknown;
}
const focusNode = (document: FakeDocument) => ({ focus() { document.activeElement = this; }, blur() { document.activeElement = document.body; } });


interface Row {
    word: unknown;
    key: string | null;
    button: TreeNode;
    node: ReturnType<typeof focusNode>;
    rendered: ReactNode;
}

for (const index of [0, 1, 2]) test(`word filter names its delete buttons and focuses a neighbour after deleting index ${index}`, async t => {
    const runtime = hooks(), document: FakeDocument = { body: {}, activeElement: null };
    t.onTestFinished(() => runtime.unmount());
    stubGlobals(t, { document, window: eventTarget(), requestAnimationFrame: (fn: () => void) => fn() });
    const { useSettingsDraft } = await loadModule<typeof import("../../../../../../logics/voice/useSettingsDraft.tsx")>(new URL("../../../../../../logics/voice/useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, 
    });
    type WordList = { data: string[] };
    const state = { currentMicWordFilterList: { data: ["alpha", "日本語", "gamma"] },
        updateMicWordFilterList(fn: (current: WordList) => string[]) { this.currentMicWordFilterList.data = fn(this.currentMicWordFilterList); },
        setMicWordFilterList: () => {} };
    // The production hook's functions are destructured, so the fake uses closures too.
    state.updateMicWordFilterList = fn => { state.currentMicWordFilterList.data = fn(state.currentMicWordFilterList); };
    const Entry = () => null;
    const { WordFilter } = await loadModule<typeof import("./word_filter/WordFilter.tsx")>(new URL("./word_filter/WordFilter.tsx", import.meta.url), runtime, { "../field_problem/FieldProblem": { FieldProblem: "field-problem" },
        "../../../../../../../logics/voice/useSettingsDraft": { useSettingsDraft },
        "@logics_configs": { useTranscription: () => state },
        "@store": { useStore_IsOpenedMicWordFilterList: () => ({ currentIsOpenedMicWordFilterList: { data: true } }) },
        "@useI18n": { useI18n: () => ({ t: (name: string, values?: { word?: string }) => values?.word ? `Remove ${values.word}` : name }) },
        "../_atoms/_entry/_Entry": { _Entry: Entry }, "../fold/Fold": { Fold: "fold" },
    });
    const buttons = new Map<string | null, ReturnType<typeof focusNode>>(), entryNode = focusNode(document);
    let rows: Row[] = [];
    const render = () => runtime.render(WordFilter, {}, tree => {
        setRef(findIn(tree, node => node.type === Entry), entryNode);
        const previous = rows;
        rows = all(tree, node => node.props?.deleteAction).map(row => {
            const rendered = draw(row);
            // Each word's delete is the kit's danger icon Button.
            const button = findIn(rendered, node => node.type === kitStandIns.Button);
            assert.deepEqual([button.props.tone, button.props.size], ["danger", "icon"]);
            const node = buttons.get(row.key) ?? focusNode(document);
            buttons.set(row.key, node);
            setRef(button, node);
            return { word: row.props.value, key: row.key, button, node, rendered };
        });
        // React detaches the buttons of the rows that went, before the effects run.
        for (const gone of previous.filter(row => !rows.some(next => next.key === row.key))) setRef(gone.button, null);
    });
    render();
    const original = rows.slice();
    for (const row of rows) {
        assert.equal(row.key, `.$${row.word}`);
        assert.equal(row.button.props["aria-label"], `Remove ${row.word}`);
        assert.equal(row.button.props.children.props["aria-hidden"], "true");
        assert.equal(row.button.props.children.props.focusable, "false");
    }
    const remove = (row: Row | undefined) => {
        assert.ok(row);
        row.node.focus();
        row.button.props.onClick({ currentTarget: row.node });
        document.activeElement = document.body; // Native removal of the focused button.
        render();
    };
    remove(rows[index]);
    assert.equal(document.activeElement, original[index === 2 ? 1 : index + 1].node);
    while (rows.length) remove(rows[0]);
    assert.equal(document.activeElement, entryNode);
});

// The settings' on/off control is the kit's switch (K-02, decided on 2026-11-25), named by its row.
const loadSettingSwitch = (runtime: ReturnType<typeof hooks>) => loadModule<typeof import("./setting_switch/SettingSwitch.tsx")>(
    new URL("./setting_switch/SettingSwitch.tsx", import.meta.url), runtime);
const switchIn = (tree: unknown) => findIn(tree, node => node.type === kitStandIns.Switch);

test("a setting's switch stays mounted and focused through pending, including rejection", async t => {
    const runtime = hooks(), document: FakeDocument = { body: {} };
    stubGlobals(t, { document });
    const { SettingSwitch } = await loadSettingSwitch(runtime);
    let toggles = 0;
    const props = { label: "Show resend button", variable: { state: "ok", data: false }, toggleFunction: () => toggles++ };
    const render = () => runtime.render(SettingSwitch, props);
    const original = switchIn(render());
    // Named by its row's label; on and off as the store holds it.
    assert.deepEqual([original.props["aria-label"], original.props.checked], ["Show resend button", false]);
    const focused = focusNode(document); focused.focus();
    original.props.onCheckedChange(true);
    assert.equal(toggles, 1);
    for (const state of ["pending", "ok"]) {
        props.variable.state = state;
        const tree = render(), control = switchIn(tree);
        assert.equal(control.key, original.key);
        assert.equal(control.props.id, original.props.id);
        assert.notEqual(control.props.disabled, true);
        assert.equal(control.props["aria-busy"], state === "pending");
        assert.equal(control.props["aria-disabled"], state === "pending");
        assert.equal(control.props["data-disabled"], undefined, "drawn as usable while it waits");
        // The switch stays in the first child of its label, which is the target around it.
        const label = findIn(tree, node => node.type === "label");
        assert.equal(label.props.htmlFor, control.props.id);
        assert.equal(label.props.children[0].props.className, "slot");
        assert.equal(label.props.children[0].props.children.props, control.props);
        assert.equal(label.props["data-pending"], state === "pending" || undefined);
        assert.equal(label.props["data-unavailable"], undefined);
        assert.equal(document.activeElement, focused);
        if (state === "pending") {
            control.props.onCheckedChange(true);
            const click = key(); control.props.onClick(click);
            const space = key(" "); control.props.onKeyDown(space);
            const enter = key("Enter"); control.props.onKeyDown(enter);
            assert.deepEqual([click.defaultPrevented, space.defaultPrevented, enter.defaultPrevented], [true, true, true]);
            assert.equal(toggles, 1);
            // The spinner beside it says that it waits; it is not read.
            assert.deepEqual([label.props.children[1].props.className, label.props.children[1].props["aria-hidden"]], ["loader", "true"]);
        } else {
            assert.equal(label.props.children[1], false);
            let stopped = false;
            const click = { ...key(), stopPropagation() { stopped = true; } }; control.props.onClick(click);
            const space = key(" "); control.props.onKeyDown(space);
            const other = key("a"); control.props.onKeyDown(other);
            assert.deepEqual([click.defaultPrevented, space.defaultPrevented, other.defaultPrevented], [false, false, false]);
            // The press stays with the switch, as the checkbox's did: the row around it does not get it too.
            assert.equal(stopped, true);
        }
    }
});

test("a setting's switch keeps the confirmed value while it waits, and a switch with its name beside it is named by it", async () => {
    const runtime = hooks();
    const { SettingSwitch } = await loadSettingSwitch(runtime);
    let calls = 0;
    const props = { label: "Auto select", variable: { state: "pending", data: false }, toggleFunction: () => { calls++; } };
    for (const confirmed of [false, true]) {
        props.variable.data = confirmed;
        const control = switchIn(runtime.render(SettingSwitch, props));
        control.props.onCheckedChange(!confirmed);
        assert.equal(control.props.checked, confirmed);
        assert.equal(control.props["aria-disabled"], true);
    }
    assert.equal(calls, 0);
    props.variable.state = "ok";
    switchIn(runtime.render(SettingSwitch, props)).props.onCheckedChange(false);
    assert.equal(calls, 1);
    // A value that is not true is off.
    assert.equal(switchIn(runtime.render(SettingSwitch, { ...props, variable: { state: "ok", data: "yes" } })).props.checked, false);
    // With show_label the name is drawn beside the switch, inside its label, instead of aria-label.
    const labelled = runtime.render(SettingSwitch, { ...props, show_label: true });
    const label = findIn(labelled, node => node.type === "label");
    assert.equal(switchIn(labelled).props["aria-label"], undefined);
    assert.equal(label.props.htmlFor, switchIn(labelled).props.id);
    assert.deepEqual([label.props.children[2].props.className, label.props.children[2].props.children], ["text", "Auto select"]);
    assert.equal(label.props.className, "target");
    // A switch among other controls has the smaller target.
    assert.equal(findIn(runtime.render(SettingSwitch, { ...props, dense: true }), node => node.type === "label").props.className, "target dense");
    // Without a toggle it does nothing.
    switchIn(runtime.render(SettingSwitch, { label: "Detector", variable: { state: "ok", data: false } })).props.onCheckedChange(true);
});

test("a switch that cannot be used still shows its keyboard focus at full strength, as the box did", () => {
    // The kit draws it half as strong, its ring too; the slot around it draws the kit's ring again.
    const css = readFileSync(new URL("./setting_switch/SettingSwitch.css.ts", import.meta.url), "utf8");
    assert.match(css, /import \{ focusRing \} from "astarot-segal\/styles";/);
    assert.match(styleOf(css, "slot"), /'&:has\(> \[data-slot="switch"\]\[data-disabled\]:focus-visible\)': focusRing,/);
    assert.match(styleOf(css, "slot"), /borderRadius: "999rem",/);
});

for (const label of ["WebSocket locked by OBS", "Mic mute sync without OSC", "OCR detector not installed"]) {
    test(`an unavailable switch ignores click, Space, Enter and change, still takes focus: ${label}`, async () => {
        const runtime = hooks();
        const { SettingSwitch } = await loadSettingSwitch(runtime);
        let calls = 0;
        const tree = runtime.render(SettingSwitch, { label, variable: { state: "ok", data: false }, is_available: false,
            "aria-describedby": "warning", toggleFunction: () => calls++ });
        const control = switchIn(tree);
        assert.equal(control.props["aria-disabled"], true);
        // Drawn as the kit draws a switch that cannot be used, and kept in the tab order to be read with its warning.
        assert.equal(control.props["data-disabled"], "");
        assert.notEqual(control.props.disabled, true);
        assert.equal(control.props["aria-busy"], false);
        assert.equal(control.props["aria-describedby"], "warning");
        assert.equal(findIn(tree, node => node.type === "label").props["data-unavailable"], true);
        for (const [handler, name] of [["onClick", undefined], ["onKeyDown", " "], ["onKeyDown", "Enter"]] as const) {
            const event = key(name); control.props[handler](event); assert.equal(event.defaultPrevented, true);
        }
        // Tab and the other keys still move on from it.
        const tab = key("Tab"); control.props.onKeyDown(tab); assert.equal(tab.defaultPrevented, false);
        control.props.onCheckedChange(true);
        assert.equal(calls, 0);
    });
}

// The props the three fields with a save button are given here.
interface SaveFieldProps {
    label: string;
    variable: string;
    state: string;
    "aria-describedby": string;
    saveFunction: () => unknown;
    onChangeFunction: () => unknown;
}

for (const [name, path] of [["EntryWithSaveButton", "entry_with_save_button"], ["AuthKey", "auth_key"], ["ColorEntryWithSaveButton", "color_entry_with_save_button"]]) {
    test(`${name} Enter saves once, keeps focus and guards pending editing`, async t => {
        const runtime = hooks(), inputRuntime = hooks(), document: FakeDocument = { ...eventTarget(), body: {} };
        stubGlobals(t, { document, window: eventTarget() });
        inputRuntime.api.useImperativeHandle = () => {};
        const { _Entry } = await loadModule<typeof import("./_atoms/_entry/_Entry.tsx")>(new URL("./_atoms/_entry/_Entry.tsx", import.meta.url), inputRuntime);
        const module = await loadModule(new URL(`./${path}/${name}.tsx`, import.meta.url), runtime, {
            clsx: { clsx }, "../_atoms/_entry/_Entry": { _Entry }, "react-colorful": { HexColorPicker: () => null },
            "../field_problem/FieldProblem": { FieldProblem: "field-problem" },
        });
        // One of the three fields with a save button, picked by name; each takes the props below.
        const Component = componentNamed(module, name);
        let saves = 0, edits = 0;
        const props: SaveFieldProps = { label: "Field", variable: "", state: "ok", "aria-describedby": "help",
            saveFunction: () => saves++, onChangeFunction: () => edits++ };
        const node = focusNode(document); node.focus();
        const render = () => {
            const entry = findIn(runtime.render(Component, props), item => item.type === _Entry);
            if (refOf(entry)) setRef(entry, node);
            return findIn(inputRuntime.render(_Entry, entry.props), item => item.type === "input");
        };
        let input = render();
        input.props.onKeyDown({ ...key("Enter"), target: node });
        assert.equal(saves, 1);
        assert.equal(document.activeElement, node);
        props.state = "pending";
        input = render();
        assert.equal(input.props.disabled, false);
        assert.equal(input.props.readOnly, true);
        assert.equal(input.props["aria-busy"], true);
        assert.equal(input.props["aria-describedby"], "help");
        input.props.onKeyDown({ ...key("Enter"), target: node });
        input.props.onChange({ target: { value: "changed" } });
        assert.equal(saves, 1); assert.equal(edits, 0);
        assert.equal(document.activeElement, node);
        const elsewhere = focusNode(document); elsewhere.focus();
        props.state = "ok"; render();
        assert.equal(document.activeElement, elsewhere);
        runtime.unmount();
    });
}

// #1111: a field that saves by itself saves when focus leaves it, puts the saved value back on
// Escape, and says its problem under it, tied to the field for screen readers.
test("a text field that saves by itself saves on leaving, reverts on Escape and says its problem", async () => {
    const runtime = hooks(), inputRuntime = hooks();
    inputRuntime.api.useImperativeHandle = () => {};
    const { _Entry } = await loadModule<typeof import("./_atoms/_entry/_Entry.tsx")>(new URL("./_atoms/_entry/_Entry.tsx", import.meta.url), inputRuntime);
    const { EntryWithSaveButton } = await loadModule<typeof import("./entry_with_save_button/EntryWithSaveButton.tsx")>(
        new URL("./entry_with_save_button/EntryWithSaveButton.tsx", import.meta.url), runtime, {
            "../_atoms/_entry/_Entry": { _Entry }, "../field_problem/FieldProblem": { FieldProblem: "field-problem" } });
    let saves = 0, reverts = 0;
    const props: Parameters<typeof EntryWithSaveButton>[0] = { label: "Field", variable: "x", state: "ok", "aria-describedby": "help",
        saveFunction: () => saves++, onRevert: () => reverts++, error: null };
    const entryOf = (tree: unknown) => findIn(tree, node => node.type === _Entry);
    let entry = entryOf(runtime.render(EntryWithSaveButton, props));
    entry.props.onBlur();
    assert.equal(saves, 1);
    entry.props.onKeyDown(key("Escape"));
    entry.props.onKeyDown(key("a"));
    assert.equal(reverts, 1);
    assert.equal(entry.props["aria-invalid"], undefined);
    assert.equal(entry.props["aria-describedby"], "help");
    props.error = "The window name is empty.";
    const drawn = runtime.render(EntryWithSaveButton, props);
    entry = entryOf(drawn);
    const problem = findIn(drawn, node => node.type === "field-problem");
    assert.equal(problem.props.text, props.error);
    assert.equal(entry.props["aria-invalid"], true);
    assert.equal(entry.props["aria-describedby"], `help ${problem.props.id}`);
    // While a save waits, leaving the field saves nothing more, and Escape puts nothing back: the
    // save goes on and its answer is still said (#1676).
    props.state = "pending";
    entryOf(runtime.render(EntryWithSaveButton, props)).props.onBlur();
    assert.equal(saves, 1);
    entryOf(runtime.render(EntryWithSaveButton, props)).props.onKeyDown(key("Escape"));
    assert.equal(reverts, 1, "while a save waits, Escape puts nothing back");
    // A field with its own leave function gets the blur, which says where focus goes (a field of a pair).
    const left: unknown[] = [], blur = { relatedTarget: "the other field" };
    props.state = "ok"; props.leaveFunction = event => { left.push(event); };
    entryOf(runtime.render(EntryWithSaveButton, props)).props.onBlur(blur);
    assert.deepEqual([saves, left], [1, [blur]]);
    props.leaveFunction = undefined;
    runtime.unmount();
});

// #1111, decided 2: an API key field that saves by itself leaves through its own function (an
// empty field keeps the key), Enter still saves, Escape puts the saved key back, and the reason a
// key was refused is under the field.
test("an API key field that saves by itself leaves, reverts and says its problem", async () => {
    const runtime = hooks(), inputRuntime = hooks();
    inputRuntime.api.useImperativeHandle = () => {};
    const { _Entry } = await loadModule<typeof import("./_atoms/_entry/_Entry.tsx")>(new URL("./_atoms/_entry/_Entry.tsx", import.meta.url), inputRuntime);
    const { AuthKey } = await loadModule<typeof import("./auth_key/AuthKey.tsx")>(new URL("./auth_key/AuthKey.tsx", import.meta.url), runtime, {
        "../_atoms/_entry/_Entry": { _Entry }, "../field_problem/FieldProblem": { FieldProblem: "field-problem" } });
    let saves = 0, leaves = 0, reverts = 0;
    const props: Parameters<typeof AuthKey>[0] = { label: "Key", variable: "", state: "ok", "aria-describedby": "help",
        onChangeFunction: () => {}, saveFunction: () => saves++, leaveFunction: () => leaves++, onRevert: () => reverts++, error: null };
    const entryOf = (tree: unknown) => findIn(tree, node => node.type === _Entry);
    let entry = entryOf(runtime.render(AuthKey, props));
    entry.props.onBlur();
    assert.deepEqual([saves, leaves], [0, 1], "leaving goes through the leave function, not the Enter one");
    entry.props.onKeyDown(key("Escape"));
    assert.equal(reverts, 1);
    // #1676: while a save waits (of the key, or of the pair it is in), Escape puts nothing back.
    props.state = "pending";
    entryOf(runtime.render(AuthKey, props)).props.onKeyDown(key("Escape"));
    assert.equal(reverts, 1, "while a save waits, Escape puts nothing back");
    props.state = "ok";
    props.error = "The key was not accepted.";
    const drawn = runtime.render(AuthKey, props);
    entry = entryOf(drawn);
    const problem = findIn(drawn, node => node.type === "field-problem");
    assert.equal(problem.props.text, props.error);
    assert.equal(entry.props["aria-invalid"], true);
    assert.equal(entry.props["aria-describedby"], `help ${problem.props.id}`);
    runtime.unmount();
});

// #1111: a color field that saves by itself saves when focus leaves it and when the picker closes
// after a color is chosen. Escape in the field puts the saved color back, but with the picker open
// it only closes the picker, which keeps the chosen color. The picker is the kit's Popover (D-25):
// the swatch opens it, and Radix tells when Escape or a press outside closes it.
async function colorField(t: TestContext) {
    const runtime = hooks();
    stubGlobals(t, { document: eventTarget(), window: eventTarget() });
    const { ColorEntryWithSaveButton } = await loadModule<typeof import("./color_entry_with_save_button/ColorEntryWithSaveButton.tsx")>(
        new URL("./color_entry_with_save_button/ColorEntryWithSaveButton.tsx", import.meta.url), runtime, {
            clsx: { clsx }, "@useI18n": { useI18n: () => ({ t: (key: string, values?: { label?: string }) => values?.label ? `${key}: ${values.label}` : key }) },
            "../_atoms/_entry/_Entry": { _Entry: "entry" }, "react-colorful": { HexColorPicker: "picker" },
            "../field_problem/FieldProblem": { FieldProblem: "field-problem" } });
    return { runtime, ColorEntryWithSaveButton };
}
const entryOf = (tree: unknown) => findIn(tree, node => node.type === "entry");
const swatchOf = (tree: unknown) => findIn(tree, node => node.type === "button");
const popoverOf = (tree: unknown) => findIn(tree, node => node.type === kitStandIns.Popover);
const pickerOf = (tree: unknown) => findIn(tree, node => node.type === kitStandIns.PopoverContent);
const pressEvent = () => { const event = { prevented: false, preventDefault() { event.prevented = true; } }; return event; };

test("a color field that saves by itself saves on leaving and on closing the picker", async t => {
    const { runtime, ColorEntryWithSaveButton } = await colorField(t);
    let saves: string[] = [], reverts = 0;
    const props: Parameters<typeof ColorEntryWithSaveButton>[0] = { label: "Font color", variable: "#FFFFFF", state: "ok",
        saveFunction: () => saves.push("first"), onRevert: () => reverts++, error: null };
    let tree = runtime.render(ColorEntryWithSaveButton, props);
    entryOf(tree).props.onBlur();
    assert.deepEqual(saves, ["first"], "leaving the field saves");
    entryOf(tree).props.onKeyDown(key("Escape"));
    assert.equal(reverts, 1, "Escape in the field puts the saved color back");
    // #1676: while a save waits, Escape puts nothing back.
    props.state = "pending";
    entryOf(runtime.render(ColorEntryWithSaveButton, props)).props.onKeyDown(key("Escape"));
    assert.equal(reverts, 1, "while a save waits, Escape puts nothing back");
    props.state = "ok";
    tree = runtime.render(ColorEntryWithSaveButton, props);
    // Open the picker, choose a color (the page's save now reads it), and close the picker.
    popoverOf(tree).props.onOpenChange(true);
    tree = runtime.render(ColorEntryWithSaveButton, props);
    assert.deepEqual([swatchOf(tree).props["aria-expanded"], popoverOf(tree).props.open], [true, true]);
    entryOf(tree).props.onKeyDown(key("Escape"));
    assert.equal(reverts, 1, "with the picker open, Escape does not revert");
    saves = []; props.saveFunction = () => saves.push("chosen");
    tree = runtime.render(ColorEntryWithSaveButton, props);
    // Escape or a press outside: Radix closes it.
    popoverOf(tree).props.onOpenChange(false);
    tree = runtime.render(ColorEntryWithSaveButton, props);
    assert.deepEqual([swatchOf(tree).props["aria-expanded"], popoverOf(tree).props.open], [false, false]);
    assert.deepEqual(saves, ["chosen"], "closing the picker saves the chosen color with the latest save");
    // The problem is said under the field and tied to it.
    props.error = "Enter # and six characters.";
    tree = runtime.render(ColorEntryWithSaveButton, props);
    const problem = findIn(tree, node => node.type === "field-problem");
    assert.equal(problem.props.text, props.error);
    assert.equal(entryOf(tree).props["aria-invalid"], true);
    assert.equal(entryOf(tree).props["aria-describedby"], problem.props.id);
    runtime.unmount();
});

test("the color picker is the kit's Popover after the swatch: it leaves the focus on the swatch and stays open until Escape or a press outside", async t => {
    const { runtime, ColorEntryWithSaveButton } = await colorField(t);
    const saves: string[] = [], chosen: string[] = [];
    const props: Parameters<typeof ColorEntryWithSaveButton>[0] = { label: "Font color", variable: " #12ab34 ", state: "ok",
        saveFunction: () => saves.push("save"), onChangeFunction: value => chosen.push(value) };
    let tree = runtime.render(ColorEntryWithSaveButton, props);
    const trigger = findIn(tree, node => node.type === kitStandIns.PopoverTrigger);
    assert.equal(trigger.props.asChild, true);
    assert.equal(findIn(trigger, node => node.type === "button").props["aria-label"], "config_page.common.open_color_picker: Font color", "the swatch opens it");
    const picker = pickerOf(tree);
    assert.deepEqual([picker.props.portal, picker.props.side, picker.props.align, picker.props.collisionPadding, picker.props["aria-label"], picker.props.className],
        [false, "bottom", "end", 8, "config_page.common.open_color_picker: Font color", undefined], "drawn after the swatch, so Tab goes into it");
    assert.equal(findIn(picker, node => node.type === "picker").props.color, "#12ab34");
    // Opening it leaves the focus on the swatch; the focus leaving it keeps it open.
    for (const handler of ["onOpenAutoFocus", "onFocusOutside"]) {
        const event = pressEvent();
        picker.props[handler](event);
        assert.equal(event.prevented, true, handler);
    }
    // Closed by Escape: the focus goes back to the swatch, without scrolling. Closed by a press
    // outside: it stays where it went, once. A press on the swatch is not outside.
    const focused: unknown[] = [];
    const swatchNode = { focus: (options?: unknown) => focused.push(options) };
    // A press, by the elements it went through, from the one pressed out to the page.
    const pressOn = (...path: unknown[]) => ({ detail: { originalEvent: { composedPath: () => path } } });
    setRef(swatchOf(tree), swatchNode);
    const close = pressEvent();
    picker.props.onCloseAutoFocus(close);
    assert.deepEqual([close.prevented, focused], [true, [{ preventScroll: true }]]);
    picker.props.onPointerDownOutside(pressOn({ id: "field" }, { id: "page" }));
    picker.props.onCloseAutoFocus(pressEvent());
    assert.deepEqual(focused, [{ preventScroll: true }]);
    // A press on the swatch (on the color inside it too) is not outside.
    picker.props.onPointerDownOutside(pressOn({ id: "color" }, swatchNode, { id: "page" }));
    picker.props.onCloseAutoFocus(pressEvent());
    assert.deepEqual(focused, [{ preventScroll: true }, { preventScroll: true }]);
    // With no swatch drawn, a press is outside, and nothing is focused.
    setRef(swatchOf(tree), null);
    assert.doesNotThrow(() => picker.props.onPointerDownOutside(pressOn({ id: "page" })));
    assert.doesNotThrow(() => picker.props.onCloseAutoFocus(pressEvent()));
    setRef(swatchOf(tree), swatchNode);
    picker.props.onCloseAutoFocus(pressEvent());
    assert.equal(focused.length, 3, "the next close by Escape gives the focus back again");
    // Pressing the swatch opens it; pressed again while open, it stays open.
    let press = pressEvent();
    swatchOf(tree).props.onClick(press);
    assert.equal(press.prevented, false, "Radix opens it");
    popoverOf(tree).props.onOpenChange(true);
    tree = runtime.render(ColorEntryWithSaveButton, props);
    press = pressEvent();
    swatchOf(tree).props.onClick(press);
    assert.equal(press.prevented, true, "pressing the swatch while open keeps it open");
    findIn(pickerOf(tree), node => node.type === "picker").props.onChange("#000000");
    assert.deepEqual([chosen, saves], [["#000000"], []]);
    assert.equal(findIn(swatchOf(tree), node => node.type === "span").props.style.backgroundColor, "#12ab34");
    // A color that is not #RRGGBB shows an empty swatch and a white picker.
    for (const variable of ["red", "x#12ab34", "#12ab34x", "#12ab3", null]) {
        props.variable = variable;
        tree = runtime.render(ColorEntryWithSaveButton, props);
        assert.equal(findIn(pickerOf(tree), node => node.type === "picker").props.color, "#FFFFFF", String(variable));
        assert.equal(findIn(swatchOf(tree), node => node.type === "span").props.style.backgroundColor, "transparent", String(variable));
    }
    runtime.unmount();
});

test("while a save waits, the swatch does not open the picker, the picker does not change the color, and closing it does not save", async t => {
    const { runtime, ColorEntryWithSaveButton } = await colorField(t);
    const saves: string[] = [], chosen: string[] = [];
    const props: Parameters<typeof ColorEntryWithSaveButton>[0] = { label: "Font color", variable: "#FFFFFF", state: "pending",
        saveFunction: () => saves.push("save"), onChangeFunction: value => chosen.push(value) };
    let tree = runtime.render(ColorEntryWithSaveButton, props);
    assert.equal(swatchOf(tree).props["aria-disabled"], true);
    const press = pressEvent();
    swatchOf(tree).props.onClick(press);
    assert.equal(press.prevented, true, "Radix does not open it");
    // Opened before the save began: the picker changes nothing and closing it saves nothing.
    popoverOf(tree).props.onOpenChange(true);
    tree = runtime.render(ColorEntryWithSaveButton, props);
    findIn(pickerOf(tree), node => node.type === "picker").props.onChange("#000000");
    popoverOf(tree).props.onOpenChange(false);
    assert.deepEqual([chosen, saves], [[], []]);
    runtime.unmount();
});

test("threshold Enter commits without blur or a duplicate blur-triggered save", async t => {
    const runtime = hooks(), saves: string[] = [], document: FakeDocument = { body: {} };
    stubGlobals(t, { document });
    const Entry = () => null;
    const { ThresholdEntry } = await loadModule<typeof import("./threshold_component/threshold_entry/ThresholdEntry.tsx")>(new URL("./threshold_component/threshold_entry/ThresholdEntry.tsx", import.meta.url), runtime, {
        "../../_atoms/_entry/_Entry": { _Entry: Entry },
    });
    const wrapper = ThresholdEntry({ ui_threshold: 120, setThresholdFunction: value => saves.push(value) });
    // The input component the wrapper draws, a function component of ThresholdEntry.tsx.
    const input = drawWith(runtime, wrapper);
    const node = focusNode(document); node.focus();
    input.props.onEnterPressed({ target: node });
    assert.equal(document.activeElement, node);
    assert.deepEqual(saves, ["120"]);
    runtime.unmount();
});

test("_Entry forwards ARIA relations and Enter ignores IME confirmation", async () => {
    const runtime = hooks(); runtime.api.useImperativeHandle = () => {};
    const { _Entry } = await loadModule<typeof import("./_atoms/_entry/_Entry.tsx")>(new URL("./_atoms/_entry/_Entry.tsx", import.meta.url), runtime);
    const aria = { "aria-label": "Name", "aria-labelledby": "label", "aria-describedby": "help error",
        "aria-invalid": true, "aria-busy": true, "aria-disabled": true, "aria-controls": "popup", "aria-expanded": false };
    let saves = 0;
    const input = findIn(runtime.render(_Entry, { ...aria, onEnterPressed: () => saves++ }), node => node.type === "input");
    for (const [name, value] of Object.entries(aria)) assert.equal(input.props[name], value);
    input.props.onKeyDown({ ...key("Enter"), nativeEvent: { isComposing: true } });
    input.props.onKeyDown({ ...key("Enter"), keyCode: 229 });
    assert.equal(saves, 0);
});

test("_Entry's handle focuses and blurs its input, and a field that cannot be edited passes no change on", async () => {
    const runtime = hooks();
    // What the field gives its parent through its ref.
    let handle: unknown;
    runtime.api.useImperativeHandle = (_ref: unknown, create: () => unknown) => { handle = create(); };
    const callHandle = (name: "focus" | "blur") => {
        const method = fieldOf(handle, name);
        assert.ok(typeof method === "function", name);
        method();
    };
    const { _Entry } = await loadModule<typeof import("./_atoms/_entry/_Entry.tsx")>(new URL("./_atoms/_entry/_Entry.tsx", import.meta.url), runtime);
    const calls: string[] = [];
    const element = { focus: () => calls.push("focus"), blur: () => calls.push("blur") };
    const props: Parameters<typeof _Entry>[0] = { placeholder: "https://example.com", onChange: () => calls.push("change"),
        onFocus: () => calls.push("onFocus"), onBlur: () => calls.push("onBlur"), onKeyUp: () => calls.push("onKeyUp"),
        onWheel: () => calls.push("onWheel") };
    const render = () => {
        const input = findIn(runtime.render(_Entry, props), node => node.type === "input");
        setRef(input, element);
        return input;
    };
    const input = render();
    assert.equal(input.props.placeholder, "https://example.com");
    callHandle("focus");
    callHandle("blur");
    assert.deepEqual(calls, ["focus", "blur"], "the parent's focus and blur reach the input");
    calls.length = 0;
    input.props.onFocus({});
    input.props.onBlur({});
    input.props.onKeyUp({});
    input.props.onChange({ target: { value: "a" } });
    assert.deepEqual(calls, ["onFocus", "onBlur", "onKeyUp", "change"]);
    // Turning the wheel over the field leaves it, so the wheel scrolls the page instead of changing a number.
    calls.length = 0;
    input.props.onWheel({ currentTarget: element });
    assert.deepEqual(calls, ["onWheel", "blur"]);
    props.onWheel = undefined;
    calls.length = 0;
    render().props.onWheel({ currentTarget: element });
    assert.deepEqual(calls, ["blur"]);
    // Read only (a save waits) or turned off: typing changes nothing.
    for (const state of [{ readOnly: true }, { is_disabled: true }]) {
        Object.assign(props, { readOnly: false, is_disabled: false }, state);
        calls.length = 0;
        render().props.onChange({ target: { value: "b" } });
        assert.deepEqual(calls, [], JSON.stringify(state));
    }
    // Without a placeholder, the field shows none.
    props.placeholder = undefined;
    assert.equal(render().props.placeholder, "");
});

test("an API key field hides a saved key behind its edit cover, which opens it and moves the focus there", async () => {
    const runtime = hooks();
    const { AuthKey } = await loadModule<typeof import("./auth_key/AuthKey.tsx")>(new URL("./auth_key/AuthKey.tsx", import.meta.url), runtime, {
        "../_atoms/_entry/_Entry": { _Entry: "entry" }, "../field_problem/FieldProblem": { FieldProblem: "field-problem" } });
    const typed: string[] = [], events: string[] = [];
    const props: Parameters<typeof AuthKey>[0] = { label: "Key", variable: "saved-key", state: "ok",
        onChangeFunction: value => typed.push(value), saveFunction: () => events.push("save") };
    const field = { focus: () => events.push("focus") };
    const render = () => {
        const tree = runtime.render(AuthKey, props);
        setRef(findIn(tree, node => node.type === "entry"), field);
        return tree;
    };
    const cover = (tree: unknown) => all(tree, node => typeof node.props?.onClick === "function" && node.type === "div")[0];
    let tree = render();
    // Nothing else describes the field and there is no problem: it names no description.
    assert.equal(findIn(tree, node => node.type === "entry").props["aria-describedby"], undefined);
    const edit = cover(tree);
    assert.ok(edit, "a saved key is behind the cover");
    assert.equal(findIn(edit, node => node.type === "button").props.children, "config_page.common.edit_button_label");
    edit.props.onClick();
    tree = render();
    assert.equal(cover(tree), undefined, "the cover is gone");
    assert.deepEqual(events, ["focus"]);
    findIn(tree, node => node.type === "entry").props.onChange({ target: { value: "new-key" } });
    assert.deepEqual(typed, ["new-key"]);
    // Without a leave function, leaving the field saves; while a save waits, it saves nothing.
    findIn(tree, node => node.type === "entry").props.onBlur({});
    assert.deepEqual(events, ["focus", "save"]);
    props.state = "pending";
    findIn(render(), node => node.type === "entry").props.onBlur({});
    assert.deepEqual(events, ["focus", "save"]);
    // A key that is not there (null) opens the field for typing, without the cover.
    runtime.remount();
    props.state = "ok"; props.variable = null;
    render();
    assert.equal(cover(render()), undefined);
    runtime.unmount();
});

test("a color typed in the color field is passed on, and leaving the field while a save waits saves nothing", async t => {
    const { runtime, ColorEntryWithSaveButton } = await colorField(t);
    const saves: string[] = [], chosen: string[] = [];
    const props: Parameters<typeof ColorEntryWithSaveButton>[0] = { label: "Font color", variable: "#FFFFFF", state: "ok",
        saveFunction: () => saves.push("save"), onChangeFunction: value => chosen.push(value) };
    entryOf(runtime.render(ColorEntryWithSaveButton, props)).props.onChange({ target: { value: "#00ff00" } });
    assert.deepEqual(chosen, ["#00ff00"]);
    props.state = "pending";
    entryOf(runtime.render(ColorEntryWithSaveButton, props)).props.onBlur();
    assert.deepEqual(saves, []);
    runtime.unmount();
});

test("a text field passes what is typed on as it is", async () => {
    const runtime = hooks();
    const { EntryWithSaveButton } = await loadModule<typeof import("./entry_with_save_button/EntryWithSaveButton.tsx")>(
        new URL("./entry_with_save_button/EntryWithSaveButton.tsx", import.meta.url), runtime, {
            "../_atoms/_entry/_Entry": { _Entry: "entry" }, "../field_problem/FieldProblem": { FieldProblem: "field-problem" } });
    const typed: string[] = [];
    const props: Parameters<typeof EntryWithSaveButton>[0] = { label: "Window name", variable: "VRChat", state: "ok",
        saveFunction: () => {}, onChangeFunction: value => typed.push(value) };
    findIn(runtime.render(EntryWithSaveButton, props), node => node.type === "entry").props.onChange({ target: { value: " VRChat 2 " } });
    assert.deepEqual(typed, [" VRChat 2 "]);
    runtime.unmount();
});
