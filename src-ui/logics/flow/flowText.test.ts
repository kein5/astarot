import { test } from "vitest";
import assert from "node:assert/strict";
import { flowNote, offGroups, oneLine, outputDetail, outputTime, stripItems, timelineRows } from "./flowText.ts";
import type { FlowNames, Translate } from "./flowText.ts";
import type { FlowInput, FlowOutputRow, Trace } from "./ioFlow.ts";
import { unchecked } from "../test/hookHarness.ts";

const t: Translate = (key, options) => options ? `${key}:${JSON.stringify(options)}` : key;
const names: FlowNames = { language: name => `lang(${name})` };
const trace = (id: string, input: FlowInput, outputs: Trace["outputs"], stages: Trace["stages"] = {}, extra: Partial<Trace> = {}): Trace => ({
    id, input, text: `text ${id}`, translation: "", origin: "final", stages, outputs, ...extra });
// Test data: outputTime reads only the row's id.
const output = (id: string) => unchecked<FlowOutputRow>({ id });

test("each output of the route map says what it does, or why it is not used", () => {
    assert.equal(outputDetail({ id: "chatbox", on: true, content: "both" }, t, names), "io_flow.content.both");
    assert.equal(outputDetail({ id: "chatbox", on: false, reason: "vrchat_off" }, t, names), "io_flow.reason.vrchat_off");
    assert.equal(outputDetail({ id: "speech", on: true, path: "converted", language: "English" }, t, names),
        'io_flow.speech_language:{"language":"lang(English)"} · io_flow.speech_path.converted');
    assert.equal(outputDetail({ id: "live_voice", on: true, carried: "converted", engine: "rvc", during_speech: "suppress" }, t, names),
        'io_flow.live.converted:{"engine":"RVC"} · io_flow.during_speech.suppress');
    assert.equal(outputDetail({ id: "live_voice", on: true, carried: "vrchat_mic", during_speech: null }, t, names), "io_flow.live.vrchat_mic");
    assert.equal(outputDetail({ id: "websocket", on: true }, t, names), "io_flow.used");
});

test("unused outputs fold into one line per reason, in their order", () => {
    const rows = [{ id: "chatbox", on: true }, { id: "vr_log", on: false, reason: "setting_off" },
        { id: "speech", on: false, reason: "tts_off" }, { id: "websocket", on: false, reason: "setting_off" }];
    assert.deepEqual(offGroups(rows, t), [
        { reason: "setting_off", outputs: "io_flow.output.vr_logio_flow.list_separatorio_flow.output.websocket", text: "io_flow.reason.setting_off" },
        { reason: "tts_off", outputs: "io_flow.output.speech", text: "io_flow.reason.tts_off" }]);
    assert.deepEqual(offGroups(undefined, t), []);
});

test("the latest message's time for an output is in ms, or its state when it did not go out", () => {
    const row = trace("a", "voice", { chatbox: { state: "sent", at_ms: 240 },
        speech: { state: "playing", at_ms: 800, converted: true, conversion_ms: 31 } });
    assert.equal(outputTime(output("chatbox"), row, t), "240 ms");
    assert.equal(outputTime(output("speech"), row, t), "831 ms");
    assert.equal(outputTime(output("chatbox"), trace("b", "chat", { chatbox: { state: "off", at_ms: null } }), t), "io_flow.state.off");
    assert.equal(outputTime(output("desktop_caption"), row, t), null);
    assert.equal(outputTime(output("chatbox"), null, t), null);
});

test("a timeline lists the stages in order, then each arrival, then what did not go out", () => {
    const rows = timelineRows(trace("a", "voice", { chatbox: { state: "sent", at_ms: 240 },
        speech: { state: "playing", at_ms: 800, converted: true, conversion_ms: 31 } }, { wait: 10, translate: 200 }), t);
    assert.deepEqual(rows.map(row => [row.kind, row.value, row.start, row.end]), [
        ["stage", "10 ms", 0, 10], ["stage", "200 ms", 10, 210], ["chatbox", "240 ms", 0, 240],
        ["speech", "800 ms", 0, 800], ["conversion", "31 ms", 800, 831]]);
    const spoken = timelineRows(trace("s", "chat", { speech: { state: "playing", at_ms: 800, converted: false, synthesis_ms: 300 } }), t);
    assert.deepEqual(spoken.map(row => [row.kind, row.label, row.value, row.start, row.end]), [
        ["synthesis", "io_flow.synthesis", "300 ms", 500, 800], ["speech", "io_flow.output_short.speech", "800 ms", 0, 800]]);
    const off = timelineRows(trace("b", "chat", { chatbox: { state: "off", at_ms: null } }), t);
    assert.deepEqual(off, [{ kind: "chatbox", label: "io_flow.output_short.chatbox", value: "io_flow.state.off", start: 0, end: 0, off: true }]);
});

