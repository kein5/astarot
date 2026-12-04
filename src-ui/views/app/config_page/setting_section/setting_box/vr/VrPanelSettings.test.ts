import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { readFileSync } from "node:fs";
import { hooks, loadModule } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";

// #1077 (decision 9 (a)): the VR UI left the experimental features for the VR page. Its switch is
// its own saved one (OVERLAY_VR_PANEL), so whoever had it on keeps it on, and the launcher's reset
// shows under it while it is on.
async function load(context: TestContext) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const toggles: boolean[] = [], sent: string[] = [];
    const vrPanel = { state: "ok", data: false };
    const module = await loadModule<typeof import("./VrPanelSettings.tsx")>(new URL("./VrPanelSettings.tsx", import.meta.url), runtime, {
        "@logics_configs": { useVr: () => ({
            currentIsEnabledOverlayVrPanel: vrPanel,
            toggleIsEnabledOverlayVrPanel: () => { toggles.push(!vrPanel.data); },
        }) },
        "../../../../../../logics/common/ipcClient.ts": { sendCommand: async (endpoint: string) => { sent.push(endpoint); } },
        "../_templates/Templates": { SwitchContainer: "switch", ActionButtonContainer: "action" },
        "../_components": { SectionLabelComponent: "heading" },
    });
    return { module, runtime, vrPanel, toggles, sent };
}

const rows = (tree: TreeNode): TreeNode[] => [tree.props.children].flat(Infinity).filter(Boolean);

test("the VR page turns the VR UI on with its own saved switch, and resets the launcher while it is on", async context => {
    const s = await load(context);
    // VrPanelSettings hands the VR UI's own switch to the section it draws.
    const section = () => {
        const element = s.runtime.render(s.module.VrPanelSettings, {});
        assert.equal(element.type, s.module.VrPanelSection);
        return s.runtime.render(s.module.VrPanelSection, element.props);
    };
    const [heading, toggle, ...rest] = rows(section());
    assert.equal(heading.props.label, "config_page.vr.section_label_vr_panel");
    assert.deepEqual([toggle.type, toggle.props.setting_id, toggle.props.label, toggle.props.desc],
        ["switch", "overlay_vr_panel", "config_page.vr.vr_panel.label", "config_page.vr.vr_panel.desc"]);
    // The value is the VR UI's own (OVERLAY_VR_PANEL): whoever had it on keeps it on.
    assert.equal(toggle.props.variable, s.vrPanel);
    assert.deepEqual(rest, [], "the launcher's reset shows only while the VR UI is on");
    toggle.props.toggleFunction();
    assert.deepEqual(s.toggles, [true]);

    s.vrPanel.data = true;
    const action = rows(section()).find(node => node.type === "action");
    assert.ok(action);
    assert.deepEqual([action.props.setting_id, action.props.label], ["overlay_vr_panel.reset_launcher", "config_page.vr.vr_panel.reset_launcher.label"]);
    await action.props.onclickFunction();
    assert.deepEqual(s.sent, ["/run/vr_launcher_reset"]);
});

test("the VR page draws the VR UI where its other VR switches are, and no row leads elsewhere", () => {
    const vr = readFileSync(new URL("./Vr.tsx", import.meta.url), "utf8");
    assert.match(vr, /\{vrInSight && <VrPanelSettings \/>\}/);
    assert.match(vr, /<SteamVrAutoLaunch \/>\n\s*<VrPanelSettings \/>/, "folded with VR's switches on the desktop");
    assert.doesNotMatch(vr, /tab="experimental_features"/);
    // Turned on, it keeps VR's part in sight wherever the app is used, as SteamVR's launch does.
    assert.match(vr, /const vrInSight = [^;]*currentIsEnabledOverlayVrPanel\.data === true/);
});
