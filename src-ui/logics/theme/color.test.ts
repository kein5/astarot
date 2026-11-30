import assert from "node:assert/strict";
import { test } from "vitest";
import { fromOklch, fromOklchKeepingHue, splitHex, toOklch } from "./color.ts";

test("a hex colour splits into its colour and its alpha; any other text is refused", () => {
    assert.deepEqual(splitHex("#AABBCC"), { rgb: "#aabbcc", alpha: "" });
    assert.deepEqual(splitHex("#aabbcc80"), { rgb: "#aabbcc", alpha: "80" });
    for (const text of ["", "aabbcc", "#abc", "#aabbccd", "#gggggg", "rgb(1, 2, 3)"]) {
        assert.throws(() => splitHex(text), { message: `not a hex colour: ${text}` }, text);
    }
});

// A dark, nearly grey blue rounds to #000001, more vivid than asked; none of its neighbours on each
// channel is both as light as it and as muted as asked, so none of them can take its place.
test("when no neighbour of the rounded colour is as light and as muted as asked, the rounded colour is kept", () => {
    const asked = { lightness: .05, chroma: .0022, hue: 264 };
    const rounded = fromOklch(asked);
    assert.equal(rounded, "#000001");
    assert.ok(toOklch(rounded).chroma > asked.chroma + .001, "the rounded colour is more vivid than asked");
    assert.equal(fromOklchKeepingHue(asked), rounded);
});
