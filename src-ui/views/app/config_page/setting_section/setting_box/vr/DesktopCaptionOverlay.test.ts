import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, find } from "../../../../../../logics/test/hookHarness.ts";
import { flush } from "../../../../../../logics/test/bridgeHarness.ts";
import * as adjust from "../../../../../../logics/captionOverlay/adjust.ts";

const DEFAULT_SETTINGS = { position: "bottom", font_size: 28, display_duration: 6, opacity: 0.6 };
// A request that changes no field: the core keeps a field sent as null (AR-07).
const NONE = { position: null, font_size: null, display_duration: null, opacity: null };

interface Options {
    settings?: typeof DEFAULT_SETTINGS;
    placement?: { x: number | null; y: number | null };
    flow?: { desktop: boolean; count: number };
    // What the shell answers when asked whether the overlay window exists here.
    supported?: () => Promise<unknown>;
}

async function setup(context: TestContext, { settings = DEFAULT_SETTINGS, placement = { x: null, y: null }, flow = { desktop: false, count: 1 },
    supported = async () => true }: Options = {}) {
    const runtime = hooks(), saved: [string, unknown][] = [];
    const { DesktopCaptionOverlay } = await loadModule<typeof import("./DesktopCaptionOverlay.tsx")>(new URL("./DesktopCaptionOverlay.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke: async (command: string) => {
            assert.equal(command, "caption_overlay_supported");
            return supported();
        } },
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key }) },
        "@ui_configs": { ui_configs: {
            overlay_desktop_default_settings: DEFAULT_SETTINGS,
            overlay_desktop_default_placement: { x: null, y: null },
        } },
        "@logics_configs": { useVr: () => ({
            currentIsEnabledOverlayDesktop: { data: true, state: "ok" },
            toggleIsEnabledOverlayDesktop: () => {},
            currentOverlayDesktopSettings: { data: settings, state: "ok" },
            setOverlayDesktopSettings: async (value: unknown) => saved.push(["settings", value]),
            currentOverlayDesktopPlacement: { data: placement, state: "ok" },
            setOverlayDesktopPlacement: async (value: unknown) => saved.push(["placement", value]),
            currentIoFlowOverlaySettings: { data: flow, state: "ok" },
            setIoFlowOverlaySettings: (value: unknown) => saved.push(["flow", value]),
        }) },
        "../_components": { SectionLabelComponent: "section" },
        "../_templates/Templates": { ActionButtonContainer: "action", SwitchContainer: "switch",
            RadioButtonContainer: "radio", SliderContainer: "slider" },
        "../../../../../../logics/captionOverlay/adjust": adjust,
        "@images/redo.svg?react": "redo", "@images/check_mark.svg?react": "check",
    });
    // Where the captions sit and how they look are the "details" part, in 「詳細設定」 (#554).
    const render = (part: "enable" | "details" = "details") => runtime.render(DesktopCaptionOverlay, { part });
    render(); await flush();
    context.onTestFinished(() => runtime.unmount());
    // The row the test reads next: one that is not there fails here, as reading it did.
    const item = (id: string) => {
        const node = find(render(), node => node.props?.setting_id === id);
        assert.ok(node);
        return node;
    };
    return { saved, item, render, runtime, DesktopCaptionOverlay };
}

test("the desktop captions are turned on by a switch of their own, under their heading (K-02)", async context => {
    const s = await setup(context);
    const tree = s.runtime.render(s.DesktopCaptionOverlay, { part: "enable" });
    assert.ok(tree);
    const [heading, row] = tree.props.children;
    assert.deepEqual([heading.type, heading.props.label], ["section", "config_page.vr.section_label_desktop_overlay"]);
    assert.deepEqual([row.type, row.props.setting_id, row.props.label, row.props.desc, row.props.variable.data],
        ["switch", "desktop_overlay", "config_page.vr.desktop_overlay.label", "config_page.vr.desktop_overlay.desc", true]);
});

test("the reset puts a dragged window back on its edge and the size back to the default", async context => {
    const s = await setup(context, { settings: { ...DEFAULT_SETTINGS, position: "top", font_size: 44 }, placement: { x: 300, y: 200 } });
    const reset = s.item("desktop_overlay_reset_adjustment");
    assert.equal(reset.props.label, "config_page.vr.desktop_overlay_reset_adjustment.label");
    assert.equal(reset.props.desc, "config_page.vr.desktop_overlay_reset_adjustment.desc");
    await reset.props.onclickFunction();
    // The edge the user chose stays; only what Ctrl changed goes back.
    assert.deepEqual(s.saved, [
        ["placement", { x: null, y: null }],
        ["settings", { ...NONE, font_size: 28 }],
    ]);
});

