import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, draw, drawWith } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import { flush } from "../../../../../../logics/test/bridgeHarness.ts";
import * as hexagram from "../../../../../../logics/companion/hexagram.ts";

// The tray companion's settings on the appearance page (TrayCompanion.tsx, #355): the section that
// says the app lives in the tray, the hexagram's switch (TRAY_COMPANION_HEXAGRAM), and while it is on
// the edge the hexagram hides at and the monitor. It was an experimental feature; these tests came
// with it from the experimental features page.

type Props = Parameters<typeof import("./TrayCompanion.tsx").TrayCompanionSettings>[0];
interface Monitor {
    id: string;
    number: number;
    width: number;
    height: number;
    primary: boolean;
}
type Current = { state?: string; data?: unknown };

async function load(context: TestContext) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const toggles: number[] = [];
    const module = await loadModule<typeof import("./TrayCompanion.tsx")>(new URL("./TrayCompanion.tsx", import.meta.url), runtime, {
        // The words' keys, and the values a text is filled with.
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key} ${JSON.stringify(values)}` : key }) },
        "@tauri-apps/api/core": { invoke: async () => [] },
        "@logics_configs": { useTrayCompanion: () => ({}) },
        "../_templates/Templates": { SwitchContainer: "switch", DropdownMenuContainer: "dropdown", ActionButtonContainer: "action" },
        "../_components": { SectionLabelComponent: "heading" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../../../../../../logics/companion/hexagram.ts": hexagram,
    });
    const props = (current: Current, more: Partial<Props> = {}): Props => ({
        current, toggle: () => { toggles.push(1); },
        edge: { current: { state: "ok", data: "right" }, set: () => {} },
        monitor: { current: { state: "ok", data: "" }, set: () => {}, list: async () => [] },
        position: { current: { state: "ok", data: "center" }, set: () => {} },
        peek: async () => undefined,
        supported: true,
        ...more,
    });
    const render = (given: Props): TreeNode => runtime.render(module.TrayCompanionSettings, given);
    return { module, runtime, render, props, toggles };
}

const flat = (tree: TreeNode | null): TreeNode[] => {
    // The list the test reads next: one that is not drawn fails here, as reading it did.
    assert.ok(tree);
    return [tree.props.children].flat(Infinity).filter(Boolean);
};
// The edge and monitor choosers, which are components of their own under the switch.
const choosers = (tree: TreeNode) => flat(tree).filter(item => typeof item.type === "function");

// #355, decided on 2026-11-29: the system tray and the hexagram overlay are two things, so they are
// two sections of their own. The tray has nothing to set: its section says how the app lives there,
// in a sentence that stays on screen.
test("the system tray is a section of its own that says how the app lives there", async context => {
    const s = await load(context);
    const tray = s.runtime.render(s.module.SystemTray, {});
    const [heading, lead, ...rest] = flat(tray);
    assert.equal(heading.type, "heading");
    assert.equal(heading.props.label, "config_page.appearance.tray_section_label");
    assert.equal(heading.props.desc, undefined);
    assert.equal(lead.type, "lead");
    assert.equal(lead.props.text, "config_page.appearance.tray_section_desc");
    assert.deepEqual(rest, [], "nothing to set");
});

test("the hexagram overlay is a section of its own, with its switch's description as a hint, off until the backend says on", async context => {
    const s = await load(context);
    const section = s.render(s.props({ state: "ok", data: false }));
    const [heading, toggle, ...rest] = flat(section);
    assert.equal(heading.type, "heading");
    assert.equal(heading.props.label, "config_page.appearance.hexagram_section_label");
    assert.equal(heading.props.desc, undefined);
    assert.equal(toggle.type, "switch");
    assert.deepEqual([toggle.props.setting_id, toggle.props.label, toggle.props.lead, toggle.props.desc, toggle.props.keep_desc],
        // No sentence stays on screen: the switch changes nothing beyond the hexagram (#355, 2026-11-29).
        ["tray_companion_hexagram", "config_page.appearance.tray_companion_hexagram.label", undefined,
            "config_page.appearance.tray_companion_hexagram.desc", undefined]);
    assert.deepEqual(toggle.props.variable, { state: "ok", data: false });
    assert.deepEqual(rest, [], "off: no edge or monitor to choose");
    toggle.props.toggleFunction();
    assert.deepEqual(s.toggles, [1]);
    // Anything but a confirmed true is off; a pending change shows as busy.
    for (const data of [undefined, null, "true", 1]) {
        const off = flat(s.render(s.props({ state: "pending", data })))[1];
        assert.deepEqual(off.props.variable, { state: "pending", data: false }, String(data));
    }
});

test("while it is on, the edge its hexagram hides at can be chosen under its switch", async context => {
    const s = await load(context);
    const edges: unknown[] = [];
    const edge = { current: { state: "ok", data: "right" }, set: (value: string) => { edges.push(value); } };
    const on = s.render(s.props({ state: "ok", data: true }, { edge }));
    const [chooser] = choosers(on);
    assert.ok(chooser);
    const dropdown = draw(chooser);
    assert.equal(dropdown.type, "dropdown");
    assert.equal(dropdown.props.setting_id, "tray_companion_edge");
    assert.equal(dropdown.props.label, "config_page.appearance.tray_companion_edge.label");
    assert.equal(dropdown.props.selected_id, "right");
    assert.deepEqual(Object.keys(dropdown.props.list), ["right", "left", "top", "bottom"]);
    assert.equal(dropdown.props.list.top, "config_page.appearance.tray_companion_edge.top");
    assert.equal(dropdown.props.desc, "config_page.appearance.tray_companion_edge.desc");
    dropdown.props.selectFunction({ selected_id: "top" });
    assert.deepEqual(edges, ["top"]);
    // A value that is not an edge's name, or none yet: the default, the right edge.
    for (const data of [undefined, null, 3]) {
        const [other] = choosers(s.render(s.props({ state: "ok", data: true }, { edge: { current: { state: "ok", data }, set: () => {} } })));
        assert.ok(other);
        assert.equal(draw(other).props.selected_id, "right", String(data));
    }
});

test("the monitor is chosen under the edge: the primary one by default, one connected now, or one unplugged", async context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const s = await load(context);
    const saved: unknown[] = [];
    let reads = 0;
    const connected = [
        { id: "\\\\.\\DISPLAY2", number: 1, width: 1920, height: 1080, primary: false },
        { id: "\\\\.\\DISPLAY1", number: 2, width: 2560, height: 1600, primary: true },
    ];
    const monitor = (data: string) => ({ current: { state: "ok", data }, set: (value: string) => { saved.push(value); },
        list: async () => { reads++; return connected; } });
    const chooser = (props: Props["monitor"]) => {
        const item = choosers(s.render(s.props({ state: "ok", data: true }, { monitor: props })))[2];
        // The chooser the test draws next: one that is not there fails here, as drawing it did.
        assert.ok(item);
        return item;
    };
    // Rendered twice: the first render reads the list, the second shows it.
    let item = chooser(monitor(""));
    drawWith(s.runtime, item);
    await flush();
    let dropdown = drawWith(s.runtime, item);
    assert.equal(dropdown.type, "dropdown");
    assert.equal(dropdown.props.setting_id, "tray_companion_monitor");
    assert.deepEqual([dropdown.props.label, dropdown.props.desc],
        ["config_page.appearance.tray_companion_monitor.label", "config_page.appearance.tray_companion_monitor.desc"]);
    assert.equal(dropdown.props.selected_id, "@primary", "nothing chosen: the primary monitor");
    assert.deepEqual(Object.keys(dropdown.props.list), ["@primary", "\\\\.\\DISPLAY2", "\\\\.\\DISPLAY1"]);
    assert.equal(dropdown.props.list["@primary"], "config_page.appearance.tray_companion_monitor.primary");
    // Each monitor is named by its number and size; only the primary one says so.
    assert.match(dropdown.props.list["\\\\.\\DISPLAY2"], /"number":1,"width":1920,"height":1080/);
    assert.doesNotMatch(dropdown.props.list["\\\\.\\DISPLAY2"], /is_primary/);
    assert.match(dropdown.props.list["\\\\.\\DISPLAY1"], /"number":2,"width":2560,"height":1600/);
    assert.match(dropdown.props.list["\\\\.\\DISPLAY1"], /is_primary/);
    dropdown.props.selectFunction({ selected_id: "\\\\.\\DISPLAY2" });
    dropdown.props.selectFunction({ selected_id: "@primary" });
    assert.deepEqual(saved, ["\\\\.\\DISPLAY2", ""], "the primary option saves an empty name");
    // The list is read again while the page is open.
    const before = reads;
    vi.advanceTimersByTime(s.module.MONITORS_EVERY_MS);
    assert.equal(reads, before + 1);
    // A chosen monitor that is unplugged stays chosen, listed as not connected.
    item = chooser(monitor("\\\\.\\DISPLAY3"));
    dropdown = drawWith(s.runtime, item);
    assert.equal(dropdown.props.selected_id, "\\\\.\\DISPLAY3");
    assert.equal(dropdown.props.list["\\\\.\\DISPLAY3"], "config_page.appearance.tray_companion_monitor.missing");
    // A saved value that is not a name: the primary monitor.
    item = chooser({ ...monitor(""), current: { state: "ok", data: 7 } });
    dropdown = drawWith(s.runtime, item);
    assert.equal(dropdown.props.selected_id, "@primary");
    assert.deepEqual(Object.keys(dropdown.props.list), ["@primary", "\\\\.\\DISPLAY2", "\\\\.\\DISPLAY1"]);
});

test("the monitor list is read no more once the chooser is gone", async context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const s = await load(context);
    let reads = 0;
    const monitor = { current: { state: "ok", data: "" }, set: () => {}, list: async () => { reads++; return []; } };
    const item = choosers(s.render(s.props({ state: "ok", data: true }, { monitor })))[2];
    assert.ok(item);
    drawWith(s.runtime, item);
    await flush();
    vi.advanceTimersByTime(s.module.MONITORS_EVERY_MS);
    const before = reads;
    assert.ok(before >= 2, String(before));
    s.runtime.unmount();
    vi.advanceTimersByTime(s.module.MONITORS_EVERY_MS * 3);
    assert.equal(reads, before);
});

test("before the monitor list arrives, the chosen monitor is not called unplugged", async context => {
    const s = await load(context);
    // The list never answers (or is refused) yet.
    const monitor = { current: { state: "ok", data: "\\\\.\\DISPLAY2" }, set: () => {}, list: () => new Promise<Monitor[]>(() => {}) };
    const item = choosers(s.render(s.props({ state: "ok", data: true }, { monitor })))[2];
    assert.ok(item);
    drawWith(s.runtime, item);
    await flush();
    const dropdown = drawWith(s.runtime, item);
    assert.equal(dropdown.props.selected_id, "\\\\.\\DISPLAY2");
    assert.equal(dropdown.props.list["\\\\.\\DISPLAY2"], "common.loading");
});

// #563: the errors were dropped, so a list that kept failing showed "Loading" for good.
test("when the monitor list cannot be read, the chosen monitor says so instead of loading for good", async context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const s = await load(context);
    let answer: () => Promise<Monitor[]> = () => Promise.reject(new Error("read_failed"));
    const monitor = { current: { state: "ok", data: "\\\\.\\DISPLAY2" }, set: () => {}, list: () => answer() };
    const item = choosers(s.render(s.props({ state: "ok", data: true }, { monitor })))[2];
    assert.ok(item);
    drawWith(s.runtime, item);
    await flush();
    let dropdown = drawWith(s.runtime, item);
    assert.equal(dropdown.props.selected_id, "\\\\.\\DISPLAY2", "the choice itself stays");
    assert.equal(dropdown.props.list["\\\\.\\DISPLAY2"], "config_page.appearance.tray_companion_monitor.unknown");
    // The next read that works shows the list again.
    answer = async () => [{ id: "\\\\.\\DISPLAY2", number: 1, width: 1920, height: 1080, primary: false }];
    vi.advanceTimersByTime(s.module.MONITORS_EVERY_MS);
    await flush();
    dropdown = drawWith(s.runtime, item);
    assert.match(dropdown.props.list["\\\\.\\DISPLAY2"], /tray_companion_monitor\.display/);
});

test("the section reads the switch, the edge and the monitor from the tray companion's settings", async context => {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const calls: string[] = [];
    const settings = {
        currentTrayCompanionHexagram: { state: "ok", data: true }, toggleTrayCompanionHexagram: () => { calls.push("toggle"); },
        currentTrayCompanionEdge: { state: "ok", data: "left" }, setTrayCompanionEdge: (edge: string) => { calls.push(`edge ${edge}`); },
        currentTrayCompanionMonitor: { state: "ok", data: "" }, setTrayCompanionMonitor: (name: string) => { calls.push(`monitor ${name}`); },
        currentTrayCompanionPosition: { state: "ok", data: "end" }, setTrayCompanionPosition: (place: string) => { calls.push(`position ${place}`); },
    };
    const invoked: string[] = [];
    const module = await loadModule<typeof import("./TrayCompanion.tsx")>(new URL("./TrayCompanion.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke: async (command: string) => { invoked.push(command); return command === "companion_hexagram_supported" ? true : []; } },
        "@logics_configs": { useTrayCompanion: () => settings },
        "../_templates/Templates": { SwitchContainer: "switch", DropdownMenuContainer: "dropdown", ActionButtonContainer: "action" },
        "../_components": { SectionLabelComponent: "heading" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../../../../../../logics/companion/hexagram.ts": hexagram,
    });
    const tree = runtime.render(module.TrayCompanion, {});
    const props = tree.props as Props;
    assert.equal(props.current, settings.currentTrayCompanionHexagram);
    props.toggle();
    props.edge.set("top");
    props.monitor.set("\\\\.\\DISPLAY2");
    await props.monitor.list();
    props.position.set("start");
    await props.peek();
    assert.deepEqual(calls, ["toggle", "edge top", "monitor \\\\.\\DISPLAY2", "position start"]);
    // The app is asked once whether the hexagram can come out here (#1503).
    assert.deepEqual(invoked, ["companion_hexagram_supported", "companion_monitors", "companion_peek"]);
    assert.equal(props.supported, null, "nothing is said before the app answers");
    await flush();
    assert.equal((runtime.render(module.TrayCompanion, {}).props as Props).supported, true);
    assert.equal(props.edge.current, settings.currentTrayCompanionEdge);
    assert.equal(props.monitor.current, settings.currentTrayCompanionMonitor);
    assert.equal(props.position.current, settings.currentTrayCompanionPosition);
});

// #1502, decision 9: where along its edge the hexagram is, named after the edge, under the edge.
test("while it is on, the place along the edge can be chosen, named after the edge", async context => {
    const s = await load(context);
    const positions: unknown[] = [];
    const position = { current: { state: "ok", data: "end" }, set: (value: string) => { positions.push(value); } };
    const side = draw(choosers(s.render(s.props({ state: "ok", data: true }, { position })))[1]);
    assert.equal(side.type, "dropdown");
    assert.equal(side.props.setting_id, "tray_companion_position");
    assert.equal(side.props.selected_id, "end");
    assert.deepEqual(side.props.list, {
        start: "config_page.appearance.tray_companion_position.start_side",
        center: "config_page.appearance.tray_companion_position.center",
        end: "config_page.appearance.tray_companion_position.end_side",
    });
    side.props.selectFunction({ selected_id: "start" });
    assert.deepEqual(positions, ["start"]);
    // Along a top or bottom edge, left and right; a value that is no place, the middle.
    const along = draw(choosers(s.render(s.props({ state: "ok", data: true }, {
        edge: { current: { state: "ok", data: "top" }, set: () => {} }, position: { current: { state: "ok", data: "middle" }, set: () => {} },
    })))[1]);
    assert.equal(along.props.list.start, "config_page.appearance.tray_companion_position.start_along");
    assert.equal(along.props.selected_id, "center");
});

// #1502, decision 6: a button brings the hexagram out for a moment where it is set to be.
test("while it is on, a button shows where the hexagram is", async context => {
    const s = await load(context);
    let peeked = 0;
    const tree = s.render(s.props({ state: "ok", data: true }, { peek: async () => { peeked += 1; } }));
    const button = draw(choosers(tree)[3]);
    assert.equal(button.type, "action");
    assert.equal(button.props.setting_id, "tray_companion_peek");
    assert.equal(button.props.action_label, "config_page.appearance.tray_companion_peek.action");
    await button.props.onclickFunction();
    assert.equal(peeked, 1);
    assert.deepEqual(flat(s.render(s.props({ state: "ok", data: false }))).filter(item => typeof item.type === "function"), [], "off: nothing to show");
});

// #1503: where the hexagram cannot come out (native Wayland), a warning under the switch says so
// and what still works, whether the switch is on or not; nothing is said until the app has said.
test("where the hexagram cannot come out, a warning under its switch says so", async context => {
    const s = await load(context);
    for (const data of [false, true]) {
        const [, toggle, readout] = flat(s.render(s.props({ state: "ok", data }, { supported: false })));
        assert.equal(toggle.type, "switch");
        assert.equal(readout.type, "readout");
        assert.equal(readout.props.tone, "warning");
        assert.equal(flat(readout)[0].props.children, "config_page.appearance.tray_companion_hexagram.unsupported");
    }
    for (const supported of [true, null]) {
        assert.ok(!flat(s.render(s.props({ state: "ok", data: false }, { supported }))).some(item => item.type === "readout"), String(supported));
    }
});

// The app's answer to whether the hexagram can come out here (#1503): a refusal (a browser has no
// shell to ask) says nothing, and an answer after the page went changes nothing.
test("a refused or late answer to whether the hexagram can come out says nothing", async context => {
    const load = async (supported: () => Promise<boolean>) => {
        const runtime = hooks();
        context.onTestFinished(() => runtime.unmount());
        const module = await loadModule<typeof import("./TrayCompanion.tsx")>(new URL("./TrayCompanion.tsx", import.meta.url), runtime, {
            "@tauri-apps/api/core": { invoke: (command: string) => command === "companion_hexagram_supported" ? supported() : Promise.resolve([]) },
            "@logics_configs": { useTrayCompanion: () => ({}) },
            "../_templates/Templates": { SwitchContainer: "switch", DropdownMenuContainer: "dropdown", ActionButtonContainer: "action" },
            "../_components": { SectionLabelComponent: "heading" },
            "../_components/lead/Lead": { Lead: "lead" },
            "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
            "../../../../../../logics/companion/hexagram.ts": hexagram,
        });
        const supportedNow = () => (runtime.render(module.TrayCompanion, {}).props as Props).supported;
        return { runtime, supportedNow };
    };
    const refused = await load(() => Promise.reject(new Error("not in the app")));
    refused.supportedNow();
    await flush();
    assert.equal(refused.supportedNow(), null);
    let answer: (value: boolean) => void = () => {};
    const late = await load(() => new Promise<boolean>(resolve => { answer = resolve; }));
    late.supportedNow();
    late.runtime.unmount();
    answer(false);
    await flush();
    // Drawn again from what it kept: the answer did not reach it.
    assert.equal(late.supportedNow(), null);
});

test("a monitor list that fails after the chooser is gone is not said", async context => {
    const s = await load(context);
    let fail: (error: Error) => void = () => {};
    const monitor = { current: { state: "ok", data: "\\\\.\\DISPLAY2" }, set: () => {},
        list: () => new Promise<Monitor[]>((_resolve, reject) => { fail = reject; }) };
    const item = choosers(s.render(s.props({ state: "ok", data: true }, { monitor })))[2];
    assert.ok(item);
    drawWith(s.runtime, item);
    s.runtime.unmount();
    fail(new Error("read_failed"));
    await flush();
    assert.equal(drawWith(s.runtime, item).props.list["\\\\.\\DISPLAY2"], "common.loading");
});
