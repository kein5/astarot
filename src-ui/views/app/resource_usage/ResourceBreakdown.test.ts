import assert from "node:assert/strict";
import { test } from "vitest";
import { componentName, draw, find, findIn, hooks, loadModule, nodesIn, treeNode } from "../../../logics/test/hookHarness.ts";
import * as resourceUsage from "../../../logics/resources/resourceUsage.ts";
import type { ResourceUsage } from "../../../logics/resources/resourceUsage.ts";

// #1924: the breakdown of what the app uses, in the main window's popover and the VR window.

const GIB = 1024 ** 3;
const t = (key: string, values?: Record<string, unknown>) => (values ? `${key}:${Object.values(values).join("|")}` : key);
const reading: ResourceUsage = {
    state: "ready", age_ms: 100, level: "over_line", cpu: { speech: 8, conversion: 0, other: 4 },
    ram: { app: { speech: 0, conversion: 0, other: GIB }, size: 16 * GIB, used: 8 * GIB, line: 12 * GIB },
    vram: { gpu: "Test GPU", memory: { app: { speech: 5 * GIB, conversion: 0, other: 0 }, size: 8 * GIB, used: 6 * GIB, line: 4 * GIB } },
};

async function breakdown(usage: ResourceUsage | null) {
    const UsageBar = () => null;
    const { ResourceBreakdown } = await loadModule<typeof import("./ResourceBreakdown.tsx")>(new URL("./ResourceBreakdown.tsx", import.meta.url), hooks(), {
        "@useI18n": { useI18n: () => ({ t }) },
        "../../../logics/resources/resourceUsage.ts": resourceUsage,
        "./UsageBar": { UsageBar },
    });
    return { tree: drawn(ResourceBreakdown({ usage })), UsageBar };
}

// The breakdown's own rows drawn out, as React would draw them: their hook gives the same words.
const drawn = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(drawn);
    const element = value && typeof value === "object" && "props" in value ? treeNode(value) : null;
    if (!element) return value;
    if (componentName(element) === "MemoryItem") return drawn(draw(element));
    return element.props.children === undefined ? element : { ...element, props: { ...element.props, children: drawn(element.props.children) } };
};
const words = (node: unknown) => nodesIn(node).flatMap(child => [child.props?.children].flat()).filter(child => typeof child === "string");

test("it says the level in words with what it means, then each memory and the processor", async () => {
    const { tree, UsageBar } = await breakdown(reading);
    // A change of level is told to a screen reader, politely; the figures are not.
    const level = findIn(tree, node => node.props?.["data-usage-level"] !== undefined, "level");
    assert.deepEqual([level.props["data-usage-level"], level.props.role, ...words(level)],
        ["over_line", "status", "resource_usage.level.over_line", "resource_usage.level_note.over_line"]);
    assert.deepEqual(nodesIn(tree).filter(node => node.props?.role === "status" || node.props?.["aria-live"] !== undefined), [level]);
    const rows = nodesIn(tree).filter(node => node.type === "li" && node.props["data-kind"] !== undefined);
    assert.deepEqual(rows.map(row => row.props["data-kind"]), ["vram", "ram"]);
    assert.deepEqual(words(rows[0]), ["resource_usage.memory.vram", "Test GPU", "resource_usage.app:5.0 GB",
        "resource_usage.part.speech:5.0 GB", "resource_usage.others:1.0 GB", "resource_usage.whole:6.0 GB|8.0 GB",
        "resource_usage.line:4.0 GB|4.0 GB"]);
    // The bar: the app's part and the other programs, and the line, which the app is past.
    const bar = find(rows[0], node => node.type === UsageBar);
    assert.deepEqual(bar?.props, { segments: [{ key: "speech", tone: "speech", share: 0.625 }, { key: "others", tone: "others", share: 0.125 }],
        line: { at: 0.5, over: true } });
    const facts = nodesIn(rows[0]).filter(node => node.type === "p" && (node.props["data-over"] !== undefined || node.props["data-full"] !== undefined));
    assert.deepEqual(facts.map(node => [node.props["data-full"], node.props["data-over"]]), [[false, undefined], [undefined, true]]);
    assert.ok(words(tree).includes("resource_usage.cpu.title"));
    assert.ok(words(tree).includes("resource_usage.cpu.app:12%"));
    assert.ok(words(tree).includes("resource_usage.part.speech:8.0%"));
});

test("without numbers it says the state only, as a status", async () => {
    for (const [usage, state] of [[null, "measuring"], [{ ...reading, state: "unsupported", ram: null, vram: null, cpu: null, level: null }, "unsupported"]] as const) {
        const tree = treeNode((await breakdown(usage)).tree);
        assert.deepEqual([tree?.type, tree?.props.role, tree?.props.children], ["p", "status", `resource_usage.state.${state}`]);
    }
});
