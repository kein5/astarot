import assert from "node:assert/strict";
import { test } from "vitest";
import { componentName, hooks, loadModule, refOf, setRef, treeNode, windowState } from "../../../../logics/test/hookHarness.ts";

// The settings page's scroll container: it lends itself to the page's scroll position
// (useSettingBoxScrollPosition.ts) before any effect of the page asks for it, and each page opens
// at its top.
test("the settings page lends its scroll container and opens each page at the top", async context => {
    const runtime = hooks(), saved: number[] = [];
    let tab = "translation";
    const refs: { setting_box_scroll_container?: unknown } = {};
    const store = {
        ...windowState(refs),
        useStore_SelectedConfigTabId: () => ({ currentSelectedConfigTabId: { state: "ok", data: tab } }),
        useStore_SettingBoxScrollPosition: () => ({ currentSettingBoxScrollPosition: { state: "ok", data: saved.at(-1) ?? 0 },
            updateSettingBoxScrollPosition: (value: number) => { saved.push(value); } }),
    };
    context.onTestFinished(() => runtime.unmount());
    // The page's scroll position as the app has it, over the same store.
    const scroll = await loadModule(new URL("../../../../logics/configs/config_page_setter/_aux/useSettingBoxScrollPosition.ts", import.meta.url),
        runtime, { "@store": store });
    const { SettingSection } = await loadModule<typeof import("./SettingSection.tsx")>(new URL("./SettingSection.tsx", import.meta.url), runtime, {
        "@store": store,
        "@logics_configs": scroll,
        "./setting_box/SettingBox": { SettingBox: Object.defineProperty(() => null, "name", { value: "SettingBox" }) },
    });
    const element = { scrollTop: 480 };
    // React puts the element into its ref before the effects run.
    const draw = () => runtime.render(SettingSection, undefined, tree => setRef(tree, element));
    const tree = treeNode(draw());
    assert.ok(tree);
    // The scroll container holds the page's box.
    assert.equal(tree.props.className, "scroll_container");
    const box = treeNode(tree.props.children);
    assert.equal(box?.props.className, "container");
    const page = treeNode(box?.props.children);
    assert.ok(page);
    assert.equal(componentName(page), "SettingBox");
    assert.equal(refs.setting_box_scroll_container, refOf(tree), "the page's scroll position reads this container");
    assert.deepEqual([element.scrollTop, saved], [0, [0]], "the first page opens at its top");

    // Scrolled down, drawn again on the same page: it stays where it is.
    element.scrollTop = 300;
    draw();
    assert.deepEqual([element.scrollTop, saved], [300, [0]]);
    // Another page: back to the top.
    tab = "appearance";
    draw();
    assert.deepEqual([element.scrollTop, saved], [0, [0, 0]]);
});
