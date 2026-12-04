import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, find, findIn, eventTarget, stubGlobals, unchecked, setRef, windowState, componentNamed, fieldOf, isRecord } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import { nextLogView, rowsBetween } from "../../../../../../logics/common/messageLogView.ts";
import { speakerContinuations } from "../../../../../../logics/common/speakerNames.ts";
import type { SavedLogView } from "./LogBox.tsx";

interface Row {
    id: string;
    // The fields of a log row that the log reads to name the speakers (#447).
    category?: string;
    status?: string;
    speakers?: string[];
    realtime?: { namespace: string; generation: number };
}
type SavedViewRef = { current: SavedLogView | null };
// A text selection as document.getSelection() gives it: its two ends.
interface Selected { isCollapsed: boolean; anchorNode: unknown; focusNode: unknown }

// What the main window gives the log; the VR log has no actions, and both read the same settings.
interface SetupOptions {
    actions?: { sendMessage: () => void; updateMessageInputValue: () => void } | null;
    speakerNames?: Record<string, Record<string, string>>;
    settings?: Record<string, unknown>;
}

// A node outside the log, such as another control.
const elsewhere = {};
// The row the log draws for each message: a stand-in that keeps its props.
const MessageContainer = () => null;

async function setup(context: TestContext, savedView: SavedViewRef | undefined, initialRows: Row[], options: SetupOptions = {}) {
    const runtime = hooks(), store: { is_vr_panel?: boolean } = {}, observers: ResizeObserver[] = [];
    let rows = initialRows, subscriptions = 0, offset = 0, padding = "16px", inert = false, selected: Selected | null = null;
    const fontSizes: [string, string][] = [];
    const settings: Record<string, unknown> = { ShowResendButton: false, MessageLogUiScaling: 100, ...options.settings };
    const element = { ...eventTarget(), clientHeight: 200, scrollHeight: 1000,
        contains: (target: unknown) => target !== elsewhere, closest: (selector: string) => (selector === "[inert]" && inert ? {} : null),
        style: { setProperty: (name: string, value: string) => { fontSizes.push([name, value]); } },
        get scrollTop() { return offset; },
        set scrollTop(value: number) { offset = Math.max(0, Math.min(value, this.scrollHeight - this.clientHeight)); },
    };
    const window = eventTarget();
    const document = { ...eventTarget(), body: {}, getSelection: () => selected,
        getElementById: (id: string) => (id === "log_container" ? element : null) };
    class ResizeObserver {
        callback: () => void;
        disconnected?: boolean;
        constructor(callback: () => void) { this.callback = callback; observers.push(this); }
        observe() {}
        disconnect() { this.disconnected = true; }
    }
    stubGlobals(context, { window, document, ResizeObserver, Node: { ELEMENT_NODE: 1 },
        getComputedStyle: () => ({ paddingTop: padding }),
    });
    const Virtualizer = () => null, nameSpeakers = () => {};
    const { LogBox } = await loadModule<typeof import("./LogBox.tsx")>(new URL("./LogBox.tsx", import.meta.url), runtime, {
        jotai: { useAtomValue: () => { subscriptions++; return { data: rows }; } },
        virtua: { Virtualizer }, "@store": { ...windowState(store), Atom_MessageLogs: {} },
        "./message_container/MessageContainer": { MessageContainer }, "./EmptyState": { EmptyState: () => null },
        "@logics_common": { useMessageActions: () => options.actions ?? null, nextLogView, rowsBetween, speakerContinuations,
            useSpeakerNaming: () => ({ speakerNames: options.speakerNames ?? {}, nameSpeakers }) },
        "@logics_configs": { useSettingValue: (name: string) => ({ data: settings[name] }) },
    });
    const cache = { measured: true };
    let drawn: TreeNode | null = null;
    const render = (): TreeNode => {
        let virtual: TreeNode | null = null;
        runtime.render(LogBox.type, { savedView }, tree => {
            drawn = tree;
            setRef(tree, element);
            virtual = find(tree, node => node.type === Virtualizer);
            assert.ok(virtual);
            setRef(virtual, { cache });
        });
        assert.ok(virtual);
        return virtual;
    };
    return { render, runtime, element, store, window, document, cache, observers, settings, fontSizes, MessageContainer, nameSpeakers,
        get tree() { assert.ok(drawn, "the log was drawn"); return drawn; },
        get subscriptions() { return subscriptions; }, setRows: (value: Row[]) => { rows = value; },
        setPadding: (value: string) => { padding = value; }, setInert: (value: boolean) => { inert = value; },
        select: (value: Selected | null) => { selected = value; document.dispatch("selectionchange"); } };
}

