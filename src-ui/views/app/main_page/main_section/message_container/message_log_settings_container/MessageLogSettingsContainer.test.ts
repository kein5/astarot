import assert from "node:assert/strict";
import { test } from "vitest";
import { findIn, hooks, loadModule } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";

// The tab over the log that opens the log's text size (MessageLogUiScalingContainer): shown while
// the pointer or the focus is on it, opened by a press or by the gear's keys, closed by Escape or
// by leaving it. mainWindowSafety.test.ts checks that the gear acts on Enter and Space once.
async function tab() {
    const runtime = hooks();
    const { MessageLogSettingsContainer } = await loadModule<typeof import("./MessageLogSettingsContainer.tsx")>(
        new URL("./MessageLogSettingsContainer.tsx", import.meta.url), runtime, { "@setting_box": { MessageLogUiScalingContainer: "scaling" } });
    let visible = false;
    const render = () => runtime.render(MessageLogSettingsContainer, { to_visible_toggle_bar: visible });
    const gear = (tree: TreeNode) => findIn(tree, node => node.props?.role === "button");
    const state = () => {
        const tree = render();
        return { classes: String(tree.props.className).split(" "), opened: findIn(tree, node => node.props?.className === "settings").props["data-opened"],
            expanded: gear(tree).props["aria-expanded"] };
    };
    return { render, gear, state, showBar: (value: boolean) => { visible = value; } };
}

const event = (extra: Record<string, unknown> = {}) => ({ stopped: false, prevented: false,
    stopPropagation() { this.stopped = true; }, preventDefault() { this.prevented = true; }, ...extra });

test("the tab shows over the log on the pointer, opens on a press, and closes when the pointer leaves", async () => {
    const s = await tab();
    assert.deepEqual(s.state(), { classes: ["container"], opened: false, expanded: false });
    // The log shows the tab while the pointer is over it.
    s.showBar(true);
    assert.deepEqual(s.state().classes, ["container", "to_visible_toggle_bar"]);
    s.render().props.onMouseOver();
    assert.deepEqual(s.state().classes, ["container", "to_visible_toggle_bar", "is_hovered"]);
    // A press anywhere on the tab opens it.
    s.render().props.onClick();
    assert.deepEqual([s.state().opened, s.state().expanded], [true, true]);
    assert.ok(s.state().classes.includes("is_opened"));
    s.render().props.onMouseLeave();
    assert.deepEqual(s.state(), { classes: ["container", "to_visible_toggle_bar"], opened: false, expanded: false });
});

test("the gear opens and closes the tab by itself, without the press reaching the tab around it", async () => {
    const s = await tab();
    const press = event();
    s.gear(s.render()).props.onClick(press);
    assert.equal(press.stopped, true);
    assert.equal(s.state().opened, true);
    s.gear(s.render()).props.onClick(event());
    assert.equal(s.state().opened, false);
    // Other keys on the gear are the page's.
    const tabKey = event({ key: "Tab" });
    s.gear(s.render()).props.onKeyDown(tabKey);
    assert.deepEqual([tabKey.prevented, s.state().opened], [false, false]);
});

test("the keyboard: focus shows the tab, Escape closes it, and the focus leaving the tab closes it", async () => {
    const s = await tab();
    s.render().props.onFocus();
    assert.ok(s.state().classes.includes("is_hovered"));
    s.gear(s.render()).props.onKeyDown(event({ key: "Enter" }));
    assert.equal(s.state().opened, true);
    // Other keys leave it open; Escape closes it and keeps it shown.
    s.render().props.onKeyDown({ key: "ArrowDown" });
    assert.equal(s.state().opened, true);
    s.render().props.onKeyDown({ key: "Escape" });
    assert.deepEqual([s.state().opened, s.state().classes.includes("is_hovered")], [false, true]);
    // The focus moving to the slider inside keeps it; moving out of the tab hides and closes it.
    s.gear(s.render()).props.onKeyDown(event({ key: " " }));
    const slider = {};
    s.render().props.onBlur({ currentTarget: { contains: (node: unknown) => node === slider }, relatedTarget: slider });
    assert.deepEqual([s.state().opened, s.state().classes.includes("is_hovered")], [true, true]);
    s.render().props.onBlur({ currentTarget: { contains: () => false }, relatedTarget: null });
    assert.deepEqual([s.state().opened, s.state().classes.includes("is_hovered")], [false, false]);
});