test("the reset sends nothing that is already at its default", async context => {
    const s = await setup(context);
    await s.item("desktop_overlay_reset_adjustment").props.onclickFunction();
    assert.deepEqual(s.saved, []);
});

test("choosing an edge moves a dragged window back to it", async context => {
    const moved = await setup(context, { placement: { x: 300, y: 200 } });
    moved.item("desktop_overlay_position").props.selectFunction("top");
    assert.deepEqual(moved.saved, [["settings", { ...NONE, position: "top" }], ["placement", { x: null, y: null }]]);
});

test("choosing an edge for a window that was never dragged saves only the edge", async context => {
    const s = await setup(context);
    s.item("desktop_overlay_position").props.selectFunction("top");
    assert.deepEqual(s.saved, [["settings", { ...NONE, position: "top" }]]);
    // The controls are explained where they are set.
    assert.equal(s.item("desktop_overlay_position").props.desc, "config_page.vr.desktop_overlay_position.desc");
    assert.equal(s.item("desktop_overlay_font_size").props.desc, "config_page.vr.desktop_overlay_font_size.desc");
});

// Where the overlay window does not exist (or the shell cannot say), nobody is offered a switch
// that does nothing.
test("the section is not offered where the overlay window does not exist", async context => {
    for (const supported of [async () => false, async () => { throw new Error("no such command"); }]) {
        const s = await setup(context, { supported });
        assert.equal(s.render("enable"), null);
        assert.equal(s.render("details"), null);
    }
});

test("an answer that comes after the section is gone shows nothing", async context => {
    let answer: (value: unknown) => void = () => {};
    const s = await setup(context, { supported: () => new Promise(resolve => { answer = resolve; }) });
    assert.equal(s.render(), null, "nothing is offered before the shell answers");
    s.runtime.unmount();
    answer(true);
    await flush();
    assert.equal(s.render(), null, "the section that is gone keeps no answer");
});

test("the size, how long a caption stays and how opaque it is are saved with the other settings", async context => {
    const s = await setup(context);
    const size = s.item("desktop_overlay_font_size");
    assert.deepEqual([size.props.variable, size.props.min, size.props.max, size.props.step], [28, 16, 72, 2]);
    size.props.setterFunction(40);
    const duration = s.item("desktop_overlay_display_duration");
    assert.equal(duration.props.variable, 6);
    assert.equal(duration.props.valueLabelFormat(10), 'config_page.common.duration_seconds:{"count":10}');
    duration.props.setterFunction(10);
    // The slider counts in percent; the setting keeps a fraction.
    const opacity = s.item("desktop_overlay_opacity");
    assert.equal(opacity.props.variable, 60);
    opacity.props.setterFunction(35);
    assert.deepEqual(s.saved, [
        ["settings", { ...NONE, font_size: 40 }],
        ["settings", { ...NONE, display_duration: 10 }],
        ["settings", { ...NONE, opacity: 0.35 }],
    ]);
});

test("the flow strip on the caption window is turned on and off and shows one to three rows", async context => {
    const off = await setup(context);
    const strip = off.item("io_flow_overlay");
    assert.deepEqual(strip.props.variable, { data: false, state: "ok" });
    strip.props.toggleFunction();
    const count = off.item("io_flow_overlay_count");
    assert.deepEqual(count.props.options.map((option: { id: number; label: string }) => [option.id, option.label]),
        [1, 2, 3].map(rows => [rows, `io_flow.settings.count_value:{"count":${rows}}`]));
    assert.deepEqual(count.props.checked_variable, { data: 1, state: "ok" });
    count.props.selectFunction(3);
    assert.deepEqual(off.saved, [["flow", { desktop: true, count: 1 }], ["flow", { desktop: false, count: 3 }]]);

    const on = await setup(context, { flow: { desktop: true, count: 2 } });
    on.item("io_flow_overlay").props.toggleFunction();
    assert.deepEqual(on.saved, [["flow", { desktop: false, count: 2 }]]);
});