test("VR reopening restores a paused scroll and cache before reconciling messages received while closed", async context => {
    const savedView: SavedViewRef = { current: null }, rows = [{ id: "a" }, { id: "b" }];
    const before = await setup(context, savedView, rows);
    before.render();
    assert.equal(before.element.scrollTop, 800);
    before.element.dispatch("wheel");
    before.element.scrollTop = 123;
    before.element.dispatch("scroll");
    before.runtime.unmount();
    assert.ok(savedView.current);
    assert.equal(savedView.current.follow, false);
    assert.equal(savedView.current.scrollTop, 123);
    assert.equal(savedView.current.cache, before.cache);
    assert.ok(before.observers.every(observer => observer.disconnected));
    const newest = [...rows, { id: "c" }];
    const after = await setup(context, savedView, newest);
    const first = after.render();
    assert.equal(first.props.cache, before.cache);
    assert.equal(first.props.data, rows); // Cache and row count match on mount.
    assert.equal(after.element.scrollTop, 123);
    const current = after.render();
    assert.equal(current.props.data, newest);
    after.element.scrollHeight = 1500;
    current.props.onResize();
    assert.equal(after.element.scrollTop, 123);
    after.runtime.unmount();
});

test("VR reopening keeps following the latest bottom; End restores follow after a manual scroll", async context => {
    const savedView: SavedViewRef = { current: null };
    const before = await setup(context, savedView, [{ id: "a" }]);
    before.render();
    before.runtime.unmount();
    assert.ok(savedView.current);
    assert.equal(savedView.current.follow, true);
    const after = await setup(context, savedView, [{ id: "a" }, { id: "b" }]);
    after.render();
    const current = after.render();
    after.element.scrollHeight = 1500;
    current.props.onResize();
    assert.equal(after.element.scrollTop, 1300);
    after.element.dispatch("wheel");
    after.element.scrollTop = 100;
    after.element.dispatch("scroll");
    current.props.onResize();
    assert.equal(after.element.scrollTop, 100);
    after.window.dispatch("keydown", { key: "End", target: after.element });
    assert.equal(after.element.scrollTop, 1300);
    after.runtime.unmount();
    assert.equal(savedView.current.follow, true);
});

test("retention during closure uses the existing two-step shift after restoring the saved view", async context => {
    const oldRows = [{ id: "a" }, { id: "b" }, { id: "c" }], newest = [{ id: "b" }, { id: "c" }, { id: "d" }];
    // Test data: a saved view with only the fields that reopening the log reads.
    const savedView: SavedViewRef = { current: unchecked<SavedLogView>({ view: { rows: oldRows, source: oldRows, shift: false }, follow: false, scrollTop: 100 }) };
    const subject = await setup(context, savedView, newest);
    assert.equal(subject.render().props.data, oldRows);
    const shift = subject.render();
    assert.equal(shift.props.shift, true);
    assert.deepEqual(shift.props.data.map((row: Row) => row.id), ["b", "c"]);
    assert.equal(subject.render().props.data, newest);
    subject.runtime.unmount();
});

test("an empty log stays at its top while the empty state grows, and follows again from the first row", async context => {
    // At startup the list under the greeting grows past the log's height; following the end
    // scrolled the greeting up (262 to 245 px in the default window with a tall input box).
    const subject = await setup(context, undefined, []);
    let virtual = subject.render();
    assert.equal(subject.element.scrollTop, 0);
    subject.observers[0].callback();
    virtual.props.onResize();
    subject.element.scrollTop = 0;
    subject.element.dispatch("scroll");
    assert.equal(subject.element.scrollTop, 0, "layout changes do not scroll the empty state");
    subject.setRows([{ id: "a" }]);
    virtual = subject.render();
    assert.equal(subject.element.scrollTop, 800, "the first message is followed as before");
    subject.runtime.unmount();
});

test("desktop without a saved view still follows layout changes and pauses only for user scroll", async context => {
    const subject = await setup(context, undefined, [{ id: "a" }]);
    const virtual = subject.render();
    assert.equal(virtual.props.cache, undefined);
    subject.element.scrollTop = 10;
    subject.element.dispatch("scroll");
    assert.equal(subject.element.scrollTop, 800);
    subject.element.dispatch("wheel");
    subject.element.scrollTop = 10;
    subject.element.dispatch("scroll");
    virtual.props.onResize();
    assert.equal(subject.element.scrollTop, 10);
    subject.runtime.unmount();
});

// Two captions of the same voice in one session, then a message the user sent.
const caption = (id: string): Row => ({ id, category: "received", status: "ok", speakers: ["A"], realtime: { namespace: "s1", generation: 1 } });
const conversation = (): Row[] => [caption("a"), caption("b"), { id: "c", category: "sent", status: "ok" }];

