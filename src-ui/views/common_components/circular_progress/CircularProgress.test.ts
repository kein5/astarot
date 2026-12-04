import assert from "node:assert/strict";
import { test } from "vitest";
import { find, hooks, loadModule, unchecked } from "../../../logics/test/hookHarness.ts";

test("shared circular progress clamps determinate values and omits unknown values", async () => {
    const { CircularProgress } = await loadModule<typeof import("./CircularProgress.tsx")>(new URL("./CircularProgress.tsx", import.meta.url), hooks());
    const cases: [number | null, number | undefined][] = [[-5, 0], [108, 100], [NaN, undefined], [null, undefined]];
    for (const [value, expected] of cases) {
        // On purpose: null, a value the backend has not sent.
        const tree = CircularProgress({ variant: "determinate", value: unchecked<number>(value), "aria-label": "Test download" });
        assert.equal(tree.props["aria-valuenow"], expected);
        const svg = find(tree, node => node.type === "svg");
        assert.ok(svg);
        assert.equal(svg.props["aria-hidden"], "true");
    }
});
