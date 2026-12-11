import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { find, findIn, hooks, kitStandIns, loadModule, nodesIn, setRef } from "../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../logics/test/hookHarness.ts";
import * as resourceUsage from "../../../../../logics/resources/resourceUsage.ts";
import type { ResourceUsage } from "../../../../../logics/resources/resourceUsage.ts";

// #1924: the foot of the rail says what the app uses of the PC now, and opens its breakdown.

const GIB = 1024 ** 3;
const reading = (level: ResourceUsage["level"] = "within"): ResourceUsage => ({
    state: "ready", age_ms: 100, level, cpu: { speech: 8, conversion: 0, other: 4 },
    ram: { app: { speech: 0, conversion: 0, other: GIB }, size: 16 * GIB, used: 8 * GIB, line: 12 * GIB },
    vram: { gpu: "Test GPU", memory: { app: { speech: 3 * GIB, conversion: 0, other: 0 }, size: 8 * GIB, used: 5 * GIB, line: 4 * GIB } },
});

// The breakdown's stand-in, found in the tree by its type.
const ResourceBreakdown = () => null;

async function readout({ ready = true, compact = false, usage = reading() }: { ready?: boolean; compact?: boolean; usage?: ResourceUsage | null } = {}) {
    const runtime = hooks();
    const { ResourceReadout } = await loadModule<typeof import("./ResourceReadout.tsx")>(new URL("./ResourceReadout.tsx", import.meta.url), runtime, {
        "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: ready } }) },
        "@logics_main": { useIsMainPageCompactMode: () => ({ currentIsMainPageCompactMode: { data: compact } }) },
        "../../../../../logics/resources/useResourceUsage.ts": { useResourceUsage: () => ({ currentResourceUsage: { data: usage } }) },
        "../../../../../logics/resources/resourceUsage.ts": resourceUsage,
        "../../../resource_usage/ResourceBreakdown": { ResourceBreakdown },
    });
    const tree = runtime.render(ResourceReadout);
    const button = tree && find(tree, node => node.type === kitStandIns.Button);
    const words = (node: TreeNode | null | undefined) => (node ? nodesIn(node).flatMap(child => [child.props?.children].flat())
        .filter(child => typeof child === "string") : []);
    return { tree, button, words, ResourceBreakdown };
}

test("the wide rail names each figure, with a stripe in the level's colour", async () => {
    const { button, words } = await readout();
    assert.ok(button);
    assert.equal(button.props["data-usage-level"], "within");
    assert.deepEqual(words(button), ["resource_usage.short.vram", "3.0 GB", "resource_usage.short.ram", "1.0 GB", "resource_usage.short.cpu", "12%"]);
    // Its name says every figure and the level, the words a screen reader reads for it.
    assert.match(button.props["aria-label"], /^resource_usage\.title: resource_usage\.short\.vram 3\.0 GB.*resource_usage\.level\.within$/);
});

test("past the line or with a memory nearly full, the wide rail says so in words as well", async () => {
    for (const level of ["over_line", "nearly_full"] as const) {
        const { button, words } = await readout({ usage: reading(level) });
        assert.equal(button?.props["data-usage-level"], level);
        assert.equal(words(button).at(-1), `resource_usage.level.${level}`);
    }
    const { button, words } = await readout({ usage: reading("within") });
    assert.ok(!words(button).includes("resource_usage.level.within"), "within the lines, the stripe is enough");
});

test("the icon rail shows the one figure the hexagram shows", async () => {
    const { button, words } = await readout({ compact: true, usage: reading("over_line") });
    assert.deepEqual(words(button), ["resource_usage.short.vram", "3.0 GB"]);
    assert.equal(button?.props["data-compact"], true);
    const noGpu = await readout({ compact: true, usage: { ...reading(), vram: null } });
    assert.deepEqual(noGpu.words(noGpu.button), ["resource_usage.short.ram", "1.0 GB"]);
});

test("before the first reading it says that it is measuring, and nothing is drawn while the engine is gone", async () => {
    const wide = await readout({ usage: null });
    assert.deepEqual(wide.words(wide.button), ["resource_usage.state.measuring"]);
    assert.equal(wide.button?.props["data-usage-level"], undefined);
    const failed = await readout({ usage: { state: "failed", age_ms: 5, ram: null, vram: null, cpu: null, level: null } });
    assert.deepEqual(failed.words(failed.button), ["resource_usage.state.failed"]);
    const compact = await readout({ usage: null, compact: true });
    assert.deepEqual(compact.words(compact.button), ["…"]);
    assert.equal((await readout({ ready: false })).tree, null);
});

test("pressing it opens the breakdown beside the rail, a group named by the button, not a dialog", async () => {
    const usage = reading();
    const { tree, ResourceBreakdown } = await readout({ usage });
    assert.ok(tree);
    const trigger = find(tree, node => node.type === kitStandIns.PopoverTrigger);
    const panel = find(tree, node => node.type === kitStandIns.PopoverContent);
    assert.ok(trigger && panel);
    assert.deepEqual([trigger.props["aria-haspopup"], trigger.props["aria-controls"]], ["false", panel.props.id]);
    assert.deepEqual([panel.props.role, panel.props["aria-label"], panel.props.side], ["group", "resource_usage.title", "right"]);
    assert.deepEqual(find(panel, node => node.type === ResourceBreakdown)?.props, { usage });
    const tip = find(tree, node => node.type === "tooltip");
    assert.deepEqual([tip?.props.title, tip?.props.placement], ["resource_usage.open", "right"]);
});

test("opened, the breakdown takes the focus, so the keyboard reaches it and scrolls it", async () => {
    const { tree } = await readout({ usage: reading() });
    const panel = findIn(tree, node => node.type === kitStandIns.PopoverContent, "breakdown");
    // Radix's own tabIndex (-1) stays: the breakdown can hold the focus, out of the Tab order.
    assert.ok(!("tabIndex" in panel.props), "the breakdown keeps Radix's tabIndex");
    const focused: unknown[] = [];
    setRef(panel, { focus: (options: unknown) => focused.push(options) });
    let prevented = false;
    panel.props.onOpenAutoFocus({ preventDefault: () => { prevented = true; } });
    // Radix's own focus (its first focusable child) is replaced by the breakdown itself, where it
    // is: the page does not scroll to it.
    assert.equal(prevented, true);
    assert.deepEqual(focused, [{ preventScroll: true }]);
});

test("the rail draws the readout once, above the settings button", () => {
    const rail = readFileSync(new URL("../SidebarSection.tsx", import.meta.url), "utf8");
    assert.match(rail, /<ResourceReadout \/>\s*<OpenSettings \/>/);
    assert.equal(rail.match(/<ResourceReadout \/>/g)?.length, 1);
});
