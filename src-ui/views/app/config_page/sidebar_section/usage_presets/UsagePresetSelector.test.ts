import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, find, findIn, nodesIn } from "../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../logics/test/hookHarness.ts";
import * as usagePresets from "../../../../../logics/configs/usagePresets.ts";

type Predicate = (node: TreeNode) => boolean;
const all = (tree: unknown, predicate: Predicate) => nodesIn(tree).filter(predicate);
const box = (boxes: TreeNode[], name: string) => {
    const found = boxes.find(node => node.props["data-usage-preset"] === name);
    assert.ok(found);
    return found;
};
const checkboxes = (tree: unknown) => all(tree, node => node.type === "input" && node.props.type === "checkbox");
const radios = (tree: unknown) => all(tree, node => node.type === "input" && node.props.type === "radio");

const Tooltip = ({ children }: { title?: unknown; placement?: string; bare?: boolean; children?: unknown }) => children;

const setup = async (data: unknown, state = "ok", environment: { data: unknown; state: string } = { data: "both", state: "ok" }) => {
    const runtime = hooks(), writes: unknown[] = [], places: unknown[] = [];
    const current = { data, state };
    const module = await loadModule<typeof import("./UsagePresetSelector.tsx")>(new URL("./UsagePresetSelector.tsx", import.meta.url), runtime, {
        "@logics_configs": {
            useUsagePresets: () => ({ currentUsagePresets: current, setUsagePresets: (value: unknown) => { writes.push(value); } }),
            useUsageEnvironment: () => ({ currentUsageEnvironment: environment, setUsageEnvironment: (value: unknown) => { places.push(value); } }),
        },
        "../../../../../logics/configs/usagePresets.ts": usagePresets,
        "astarot-segal": { Tooltip },
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key }) },
    });
    const render = (props: { isCompact: boolean } = { isCompact: false }) => runtime.render(module.UsagePresetSelector, props);
    const open = () => {
        findIn(render(), node => node.type === "button").props.onClick();
        return render();
    };
    return { runtime, render, open, writes, places, current };
};

test("the button names where and what for, and opens the two lists under it", async () => {
    const s = await setup(["translation", "voice_changer"], "ok", { data: "vr", state: "ok" });
    let tree = s.render();
    const button = findIn(tree, node => node.type === "button");
    assert.equal(button.props["aria-expanded"], false);
    assert.equal(button.props.disabled, false, "the uses are known");
    assert.match(button.props["aria-label"], /button_label/);
    // Both axes on one line (#1570, ★2): the environment, then the purposes.
    assert.match(button.props["aria-label"], /usage_presets\.summary.*environments\.vr\.label.*translation\.label.*voice_changer\.label/);
    assert.equal(find(tree, node => node.type === "fieldset"), null, "closed until pressed");
    tree = s.open();
    assert.equal(findIn(tree, node => node.type === "button").props["aria-expanded"], true);
    // Where comes first, then what for, each a fieldset with a name in sight.
    const sets = all(tree, node => node.type === "fieldset");
    assert.deepEqual(sets.map(set => findIn(set, node => node.type === "legend").props.children),
        ["config_page.usage_presets.environment_title", "config_page.usage_presets.purpose_title"]);
    assert.deepEqual(radios(tree).map(item => [item.props["data-usage-environment"], item.props.checked]),
        [["vr", true], ["desktop", false], ["both", false]]);
    const boxes = checkboxes(tree);
    assert.deepEqual(boxes.map(item => [item.props["data-usage-preset"], item.props.checked]),
        [["translation", true], ["nonverbal", false], ["voice_changer", true], ["accessibility", false], ["all", false]]);
    // Picking one adds it; the value keeps the table's order. Each change names the list it was made
    // against, so the core keeps a list another window changed meanwhile (AR-07).
    box(boxes, "nonverbal").props.onChange();
    assert.deepEqual(s.writes, [{ value: ["translation", "nonverbal", "voice_changer"], expected: ["translation", "voice_changer"] }]);
    box(boxes, "translation").props.onChange();
    assert.deepEqual(s.writes.at(-1), { value: ["voice_changer"], expected: ["translation", "voice_changer"] });
});

