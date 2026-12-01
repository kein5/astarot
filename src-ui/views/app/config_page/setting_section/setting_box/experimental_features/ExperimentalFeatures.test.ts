import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { readFileSync } from "node:fs";
import { hooks, loadModule, draw, drawWith } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import * as registry from "../../../../../../logics/configs/experimentalFeatures.ts";

const REGISTRY_PATH = "../../../../../../logics/configs/experimentalFeatures.ts";

// The real list is empty until a feature graduates, so the tests list made-up ones.
const FAKE_IDS = ["first_trial", "second_trial"];
const fakeRegistry = { ...registry,
    isExperimentalFeatureEnabled: (values: unknown, id: string) => FAKE_IDS.includes(id)
        && typeof values === "object" && values !== null && Reflect.get(values, id) === true };

type ListProps = Parameters<typeof import("./ExperimentalFeatures.tsx").ExperimentalFeatureList>[0];

// The page shows its descriptions as hints (#614): the list is drawn inside HintDescriptions.
const inside = (page: TreeNode): TreeNode => {
    assert.equal(page.type, "hints");
    return page.props.children;
};

async function load(context: TestContext, registryModule: typeof registry = registry) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const writes: unknown[] = [], vrPanelToggles: boolean[] = [], sent: string[] = [];
    const current = { state: "ok", data: {} };
    const vrPanel = { state: "ok", data: false };
    const module = await loadModule<typeof import("./ExperimentalFeatures.tsx")>(new URL("./ExperimentalFeatures.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke: async () => [] },
        "@logics_configs": { useExperimentalFeatures: () => ({
            currentExperimentalFeatures: current,
            setExperimentalFeatures: (value: unknown) => { writes.push(value); },
        }), useVr: () => ({
            currentIsEnabledOverlayVrPanel: vrPanel,
            toggleIsEnabledOverlayVrPanel: () => { vrPanelToggles.push(!vrPanel.data); },
        }) },
        "../../../../../../logics/common/ipcClient.ts": { sendCommand: async (endpoint: string) => { sent.push(endpoint); } },
        [REGISTRY_PATH]: registryModule,
        "../_templates/Templates": { SwitchContainer: "switch", ActionButtonContainer: "action" },
        "../_components": { SectionLabelComponent: "heading" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/page_pointer/PagePointer": { PagePointer: "page-pointer" },
        "./AvatarParameters": { AvatarParametersSettings: "avatar-settings" },
    });
    const render = (props: ListProps): TreeNode => inside(runtime.render(module.ExperimentalFeatureList, props));
    return { module, runtime, render, writes, current, vrPanel, vrPanelToggles, sent };
}

const flat = (tree: TreeNode | null): TreeNode[] => {
    // The list the test reads next: one that is not drawn fails here, as reading it did.
    assert.ok(tree);
    return [tree.props.children].flat(Infinity).filter(Boolean);
};
// Each feature is a group: its switch, and below it any setting of its own.
const children = (tree: TreeNode | null) => flat(tree).flatMap(item => (item.type === "div" ? flat(item) : [item]));

test("the page says there is nothing to try while no feature is listed", async context => {
    const s = await load(context);
    const list = s.render({ features: [], current: s.current, setValues: () => {} });
    const [heading, empty] = children(list);
    assert.equal(heading.props.label, "config_page.experimental_features.section_label");
    assert.equal(heading.props.desc, "config_page.experimental_features.notice");
    assert.equal(empty.props.children, "config_page.experimental_features.empty");
    assert.equal(children(list).some(item => item.type === "switch"), false);
});

