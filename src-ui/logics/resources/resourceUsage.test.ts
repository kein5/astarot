import assert from "node:assert/strict";
import { test } from "vitest";
import {
    companionResources, formatPercent, readResourceUsage, RESOURCE_POLL_HEXAGRAM_MS, RESOURCE_POLL_MS, resourceGlance, resourcePollEvery,
    resourceUsageShape, resourceView, sameReading, type ResourceUsage,
} from "./resourceUsage.ts";

// #1924: what the app uses of the PC, as /get/data/resource_usage answers it, worded for the
// readout, its breakdown, the VR window and the hexagram.

const GIB = 1024 ** 3, MIB = 1024 ** 2;
// The words are their keys, with what fills them after a colon.
const t = (key: string, values?: Record<string, unknown>) => (values ? `${key}:${JSON.stringify(values)}` : key);

const ready = (): ResourceUsage => ({
    state: "ready",
    age_ms: 300,
    ram: { app: { speech: 512 * MIB, conversion: 0, other: GIB }, size: 32 * GIB, used: 20 * GIB, line: 28 * GIB },
    vram: { gpu: "Test GPU", memory: { app: { speech: 2 * GIB, conversion: GIB, other: 0 }, size: 8 * GIB, used: 6 * GIB, line: 4 * GIB } },
    cpu: { speech: 12.3, conversion: 0, other: 4.5 },
    level: "within",
});

test("an answer of the core's shape is taken as it is, and one of another shape is not", () => {
    assert.deepEqual(readResourceUsage(ready()), ready());
    const measuring = { state: "measuring", age_ms: null, ram: null, vram: null, cpu: null, level: null };
    assert.deepEqual(readResourceUsage(measuring), measuring);
    // A GPU whose name is not known yet, as the core may answer it.
    const unnamed = { ...ready(), vram: { gpu: null, memory: ready().vram?.memory } };
    assert.deepEqual(readResourceUsage(unnamed), unnamed);
    for (const wrong of [
        null, "ready", { ...ready(), state: "done" }, { ...ready(), level: "high" },
        { ...ready(), ram: { ...ready().ram, size: -1 } },
        { ...ready(), ram: { ...ready().ram, app: { speech: 1, conversion: 2 } } },
        { ...ready(), cpu: { speech: "12", conversion: 0, other: 0 } },
        { ...ready(), vram: { gpu: "Test GPU" } },
    ]) {
        assert.equal(readResourceUsage(wrong), null, JSON.stringify(wrong));
    }
    // The refusal names the place, never the value.
    assert.equal(resourceUsageShape({ ...ready(), vram: { gpu: 7, memory: ready().vram?.memory } }, "answer"), "answer.vram.gpu is not a string");
});

test("a reading left from before the readout was shown again says that it is measuring", () => {
    assert.deepEqual(readResourceUsage({ ...ready(), age_ms: 12_000 }), { ...ready(), age_ms: 12_000 });
    assert.deepEqual(readResourceUsage({ ...ready(), age_ms: 12_001 }),
        { state: "measuring", age_ms: 12_001, ram: null, vram: null, cpu: null, level: null });
});

test("two readings are the same when only their age differs", () => {
    assert.equal(sameReading(ready(), { ...ready(), age_ms: 1800 }), true);
    assert.equal(sameReading(ready(), { ...ready(), cpu: { speech: 12.4, conversion: 0, other: 4.5 } }), false);
    assert.equal(sameReading(null, null), true);
    assert.equal(sameReading(null, ready()), false);
});

test("a percent is whole from ten, with one decimal below", () => {
    assert.deepEqual([0, 0.04, 4.56, 9.96, 10, 12.5, 100].map(formatPercent), ["0.0%", "0.0%", "4.6%", "10%", "10%", "13%", "100%"]);
});

test("the breakdown gives each memory its parts, the other programs, its bar and its line", () => {
    const view = resourceView(ready(), t);
    assert.deepEqual([view.state, view.level, view.rows.map(row => row.kind)], ["ready", "within", ["vram", "ram"]]);
    const [vram, ram] = view.rows;
    assert.deepEqual(vram, {
        kind: "vram", name: "resource_usage.memory.vram", device: "Test GPU", app: "3.0 GB",
        parts: [{ part: "speech", text: 'resource_usage.part.speech:{"amount":"2.0 GB"}' },
            { part: "conversion", text: 'resource_usage.part.conversion:{"amount":"1.0 GB"}' }],
        others: 'resource_usage.others:{"amount":"3.0 GB"}',
        whole: 'resource_usage.whole:{"used":"6.0 GB","size":"8.0 GB"}',
        line: 'resource_usage.line:{"line":"4.0 GB","left":"4.0 GB"}',
        segments: [{ part: "speech", share: 0.25 }, { part: "conversion", share: 0.125 }, { part: "others", share: 0.375 }],
        line_at: 0.5, over_line: false, nearly_full: false,
    });
    assert.deepEqual([ram.device, ram.app, ram.segments.map(segment => segment.part), ram.line_at],
        [null, "1.5 GB", ["speech", "other", "others"], 28 / 32]);
    assert.deepEqual(view.cpu, { total: "17%", parts: [{ part: "speech", text: 'resource_usage.part.speech:{"amount":"12%"}' },
        { part: "other", text: 'resource_usage.part.other:{"amount":"4.5%"}' }] });
});

