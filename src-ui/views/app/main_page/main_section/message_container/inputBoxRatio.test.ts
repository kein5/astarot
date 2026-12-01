import assert from "node:assert/strict";
import { test } from "vitest";
import { inputBoxRatio } from "./inputBoxRatio.ts";

// A column 600px tall in its parts: a 440px log, a 10px separator counted twice and a 140px box.
const column = { paddingBottom: 12, log: 440, separator: 10, inputBox: 140 };

test("the input box's share is where the separator is, above the column's padding, in percent of the column", () => {
    assert.equal(inputBoxRatio(162, column), 25);
    assert.equal(inputBoxRatio(612, column), 100);
    // Dragged down to the padding, the box has no height left.
    assert.equal(inputBoxRatio(12, column), 0);
    assert.equal(inputBoxRatio(6, column), -1, "below it, the share goes under 0; the save keeps it to 1% to 99%");
});

test("the separator counts twice in the column's height, and the padding only moves where it starts", () => {
    assert.equal(inputBoxRatio(162, { ...column, separator: 30 }), 150 / 640 * 100);
    assert.equal(inputBoxRatio(150, { ...column, paddingBottom: 0 }), inputBoxRatio(162, column));
});
