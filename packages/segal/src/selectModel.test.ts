import assert from "node:assert/strict";
import { test } from "vitest";
import { VALUE_SLOT, chosenWords, wordsCut } from "./selectModel.ts";
import type { FieldStyle } from "./selectModel.ts";

// The field's style as the page computes it: 1.2rem on the left, 3.6rem for the chevron on the right.
const style: FieldStyle = { paddingLeft: "12px", paddingRight: "36px", fontStyle: "normal", fontWeight: "400", fontSize: "14px", fontFamily: "\"Noto Sans JP\", sans-serif" };
// Words as wide as ten pixels a character, and the fonts they were measured in.
const fonts: string[] = [];
const measure = (words: string, font: string) => { fonts.push(font); return words.length * 10; };

test("the chosen words are the chosen option's, without the spaces around them", () => {
    assert.equal(chosenWords({ selectedOptions: [{ textContent: "  Line In \n" }] }), "Line In");
    // No options yet (the list has not arrived), or an option without words.
    assert.equal(chosenWords({ selectedOptions: [] }), "");
    assert.equal(chosenWords({ selectedOptions: [{ textContent: null }] }), "");
});

// #1534: the tooltip shows a device's whole name only while the field cuts it.
test("where the page draws the field, the value's own box says whether it is cut", () => {
    const asked: string[] = [];
    const field = (scrollWidth: number, clientWidth: number) => ({ clientWidth: 320,
        querySelector: (selector: string) => { asked.push(selector); return { scrollWidth, clientWidth }; } });
    const noStyle = () => { throw new Error("the page draws the field: no measuring"); };
    assert.equal(wordsCut(field(380, 260), "Headset Stereo Microphones (High Definition Audio)", noStyle, measure), true);
    assert.equal(wordsCut(field(120, 260), "Line In", noStyle, measure), false);
    assert.equal(wordsCut(field(260, 260), "Exactly as wide", noStyle, measure), false, "a value that just fits is not cut");
    assert.deepEqual(asked, Array(3).fill(`[data-slot="${VALUE_SLOT}"]`));
});

test("where the system draws the field, the words are measured against the room left of the chevron", () => {
    const system = (clientWidth: number) => ({ clientWidth, querySelector: () => null });
    // 200px wide: 152px of room. Fifteen characters (150px) fit; sixteen (160px) do not.
    assert.equal(wordsCut(system(200), "a".repeat(15), () => style, measure), false);
    assert.equal(wordsCut(system(200), "a".repeat(16), () => style, measure), true);
    assert.equal(fonts.at(-1), "normal 400 14px \"Noto Sans JP\", sans-serif", "in the field's own font");
    // No words: nothing is cut, and nothing is measured.
    const before = fonts.length;
    assert.equal(wordsCut(system(10), "", () => style, measure), false);
    assert.equal(fonts.length, before);
});
