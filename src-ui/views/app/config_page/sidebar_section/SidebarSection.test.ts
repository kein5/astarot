import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { eventTarget, find, hooks, loadModule, nodesIn, stubGlobals, treeNode } from "../../../../logics/test/hookHarness.ts";
import * as featureLabel from "../../../../logics/common/featureLabel.ts";
import * as settingsMenu from "../../../../logics/configs/settingsMenu.ts";
import * as usagePresets from "../../../../logics/configs/usagePresets.ts";
import * as experimentalFeatures from "../../../../logics/configs/experimentalFeatures.ts";
import * as presetSurfaces from "../../../../logics/configs/presetSurfaces.ts";
import { SETTINGS_PAGE_IDS } from "../../../../logics/catalog/index.ts";

// The settings menu on a narrow window is a rail of icons. It opens over the page for the pointer
// and for keyboard focus, and not for focus from a click or from opening the page, or it would stay
// over the page after the pointer left. A focus counts as keyboard focus when a key was pressed
// just before it (WebKitGTK's :focus-visible is not reliable for this); a text field keeps it open
// for typing.
async function menu(context: TestContext, narrow = true) {
    // The key presses it watches, on the window, and the time they were pressed at.
    vi.useFakeTimers({ toFake: ["performance"] });
    const window = eventTarget(), capture: unknown[] = [];
    stubGlobals(context, { window: { ...window, addEventListener: (type: string, fn: (event: unknown) => unknown, options: unknown) => {
        capture.push([type, options]);
        window.addEventListener(type, fn);
    } } });
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const sidebar = await loadModule<typeof import("./SidebarSection.tsx")>(new URL("./SidebarSection.tsx", import.meta.url), runtime, {
        "@store": { useStore_SelectedConfigTabId: () => ({ currentSelectedConfigTabId: { state: "ok", data: "device" }, updateSelectedConfigTabId() {} }),
            useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { state: "ok", data: narrow } }) },
        // No experimental feature on, and none of the settings the menu reads (presetSurfaces.ts) set up.
        "@logics_configs": { useUsagePresets: () => ({ currentUsagePresets: { state: "ok", data: ["all"] } }),
            useSettingValue: (name: string) => ({ state: "ok", data: name === "ExperimentalFeatures" ? {} : undefined }) },
        "@images/brand/icon-small.svg": "brand.svg",
        "../version_label/VersionLabel": { VersionLabel: "version" },
        "./usage_presets/UsagePresetSelector.tsx": { UsagePresetSelector: "presets" },
        "../../../../logics/common/featureLabel.ts": featureLabel, "../../../../logics/configs/settingsMenu.ts": settingsMenu,
        "../../../../logics/configs/usagePresets.ts": usagePresets, "../../../../logics/configs/experimentalFeatures.ts": experimentalFeatures,
        "../../../../logics/configs/presetSurfaces.ts": presetSurfaces,
    });
    const draw = () => {
        const rail = treeNode(runtime.render(sidebar.SidebarSection));
        assert.ok(rail);
        return rail;
    };
    // Whether the rail is open: its look, and the parts drawn in full or as icons in it.
    const open = () => {
        const rail = draw();
        const classes = String(rail.props.className).split(" ");
        const compact = [find(rail, node => node.type === "presets")?.props.isCompact, find(rail, node => node.type === "version")?.props.isCompact];
        const groups = [...new Set(nodesIn(rail).filter(node => node.props?.group).map(node => node.props.isHovered))];
        assert.equal(groups.length, 1, "every group of the menu is drawn the same");
        return { expanded: classes.includes("is_expanded"), small: classes.includes("is_small"), compact, hovered: groups[0] };
    };
    return { sidebar, rail: draw, open, window, capture };
}

// An element as the focus handler reads it: Element.matches for a tag and its type, as far as the
// selector of text fields goes (a tag, each :not([type=…]) after it, parts split by commas).
const element = (tag: string, type = "") => ({ matches: (selector: string) => selector.split(",").some(part => {
    const [name, ...nots] = part.trim().split(":not(");
    return name === tag && nots.every(not => not !== `[type=${type}])`);
}) });
const OPEN = { expanded: true, small: true, compact: [false, false], hovered: true };
const CLOSED = { expanded: false, small: true, compact: [true, true], hovered: false };

