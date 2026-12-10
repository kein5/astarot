import assert from "node:assert/strict";
import { test } from "vitest";
import { FEATURE_SWITCH_IDS } from "../catalog/index.ts";
import { localeAt, readLocale, textAt } from "../test/locales.ts";
import {
    CPU_LOADS, forecastAgrees, forecastSegments, forecastView, readResourceForecast, type FeatureForecast, type ResourceForecast,
} from "./resourceForecast.ts";

// #1925: what turning each main switch on is predicted to add, as /get/data/resource_forecast
// answers it, worded for the bars of a switch that is off.

const GIB = 1024 ** 3, MIB = 1024 ** 2;
// The words are their keys, with what fills them after a colon.
const t = (key: string, values?: Record<string, unknown>) => (values ? `${key}:${JSON.stringify(values)}` : key);

const feature = (over: Partial<FeatureForecast> = {}): FeatureForecast =>
    ({ on: false, adds: { vram: 0, ram: 0 }, measured: true, cpu: "light", with_chat_reading: false, ...over });
const features = () => ({
    translation: feature({ on: true }),
    transcription_send: feature({ adds: { vram: 1007 * MIB, ram: 168 * MIB } }),
    transcription_receive: feature({ adds: { vram: 1007 * MIB, ram: 168 * MIB } }),
    ocr: feature({ adds: { vram: 0, ram: 56 * MIB }, cpu: "medium" }),
    tts: feature({ adds: { vram: 3055 * MIB, ram: 190 * MIB } }),
    rvc: feature(),
});
const inUse = () => ({ vram: 2 * GIB, ram: 2 * GIB, measured: true });
const ready = (): ResourceForecast => ({
    state: "ready",
    vram: { size: 8 * GIB, line: 4 * GIB },
    ram: { size: 16 * GIB, line: 12 * GIB },
    in_use: inUse(),
    features: features(),
});
const withFeature = (id: keyof ReturnType<typeof features>, over: Partial<FeatureForecast>): ResourceForecast => {
    const all = features();
    return { ...ready(), features: { ...all, [id]: feature({ ...all[id], ...over }) } };
};

test("an answer of the core's shape is taken as it is, and one of another shape is not", () => {
    assert.deepEqual(readResourceForecast(ready()), ready());
    const measuring = { state: "measuring", vram: null, ram: null, in_use: null, features: null };
    assert.deepEqual(readResourceForecast(measuring), measuring);
    // No separate GPU: no VRAM, as the core answers it.
    assert.deepEqual(readResourceForecast({ ...ready(), vram: null }), { ...ready(), vram: null });
    const { rvc: _rvc, ...fewer } = features();
    for (const wrong of [
        null, "ready", { ...ready(), state: "done" }, { ...ready(), ram: { size: -1, line: 0 } },
        { ...ready(), in_use: { vram: 0, ram: 0 } }, { ...ready(), features: fewer },
        { ...ready(), features: { ...features(), ocr: { ...feature(), cpu: "high" } } },
        { ...ready(), features: { ...features(), tts: { ...feature(), adds: { vram: 1 } } } },
    ]) {
        assert.equal(readResourceForecast(wrong), null, JSON.stringify(wrong));
    }
});

test("a forecast is of safe mode's hold's moment when the hold's total and limit are its own and it counts the switches as they are shown", () => {
    // Text to speech adds 3055 MiB of VRAM to the 2 GiB the switches on use; the limit is 4 GiB.
    const hold = { resource: "vram", predicted_bytes: 2 * GIB + 3055 * MIB, limit_bytes: 4 * GIB } as const;
    // The switches as the window shows them: translation on, the others off.
    const shown = { translation: true, transcription_send: false, transcription_receive: false, ocr: false, tts: false, rvc: false };
    assert.equal(forecastAgrees(ready(), "tts", hold, shown), true);
    // A moment apart: the voice changer turned on since, or the room left for VRChat changed.
    assert.equal(forecastAgrees(ready(), "tts", { ...hold, predicted_bytes: hold.predicted_bytes + 1341 * MIB }, shown), false);
    assert.equal(forecastAgrees(ready(), "tts", { ...hold, limit_bytes: 6 * GIB }, shown), false);
    // The main memory's figures are the main memory's.
    assert.equal(forecastAgrees(ready(), "tts", { resource: "ram", predicted_bytes: 2 * GIB + 190 * MIB, limit_bytes: 12 * GIB }, shown), true);
    // A switch that changes nothing in the held memory, as translation on the CPU in the GPU
    // memory's hold: the forecast that counts it otherwise than the window shows it is a moment
    // apart too, and so is one beside a switch on its way.
    assert.equal(forecastAgrees(ready(), "tts", hold, { ...shown, translation: false }), false);
    assert.equal(forecastAgrees(ready(), "tts", hold, { ...shown, ocr: true }), false);
    assert.equal(forecastAgrees(ready(), "tts", hold, { ...shown, rvc: null }), false);
    // A switch whose state is not known yet is not compared.
    const { rvc: _rvc, ...known } = shown;
    assert.equal(forecastAgrees(withFeature("rvc", { on: true }), "tts", hold, known), true);
    assert.equal(forecastAgrees(withFeature("rvc", { on: true }), "tts", hold, shown), false);
    // Nothing to be of the hold's moment.
    assert.equal(forecastAgrees(null, "tts", hold, shown), false);
    assert.equal(forecastAgrees({ state: "measuring", vram: null, ram: null, in_use: null, features: null }, "tts", hold, shown), false);
    assert.equal(forecastAgrees({ ...ready(), vram: null }, "tts", hold, shown), false);
});

