import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, nodesIn } from "../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../logics/test/hookHarness.ts";
import * as featureLabel from "../../../../logics/common/featureLabel.ts";
import * as settingsMenu from "../../../../logics/configs/settingsMenu.ts";
import * as usagePresets from "../../../../logics/configs/usagePresets.ts";
import * as experimentalFeatures from "../../../../logics/configs/experimentalFeatures.ts";
import * as presetSurfaces from "../../../../logics/configs/presetSurfaces.ts";

// #1570 (★4 (a) of docs/design/information-architecture/usage-presets-review-2026-11-30.md): under
// specific purposes, Advanced and Experimental are behind 「ほかのページ」 at the menu's foot; one
// that is open, or holds a setting the user turned on or changed, stays in the menu.

const icon = (name: string) => Object.assign(() => null, { icon: name });
const IMAGES = ["mic", "tts_speaker", "voice_conversion", "mui_palette", "translation", "mui_graphic_eq", "mui_head_mounted_device",
    "mui_keyboard_alt", "mui_code_blocks", "refresh", "chat_transcribe", "mui_document_scanner", "send_message", "narrow_arrow_down", "talk_ai"];

type World = { presets: string[] | null; selected?: string; values?: Record<string, unknown>; compact?: boolean };

const load = async (world: World) => {
    const runtime = hooks();
    const sidebar = await loadModule<typeof import("./SidebarSection.tsx")>(new URL("./SidebarSection.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key }) },
        "@store": {
            useStore_SelectedConfigTabId: () => ({ currentSelectedConfigTabId: { data: world.selected ?? "translation" }, updateSelectedConfigTabId() {} }),
            useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: world.compact ?? false } }),
        },
        ...Object.fromEntries(IMAGES.map(name => [`@images/${name}.svg?react`, icon(`${name}.svg?react`)])),
        "@images/brand/icon-small.svg": "brand", "../version_label/VersionLabel.tsx": { VersionLabel: "version" },
        "../../../../logics/common/featureLabel.ts": featureLabel, "../../../../logics/configs/settingsMenu.ts": settingsMenu,
        "../../../../logics/configs/usagePresets.ts": usagePresets, "./usage_presets/UsagePresetSelector.tsx": { UsagePresetSelector: "presets" },
        "../../../../logics/configs/presetSurfaces.ts": presetSurfaces,
        "../../../../logics/configs/experimentalFeatures.ts": experimentalFeatures,
        "@logics_configs": {
            useUsagePresets: () => ({ currentUsagePresets: { state: "ok", data: world.presets } }),
            useSettingValue: (name: string) => ({ state: "ok", data: world.values?.[name] ?? (name === "ExperimentalFeatures" ? {} : undefined) }),
        },
    });
    const render = () => runtime.render(sidebar.SidebarSection);
    const appGroup = (tree: unknown) => nodesIn(tree).find(node => node.props?.group?.id === "app")?.props.group.tabs;
    const more = (tree: unknown): TreeNode | undefined => nodesIn(tree).find(node => node.type === sidebar.MorePagesButton);
    return { runtime, sidebar, render, appGroup, more };
};

test("specific purposes leave Advanced and Experimental behind 「ほかのページ」, which shows them in their group and saves nothing", async () => {
    const s = await load({ presets: ["translation"] });
    let tree = s.render();
    assert.deepEqual(s.appGroup(tree), ["updater", "about_vrct"]);
    let more = s.more(tree);
    assert.ok(more);
    assert.deepEqual([more.props.count, more.props.expanded], [2, false]);
    more.props.onToggle();
    tree = s.render();
    assert.deepEqual(s.appGroup(tree), ["updater", "advanced_settings", "experimental_features", "about_vrct"], "in the menu's order");
    more = s.more(tree);
    assert.ok(more);
    assert.deepEqual([more.props.count, more.props.expanded], [2, true]);
    // Talk AI stays in its group with every purpose (★7 (a)), at the end of Conversation (#1539).
    assert.equal(nodesIn(tree).find(node => node.props?.group?.id === "conversation")?.props.group.tabs.at(-1), "talk_ai");
});

