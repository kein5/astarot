import assert from "node:assert/strict";
import { test } from "vitest";
import { draw, find, findIn, hooks, loadModule, nodesIn } from "../../../../../logics/test/hookHarness.ts";

// The ASTAROT symbol and wordmark at the top of the rail (docs/brand/astarot). A narrow rail keeps
// the symbol only. Either way it reads as one image named ASTAROT, which is not translated.
const logoFor = async (compact: boolean) => {
    const { Logo } = await loadModule<typeof import("./Logo.tsx")>(new URL("./Logo.tsx", import.meta.url), hooks(), {
        "@logics_main": { useIsMainPageCompactMode: () => ({ currentIsMainPageCompactMode: { data: compact } }) },
    });
    const box = draw(findIn(Logo(), node => typeof node.type === "function", "logo box"));
    // The drawings are the SVG images (stand-ins here), told apart by their class.
    const drawings = nodesIn(box).filter(node => typeof node.type === "function").map(node => node.props);
    return { box, drawings };
};

test("a wide rail shows the symbol and the wordmark as one image named ASTAROT", async () => {
    const { box, drawings } = await logoFor(false);
    assert.deepEqual([box.props.role, box.props["aria-label"], box.props.translate], ["img", "ASTAROT", "no"]);
    assert.deepEqual(drawings.map(props => props.className), ["symbol", "name"]);
    assert.ok(drawings.every(props => props["aria-hidden"] === "true"));
});

test("a narrow rail keeps the symbol only, still named ASTAROT", async () => {
    const { box, drawings } = await logoFor(true);
    assert.equal(box.props["aria-label"], "ASTAROT");
    assert.deepEqual(drawings.map(props => props.className), ["symbol"]);
    assert.equal(find(box, node => node.props?.className === "name"), null);
});
