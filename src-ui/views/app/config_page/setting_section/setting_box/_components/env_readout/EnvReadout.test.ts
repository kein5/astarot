import assert from "node:assert/strict";
import { test } from "vitest";
import { draw, find, findIn, hooks, loadModule, nodesIn } from "../../../../../../../logics/test/hookHarness.ts";
import type { EnvReadoutProgress } from "./EnvReadout.tsx";

// #912: a readout whose mark comes and goes keeps the mark's place, so its words stay put.
test("a readout keeps the mark's place only when asked to", async () => {
    const runtime = hooks();
    const { EnvReadout } = await loadModule<typeof import("./EnvReadout.tsx")>(new URL("./EnvReadout.tsx", import.meta.url), runtime);
    const mark = (props: object) => find(runtime.render(EnvReadout, props), node => node.props?.className === "mark")?.props ?? null;
    assert.equal(mark({}), null);
    assert.deepEqual(mark({ reserveMark: true }), { className: "mark", "aria-hidden": "true" });
    // Its words wrap beside the kept place, not under it.
    assert.equal(runtime.render(EnvReadout, { reserveMark: true }).props.className, "readout neutral reserved");
    assert.equal(runtime.render(EnvReadout, {}).props.className, "readout neutral");
    // A mark in use is drawn in the same place, whether its place is kept or not, and no empty one beside it.
    for (const reserveMark of [false, true]) {
        const tree = runtime.render(EnvReadout, { progress: "working", reserveMark });
        assert.equal(find(tree, node => node.props?.state === "working")?.props.arrived, false);
        assert.equal(find(tree, node => node.props?.className === "mark"), null);
    }
    runtime.unmount();
});

// The check fills in and draws itself only when the work finishes while the page is open.
test("a readout marks its check as arrived only when the work it showed finishes", async () => {
    const runtime = hooks();
    const { EnvReadout } = await loadModule<typeof import("./EnvReadout.tsx")>(new URL("./EnvReadout.tsx", import.meta.url), runtime);
    const arrivedMark = (progress?: "working" | "done") => {
        const mark = find(runtime.render(EnvReadout, { progress }), node => node.props?.state !== undefined);
        return mark ? draw(mark).props["data-arrived"] ?? false : null;
    };
    assert.equal(arrivedMark("working"), false);
    assert.equal(arrivedMark("done"), true, "working, then done: it arrived now");
    assert.equal(arrivedMark("done"), true, "drawn again, it stays arrived");
    // Done already when the page opened: the check just shows.
    runtime.remount();
    assert.equal(arrivedMark("done"), false);
    // Nothing shown, then done (a download that finished out of sight): not arrived either.
    runtime.remount();
    assert.equal(arrivedMark(undefined), null);
    assert.equal(arrivedMark("done"), false);
    runtime.unmount();
});

// The mark before the words: a ring that spins while the work runs, a disc and a tick once it is
// done; the tick draws itself only when it arrives while the page is open.
test("a readout's progress mark is a ring while working and a check when done, hidden from screen readers", async () => {
    const runtime = hooks();
    const { EnvReadout } = await loadModule<typeof import("./EnvReadout.tsx")>(new URL("./EnvReadout.tsx", import.meta.url), runtime);
    const markOf = (progress: EnvReadoutProgress) => findIn(runtime.render(EnvReadout, { progress }), node => node.props?.state === progress, "the progress mark");
    const working = draw(markOf("working"));
    assert.deepEqual([working.props.className, working.props["data-progress"], working.props["data-arrived"], working.props["aria-hidden"]],
        ["mark mark_working", "working", undefined, "true"]);
    assert.deepEqual(nodesIn(working).filter(node => node.type === "circle").map(node => node.props.className), ["ring"]);
    // A readout drawn afresh, done from the start.
    runtime.remount();
    const done = markOf("done");
    assert.equal(done.props.arrived, false, "a check already done when the page opened just shows");
    const shown = draw(done);
    assert.deepEqual([shown.props.className, shown.props["data-progress"], shown.props["data-arrived"]], ["mark mark_done", "done", undefined]);
    assert.deepEqual(nodesIn(shown).filter(node => node.type === "circle" || node.type === "path").map(node => node.props.className), ["disc", "tick"]);
    const arrived = draw(done, { ...done.props, arrived: true });
    assert.deepEqual([arrived.props.className, arrived.props["data-arrived"]], ["mark mark_done arrived", true]);
    runtime.unmount();
});

test("a readout is a live status unless told otherwise, and draws its actions after the words", async () => {
    const runtime = hooks();
    const { EnvReadout } = await loadModule<typeof import("./EnvReadout.tsx")>(new URL("./EnvReadout.tsx", import.meta.url), runtime);
    const words = (tree: unknown) => findIn(tree, node => node.props?.className === "text");
    const live = runtime.render(EnvReadout, { tone: "failed", children: "Server stopped" });
    assert.deepEqual([live.props.className, words(live).props.role, words(live).props.children], ["readout failed", "status", "Server stopped"]);
    assert.equal(find(live, node => node.props?.className === "actions"), null);
    const fixed = runtime.render(EnvReadout, { live: false, actions: "retry", className: "card", children: "GPU: none" });
    assert.equal(words(fixed).props.role, undefined, "a readout that does not change is not announced");
    assert.equal(fixed.props.className, "readout neutral card");
    assert.equal(fixed.props.children[2].props.className, "actions");
    assert.equal(fixed.props.children[2].props.children, "retry");
    runtime.unmount();
});
