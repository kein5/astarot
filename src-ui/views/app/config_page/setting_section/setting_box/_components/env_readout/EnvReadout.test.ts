import assert from "node:assert/strict";
import { test } from "vitest";
import { draw, find, hooks, loadModule } from "../../../../../../../logics/test/hookHarness.ts";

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