test("on a narrow window the rail opens while the pointer is over it", async context => {
    const s = await menu(context);
    assert.deepEqual(s.open(), CLOSED);
    s.rail().props.onMouseEnter();
    assert.deepEqual(s.open(), OPEN);
    s.rail().props.onMouseLeave();
    assert.deepEqual(s.open(), CLOSED);
    // On a wide window the menu is drawn in full: the pointer only marks it as open.
    const wide = await menu(context, false);
    assert.deepEqual(wide.open(), { expanded: false, small: false, compact: [false, false], hovered: false });
    wide.rail().props.onMouseEnter();
    assert.deepEqual(wide.open(), { expanded: true, small: false, compact: [false, false], hovered: true });
});

test("keyboard focus opens the rail; focus from a click or from opening the page does not", async context => {
    const s = await menu(context);
    // The keys are watched on the window in the capture phase, so a key a control stops still counts.
    assert.deepEqual(s.capture, [["keydown", true]]);
    const focus = (target: unknown) => { s.rail().props.onFocusCapture({ target }); return s.open(); };
    const tab = element("button");
    vi.advanceTimersByTime(5000);
    assert.deepEqual(focus(tab), CLOSED, "no key before it: a click or the page opening");
    s.window.dispatch("keydown");
    vi.advanceTimersByTime(500);
    assert.deepEqual(focus(tab), OPEN, "just after a key");
    // A focus a second or more after the last key is not the keyboard's.
    s.window.dispatch("keydown");
    vi.advanceTimersByTime(999);
    assert.deepEqual(focus(tab), OPEN);
    vi.advanceTimersByTime(1);
    assert.deepEqual(focus(tab), CLOSED);
    // A text field keeps it open for typing, whether or not a key came before; a box to tick does not.
    for (const [tag, type, opens] of [["input", "text", true], ["input", "search", true], ["textarea", "", true],
        ["input", "checkbox", false], ["input", "radio", false], ["select", "", false]] as const) {
        assert.equal(focus(element(tag, type)).expanded, opens, `${tag} ${type}`);
    }
});

test("the rail stays open while the focus moves inside it, and closes when it leaves", async context => {
    const s = await menu(context);
    const inside = element("button"), outside = element("button");
    const blur = (relatedTarget: unknown) => {
        s.rail().props.onBlurCapture({ relatedTarget, currentTarget: { contains: (node: unknown) => node === inside } });
        return s.open();
    };
    s.rail().props.onFocusCapture({ target: element("input", "text") });
    assert.deepEqual(blur(inside), OPEN, "to another tab of the menu");
    assert.deepEqual(blur(outside), CLOSED, "to the page");
    s.rail().props.onFocusCapture({ target: element("textarea") });
    assert.deepEqual(blur(null), CLOSED, "the window lost the focus");
    // The pointer still over it keeps it open when the focus leaves.
    s.rail().props.onMouseEnter();
    s.rail().props.onFocusCapture({ target: element("textarea") });
    assert.deepEqual(blur(outside), OPEN);
});

test("every page of the menu has an icon of its own, and an unknown page none", async context => {
    const { sidebar } = await menu(context);
    const icons = SETTINGS_PAGE_IDS.map(id => {
        const icon = treeNode(sidebar.TabIcon({ tab_id: id, className: "tab_icon" }));
        assert.ok(icon, id);
        assert.equal(String(icon.props.className).split(" ")[0], "tab_icon", `${id}: the menu's class comes first`);
        return icon;
    });
    assert.equal(new Set(icons.map(icon => icon.type)).size, SETTINGS_PAGE_IDS.length, "no two pages share an icon");
    // The About page shows the app's own icon, as an image the tab's name already describes.
    const about = icons[SETTINGS_PAGE_IDS.indexOf("about_vrct")];
    assert.deepEqual([about.type, about.props.src, about.props.alt], ["img", "brand.svg", ""]);
    for (const id of ["", "others", "unknown_page"]) assert.equal(sidebar.TabIcon({ tab_id: id }), null, JSON.stringify(id));
});
