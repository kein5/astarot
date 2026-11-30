import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, findIn, setRef, stubGlobals, componentName, draw } from "../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../logics/test/hookHarness.ts";
import * as inputBoxRatio from "./inputBoxRatio.ts";

// #912: the composer starts at the ratio already known (the saved one, or the store's default),
// so the log above does not jump once the first frame is drawn.
test("the composer's first frame is drawn at the ratio already known", async () => {
    const runtime = hooks();
    const { MessageContainer } = await loadModule<typeof import("./MessageContainer.tsx")>(new URL("./MessageContainer.tsx", import.meta.url), runtime, {
        "react-resizable-layout": { useResizable: () => ({ position: 0, separatorProps: {} }) },
        "./log_box/LogBox": { LogBox: "log" },
        "./message_log_settings_container/MessageLogSettingsContainer": { MessageLogSettingsContainer: "log-settings" },
        "./message_input_box/MessageInputBox": { MessageInputBox: "composer" },
        "./message_input_box/ChatboxLengthWarning": { ChatboxLengthWarning: "warning" },
        "@logics_main": { useMessageInputBoxRatio: () => ({ currentMessageInputBoxRatio: { data: 35 }, asyncSetMessageInputBoxRatio: () => {} }) },
        "@logics_common": { MessageActionsProvider: "provider" },
        "./inputBoxRatio.ts": inputBoxRatio,
        "../../../others/vrchat_presence/VrchatLogLine": { VrchatLogLine: "vrchat-line" },
    });
    const tree = runtime.render(MessageContainer.type, {});
    const composer = findIn(tree, node => node.props?.className === "message_box_resize_wrapper");
    assert.equal(composer.props.style.height, "35%");
    // #1515: the step that turns OSC on in VRChat stands above the log, not in it, so it does not
    // scroll away with the rows.
    const column = findIn(tree, node => node.props?.className === "container");
    const parts = [column.props.children].flat().filter(Boolean).map(node => typeof node.type === "string" ? node.type : node.props?.className);
    assert.deepEqual(parts.slice(0, 2), ["vrchat-line", "div"]);
    assert.equal(findIn(tree, node => node.type === "vrchat-line").props.className, "vrchat_line");
    runtime.unmount();
});

// The column as the page lays it out: the log 400 px high, the separator 4 px (counted twice, for
// the room on each side of its line), the composer 92 px, and 8 px of padding under the column. A
// drag of the separator moves `position`, the composer's height from the column's bottom edge.
async function column(context: TestContext) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    stubGlobals(context, { window: { getComputedStyle: () => ({ paddingBottom: "8px" }) } });
    const runtime = hooks(), saved: number[] = [];
    context.onTestFinished(() => runtime.unmount());
    let position = 0;
    // The saved ratio, the same object until the core says another.
    const ratio = { data: 35 };
    const { MessageContainer } = await loadModule<typeof import("./MessageContainer.tsx")>(new URL("./MessageContainer.tsx", import.meta.url), runtime, {
        "react-resizable-layout": { useResizable: () => ({ position, separatorProps: { role: "separator", "aria-valuenow": position } }) },
        "./log_box/LogBox": { LogBox: "log" },
        "./message_log_settings_container/MessageLogSettingsContainer": { MessageLogSettingsContainer: "log-settings" },
        "./message_input_box/MessageInputBox": { MessageInputBox: "composer" },
        "./message_input_box/ChatboxLengthWarning": { ChatboxLengthWarning: "warning" },
        "@logics_main": { useMessageInputBoxRatio: () => ({ currentMessageInputBoxRatio: ratio,
            asyncSetMessageInputBoxRatio: (value: number) => { saved.push(value); } }) },
        "@logics_common": { MessageActionsProvider: "provider" },
        "./inputBoxRatio.ts": inputBoxRatio,
        "../../../others/vrchat_presence/VrchatLogLine": { VrchatLogLine: "vrchat-line" },
    });
    const byClass = (name: string) => (node: TreeNode) => node.props?.className === name;
    const render = () => runtime.render(MessageContainer.type, {}, tree => {
        setRef(findIn(tree, byClass("container")), {});
        setRef(findIn(tree, byClass("log_box_resize_wrapper")), { offsetHeight: 400 });
        setRef(findIn(tree, node => componentName(node) === "Separator"), { offsetHeight: 4 });
        setRef(findIn(tree, byClass("message_box_resize_wrapper")), { offsetHeight: 92 });
    });
    return { runtime, render, saved, byClass,
        drag: (to: number) => { position = to; render(); return render(); },
        height: (tree: TreeNode) => findIn(tree, byClass("message_box_resize_wrapper")).props.style.height };
}

test("dragging the separator resizes the composer at once and saves only where the drag stopped, 200 ms later", async context => {
    const s = await column(context);
    assert.equal(s.height(s.render()), "35%");
    // 108 px from the bottom, less the padding, is 100 px of the 500 px column: a fifth.
    assert.equal(s.height(s.drag(108)), "20%");
    vi.advanceTimersByTime(199);
    assert.deepEqual(s.saved, [], "nothing is saved while the drag goes on");
    assert.equal(s.height(s.drag(158)), "30%");
    vi.advanceTimersByTime(199);
    assert.deepEqual(s.saved, [], "a move starts the wait again");
    vi.advanceTimersByTime(1);
    assert.deepEqual(s.saved, [30]);
    vi.advanceTimersByTime(1000);
    assert.deepEqual(s.saved, [30], "saved once");
});

test("the log's settings tab shows while the pointer is over the log, and the separator is a focusable handle", async context => {
    const s = await column(context);
    const settings = (tree: TreeNode) => findIn(tree, node => node.type === "log-settings").props.to_visible_toggle_bar;
    let tree = s.render();
    assert.equal(settings(tree), false);
    findIn(tree, s.byClass("log_box_resize_wrapper")).props.onMouseOver();
    tree = s.render();
    assert.equal(settings(tree), true);
    findIn(tree, s.byClass("log_box_resize_wrapper")).props.onMouseLeave();
    assert.equal(settings(s.render()), false);
    // The handle is drawn as the resizer asks, and the keyboard reaches it.
    const handle = draw(findIn(s.drag(108), node => componentName(node) === "Separator"));
    assert.deepEqual([handle.type, handle.props.tabIndex, handle.props.className, handle.props.role, handle.props["aria-valuenow"]],
        ["div", 0, "separator", "separator", 108]);
    assert.equal(findIn(handle, node => node.type === "span").props.className, "separator_line");
});