test("typed text that is spoken says what is spoken, and speech or a conversion not named yet still reads", () => {
    // The chat lane's speech row says what it speaks (the core's "content": the original or the translation).
    assert.equal(outputDetail({ id: "speech", on: true, path: "device", content: "translated", language: "English" }, t, names),
        'io_flow.chat_speech.translated · io_flow.speech_language:{"language":"lang(English)"} · io_flow.speech_path.device');
    // Speaking with no language decided yet leaves the language out.
    assert.equal(outputDetail({ id: "speech", on: true, path: "device", language: null }, t, names), "io_flow.speech_path.device");
    // The conversion runs before the core has named its engine (or names one this copy does not know).
    assert.equal(outputDetail({ id: "live_voice", on: true, carried: "converted", engine: null, during_speech: null }, t, names),
        "io_flow.live.converted_unknown");
    assert.equal(outputDetail({ id: "live_voice", on: true, carried: "converted", engine: "beatrice", during_speech: null }, t, names),
        "io_flow.live.converted_unknown");
});

test("the desktop strip lists the newest inputs first, worded, and fits the overlay's limits", () => {
    const traces = [trace("1", "voice", { chatbox: { state: "sent", at_ms: 300 } }),
        trace("2", "chat", { chatbox: { state: "sent", at_ms: 120 } }, {}, { translation: "hola" })];
    const [first, second] = stripItems(traces, 2, t);
    assert.equal(first.id, "2");
    assert.equal(first.label, "io_flow.chat");
    assert.equal(first.text, "text 2 → hola");
    assert.equal(first.scale, 200);
    assert.equal(second.scale, 500);
    assert.equal(stripItems(traces, 1, t).length, 1);
    // The strip window draws no synthesis row (caption_overlay.rs refuses unknown kinds).
    const spoken = stripItems([trace("6", "chat", { speech: { state: "playing", at_ms: 400, converted: false, synthesis_ms: 100 } })], 1, t)[0];
    assert.deepEqual(spoken.rows.map(row => row.kind), ["speech"]);
    const long = stripItems([trace("3", "voice", { speech: { state: "playing", at_ms: 900000, converted: false } }, {}, { text: "x".repeat(300) })], 1, t)[0];
    assert.equal(long.text.length, 200);
    assert.ok(long.rows.every(row => row.end <= long.scale && long.scale <= 600000));
    // Of the stages, the strip draws only recognition and translation.
    const staged = stripItems([trace("7", "voice", { chatbox: { state: "sent", at_ms: 600 } },
        { recognition: 200, wait: 50, translate: 100, deliver: 30 })], 1, t)[0];
    assert.deepEqual(staged.rows.map(row => [row.kind, row.label]), [
        ["stage", "io_flow.stage.recognition"], ["stage", "io_flow.stage.translate"], ["chatbox", "io_flow.output_short.chatbox"]]);
});

test("the strip's text is one line that the native side accepts, whatever was said", () => {
    // A line break or a tab from speech or a pasted message becomes one space.
    const [broken] = stripItems([trace("4", "chat", {}, {}, { text: "line one\r\n\nline two\tend" })], 1, t);
    assert.equal(broken.text, "line one line two end");
    assert.doesNotMatch(broken.text, /\p{Cc}/u);
    // An emoji at the limit is kept whole or left out, never cut in half.
    const [emoji] = stripItems([trace("5", "voice", {}, {}, { text: "a" + "😀".repeat(250) })], 1, t);
    assert.equal([...emoji.text].length, 200);
    assert.ok([...emoji.text].every(char => char === "a" || char === "😀"));
    // A lone surrogate already in the text cannot be sent and is dropped.
    assert.equal(oneLine("x\uD83Dy", 10), "xy");
    // Japanese spacing is kept as it is.
    assert.equal(oneLine("こんにちは　世界", 10), "こんにちは　世界");
});

test("the note under the strip is the conversion's round trip while it runs", () => {
    assert.equal(flowNote({ conversion_round_trip_ms: 31 }, t), 'io_flow.conversion_live:{"ms":31}');
    assert.equal(flowNote({ conversion_round_trip_ms: null }, t), "");
    assert.equal(flowNote(null, t), "");
});
