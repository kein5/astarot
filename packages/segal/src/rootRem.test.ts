import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { stubGlobals } from "../../../src-ui/logics/test/hookHarness.ts";
import { rootRem } from "./rootRem.ts";

// Segal's copy of rootRem, held to what the app's is held to (src-ui/logics/common/rootRem.test.ts).
// A page whose root element has the computed font size given; what was read, in order.
const page = (context: TestContext, fontSize: string) => {
    const root = {}, read: unknown[] = [];
    stubGlobals(context, { document: { documentElement: root },
        getComputedStyle: (element: unknown) => { read.push(element); return { fontSize }; } });
    return { root, read };
};

test("one rem is the root element's font size in pixels", context => {
    const { root, read } = page(context, "12.5px");
    assert.equal(rootRem(), 12.5);
    assert.equal(read.length, 1);
    assert.equal(read[0], root, "the root element's style is the one read");
});

test("a root font size that does not read as a number, or reads as 0, counts as 10px", context => {
    for (const fontSize of ["", "medium", "NaN", "0px"]) {
        page(context, fontSize);
        assert.equal(rootRem(), 10, JSON.stringify(fontSize));
    }
});
