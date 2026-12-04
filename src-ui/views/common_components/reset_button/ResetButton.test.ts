import assert from "node:assert/strict";
import { test } from "vitest";
import { findIn, hooks, loadModule } from "../../../logics/test/hookHarness.ts";

// The icon-only button that puts a setting back to its default (message formats, captions and VR):
// a plain button named by its label, which does not submit a form; the icon is decoration.
test("the reset button is named by its label, calls back when pressed and hides its icon", async () => {
    const { ResetButton } = await loadModule<typeof import("./ResetButton.tsx")>(new URL("./ResetButton.tsx", import.meta.url), hooks());
    const pressed: unknown[] = [];
    const button = ResetButton({ label: "Reset to default", onClickFunction: event => pressed.push(event) });
    assert.deepEqual([button.type, button.props.type, button.props["aria-label"]], ["button", "button", "Reset to default"]);
    button.props.onClick("click");
    assert.deepEqual(pressed, ["click"]);
    assert.equal(findIn(button, node => typeof node.type === "function", "icon").props["aria-hidden"], "true");
});
