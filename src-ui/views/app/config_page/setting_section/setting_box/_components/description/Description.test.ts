import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../../../../../logics/test/hookHarness.ts";
import * as descriptionSplit from "../../../../../../../logics/configs/descriptionSplit.ts";

// A setting's description (Description.tsx, DESIGN.md "General description"): its first sentence in
// sight, the rest under 「詳細」 when there is enough of it. How the text splits is
// descriptionSplit.test.ts's; this is what is drawn for each case.

const LONG = "Runs on this PC. The model is downloaded once and kept until you remove it.";

async function load() {
    const runtime = hooks();
    const { Description } = await loadModule<typeof import("./Description.tsx")>(new URL("./Description.tsx", import.meta.url), runtime, {
        "../../../../../../../logics/configs/descriptionSplit": descriptionSplit,
        "../fold/Fold": { Fold: "fold" },
    });
    return { runtime, Description };
}

test("a description with little after its first sentence is one paragraph a control can point at", async () => {
    const { runtime, Description } = await load();
    const tree = runtime.render(Description, { id: "help", className: "description", text: "Runs on this PC. Free." });
    assert.deepEqual([tree.type, tree.props.id, tree.props.className, tree.props.children], ["p", "help", "description", "Runs on this PC. Free."]);
});

test("a longer description keeps its first sentence in sight and folds the rest under the details", async () => {
    const { runtime, Description } = await load();
    const tree = runtime.render(Description, { id: "help", className: "description", text: LONG });
    // The id is the whole description's, so the control is described by both parts.
    assert.deepEqual([tree.type, tree.props.id, tree.props.className], ["div", "help", "description"]);
    const [first, fold] = tree.props.children;
    assert.deepEqual([first.type, first.props.className, first.props.children], ["p", "description", "Runs on this PC."]);
    assert.deepEqual([fold.type, fold.props.size, fold.props.className, fold.props.summary], ["fold", "link", "more", "voice_ui.details"]);
    assert.deepEqual([fold.props.children.type, fold.props.children.props.className, fold.props.children.props.children],
        ["p", "description", "The model is downloaded once and kept until you remove it."]);
});

test("a description that is not folded stays one paragraph, however long", async () => {
    const { runtime, Description } = await load();
    // Text that changes as it is typed, such as a count of characters, stays in view.
    const tree = runtime.render(Description, { id: "count", text: LONG, fold: false });
    assert.deepEqual([tree.type, tree.props.id, tree.props.children], ["p", "count", LONG]);
});