test("one environment is chosen at a time, and choosing it writes only the environment", async () => {
    const s = await setup(["translation"]);
    const tree = s.open();
    const choices = radios(tree);
    // One group: the same name on the three.
    assert.equal(new Set(choices.map(item => item.props.name)).size, 1);
    assert.deepEqual(choices.map(item => item.props.checked), [false, false, true], "both until chosen");
    choices.find(item => item.props["data-usage-environment"] === "desktop")?.props.onChange();
    assert.deepEqual([s.places, s.writes], [["desktop"], []], "the purposes are not written");
});

test("an environment not known yet counts as both, and while one is saved the choices wait", async () => {
    for (const data of [null, "a_later_one"]) {
        const s = await setup(["translation"], "ok", { data, state: "ok" });
        assert.match(findIn(s.render(), node => node.type === "button").props["aria-label"], /environments\.both\.label/, String(data));
        assert.equal(radios(s.open()).find(item => item.props.checked)?.props["data-usage-environment"], "both", String(data));
    }
    const s = await setup(["translation"], "ok", { data: "vr", state: "pending" });
    const tree = s.open();
    assert.ok(radios(tree).every(item => item.props.disabled));
    assert.ok(checkboxes(tree).some(item => !item.props.disabled), "the purposes do not wait for it");
});

test("the last use picked cannot be unpicked, and nothing is offered before the uses are known", async () => {
    const s = await setup(["translation"]);
    const boxes = checkboxes(s.open());
    assert.equal(box(boxes, "translation").props.disabled, true);
    assert.equal(box(boxes, "all").props.disabled, false);

    const unknown = await setup(null);
    const button = findIn(unknown.render(), node => node.type === "button");
    assert.equal(button.props.disabled, true);
    assert.match(button.props["aria-label"], /common\.loading/);
});

test("while a pick is saved the boxes wait, and the icon rail closes the list", async () => {
    const s = await setup(["translation", "voice_changer"], "pending");
    assert.ok(checkboxes(s.open()).every(item => item.props.disabled));
    const compact = s.render({ isCompact: true });
    assert.equal(find(compact, node => node.type === "fieldset"), null);
});

test("show-all and specific use cases are mutually exclusive in checks, writes, and header summary (#1107)", async () => {
    // Starting in show-all mode: only "all" is checked and the summary names only "all".
    const allMode = await setup(["all"]);
    const allButton = findIn(allMode.render(), node => node.type === "button");
    assert.match(allButton.props["aria-label"], /all\.label/);
    assert.doesNotMatch(allButton.props["aria-label"], /translation\.label/);
    const allBoxes = checkboxes(allMode.open());
    assert.deepEqual(allBoxes.map(item => [item.props["data-usage-preset"], item.props.checked]),
        [["translation", false], ["nonverbal", false], ["voice_changer", false], ["accessibility", false], ["all", true]]);
    assert.equal(box(allBoxes, "all").props.disabled, true);
    // Picking a specific use leaves show-all mode instead of checking both.
    box(allBoxes, "translation").props.onChange();
    assert.deepEqual(allMode.writes, [{ value: ["translation"], expected: ["all"] }]);

    // Picking show-all from specific uses clears every specific use.
    const specificMode = await setup(["translation", "voice_changer"]);
    box(checkboxes(specificMode.open()), "all").props.onChange();
    assert.deepEqual(specificMode.writes, [{ value: ["all"], expected: ["translation", "voice_changer"] }]);

    // A previously saved mixed value shows only show-all checked and in the header summary.
    const mixed = await setup(["translation", "all"]);
    const mixedButton = findIn(mixed.render(), node => node.type === "button");
    assert.match(mixedButton.props["aria-label"], /all\.label/);
    assert.doesNotMatch(mixedButton.props["aria-label"], /translation\.label/);
    const mixedBoxes = checkboxes(mixed.open());
    assert.deepEqual(mixedBoxes.map(item => [item.props["data-usage-preset"], item.props.checked]),
        [["translation", false], ["nonverbal", false], ["voice_changer", false], ["accessibility", false], ["all", true]]);
    box(mixedBoxes, "translation").props.onChange();
    // The change is made against the saved list as it was read, not as it is shown.
    assert.deepEqual(mixed.writes, [{ value: ["translation"], expected: ["translation", "all"] }]);
});