test("a memory past its line, or whose whole use reaches 19 in 20 of its size, says so", () => {
    const usage = ready();
    if (!usage.vram) throw new Error("the reading has a GPU");
    usage.vram.memory = { app: { speech: 5 * GIB, conversion: 0, other: 0 }, size: 8 * GIB, used: Math.ceil(8 * GIB * 19 / 20), line: 4 * GIB };
    const [vram] = resourceView(usage, t).rows;
    assert.deepEqual([vram.over_line, vram.nearly_full], [true, true]);
    usage.vram.memory.used = Math.ceil(8 * GIB * 19 / 20) - 1;
    usage.vram.memory.app.speech = 4 * GIB;
    const [within] = resourceView(usage, t).rows;
    assert.deepEqual([within.over_line, within.nearly_full], [false, false]);
});

test("a memory whose size or use the OS does not tell has no bar, no whole and no line", () => {
    const usage = ready();
    usage.ram = { app: { speech: 0, conversion: 0, other: GIB }, size: null, used: null, line: null };
    usage.vram = null;
    const [ram] = resourceView(usage, t).rows;
    assert.deepEqual([ram.segments, ram.others, ram.whole, ram.line, ram.line_at, ram.over_line, ram.nearly_full],
        [[], null, null, null, null, false, false]);
});

test("without numbers the breakdown says the state only", () => {
    assert.deepEqual(resourceView(null, t), { state: "measuring", level: null, rows: [], cpu: null });
    const failed = { state: "failed", age_ms: 10, ram: null, vram: null, cpu: null, level: null } as const;
    assert.deepEqual(resourceView(failed, t), { state: "failed", level: null, rows: [], cpu: null });
});

test("the glance names each figure and the level, and the hexagram takes the GPU memory, else the main memory", () => {
    const glance = resourceGlance(ready(), t);
    assert.deepEqual(glance.figures, [{ kind: "vram", label: "resource_usage.short.vram", value: "3.0 GB" },
        { kind: "ram", label: "resource_usage.short.ram", value: "1.5 GB" }, { kind: "cpu", label: "resource_usage.short.cpu", value: "17%" }]);
    assert.deepEqual(glance.main, { kind: "vram", label: "resource_usage.short.vram", value: "3.0 GB" });
    assert.equal(glance.label, "resource_usage.title: resource_usage.short.vram 3.0 GBresource_usage.separatorresource_usage.short.ram 1.5 GB"
        + "resource_usage.separatorresource_usage.short.cpu 17%resource_usage.separatorresource_usage.level.within");
    assert.deepEqual(companionResources(ready(), t), { value: "resource_usage.short.vram 3.0 GB", level: "within" });
    // No separate GPU, and the first reading of the CPU still to come: the main memory alone.
    const noGpu = { ...ready(), vram: null, cpu: null, level: "over_line" as const };
    assert.deepEqual(resourceGlance(noGpu, t).main, { kind: "ram", label: "resource_usage.short.ram", value: "1.5 GB" });
    assert.deepEqual(companionResources(noGpu, t).value, "resource_usage.short.ram 1.5 GB");
});

test("without a reading the glance has no figure and says the state in words", () => {
    for (const [usage, state] of [[null, "measuring"], [{ state: "unsupported", age_ms: 5, ram: null, vram: null, cpu: null, level: null }, "unsupported"]] as const) {
        const glance = resourceGlance(usage, t);
        assert.deepEqual(glance, { level: null, figures: [], main: null, label: `resource_usage.title: resource_usage.state.${state}` });
        assert.deepEqual(companionResources(usage, t), { value: "", level: null });
    }
});

test("the readout is read every 2 s while the main window is in sight or the VR panel is on, every 5 s for the hexagram alone, and not otherwise", () => {
    const every = (mainWindow: boolean, vrPanel: boolean, hexagram: boolean) => resourcePollEvery({ mainWindow, vrPanel, hexagram });
    assert.equal(every(true, false, false), RESOURCE_POLL_MS);
    assert.equal(every(false, true, false), RESOURCE_POLL_MS);
    assert.equal(every(true, true, true), RESOURCE_POLL_MS);
    assert.equal(every(false, true, true), RESOURCE_POLL_MS, "the VR panel keeps the 2 s beside the hexagram");
    assert.equal(every(true, false, true), RESOURCE_POLL_MS);
    assert.equal(every(false, false, true), RESOURCE_POLL_HEXAGRAM_MS);
    assert.equal(every(false, false, false), null, "nothing shows it");
});
