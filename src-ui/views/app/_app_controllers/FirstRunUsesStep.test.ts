import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, kitStandIns, loadModule, nodesIn } from "../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../logics/test/hookHarness.ts";
import { ui_configs } from "../../../logics/ui_configs.ts";
import * as languageNames from "../../../logics/common/languageNames.ts";
import * as usagePresets from "../../../logics/configs/usagePresets.ts";
import * as usesLogic from "../../../logics/setup/setupUses.ts";

// #1572: the first step of the first-run setup asks the UI language, where the app is used and what
// for. Each choice is saved as it is made; the display settings are applied only when ticked.

const ok = (data: unknown) => ({ state: "ok", data });

interface Values { language: string; presets: string[] | null; environment: string | null; desktop: boolean; smallLog: boolean; scaling: number }

async function setup(context: TestContext, values: Partial<Values> = {}) {
    const v: Values = { language: "en", presets: ["translation"], environment: "both", desktop: false, smallLog: false, scaling: 100, ...values };
    const calls: unknown[][] = [];
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const { FirstRunUsesStep } = await loadModule<typeof import("./FirstRunUsesStep.tsx")>(new URL("./FirstRunUsesStep.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, vars?: object) => vars ? `${key} ${JSON.stringify(vars)}` : key, i18n: { language: v.language } }) },
        "@ui_configs": { ui_configs },
        "@logics_configs": {
            useAppearance: () => ({ currentUiLanguage: ok(v.language), setUiLanguage: (id: string) => calls.push(["language", id]),
                currentUiScaling: ok(v.scaling), setUiScaling: (value: number) => { calls.push(["scaling", value]); return true; } }),
            useUsagePresets: () => ({ currentUsagePresets: ok(v.presets), setUsagePresets: (value: unknown) => calls.push(["presets", value]) }),
            useUsageEnvironment: () => ({ currentUsageEnvironment: ok(v.environment), setUsageEnvironment: (value: unknown) => calls.push(["environment", value]) }),
            useVr: () => ({ currentIsEnabledOverlayDesktop: ok(v.desktop), currentIsEnabledOverlaySmallLog: ok(v.smallLog),
                currentOverlayDesktopSettings: ok({ position: "bottom", font_size: 28, display_duration: 6, opacity: 0.6 }),
                toggleIsEnabledOverlayDesktop: () => calls.push(["desktop captions"]), toggleIsEnabledOverlaySmallLog: () => calls.push(["vr captions"]),
                setOverlayDesktopSettings: (value: unknown) => calls.push(["desktop look", value]) }),
        },
        "@logics_common": { useWindow: () => ({ asyncUpdateBreakPoint: () => calls.push(["break point"]) }) },
        "../../../logics/common/languageNames.ts": languageNames,
        "../../../logics/configs/usagePresets.ts": usagePresets,
        "../../../logics/setup/setupUses.ts": usesLogic,
        "astarot-segal": kitStandIns,
    });
    const done: string[] = [];
    const render = () => runtime.render(FirstRunUsesStep, { onLater: () => done.push("later"), onNext: () => done.push("next") });
    const inputs = (tree: unknown, attribute: string) => nodesIn(tree).filter(node => node.type === "input" && node.props[attribute] !== undefined);
    const button = (tree: unknown, label: string) => nodesIn(tree).find(node => node.type === kitStandIns.Button && [node.props.children].flat().includes(label));
    return { render, inputs, button, calls, done, v };
}

