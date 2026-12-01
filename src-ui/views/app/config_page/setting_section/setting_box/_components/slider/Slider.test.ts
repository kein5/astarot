import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, findIn, nodesIn, setRef, eventTarget, unchecked } from "../../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../../logics/test/hookHarness.ts";
import type { SliderProps } from "./Slider.tsx";

const pointer = (x: number, y = 0) => ({ button: 0, clientX: x, clientY: y, preventDefault() {} });
const key = (name: string) => ({ key: name, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } });
const track = { getBoundingClientRect: () => ({ left: 0, top: 0, width: 100, height: 100 }) };


// What the slider logic stands in with: the value it holds and the marks it made.
interface SliderLogic {
    ui_value?: number;
    marks?: { value: number; label: string }[] | null;
}

async function slider(t: TestContext, props: Partial<SliderProps>, logic: SliderLogic = {}) {
    const runtime = hooks(), window = eventTarget(), changed: number[] = [], committed: number[] = [];
    Reflect.set(globalThis, "window", window);
    t.onTestFinished(() => { runtime.unmount(); Reflect.deleteProperty(globalThis, "window"); });
    const { Slider } = await loadModule<typeof import("./Slider.tsx")>(new URL("./Slider.tsx", import.meta.url), runtime, {
        "@logics_configs": { useSliderLogic: () => ({ ui_value: logic.ui_value ?? 50, marks: logic.marks ?? null,
            onChangeFunction: (next: number) => changed.push(next), onChangeCommittedFunction: (next: number) => committed.push(next) }) },
    });
    // Test data: the slider reads only these props here; the slider logic above stands in for the
    // value and the setter.
    const render = () => runtime.render(Slider, unchecked<SliderProps>({ min: 0, max: 100, step: 1, ...props }), tree => {
        setRef(findIn(tree, node => node.props?.onPointerDown), track);
    });
    return { render, window, changed, committed };
}

const parts = (tree: TreeNode) => ({
    root: findIn(tree, node => node.props?.onPointerDown),
    thumb: findIn(tree, node => node.props?.role === "slider"),
});

// shadcn/ui's Slider is Radix's: a disabled one is drawn half as strong (data-disabled), leaves
// the tab order, says it is disabled, and neither the pointer nor the keys move it.
test("a disabled slider says so, leaves the tab order and does not move", async t => {
    const { render, window, changed } = await slider(t, { disabled: true });
    const { root, thumb } = parts(render());
    assert.equal(root.props["data-disabled"], "");
    assert.equal(thumb.props.tabIndex, undefined);
    assert.equal(thumb.props["aria-disabled"], true);
    root.props.onPointerDown(pointer(80));
    render();
    assert.deepEqual(window.added, [], "no drag starts");
    const right = key("ArrowRight");
    thumb.props.onKeyDown(right);
    assert.equal(right.defaultPrevented, false);
    assert.deepEqual(changed, []);
});

test("a slider that can be used is in the tab order and moves", async t => {
    const { render, changed } = await slider(t, {});
    const { root, thumb } = parts(render());
    assert.equal(root.props["data-disabled"], undefined);
    assert.equal(thumb.props.tabIndex, 0);
    assert.equal(thumb.props["aria-disabled"], undefined);
    thumb.props.onKeyDown(key("ArrowRight"));
    assert.deepEqual(changed, [51]);
});

test("Home and End go to the ends, a key at an end sends nothing, and other keys are left to the page", async t => {
    const { render, changed, committed } = await slider(t, {});
    parts(render()).thumb.props.onKeyDown(key("Home"));
    parts(render()).thumb.props.onKeyDown(key("End"));
    assert.deepEqual([changed, committed], [[0, 100], [0, 100]]);
    const again = key("End");
    parts(render()).thumb.props.onKeyDown(again);
    assert.equal(again.defaultPrevented, true, "the page does not scroll");
    const up = key("ArrowUp");
    parts(render()).thumb.props.onKeyDown(up);
    assert.deepEqual([changed, up.defaultPrevented], [[0, 100], true], "already at the top, the value stays");
    const other = key("a");
    parts(render()).thumb.props.onKeyDown(other);
    assert.deepEqual([changed, other.defaultPrevented], [[0, 100], false]);
});