test("each listed feature gets a switch with its name and description, off until confirmed on", async context => {
    const s = await load(context, fakeRegistry);
    const features = FAKE_IDS.map(id => ({ id }));
    const tree = s.render({ features, current: { state: "ok", data: { second_trial: true, first_trial: "yes" } },
        setValues: () => {} });
    const switches = children(tree).filter(item => item.type === "switch");
    assert.deepEqual(switches.map(item => item.props.setting_id),
        ["experimental_features.first_trial", "experimental_features.second_trial"]);
    assert.equal(switches[0].props.label, "config_page.experimental_features.items.first_trial.label");
    assert.equal(switches[0].props.desc, "config_page.experimental_features.items.first_trial.desc");
    assert.deepEqual(switches.map(item => item.props.variable.data), [false, true]);
});

test("a switch asks the backend for that one feature only, and turns an on feature off", async context => {
    const s = await load(context, fakeRegistry);
    const writes: unknown[] = [];
    const tree = s.render({ features: FAKE_IDS.map(id => ({ id })), current: { state: "pending", data: { second_trial: true } },
        setValues: value => writes.push(value) });
    const [first, second] = children(tree).filter(item => item.type === "switch");
    first.props.toggleFunction();
    second.props.toggleFunction();
    assert.deepEqual(writes, [{ first_trial: true }, { second_trial: false }]);
    // While a request is out the switch shows it is busy (it ignores presses then).
    assert.equal(first.props.variable.state, "pending");
});

test("a feature counts as on only when it is listed and the backend said true", () => {
    assert.equal(registry.isExperimentalFeatureEnabled({ anything: true }, "anything"), false);
    assert.equal(registry.isExperimentalFeatureEnabled(null, "anything"), false);
    assert.equal(registry.isExperimentalFeatureEnabled(undefined, "anything"), false);
    assert.deepEqual(registry.experimentalFeatureRequest("x", true), { x: true });
    assert.deepEqual(registry.experimentalFeatureRequest("x", "yes"), { x: false });
});

test("every listed feature has a name and a description in English and Japanese", () => {
    const root = new URL("../../../../../../../locales/", import.meta.url);
    for (const language of ["en", "ja"]) {
        const text = readFileSync(new URL(`${language}.yml`, root), "utf8");
        assert.match(text, /^ {8}experimental_features: ".+"$/m, `${language}: side menu label`);
        assert.match(text, /^ {4}experimental_features:\n {8}notice: ".+"\n {8}empty: ".+"/m, `${language}: page text`);
        for (const { id } of registry.EXPERIMENTAL_FEATURES) {
            // A feature that changes something beyond itself has a lead between the two (#614).
            const lead = registry.experimentalFeatureLeadKey(id) ? ' {16}lead: ".+"\\n' : "";
            assert.match(text, new RegExp(`^ {12}${id}:\\n {16}label: ".+"\\n${lead} {16}desc: ".+"`, "m"), `${language}: ${id}`);
        }
    }
});

// #355 and #388: the tray companion and Talk AI graduated. The saved phrases (#445), the proxy
// conversation (#1563) and the avatar link (#382) are the features on trial; the page keeps the VR
// panel too.
test("the saved phrases, the proxy conversation and the avatar link are listed and stay off until the user turns them on; the graduated features are not", async context => {
    const s = await load(context);
    assert.deepEqual(registry.EXPERIMENTAL_FEATURES, [{ id: "saved_phrases" }, { id: "talk_ai_proxy" }, { id: "avatar_parameters" }]);
    const list = inside(draw(s.runtime.render(s.module.ExperimentalFeatures, {})));
    const switches = children(list).filter(item => item.type === "switch");
    assert.deepEqual(switches.map(item => item.props.setting_id),
        ["experimental_features.saved_phrases", "experimental_features.talk_ai_proxy", "experimental_features.avatar_parameters"]);
    assert.equal(switches[0].props.label, "config_page.experimental_features.items.saved_phrases.label");
    assert.equal(switches[1].props.label, "config_page.experimental_features.items.talk_ai_proxy.label");
    assert.equal(switches[2].props.label, "config_page.experimental_features.items.avatar_parameters.label");
    assert.deepEqual(switches.map(item => item.props.variable.data), [false, false, false]);
    switches[0].props.toggleFunction();
    switches[2].props.toggleFunction();
    // Each switch asks for its own feature only; the core keeps the others as they are.
    assert.deepEqual(s.writes, [{ saved_phrases: true }, { avatar_parameters: true }]);
    const rows = flat(list).filter(node => typeof node.type === "function");
    assert.equal(rows.length, 1, "the VR panel");
    assert.equal(children(list).some(item => item.type === "page-pointer"), false, "off: no row to a feature's page");
});