test("it asks the UI language, where and what for, and saves each choice as it is made", async context => {
    const s = await setup(context);
    const tree = s.render();
    // The language's question is in both languages, so it is found whatever the UI's language.
    assert.ok(nodesIn(tree).some(node => node.type === "legend" && node.props.children === "UI Language / 言語"));
    const languages = s.inputs(tree, "data-setup-language");
    assert.deepEqual(languages.map(node => [node.props["data-setup-language"], node.props.checked]), [["en", true], ["ja", false]]);
    languages[1].props.onChange();
    const places = s.inputs(tree, "data-setup-environment");
    assert.deepEqual(places.map(node => [node.props["data-setup-environment"], node.props.checked]), [["vr", false], ["desktop", false], ["both", true]]);
    places[1].props.onChange();
    const uses = s.inputs(tree, "data-setup-use");
    assert.deepEqual(uses.map(node => [node.props["data-setup-use"], node.props.checked, node.props.disabled]),
        [["translation", true, true], ["nonverbal", false, false], ["voice_changer", false, false], ["accessibility", false, false], ["all", false, false]]);
    uses[1].props.onChange();
    // The uses are changed against the list as it was read (AR-07).
    assert.deepEqual(s.calls, [["language", "ja"], ["environment", "desktop"], ["presets", { value: ["translation", "nonverbal"], expected: ["translation"] }]]);
    // Each use is named by its name alone, and its line, on screen under it, is its description.
    for (const use of uses.slice(0, 4)) {
        const name = nodesIn(tree).find(node => node.props?.id === use.props["aria-labelledby"]);
        assert.equal(name?.props.children, `config_page.usage_presets.items.${use.props["data-setup-use"]}.label`);
    }
    // Each use says what it is for on screen, under its name.
    const lines = nodesIn(tree).filter(node => typeof node.props?.id === "string" && uses.some(use => use.props["aria-describedby"] === node.props.id));
    assert.equal(lines.length, 4);
    assert.ok(lines.every(line => !line.props.hidden));
});

test("Show everything is one quiet choice that comes and goes with the specific uses", async context => {
    const s = await setup(context);
    s.inputs(s.render(), "data-setup-use").find(node => node.props["data-setup-use"] === "all")?.props.onChange();
    assert.deepEqual(s.calls.at(-1), ["presets", { value: ["all"], expected: ["translation"] }]);
    const all = await setup(context, { presets: ["all"] });
    const uses = all.inputs(all.render(), "data-setup-use");
    assert.deepEqual(uses.map(node => node.props.checked), [false, false, false, false, true]);
    uses[4].props.onChange();
    assert.deepEqual(all.calls.at(-1), ["presets", { value: ["translation"], expected: ["all"] }], "unticked, the default use");
    uses[2].props.onChange();
    assert.deepEqual(all.calls.at(-1), ["presets", { value: ["voice_changer"], expected: ["all"] }]);
});

test("the display settings are offered behind one checkbox and applied by Next only when ticked", async context => {
    // Not ticked: Next applies nothing.
    let s = await setup(context, { environment: "desktop", presets: ["accessibility"] });
    let tree = s.render();
    const offer = nodesIn(tree).find(node => node.props?.["data-setup-display-defaults"]);
    assert.ok(offer);
    assert.equal(offer.props.checked, false, "never ticked for the user");
    s.button(tree, "first_run_setup.uses.next")?.props.onClick();
    assert.deepEqual([s.calls, s.done], [[], ["next"]]);
    // Ticked: what it says, then Next.
    s = await setup(context, { environment: "desktop", presets: ["accessibility"] });
    tree = s.render();
    nodesIn(tree).find(node => node.props?.["data-setup-display-defaults"])?.props.onChange({ target: { checked: true } });
    tree = s.render();
    s.button(tree, "first_run_setup.uses.next")?.props.onClick();
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.deepEqual(s.calls, [["desktop captions"], ["desktop look", { position: null, font_size: 36, display_duration: null, opacity: 0.8 }],
        ["scaling", 120], ["break point"]]);
    assert.deepEqual(s.done, ["next"]);
    // Nothing to offer: no checkbox.
    const none = await setup(context, { environment: "vr", smallLog: true });
    assert.equal(nodesIn(none.render()).find(node => node.props?.["data-setup-display-defaults"]), undefined);
    // Later leaves everything as it is.
    const later = await setup(context);
    later.button(later.render(), "first_run_setup.later")?.props.onClick();
    assert.deepEqual([later.calls, later.done], [[], ["later"]]);
});

test("nothing is offered to pick while the uses are not known", async context => {
    const s = await setup(context, { presets: null, environment: null });
    const tree = s.render();
    assert.ok(s.inputs(tree, "data-setup-use").every((node: TreeNode) => node.props.disabled));
    assert.equal(s.inputs(tree, "data-setup-environment").find(node => node.props.checked)?.props["data-setup-environment"], "both");
});
