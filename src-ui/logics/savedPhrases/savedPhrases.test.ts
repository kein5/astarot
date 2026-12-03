import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import {
    EMPTY_SAVED_PHRASES, SAVED_PHRASE_AUDIO_ERRORS, SAVED_PHRASE_AUDIO_EXTENSIONS, SAVED_PHRASE_AUDIO_MAX_SECONDS, SAVED_PHRASE_IDS,
    SAVED_PHRASE_LABEL_MAX_CHARS, SAVED_PHRASE_MAX_CHARS, filledSavedPhrases, hasSavedPhrase, isSavedPhraseId, savedPhraseAudio,
    savedPhraseAudioError, savedPhraseAudioSeconds, savedPhraseLabel, savedPhraseNumber, savedPhraseProblem, savedPhraseRequest,
    savedPhraseText, sendSavedPhrase,
} from "./savedPhrases.ts";
import type { SavedPhraseId } from "./savedPhrases.ts";
import { localeAt, readLocale } from "../test/locales.ts";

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

// #1746: a slot's audio, as the core keeps it beside the phrase.
const AUDIO = { file: "saved_phrase_1-0123456789abcdef.wav", source: "file", name: "hello.wav", ms: 1260 } as const;

test("a slot's audio is read from what the core answered, and an odd one is none", () => {
    const phrases = { saved_phrase_1: { text: "hello", audio: AUDIO }, saved_phrase_2: { text: "", audio: { ...AUDIO, ms: "1" } },
        saved_phrase_3: { text: "", audio: null }, saved_phrase_4: { text: "", audio: { ...AUDIO, source: "recording" } }, saved_phrase_5: "x" };
    assert.deepEqual(savedPhraseAudio(phrases, "saved_phrase_1"), AUDIO);
    for (const id of ["saved_phrase_2", "saved_phrase_3", "saved_phrase_4", "saved_phrase_5", "saved_phrase_6"] as const) {
        assert.equal(savedPhraseAudio(phrases, id), null, id);
    }
    for (const odd of [null, undefined, "x", 1]) assert.equal(savedPhraseAudio(odd, "saved_phrase_1"), null);
    assert.equal(savedPhraseAudioSeconds(AUDIO), "1.3");
    assert.equal(savedPhraseAudioSeconds({ ...AUDIO, ms: 1 }), "0.1", "a very short sound is not said as no time");
    assert.equal(savedPhraseAudioSeconds({ ...AUDIO, ms: 30000 }), "30.0");
});

test("a slot with audio names itself as its words are sent, and one with only audio plays it", () => {
    const sent: [string, SavedPhraseId | null][] = [], played: SavedPhraseId[] = [];
    const phrases = { saved_phrase_1: { text: "hello", audio: AUDIO }, saved_phrase_2: { text: "", audio: { ...AUDIO, file: "saved_phrase_2-0123456789abcdef.wav" } },
        saved_phrase_3: { text: "words" }, saved_phrase_4: { text: "  " } };
    const send = (text: string, audioOf: SavedPhraseId | null) => { sent.push([text, audioOf]); };
    const play = (id: SavedPhraseId) => { played.push(id); };
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_1", true, send, play), true);
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_2", true, send, play), true);
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_3", true, send, play), true);
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_4", true, send, play), false);
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_2", false, send, play), false, "nothing while sending cannot start");
    assert.deepEqual(sent, [["hello", "saved_phrase_1"], ["words", null]]);
    assert.deepEqual(played, ["saved_phrase_2"]);
    // Without a way to play, a slot of audio only is still taken as sent (the hotkeys need no other).
    assert.equal(sendSavedPhrase(phrases, "saved_phrase_2", true, send), true);
});

test("the audio's limits and codes are the core's, and each code has its words in both languages", () => {
    const schema = read("native/core/src/config/schema.rs");
    assert.match(schema, new RegExp(`pub const SAVED_PHRASE_AUDIO_MAX_MS: u64 = ${SAVED_PHRASE_AUDIO_MAX_SECONDS}_000;`));
    assert.match(read("native/tts/src/clip.rs"), new RegExp(`pub const MAX_DURATION: Duration = Duration::from_secs\\(${SAVED_PHRASE_AUDIO_MAX_SECONDS}\\);`));
    assert.deepEqual([...SAVED_PHRASE_AUDIO_EXTENSIONS], ["wav"]);
    // Every code the core can answer a slot's audio with is one the settings say in words.
    const sources = ["native/tts/src/clip.rs", "native/core/src/controller/saved_phrases.rs", "native/core/src/controller/voice/mod.rs"].map(read).join("\n");
    const codes = new Set([...sources.matchAll(/"(saved_phrases?_(?:audio_)?[a-z_]+)"/g)].map(match => match[1])
        .filter(code => code === "saved_phrases_off" || (code.startsWith("saved_phrase_audio_") && !code.endsWith("_"))));
    assert.deepEqual([...codes].sort(), [...SAVED_PHRASE_AUDIO_ERRORS].sort());
    for (const code of SAVED_PHRASE_AUDIO_ERRORS) assert.equal(savedPhraseAudioError(code), code);
    for (const other of ["vc_worker_eof", null, 3]) assert.equal(savedPhraseAudioError(other), "failed");
    for (const language of ["en", "ja"]) {
        const locale = readLocale(language);
        for (const key of ["label", "none", "chosen", "remove", "remove_for", "play_notice"]) {
            assert.equal(typeof localeAt(locale, `config_page.saved_phrases.audio.${key}`), "string", `${language}: ${key}`);
        }
        for (const code of [...SAVED_PHRASE_AUDIO_ERRORS, "failed"]) {
            assert.equal(typeof localeAt(locale, `config_page.saved_phrases.audio.errors.${code}`), "string", `${language}: ${code}`);
        }
    }
});