// #382: the avatar link's parts and names are set under its switch, while it is on.
test("while the avatar link is on, its settings are under its switch", async context => {
    const s = await load(context);
    const features = [{ id: "avatar_parameters" }];
    const settings = (on: boolean) => children(s.render({ features, current: { state: "ok", data: { avatar_parameters: on } }, setValues: () => {} }))
        .find(item => item.type === "avatar-settings");
    assert.equal(settings(false), undefined, "off: nothing under the switch");
    assert.ok(settings(true));
    // Under its own switch only: another feature that is on does not get them.
    const others = children(s.render({ features: [{ id: "saved_phrases" }], current: { state: "ok", data: { saved_phrases: true } }, setValues: () => {} }));
    assert.equal(others.find(item => item.type === "avatar-settings"), undefined);
});

// #445: the saved phrases' page is in another group of the menu; while they are on, a row under
// their switch leads there.
test("while the saved phrases are on, a row under their switch opens their page", async context => {
    const s = await load(context);
    const features = [{ id: "saved_phrases" }];
    const pointer = (on: boolean) => children(s.render({ features, current: { state: "ok", data: { saved_phrases: on } }, setValues: () => {} }))
        .find(item => item.type === "page-pointer");
    assert.equal(pointer(false), undefined, "off: no page to open");
    const row = pointer(true);
    assert.ok(row);
    assert.deepEqual([row.props.label, row.props.description, row.props.tab],
        ["config_page.experimental_features.items.saved_phrases.page.label", "config_page.experimental_features.items.saved_phrases.page.desc", "saved_phrases"]);
    // Talk AI graduated (#388): its switch and its row are gone with it.
    const talk = children(s.render({ features: [{ id: "talk_ai" }], current: { state: "ok", data: { talk_ai: true } }, setValues: () => {} }));
    assert.equal(talk.some(item => item.type === "page-pointer"), false);
});

test("#554 (Q-05): the VR panel is listed with the features on trial and keeps its own saved switch", async context => {
    const s = await load(context);
    const tree = s.runtime.render(s.module.ExperimentalFeatures, {});
    const list = inside(draw(tree));
    const item = flat(list).find(node => typeof node.type === "function" && node.props.current === s.vrPanel);
    assert.ok(item, "the page lists the VR panel");
    const off = drawWith(s.runtime, item);
    const [toggle, ...rest] = flat(off);
    assert.equal(toggle.type, "switch");
    assert.equal(toggle.props.setting_id, "experimental_features.vr_panel");
    assert.equal(toggle.props.label, "config_page.experimental_features.items.vr_panel.label");
    // The value is the VR panel's own (OVERLAY_VR_PANEL): whoever had it on keeps it on.
    assert.equal(toggle.props.variable, s.vrPanel);
    assert.deepEqual(rest, [], "the launcher's reset shows only while the panel is on");
    toggle.props.toggleFunction();
    assert.deepEqual(s.vrPanelToggles, [true]);
    assert.deepEqual(s.writes, [], "the experimental features' dictionary is not written");

    s.vrPanel.data = true;
    const on = drawWith(s.runtime, item);
    const action = flat(on).find(node => node.type === "action");
    assert.ok(action);
    assert.equal(action.props.label, "config_page.experimental_features.items.vr_panel.reset_launcher.label");
    await action.props.onclickFunction();
    assert.deepEqual(s.sent, ["/run/vr_launcher_reset"]);

    // The VR page no longer carries the switch: it leads here.
    const vr = readFileSync(new URL("../vr/Vr.tsx", import.meta.url), "utf8");
    assert.doesNotMatch(vr, /IsEnabledOverlayVrPanel|vr_launcher_reset/);
    assert.match(vr, /<PagePointer [^>]*tab="experimental_features"/);
});

