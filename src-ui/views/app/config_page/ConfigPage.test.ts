import assert from "node:assert/strict";
import { test } from "vitest";
import { eventTarget, hooks, loadModule, stubGlobals } from "../../../logics/test/hookHarness.ts";

// The page's parts, which draw nothing here.
const Nothing = () => null;

// The sidebar hides the focus ring of its tabs while the last input was a pointer (WebKit draws it
// after a click too): the page notes on the document which input came last, as long as it is there.
test("the settings page notes the last input while it is there, and stops when it goes", async context => {
    const target = eventTarget(), dataset: Record<string, string> = {};
    stubGlobals(context, { window: target, document: { documentElement: { dataset }, querySelector: () => null } });
    const runtime = hooks();
    const { ConfigPage } = await loadModule<typeof import("./ConfigPage.tsx")>(new URL("./ConfigPage.tsx", import.meta.url), runtime, {
        "@logics_common": { useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: false } }) },
        "@logics_configs": { useOcr: () => ({ getOcrCaptureStatus() {} }) },
        "./topbar/Topbar": { Topbar: Nothing },
        "./sidebar_section/SidebarSection": { SidebarSection: Nothing },
        "./setting_section/SettingSection": { SettingSection: Nothing },
        "./search_bar/SearchBar": { SearchBar: Nothing },
        "./relayoutFromAbove.ts": { relayoutFromAbove: () => {} },
    });
    runtime.render(ConfigPage);
    assert.deepEqual(target.added.map(([type]) => type), ["pointerdown", "keydown"]);
    target.dispatch("pointerdown");
    assert.equal(dataset.lastInput, "pointer");
    target.dispatch("keydown");
    assert.equal(dataset.lastInput, "keyboard");
    runtime.render(ConfigPage);
    assert.equal(target.added.length, 2, "drawn again, it listens once");
    runtime.unmount();
    assert.deepEqual(target.removed, target.added);
    target.dispatch("pointerdown");
    assert.equal(dataset.lastInput, "keyboard");
});