// The OCR confidence: from 0.1 to 0.99 by 0.01.
test("a step of a hundredth moves by it and keeps two decimals, from the keys and the pointer alike", async t => {
    const { render, changed } = await slider(t, { min: 0.1, max: 0.99, step: 0.01 }, { ui_value: 0.5 });
    parts(render()).thumb.props.onKeyDown(key("ArrowRight"));
    parts(render()).thumb.props.onKeyDown(key("PageDown"));
    // 0.504 of the track: 0.548..., the nearest step 0.55.
    parts(render()).root.props.onPointerDown(pointer(50.4));
    assert.deepEqual(changed, [0.51, 0.41, 0.55]);
    assert.equal(parts(render()).thumb.props["aria-valuenow"], 0.55);
});

test("without a step the keys move a hundredth of the range and the pointer's value is kept as it is", async t => {
    const { render, changed } = await slider(t, { min: 0, max: 200, step: undefined });
    parts(render()).thumb.props.onKeyDown(key("ArrowRight"));
    parts(render()).root.props.onPointerDown(pointer(18.75));
    assert.deepEqual(changed, [52, 37.5]);
});

test("pressing the track at the value the slider holds sends nothing", async t => {
    const { render, changed } = await slider(t, {});
    parts(render()).root.props.onPointerDown(pointer(50));
    assert.deepEqual(changed, []);
    assert.equal(parts(render()).thumb.props["aria-valuenow"], 50);
});

const bubbleOpen = (tree: TreeNode) => String(findIn(parts(tree).thumb, node => String(node.props?.className).startsWith("valueLabel")).props.className)
    .split(" ").includes("valueLabelOpen");

test("the value's bubble shows while the pointer is on the slider or it has the focus", async t => {
    const { render } = await slider(t, {});
    let tree = render();
    assert.equal(bubbleOpen(tree), false);
    tree.props.onMouseEnter();
    tree = render();
    assert.equal(bubbleOpen(tree), true);
    tree.props.onMouseLeave();
    tree = render();
    assert.equal(bubbleOpen(tree), false);
    parts(tree).thumb.props.onFocus();
    assert.equal(bubbleOpen(render()), true);
    parts(render()).thumb.props.onBlur();
    assert.equal(bubbleOpen(render()), false);
    // Shown always when asked.
    assert.equal(bubbleOpen((await slider(t, { valueLabelDisplay: "on" })).render()), true);
});

// The VR panel's opacity: the shown value, whole, in a text whose "value" it replaces.
test("the value is said and shown as the shown value in its text", async t => {
    const { render } = await slider(t, { min: 10, max: 100, step: 5, valueLabelFunction: value => value.toFixed(0), valueLabelFormat: "value %" }, { ui_value: 55 });
    const { thumb } = parts(render());
    assert.equal(thumb.props["aria-valuetext"], "55 %");
    assert.equal(findIn(thumb, node => node.props?.className === "valueLabelLabel").props.children, "55 %");
    // The VR panel's tilt shows the value turned round.
    const tilt = await slider(t, { min: -90, max: 90, valueLabelFunction: value => -value }, { ui_value: 30 });
    assert.equal(parts(tilt.render()).thumb.props["aria-valuetext"], "-30");
});

test("marks sit where their values are, with words only where they have some, from the bottom on a vertical slider", async t => {
    const marks = [{ value: 0, label: "0" }, { value: 25, label: "" }, { value: 100, label: "100" }];
    const drawnMarks = (tree: TreeNode) => nodesIn(tree).filter(node => node.props?.className === "mark");
    const horizontal = drawnMarks((await slider(t, {}, { marks })).render());
    assert.deepEqual(horizontal.map(mark => mark.props.style), [{ left: "0%" }, { left: "25%" }, { left: "100%" }]);
    assert.deepEqual(horizontal.map(mark => mark.props.children ? mark.props.children.props.children : null), ["0", null, "100"]);
    const vertical = drawnMarks((await slider(t, { orientation: "vertical" }, { marks })).render());
    assert.deepEqual(vertical.map(mark => mark.props.style), [{ bottom: "0%" }, { bottom: "25%" }, { bottom: "100%" }]);
});

test("a slider is named by its row's label when that is words", async t => {
    assert.equal(parts((await slider(t, { label: "Opacity" })).render()).thumb.props["aria-label"], "Opacity");
    assert.equal(parts((await slider(t, { label: "Opacity", "aria-label": "VR opacity" })).render()).thumb.props["aria-label"], "VR opacity");
});
