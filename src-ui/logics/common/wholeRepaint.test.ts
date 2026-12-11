import assert from "node:assert/strict";
import { test } from "vitest";
import { unchecked } from "../test/hookHarness.ts";
import { keepRepaintingWhole, repaintsWhole, startWholeRepaint, WHOLE_REPAINT_COLOURS, WHOLE_REPAINT_GLOBAL } from "./wholeRepaint.ts";
import type { Frames } from "./wholeRepaint.ts";

// A transparent window while WebKitGTK 2.54 draws without the GPU (src-tauri/src/whole_repaint.rs):
// the shell sets the global, and the page changes a layer as large as the window on every frame.

// A page with a body, and the layers it was given.
const fakePage = () => {
    const layers: { attributes: Map<string, string>; style: Record<string, string>; removed: boolean }[] = [];
    const page = {
        createElement: (tag: string) => {
            assert.equal(tag, "div");
            const style: Record<string, string> = {};
            const layer = { attributes: new Map<string, string>(), style, removed: false,
                setAttribute(name: string, value: string) { layer.attributes.set(name, value); },
                remove() { layer.removed = true; } };
            return layer;
        },
        body: { prepend: (layer: (typeof layers)[number]) => { layers.push(layer); } },
    };
    // Test data: a page with only what startWholeRepaint uses (createElement and body.prepend), and
    // layers with only the attributes, style and remove it touches.
    return { layers, page: unchecked<Pick<Document, "createElement" | "body">>(page) };
};
// Frames the test runs one at a time.
const fakeFrames = () => {
    const waiting = new Map<number, () => void>();
    let next = 0;
    const frames: Frames = {
        request: step => { next += 1; waiting.set(next, step); return next; },
        cancel: handle => { waiting.delete(handle); },
    };
    const run = () => {
        const steps = [...waiting.values()];
        waiting.clear();
        for (const step of steps) step();
    };
    return { frames, run, waiting };
};

test("only a page the shell asked draws itself whole", () => {
    assert.equal(repaintsWhole({ [WHOLE_REPAINT_GLOBAL]: true }), true);
    for (const scope of [{}, { [WHOLE_REPAINT_GLOBAL]: false }, { [WHOLE_REPAINT_GLOBAL]: "true" }]) {
        assert.equal(repaintsWhole(scope), false, JSON.stringify(scope));
        assert.equal(keepRepaintingWhole(scope), undefined, "a browser, or a page that need not, gets no layer");
    }
});

test("the layer lies behind the page, takes no pointer and changes on every frame until it stops", () => {
    const { layers, page } = fakePage();
    const { frames, run, waiting } = fakeFrames();
    const stop = startWholeRepaint(page, frames);
    assert.equal(layers.length, 1);
    const [layer] = layers;
    assert.equal(layer.attributes.get("aria-hidden"), "true");
    assert.deepEqual({ position: layer.style.position, inset: layer.style.inset, zIndex: layer.style.zIndex, pointerEvents: layer.style.pointerEvents },
        { position: "fixed", inset: "0", zIndex: "-1", pointerEvents: "none" });
    // Changed for the first frame already, then on each frame, never the same twice in a row.
    const seen = [layer.style.backgroundColor];
    for (let frame = 0; frame < 4; frame += 1) {
        assert.equal(waiting.size, 1, "one frame asked for at a time");
        run();
        seen.push(layer.style.backgroundColor);
    }
    assert.deepEqual(seen, [WHOLE_REPAINT_COLOURS[1], WHOLE_REPAINT_COLOURS[0], WHOLE_REPAINT_COLOURS[1], WHOLE_REPAINT_COLOURS[0], WHOLE_REPAINT_COLOURS[1]]);
    stop();
    assert.equal(waiting.size, 0, "no frame asked for after it stops");
    assert.equal(layer.removed, true);
});

test("the two colours differ, and both are black at the least alpha", () => {
    const [first, second] = WHOLE_REPAINT_COLOURS;
    assert.notEqual(first, second);
    for (const colour of WHOLE_REPAINT_COLOURS) assert.match(colour, /^rgb\(0 0 [01] \/ 0\.004\)$/);
});
