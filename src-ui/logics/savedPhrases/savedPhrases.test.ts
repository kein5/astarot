import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import {
    EMPTY_SAVED_PHRASES, SAVED_PHRASE_IDS, SAVED_PHRASE_LABEL_MAX_CHARS, SAVED_PHRASE_MAX_CHARS, filledSavedPhrases, hasSavedPhrase,
    isSavedPhraseId, savedPhraseLabel, savedPhraseNumber, savedPhraseProblem, savedPhraseRequest, savedPhraseText, sendSavedPhrase,
} from "./savedPhrases.ts";

const read = (path: string) => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");

// #445: the UI, the core and the shell name the same eight slots, and the core keeps a phrase as
// long as the UI lets one be saved.
test("the slots and the longest phrase are the core's, the shell's and the desktop shortcuts'", () => {
    const schema = read("native/core/src/config/schema.rs");
    const coreIds = [...schema.split("pub const SAVED_PHRASE_IDS")[1].split("];")[0].matchAll(/"(saved_phrase_\d)"/g)].map(match => match[1]);
    assert.deepEqual(coreIds, [...SAVED_PHRASE_IDS]);
    assert.match(schema, new RegExp(`pub const SAVED_PHRASE_MAX_CHARS: usize = ${SAVED_PHRASE_MAX_CHARS};`));
    const companion = read("src-tauri/src/companion.rs");
    assert.deepEqual([...companion.split("const PHRASES:")[1].split("];")[0].matchAll(/"(saved_phrase_\d)"/g)].map(match => match[1]), [...SAVED_PHRASE_IDS]);
    assert.match(companion, new RegExp(`const MAX_LABEL: usize = ${SAVED_PHRASE_LABEL_MAX_CHARS};`));
    const portal = read("src-tauri/src/portal_shortcuts.rs");
    for (const id of SAVED_PHRASE_IDS) assert.match(portal, new RegExp(`\\("${id}", "Send saved phrase \\d"\\)`), id);
});

test("a slot is known by its id, numbered from 1, and empty until the core answers", () => {
    assert.equal(SAVED_PHRASE_IDS.length, 8);
    assert.ok(isSavedPhraseId("saved_phrase_1"));
    for (const other of ["saved_phrase_0", "saved_phrase_9", "toggle_tts", 1, null]) assert.equal(isSavedPhraseId(other), false, String(other));
    assert.deepEqual(SAVED_PHRASE_IDS.map(savedPhraseNumber), [1, 2, 3, 4, 5, 6, 7, 8]);
    assert.ok(SAVED_PHRASE_IDS.every(id => savedPhraseText(EMPTY_SAVED_PHRASES, id) === ""));
    assert.ok(Object.isFrozen(EMPTY_SAVED_PHRASES));
});

test("a slot's phrase is read from what the core answered, and a missing or odd one is empty", () => {
    const phrases = { saved_phrase_1: { text: "hello" }, saved_phrase_2: { text: 3 }, saved_phrase_3: "text", saved_phrase_4: { text: "  " },
        saved_phrase_6: null };
    assert.equal(savedPhraseText(phrases, "saved_phrase_1"), "hello");
    for (const id of ["saved_phrase_2", "saved_phrase_3", "saved_phrase_5", "saved_phrase_6"] as const) assert.equal(savedPhraseText(phrases, id), "", id);
    for (const odd of [null, undefined, "x", 1]) assert.equal(savedPhraseText(odd, "saved_phrase_1"), "");
    assert.equal(hasSavedPhrase(phrases, "saved_phrase_1"), true);
    assert.equal(hasSavedPhrase(phrases, "saved_phrase_4"), false, "only spaces is no phrase, as sending takes it");
    assert.deepEqual(filledSavedPhrases(phrases), [{ id: "saved_phrase_1", text: "hello" }]);
    assert.deepEqual(filledSavedPhrases(null), []);
});

test("the panel's label is the phrase on one line, cut with an ellipsis at the panel's limit", () => {
    assert.equal(savedPhraseLabel("  good\tmorning 　 all  "), "good morning all");
    const long = "あ".repeat(SAVED_PHRASE_LABEL_MAX_CHARS + 5);
    const label = savedPhraseLabel(long);
    assert.equal([...label].length, SAVED_PHRASE_LABEL_MAX_CHARS);
    assert.ok(label.endsWith("…"));
    // Counted by code point, as the shell counts: an emoji is one character.
    const emoji = "😀".repeat(SAVED_PHRASE_LABEL_MAX_CHARS);
    assert.equal(savedPhraseLabel(emoji), emoji);
    assert.equal(savedPhraseLabel("abc def", 5), "abc…", "the space before the cut is dropped");
});

test("a set names only its own slot, and a phrase the core would refuse is said before it is sent", () => {
    assert.deepEqual(savedPhraseRequest("saved_phrase_3", "hi"), { saved_phrase_3: { text: "hi" } });
    assert.equal(savedPhraseProblem(""), null);
    assert.equal(savedPhraseProblem("x".repeat(SAVED_PHRASE_MAX_CHARS)), null);
    assert.equal(savedPhraseProblem("😀".repeat(SAVED_PHRASE_MAX_CHARS)), null, "counted by code point, as the core counts");
    assert.equal(savedPhraseProblem("x".repeat(SAVED_PHRASE_MAX_CHARS + 1)), "too_long");
    for (const control of ["a\nb", "a\tb", "a\u0007b"]) assert.equal(savedPhraseProblem(control), "line_break", JSON.stringify(control));
});

test("a phrase is sent only from a known slot with words in it, and only while sending can start", () => {
    const sent: string[] = [];
    const phrases = { saved_phrase_1: { text: "hello" }, saved_phrase_2: { text: "" } };
    const send = (text: string) => { sent.push(text); };
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_1", true, send), true);
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_2", true, send), false);
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_9", true, send), false);
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_1", false, send), false);
    assert.deepEqual(sent, ["hello"]);
});
