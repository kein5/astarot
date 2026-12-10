import assert from "node:assert/strict";
import { test } from "vitest";
import { draw, find, findIn, hooks, loadModule, nodesIn, treeNode } from "../../../logics/test/hookHarness.ts";
import { forecastView, type ForecastView, type ResourceForecast } from "../../../logics/resources/resourceForecast.ts";

// #1925: the bars of what turning a switch on would add, in its tooltip and in safe mode's dialog.

const GIB = 1024 ** 3;
const t = (key: string, values?: Record<string, unknown>) => (values ? `${key}:${Object.values(values).join("|")}` : key);
const feature = { on: false, adds: { vram: 0, ram: 0 }, measured: true, cpu: "light", with_chat_reading: false } as const;
const forecast: ResourceForecast = {
    state: "ready", vram: { size: 8 * GIB, line: 4 * GIB }, ram: { size: 16 * GIB, line: 12 * GIB },
    in_use: { vram: 2 * GIB, ram: 2 * GIB, measured: true },
    features: { translation: feature, transcription_send: feature, transcription_receive: feature, rvc: feature,
        ocr: { ...feature, adds: { vram: 0, ram: GIB }, cpu: "medium", with_chat_reading: true },
        tts: { ...feature, adds: { vram: 7 * GIB, ram: GIB } } },
};
const viewOf = (id: "ocr" | "tts"): ForecastView => {
    const view = forecastView(forecast, id, t);
    assert.ok(view, `${id} has a forecast`);
    return view;
};

// The bar itself stands in by its type.
const UsageBar = () => null;
async function bars(view: ForecastView) {
    const module = await loadModule<typeof import("./ForecastBars.tsx")>(new URL("./ForecastBars.tsx", import.meta.url), hooks(), {
        "./UsageBar": { UsageBar },
    });
    return { tree: drawn(module.ForecastBars({ view })), UsageBar, module };
}

// The rows drawn out, as React would draw them.
const drawn = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(drawn);
    const element = treeNode(value);
    if (!element) return value;
    if (typeof element.type === "function" && element.type.name === "ForecastRow") return drawn(draw(element));
    return element.props.children === undefined ? element : { ...element, props: { ...element.props, children: drawn(element.props.children) } };
};
const words = (tree: unknown) => nodesIn(tree).flatMap(child => [child.props?.children].flat()).filter(child => typeof child === "string");

test("each memory has its bar with the limit and the whole memory, and every figure in words under it", async () => {
    const { tree, UsageBar } = await bars(viewOf("tts"));
    const rows = nodesIn(tree).filter(node => node.props?.["data-kind"] !== undefined);
    assert.deepEqual(rows.map(row => [row.props["data-kind"], row.props["data-verdict"]]), [["vram", "past"], ["ram", "within"]]);
    assert.deepEqual(words(rows[0]), ["resource_usage.memory.vram", "resource_forecast.in_use:2.0 GB", "resource_forecast.adds:7.0 GB",
        "resource_forecast.total:9.0 GB", "resource_usage.line:4.0 GB|4.0 GB", "resource_forecast.capacity:8.0 GB", "resource_forecast.verdict.past"]);
    // The total runs past the whole memory: the bar is as wide as the total, the marks inside it.
    const bar = find(rows[0], node => node.type === UsageBar);
    assert.deepEqual([bar?.props.line, bar?.props.capacity], [{ at: 4 / 9, over: true }, 8 / 9]);
    assert.deepEqual(bar?.props.segments.map((segment: { tone: string }) => segment.tone), ["in_use", "candidate", "over_line", "past"]);
    assert.deepEqual(words(rows[1]).slice(0, 4), ["resource_usage.memory.ram", "resource_forecast.in_use:2.0 GB", "resource_forecast.adds:1.0 GB",
        "resource_forecast.total:3.0 GB"]);
    // The title first, the CPU's level last.
    const all = words(tree);
    assert.deepEqual([all[0], all.at(-1)], ["resource_forecast.title", "resource_forecast.cpu:resource_forecast.cpu_level.light"]);
});

test("a switch that adds nothing to a memory has no swatch for it and no total, and beside chat reading it warns", async () => {
    const { tree } = await bars(viewOf("ocr"));
    const vram = findIn(tree, node => node.props?.["data-kind"] === "vram", "VRAM's row");
    const adds = findIn(vram, node => node.type === "li" && [node.props.children].flat().includes("resource_forecast.adds_none"), "what it adds");
    assert.deepEqual([adds.props.children].flat().filter(Boolean), ["resource_forecast.adds_none"]);
    assert.ok(!words(vram).some(text => text.startsWith("resource_forecast.total")));
    assert.equal(words(tree).at(-1), "resource_forecast.with_chat_reading");
});

test("in a tooltip the switch's other words stand above the bars", async () => {
    const { module } = await bars(viewOf("ocr"));
    const tip = treeNode(module.forecastTooltip("Chat reading (OCR)", viewOf("ocr")));
    const [words, forecastBars] = [tip?.props.children].flat().map(treeNode);
    assert.equal(words?.props.children, "Chat reading (OCR)");
    assert.equal(forecastBars?.props.view.said, viewOf("ocr").said);
    assert.equal([treeNode(module.forecastTooltip(undefined, viewOf("ocr")))?.props.children].flat()[0], undefined);
});