// #1537: the update channel is no longer on trial here; it is on the Updater page.
test("the update channel is not on this page", async context => {
    const s = await load(context);
    const rows = children(inside(draw(s.runtime.render(s.module.ExperimentalFeatures, {}))));
    assert.deepEqual(rows.filter(row => typeof row.type === "string" && row.type !== "heading").map(row => row.props.setting_id),
        ["experimental_features.saved_phrases", "experimental_features.talk_ai_proxy", "experimental_features.avatar_parameters"]);
    const source = readFileSync(new URL("./ExperimentalFeatures.tsx", import.meta.url), "utf8");
    assert.doesNotMatch(source, /ReleaseChannel|release_channel/);
});

test("the page is not empty while the VR panel is listed", async context => {
    const s = await load(context);
    const vrPanel = { current: { state: "ok", data: false }, toggle: () => {}, resetLauncher: () => {} };
    const list = s.render({ features: [], current: s.current, setValues: () => {}, vrPanel });
    assert.equal(children(list).some(item => item.props?.children === "config_page.experimental_features.empty"), false);
});

// #614: the features' descriptions are their labels' hints. A feature that changes something beyond
// itself keeps one sentence on screen (experimentalFeatureLeadKey): the saved phrases add a settings
// page (#445), the proxy conversation a section of the Talk AI page (#1564), and the avatar link
// needs an avatar made for it (#382). The graduated features' sentences went with them.
test("the features' descriptions are left to become hints; the saved phrases, the proxy conversation and the avatar link keep their sentence on screen", async context => {
    const real = await load(context);
    const phrases = "config_page.experimental_features.items.saved_phrases";
    const proxy = "config_page.experimental_features.items.talk_ai_proxy";
    const avatar = "config_page.experimental_features.items.avatar_parameters";
    const rows = children(inside(draw(real.runtime.render(real.module.ExperimentalFeatures, {})))).filter(item => item.type === "switch");
    assert.deepEqual(rows.map(row => [row.props.setting_id, row.props.lead, row.props.desc, row.props.keep_desc]),
        [["experimental_features.saved_phrases", `${phrases}.lead`, `${phrases}.desc`, undefined],
            ["experimental_features.talk_ai_proxy", `${proxy}.lead`, `${proxy}.desc`, undefined],
            ["experimental_features.avatar_parameters", `${avatar}.lead`, `${avatar}.desc`, undefined]]);
    const fake = await load(context, fakeRegistry);
    const others = children(fake.render({ features: FAKE_IDS.map(id => ({ id })), current: fake.current, setValues: () => {} }))
        .filter(item => item.type === "switch");
    assert.deepEqual(others.map(item => [typeof item.props.desc, item.props.lead, item.props.keep_desc]),
        [["string", undefined, undefined], ["string", undefined, undefined]]);
    for (const id of ["talk_ai", "tray_companion", ...FAKE_IDS]) assert.equal(registry.experimentalFeatureLeadKey(id), null, id);
    // The VR panel and its launcher's reset: descriptions, and no keep.
    const s = await load(context);
    const list = s.render({ features: [], current: s.current, setValues: () => {},
        vrPanel: { current: { state: "ok", data: true }, toggle: () => {}, resetLauncher: () => {} } });
    const drawn = children(list).filter(item => typeof item.type === "function").flatMap(item => { s.runtime.remount(); return [drawWith(s.runtime, item)].flatMap(node => node.type === "div" ? flat(node) : [node]); });
    assert.deepEqual(drawn.map(row => [row.props.setting_id, typeof row.props.desc, row.props.keep_desc]), [
        ["experimental_features.vr_panel", "string", undefined],
        ["experimental_features.vr_panel.reset_launcher", "string", undefined],
    ]);
});