test("the log draws a removed row as an empty row, and each other row with its speakers' names, its run of voices and the main window's actions", async context => {
    const actions = { sendMessage: () => {}, updateMessageInputValue: () => {} }, names = { s1: { A: "Mia" } };
    const subject = await setup(context, undefined, conversation(), { actions, speakerNames: names, settings: { ShowResendButton: true } });
    const rowOf = subject.render().props.children;
    const gone = rowOf({ id: "x", gone: true });
    assert.deepEqual([gone.type, gone.key, gone.props], ["div", "x", {}]);
    const [first, second, sent] = conversation().map(row => rowOf(row));
    assert.deepEqual([first.type, first.key, first.props.id, first.props.category], [subject.MessageContainer, "a", "a", "received"]);
    // The names given to the voices of the row's own session; a sent message has none.
    assert.deepEqual([first.props.speaker_names, sent.props.speaker_names], [names.s1, undefined]);
    // The second caption goes on with the voices of the first, so its speakers are not said again.
    assert.deepEqual([first.props.continues, second.props.continues, sent.props.continues], [false, true, false]);
    assert.equal(first.props.nameSpeakers, subject.nameSpeakers);
    assert.deepEqual([first.props.showResendButton, first.props.sendMessage, first.props.updateMessageInputValue],
        [true, actions.sendMessage, actions.updateMessageInputValue]);
    // With the resend button turned off in the settings, the rows offer none.
    subject.settings.ShowResendButton = false;
    assert.equal(subject.render().props.children(caption("a")).props.showResendButton, false);
    subject.runtime.unmount();
});

test("the VR log offers no resend button and no naming of voices, whatever the settings say", async context => {
    const subject = await setup(context, undefined, conversation(), { settings: { ShowResendButton: true } });
    subject.store.is_vr_panel = true;
    const row = subject.render().props.children(caption("a"));
    assert.deepEqual([row.props.nameSpeakers, row.props.showResendButton, row.props.sendMessage, row.props.updateMessageInputValue],
        [undefined, false, undefined, undefined]);
    subject.runtime.unmount();
});

// The log's own part that sizes its text: a memo, drawn here on its own.
const sizeControllerOf = (tree: TreeNode) => {
    const controller = findIn(tree, node => fieldOf(node.type, "type", "name") === "MessageLogUiSizeController", "text size controller");
    const type: unknown = controller.type;
    assert.ok(isRecord(type));
    return componentNamed(type, "type");
};

test("the log's text takes the size of the log's scale setting, written on the log's container when the setting changes", async context => {
    const subject = await setup(context, undefined, [{ id: "a" }], { settings: { MessageLogUiScaling: 125 } });
    subject.render();
    const controller = sizeControllerOf(subject.tree);
    // Drawn again on its own, on the same hooks.
    subject.runtime.remount();
    assert.equal(subject.runtime.render(controller, {}), null);
    assert.deepEqual(subject.fontSizes, [["font-size", "1.25rem"]]);
    subject.runtime.render(controller, {});
    assert.equal(subject.fontSizes.length, 1, "the same scale is not written again");
    subject.settings.MessageLogUiScaling = 80;
    subject.runtime.render(controller, {});
    assert.deepEqual(subject.fontSizes, [["font-size", "1.25rem"], ["font-size", "0.8rem"]]);
    subject.runtime.unmount();
});

// Where a key leaves the log after the scroll it caused: a scroll the user made stops the
// following there; any other goes back to the end.
const scrollAfterKey = (subject: Awaited<ReturnType<typeof setup>>, event: Record<string, unknown>) => {
    subject.window.dispatch("keydown", { key: "PageUp", target: subject.element, defaultPrevented: false, ...event });
    subject.element.scrollTop = 10;
    subject.element.dispatch("scroll");
    return subject.element.scrollTop;
};

test("only a scroll key aimed at the log, not handled by another control and not under the settings, stops the log following", async context => {
    const subject = await setup(context, undefined, [{ id: "a" }]);
    subject.render();
    assert.equal(scrollAfterKey(subject, { key: "a" }), 800, "a key that does not scroll");
    assert.equal(scrollAfterKey(subject, { defaultPrevented: true }), 800, "a key another control handled");
    subject.setInert(true);
    assert.equal(scrollAfterKey(subject, {}), 800, "a key while the settings cover the log");
    subject.setInert(false);
    assert.equal(scrollAfterKey(subject, { target: elsewhere }), 800, "a key aimed at another control");
    // After a click in the log the focus may be on the page's body: PageUp still scrolls the log.
    assert.equal(scrollAfterKey(subject, { target: subject.document.body }), 10);
    subject.runtime.unmount();
    assert.deepEqual(subject.window.removed.map(([type]) => type), ["keydown", "pointerup", "pointercancel"]);
});