test("a bar's pieces split what this switch adds at the limit and at the whole memory", () => {
    const pieces = (inUse: number, adds: number, line: number, size: number) => {
        const { segments, scale } = forecastSegments(inUse, adds, line, size);
        return { scale, pieces: segments.map(segment => [segment.tone, Math.round(segment.share * scale)]) };
    };
    // Below the limit: what is on, then what this adds.
    assert.deepEqual(pieces(2, 3, 8, 10), { scale: 10, pieces: [["in_use", 2], ["candidate", 3]] });
    // Past the limit, not past the whole memory.
    assert.deepEqual(pieces(2, 7, 8, 10), { scale: 10, pieces: [["in_use", 2], ["candidate", 6], ["over_line", 1]] });
    // Past the whole memory: the bar is as wide as the total, the rest in the failure color.
    assert.deepEqual(pieces(2, 10, 8, 10), { scale: 12, pieces: [["in_use", 2], ["candidate", 6], ["over_line", 2], ["past", 2]] });
    // What is on is past the limit already: all it adds is past it.
    assert.deepEqual(pieces(9, 2, 8, 12), { scale: 12, pieces: [["in_use", 9], ["over_line", 2]] });
    // What is on is past the whole memory already (never seen, but the bar still adds up).
    assert.deepEqual(pieces(11, 1, 8, 10), { scale: 12, pieces: [["in_use", 10], ["in_use_past", 1], ["past", 1]] });
    // Nothing on and nothing added: no piece, and no scale of 0.
    assert.deepEqual(pieces(0, 0, 0, 0), { scale: 1, pieces: [] });
});

test("the bars of a switch that is off say what is on, what it adds, the total and the lines", () => {
    const view = forecastView(ready(), "tts", t);
    assert.ok(view);
    assert.equal(view.title, "resource_forecast.title");
    const [vram, ram] = view.bars;
    assert.deepEqual([vram.kind, vram.name, ram.kind], ["vram", "resource_usage.memory.vram", "ram"]);
    assert.deepEqual([vram.in_use, vram.adds, vram.total], [
        'resource_forecast.in_use:{"amount":"2.0 GB"}', 'resource_forecast.adds:{"amount":"3.0 GB"}', 'resource_forecast.total:{"amount":"5.0 GB"}']);
    assert.deepEqual([vram.line, vram.capacity], [
        'resource_usage.line:{"line":"4.0 GB","left":"4.0 GB"}', 'resource_forecast.capacity:{"size":"8.0 GB"}']);
    // 2 GiB on and 3055 MiB more pass the 4 GiB limit.
    assert.deepEqual([vram.verdict, vram.verdict_text], ["over_line", "resource_forecast.verdict.over_line"]);
    assert.deepEqual([vram.line_at, vram.capacity_at], [0.5, 1]);
    assert.deepEqual([ram.verdict, ram.verdict_text], ["within", null]);
    assert.deepEqual(view.notes, []);
    assert.equal(view.cpu, 'resource_forecast.cpu:{"level":"resource_forecast.cpu_level.light"}');
    assert.equal(view.with_chat_reading, null);
    // All of it in words for the switch's description.
    for (const words of [view.title, vram.name, vram.in_use, vram.adds, vram.total, vram.line, vram.capacity, vram.verdict_text, ram.name, view.cpu]) {
        assert.ok(view.said.includes(String(words)), String(words));
    }
});