test("Everything, and presets not known yet, show every page and no 「ほかのページ」", async () => {
    for (const presets of [["all"], null]) {
        const s = await load({ presets });
        const tree = s.render();
        assert.deepEqual(s.appGroup(tree), ["updater", "advanced_settings", "experimental_features", "about_vrct"], String(presets));
        assert.equal(s.more(tree), undefined, String(presets));
    }
});

test("a tucked page stays in the menu while it is open or holds a setting the user turned on or changed", async () => {
    // Open now: in the menu, and the button counts only the other.
    let s = await load({ presets: ["nonverbal"], selected: "advanced_settings" });
    let tree = s.render();
    assert.deepEqual(s.appGroup(tree), ["updater", "advanced_settings", "about_vrct"]);
    assert.equal(s.more(tree)?.props.count, 1);
    // The WebSocket server on (Advanced) and a feature on trial (Experimental): both stay, no button.
    s = await load({ presets: ["voice_changer"], values: { EnableWebsocket: true, ExperimentalFeatures: { saved_phrases: true } } });
    tree = s.render();
    assert.deepEqual(s.appGroup(tree), ["updater", "advanced_settings", "experimental_features", "about_vrct"]);
    assert.equal(s.more(tree), undefined);
    // The VR UI is on the VR page since it left the experimental features (#1077, decision 9 (a)):
    // turned on, it keeps that page in the menu also for the voice changer alone, which leaves it
    // out, and Experimental stays behind the button with Advanced at its defaults.
    const conversation = (tree: unknown) => nodesIn(tree).find(node => node.props?.group?.id === "conversation")?.props.group.tabs as string[];
    s = await load({ presets: ["voice_changer"], values: { OscIpAddress: "127.0.0.1", OscPort: 9000, EnableOscQuery: true, RvcBlockMs: 0 } });
    assert.equal(conversation(s.render()).includes("vr"), false, "off: the voice changer alone leaves the VR page out");
    s = await load({ presets: ["voice_changer"], values: { IsEnabledOverlayVrPanel: true, OscIpAddress: "127.0.0.1", OscPort: 9000, EnableOscQuery: true, RvcBlockMs: 0 } });
    tree = s.render();
    assert.equal(conversation(tree).includes("vr"), true, "on: the VR page stays");
    assert.deepEqual(s.appGroup(tree), ["updater", "about_vrct"]);
    assert.equal(s.more(tree)?.props.count, 2);
});

test("「ほかのページ」 says what it does, keeps the icon rail's column, and has no tooltip in the icon rail", async () => {
    const s = await load({ presets: ["translation"] });
    const wide = s.runtime.render(s.sidebar.MorePagesButton, { count: 2, expanded: false, isCompact: false, onToggle() {} });
    const button = nodesIn(wide).find(node => node.type === "button");
    assert.ok(button);
    assert.equal(button.props["aria-expanded"], false);
    assert.equal(button.props["aria-label"], `config_page.more_pages:${JSON.stringify({ number: 2 })}`);
    const hint = nodesIn(button).find(node => node.props?.id === button.props["aria-describedby"]);
    assert.deepEqual([hint?.props.hidden, hint?.props.children], [true, "config_page.more_pages_hint"]);
    assert.equal(wide.props.title, "config_page.more_pages_hint", "the tooltip beside the rail");
    const open = s.runtime.render(s.sidebar.MorePagesButton, { count: 2, expanded: true, isCompact: true, onToggle() {} });
    const openButton = nodesIn(open).find(node => node.type === "button");
    assert.equal(openButton?.props["aria-label"], "config_page.more_pages_hide");
    assert.equal(open.props.title, undefined, "no tooltip on a rail that is widening (D-21)");
});