test("a drag on the log released before its scroll arrives still counts as the user's; a release elsewhere does not", async context => {
    vi.useFakeTimers({ toFake: ["performance"] });
    const subject = await setup(context, undefined, [{ id: "a" }]);
    const virtual = subject.render();
    const scrollTo = (top: number) => { subject.element.scrollTop = top; subject.element.dispatch("scroll"); return subject.element.scrollTop; };
    // A press and release elsewhere in the window, then a scroll from the layout.
    subject.window.dispatch("pointerup");
    assert.equal(scrollTo(10), 800);
    subject.element.dispatch("pointerdown");
    subject.window.dispatch("pointerup");
    assert.equal(scrollTo(10), 10);
    virtual.props.onResize();
    assert.equal(subject.element.scrollTop, 10, "the log stays where the user left it");
    // While the scrollbar is held, its scrolls are the user's however long the drag takes.
    subject.window.dispatch("keydown", { key: "End", target: subject.element });
    assert.equal(subject.element.scrollTop, 800);
    vi.advanceTimersByTime(1000);
    subject.element.dispatch("pointerdown");
    vi.advanceTimersByTime(1000);
    assert.equal(scrollTo(10), 10);
    // A cancelled drag ends it as a release does: past the user's last input, a scroll is the layout's.
    subject.window.dispatch("pointercancel");
    subject.window.dispatch("keydown", { key: "End", target: subject.element });
    vi.advanceTimersByTime(301);
    assert.equal(scrollTo(10), 800);
    subject.runtime.unmount();
});

test("a scroll that brings the end into view by itself starts the following again", async context => {
    vi.useFakeTimers({ toFake: ["performance"] });
    const subject = await setup(context, undefined, [{ id: "a" }]);
    const virtual = subject.render();
    subject.element.dispatch("wheel");
    subject.element.scrollTop = 10;
    subject.element.dispatch("scroll");
    vi.advanceTimersByTime(301);
    // Rows above leave and the end comes into view without the user.
    subject.element.scrollHeight = 212;
    subject.element.dispatch("scroll");
    subject.element.scrollHeight = 1500;
    virtual.props.onResize();
    assert.equal(subject.element.scrollTop, 1300);
    subject.runtime.unmount();
});

test("the space before the rows follows the log's padding, and is none when the padding cannot be read", async context => {
    const subject = await setup(context, undefined, [{ id: "a" }]);
    assert.equal(subject.render().props.startMargin, 0);
    subject.observers[0].callback();
    assert.equal(subject.render().props.startMargin, 16);
    // A log taken out of the page has no computed padding.
    subject.setPadding("");
    subject.observers[0].callback();
    assert.equal(subject.render().props.startMargin, 0);
    subject.runtime.unmount();
});

// A row of the log as an element, and text inside it.
const rowElement = (id: string) => ({ nodeType: 1, closest: (selector: string) => (selector === "[data-log-row]" ? { dataset: { logRow: id } } : null) });
const textIn = (id: string) => ({ nodeType: 3, parentElement: rowElement(id) });
const outsideLog = { nodeType: 1, closest: () => null };

test("a text selection across rows keeps every row between its ends drawn, until it collapses or leaves the log", async context => {
    const subject = await setup(context, undefined, [{ id: "a" }, { id: "b" }, { id: "c" }, { id: "d" }]);
    assert.equal(subject.render().props.keepMounted, undefined);
    subject.select({ isCollapsed: false, anchorNode: textIn("b"), focusNode: rowElement("d") });
    const kept = subject.render().props.keepMounted;
    assert.deepEqual(kept, [1, 2, 3]);
    // The same ends reached from other nodes of the same rows: nothing changes.
    subject.select({ isCollapsed: false, anchorNode: rowElement("b"), focusNode: textIn("d") });
    assert.equal(subject.render().props.keepMounted, kept);
    // Dragged back above its start.
    subject.select({ isCollapsed: false, anchorNode: textIn("b"), focusNode: textIn("a") });
    assert.deepEqual(subject.render().props.keepMounted, [0, 1]);
    subject.select({ isCollapsed: false, anchorNode: textIn("c"), focusNode: textIn("a") });
    assert.deepEqual(subject.render().props.keepMounted, [0, 1, 2]);
    subject.select({ isCollapsed: true, anchorNode: textIn("a"), focusNode: textIn("a") });
    assert.equal(subject.render().props.keepMounted, undefined, "a collapsed selection");
    subject.select({ isCollapsed: false, anchorNode: outsideLog, focusNode: textIn("a") });
    assert.equal(subject.render().props.keepMounted, undefined, "a selection that starts outside the log");
    subject.select({ isCollapsed: false, anchorNode: textIn("a"), focusNode: outsideLog });
    assert.equal(subject.render().props.keepMounted, undefined, "a selection that ends outside the log");
    subject.runtime.unmount();
    assert.deepEqual(subject.document.removed.map(([type]) => type), ["selectionchange"]);
});