test("past the whole memory the bar runs on, and the whole memory's mark stands inside it", () => {
    const view = forecastView(withFeature("tts", { adds: { vram: 8 * GIB, ram: 0 } }), "tts", t);
    const vram = view?.bars[0];
    assert.deepEqual([vram?.verdict, vram?.verdict_text], ["past", "resource_forecast.verdict.past"]);
    assert.deepEqual([vram?.line_at, vram?.capacity_at], [0.4, 0.8]);
    assert.deepEqual(vram?.segments.map(segment => segment.tone), ["in_use", "candidate", "over_line", "past"]);
});

test("a switch that adds nothing known says whether nothing more is loaded or what it loads is not measured", () => {
    // The voice changer in a mode that loads no model.
    const none = forecastView(ready(), "rvc", t);
    assert.deepEqual(none?.bars.map(bar => [bar.adds, bar.total, bar.verdict]),
        [["resource_forecast.adds_none", null, "within"], ["resource_forecast.adds_none", null, "within"]]);
    assert.deepEqual(none?.notes, []);
    // A model that is not measured: said in the legend, not again as a note.
    const unmeasured = forecastView(withFeature("rvc", { measured: false, cpu: "heavy" }), "rvc", t);
    assert.deepEqual(unmeasured?.bars.map(bar => bar.adds), ["resource_forecast.adds_unmeasured", "resource_forecast.adds_unmeasured"]);
    assert.deepEqual(unmeasured?.notes, []);
    assert.equal(unmeasured?.cpu, 'resource_forecast.cpu:{"level":"resource_forecast.cpu_level.heavy"}');
    // Some of what it adds is known: the figure, and a note that it may be more.
    const partial = forecastView(withFeature("tts", { measured: false }), "tts", t);
    assert.deepEqual(partial?.notes, ["resource_forecast.partial_adds"]);
    // What is on leaves a model out.
    const onPartly = forecastView({ ...ready(), in_use: { ...inUse(), measured: false } }, "ocr", t);
    assert.deepEqual(onPartly?.notes, ["resource_forecast.partial_in_use"]);
});

test("beside chat reading a switch warns that the CPU may rise more than the two added up", () => {
    const view = forecastView(withFeature("ocr", { with_chat_reading: true }), "ocr", t);
    assert.equal(view?.with_chat_reading, "resource_forecast.with_chat_reading");
    assert.ok(view?.said.endsWith("resource_forecast.with_chat_reading"));
});

test("without a separate GPU only the main memory has a bar, and a limit that leaves nothing is not drawn", () => {
    const forecast = { ...ready(), vram: null, ram: { size: 16 * GIB, line: 16 * GIB } };
    const view = forecastView(forecast, "ocr", t);
    assert.deepEqual(view?.bars.map(bar => [bar.kind, bar.line, bar.line_at]), [["ram", null, null]]);
});

test("nothing is shown while the sizes are read, for a switch that is on, or without any memory's size", () => {
    assert.equal(forecastView(null, "ocr", t), null);
    assert.equal(forecastView({ state: "measuring", vram: null, ram: null, in_use: null, features: null }, "ocr", t), null);
    assert.equal(forecastView(ready(), "translation", t), null);
    assert.equal(forecastView({ ...ready(), vram: null, ram: null }, "ocr", t), null);
});

test("the forecast's words exist in both languages, with the same figures to fill", () => {
    const keys = ["title", "in_use", "adds", "adds_none", "adds_unmeasured", "total", "capacity", "verdict.over_line", "verdict.past",
        "partial_adds", "partial_in_use", "cpu", "with_chat_reading", ...CPU_LOADS.map(level => `cpu_level.${level}`)];
    const fills = (text: string) => [...text.matchAll(/\{\{(\w+)\}\}/g)].map(match => match[1]).sort();
    const [english, japanese] = [readLocale("en"), readLocale("ja")];
    for (const key of keys) {
        const path = `resource_forecast.${key}`;
        assert.equal(typeof localeAt(english, path), "string", path);
        assert.deepEqual(fills(textAt(japanese, path)), fills(textAt(english, path)), path);
    }
    // Every switch has a name the bars may stand under.
    for (const id of FEATURE_SWITCH_IDS) assert.equal(typeof localeAt(english, `main_page.${id}`), "string", id);
});