test("explanations move to right-side tooltips and remain accessible descriptions without always-visible copy (#1106)", async () => {
    const s = await setup(["translation"]);
    const tree = s.open();
    // No always-visible introductory paragraph inside the list.
    assert.equal(find(tree, node => node.type === "p"), null);
    // The toggle button, every environment and every preset carry their explanation in a right-side bare Tooltip.
    const tooltips = all(tree, node => node.type === Tooltip);
    assert.deepEqual(
        tooltips.map(node => [node.props.bare, node.props.placement, node.props.title]),
        [
            [true, "right", "config_page.usage_presets.help"],
            ...usagePresets.USAGE_ENVIRONMENTS.map(id => [true, "right", usagePresets.usageEnvironmentDescKey(id)]),
            ...usagePresets.USAGE_PRESETS.map(({ id }) => [true, "right", usagePresets.usagePresetDescKey(id)]),
        ],
    );
    // Screen readers still receive the help text and each description via aria-describedby.
    const button = findIn(tree, node => node.type === "button");
    for (const fieldset of all(tree, node => node.type === "fieldset")) assert.equal(button.props["aria-describedby"], fieldset.props["aria-describedby"]);
    const helpNode = findIn(tree, node => node.props.id === button.props["aria-describedby"]);
    assert.equal(helpNode.props.className, "visuallyHidden");
    assert.equal(helpNode.props.children, "config_page.usage_presets.help");
    for (const input of [...radios(tree), ...checkboxes(tree)]) {
        const descNode = findIn(tree, node => node.props.id === input.props["aria-describedby"]);
        assert.equal(descNode.props.className, "visuallyHidden");
        const id = input.props["data-usage-preset"] ?? input.props["data-usage-environment"];
        assert.equal(descNode.props.children, input.props.type === "radio" ? usagePresets.usageEnvironmentDescKey(id) : usagePresets.usagePresetDescKey(id));
    }
    // Labels contain only the name (never the description text).
    for (const label of all(tree, node => node.type === "label")) {
        const texts = all(label, node => typeof node.props.children === "string").map(node => node.props.children);
        assert.equal(texts.length, 1);
        assert.match(texts[0], /\.label$/);
    }
    // The icon rail has neither the help tooltip nor a native title (D-21): the rail widens as soon
    // as the pointer or the focus reaches it. The button is still named by its words.
    const compact = s.render({ isCompact: true });
    const compactButton = findIn(compact, node => node.type === "button");
    assert.deepEqual([findIn(compact, node => node.type === Tooltip).props.title, compactButton.props.title],
        [undefined, undefined]);
    assert.match(compactButton.props["aria-label"], /button_label/);
});

test("every environment has a name and a description in both languages, and the summary takes both axes", async () => {
    const { readLocale, localeAt } = await import("../../../../../logics/test/locales.ts");
    for (const language of ["en", "ja"]) {
        const strings = readLocale(language);
        for (const id of usagePresets.USAGE_ENVIRONMENTS) {
            assert.equal(typeof localeAt(strings, usagePresets.usageEnvironmentLabelKey(id)), "string", `${language}: ${id}`);
            assert.equal(typeof localeAt(strings, usagePresets.usageEnvironmentDescKey(id)), "string", `${language}: ${id}`);
        }
        const summary = localeAt(strings, "config_page.usage_presets.summary");
        assert.ok(typeof summary === "string" && summary.includes("{{environment}}") && summary.includes("{{names}}"), language);
    }
});
