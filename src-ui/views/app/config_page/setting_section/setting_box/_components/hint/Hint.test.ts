import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, findIn } from "../../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../../logics/test/hookHarness.ts";

// The hint of a setting (Hint.tsx, #614): a question mark after the label whose words open in a
// bubble, and the switch a page turns on for its rows with <HintDescriptions>.

// React's context, as far as Hint.tsx uses it: a Provider gives its value to what is drawn inside
// it, and a component drawn anywhere else reads the context's default. The harness's runtime has no
// context of its own, so this test keeps one.
async function load() {
    const runtime = hooks();
    const defaults = new Map<unknown, unknown>(), inside: [unknown, unknown][] = [];
    const react = { ...runtime.api,
        // As React 19's, a context is its own Provider.
        createContext: (value: unknown) => {
            const context: { Provider?: unknown } = {};
            context.Provider = context;
            defaults.set(context, value);
            return context;
        },
        useContext: (context: unknown) => {
            const given = inside.findLast(([provided]) => provided === context);
            return given ? given[1] : defaults.get(context);
        },
    };
    const module = await loadModule<typeof import("./Hint.tsx")>(new URL("./Hint.tsx", import.meta.url), runtime, { react });
    // Draws as React would inside the element of a Provider.
    const within = <R>(provider: TreeNode, draw: () => R): R => {
        assert.ok(defaults.has(provider.type), "the element is a context's Provider");
        inside.push([provider.type, provider.props.value]);
        try { return draw(); } finally { inside.pop(); }
    };
    return { runtime, within, ...module };
}

test("descriptions are hints only on a page that wraps its rows in HintDescriptions", async () => {
    const h = await load();
    assert.equal(h.runtime.render(h.useHintDescriptions), false, "a page not reviewed against #614 keeps its descriptions in sight");
    const page = h.runtime.render(h.HintDescriptions, { children: "rows" });
    assert.equal(page.props.children, "rows", "the rows are drawn as they are");
    assert.equal(h.within(page, () => h.runtime.render(h.useHintDescriptions)), true);
    assert.equal(h.runtime.render(h.useHintDescriptions), false, "only inside it");
});

test("a hint is a mark hidden from screen readers and a bubble its id lets a control read as its description", async () => {
    const h = await load();
    const hint = h.runtime.render(h.Hint, { text: "Uses more power.", id: "low-latency-help" });
    assert.deepEqual([hint.type, hint.props.className, hint.props["data-hint"]], ["span", "hint", true]);
    const [mark, bubble] = hint.props.children;
    assert.deepEqual([mark.props.className, mark.props["aria-hidden"], mark.props.tabIndex], ["mark", "true", undefined]);
    // The bubble is read once, as the description: aria-hidden keeps it out of any name.
    assert.deepEqual([bubble.props.id, bubble.props.role, bubble.props["aria-hidden"], bubble.props["data-slot"], bubble.props.className, bubble.props.children],
        ["low-latency-help", "tooltip", "true", "tooltip-content", "tip", "Uses more power."]);
    // A row's hint is also opened by focus anywhere in its row, and is drawn as the row's.
    const row = h.runtime.render(h.Hint, { text: "Help", id: "row-help", row: true });
    assert.equal(row.props.children[1].props.className, "tip tip_row");
});

test("a hint no control points at takes the focus itself and carries its words as its name", async () => {
    const h = await load();
    const hint = h.runtime.render(h.Hint, { text: "What this section sets.", focusable: true });
    const [mark, bubble] = hint.props.children;
    assert.deepEqual([mark.type, mark.props.className, mark.props.tabIndex, mark.props.role, mark.props["aria-label"]],
        ["span", "focus_mark", 0, "img", "What this section sets."]);
    assert.equal(findIn(mark, node => node.props?.className === "mark").props["aria-hidden"], "true");
    assert.deepEqual([bubble.props.id, bubble.props["aria-hidden"], bubble.props.className], [undefined, "true", "tip"]);
});
