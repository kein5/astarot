import assert from "node:assert/strict";
import { test } from "vitest";
import { componentName, drawWith, hooks, loadModule, treeNode } from "../../../../logics/test/hookHarness.ts";
import type { HookRuntime, TreeNode } from "../../../../logics/test/hookHarness.ts";

type MainSectionModule = typeof import("./MainSection.tsx");
type Opened = { your_language: boolean; target_language: boolean; target_key: string };
type Language = { language: string; country: string };

// The parts the section lays out: stand-ins named for each.
const TopBar = () => null, IoFlowPanel = () => null, MessageContainer = () => null, LanguageSelector = () => null;

// The main section with the language selector opened as `opened` says, on preset tab 1, the second
// target language of that tab on or off. What the section asks of the selector's atom and of the
// language settings is kept.
async function section(opened: Opened, { secondTarget = false, canChange = true } = {}) {
    const runtime = hooks();
    const state = {
        opened, canChange, preset: "1",
        yours: { "1": { "1": { language: "Japanese", country: "Japan", enable: true } } },
        targets: { "1": { "1": { language: "English", country: "United States", enable: true },
            "2": { language: "Korean", country: "South Korea", enable: secondTarget } } },
    };
    const updates: Opened[] = [], yoursSet: Language[] = [], targetsSet: (Language & { target_key: string })[] = [];
    const { MainSection } = await loadModule<MainSectionModule>(new URL("./MainSection.tsx", import.meta.url), runtime, {
        "./top_bar/TopBar": { TopBar },
        "./io_flow_panel/IoFlowPanel": { IoFlowPanel },
        "./message_container/MessageContainer": { MessageContainer },
        "./language_selector/LanguageSelector": { LanguageSelector },
        "@store": { useStore_IsOpenedLanguageSelector: () => ({ currentIsOpenedLanguageSelector: { data: state.opened },
            updateIsOpenedLanguageSelector: (value: Opened) => { updates.push(value); } }) },
        "@logics_main": { useLanguageSettings: () => ({
            canChangeLanguageSettings: () => state.canChange,
            currentSelectedPresetTabNumber: { data: state.preset },
            currentSelectedYourLanguages: { data: state.yours },
            setSelectedYourLanguages: (value: Language) => { yoursSet.push(value); },
            currentSelectedTargetLanguages: { data: state.targets },
            setSelectedTargetLanguages: (value: Language & { target_key: string }) => { targetsSet.push(value); },
        }) },
    });
    const tree: TreeNode = MainSection();
    const children: TreeNode[] = tree.props.children;
    const handler = children[3];
    return { tree, children, handler, runtime, state, updates, yoursSet, targetsSet };
}

// The selector's part as the section draws it, on the test's runtime.
const drawSelector = (runtime: HookRuntime, handler: TreeNode) => treeNode(drawWith(runtime, handler));

test("the main section lays out the top bar, the input and output strip, the conversation and the language selector, in that order", async () => {
    const { tree, children } = await section({ your_language: false, target_language: false, target_key: "1" });
    assert.deepEqual([tree.type, tree.props.className], ["div", "container"]);
    assert.deepEqual(children.map(child => child.type).slice(0, 3), [TopBar, IoFlowPanel, MessageContainer]);
    assert.equal(componentName(children[3]), "HandleLanguageSelector");
});

test("with neither side open the language selector draws nothing", async () => {
    const { handler, runtime } = await section({ your_language: false, target_language: false, target_key: "1" });
    assert.equal(drawSelector(runtime, handler), null);
});

test("the language selector closes when the preset tab or a chosen language changes, and not on every render", async () => {
    const { handler, runtime, state, updates } = await section({ your_language: true, target_language: false, target_key: "2" });
    const closed = { your_language: false, target_language: false, target_key: "1" };
    drawSelector(runtime, handler);
    assert.deepEqual(updates, [closed]);
    drawSelector(runtime, handler);
    assert.equal(updates.length, 1);
    state.preset = "2";
    drawSelector(runtime, handler);
    assert.equal(updates.length, 2);
    state.yours = { ...state.yours };
    drawSelector(runtime, handler);
    assert.equal(updates.length, 3);
    state.targets = { ...state.targets };
    drawSelector(runtime, handler);
    assert.deepEqual(updates, [closed, closed, closed, closed]);
});

test("your language's selector says what it is for, and a pick closes it and sets your language", async () => {
    const { handler, runtime, updates, yoursSet, targetsSet } = await section({ your_language: true, target_language: false, target_key: "2" });
    const selector = drawSelector(runtime, handler);
    assert.ok(selector);
    assert.equal(selector.type, LanguageSelector);
    assert.deepEqual([selector.props.title, selector.props.hint],
        ["main_page.language_selector.title_your_language", "main_page.your_language_hint"]);
    updates.length = 0;
    const picked = { language: "French", country: "France" };
    selector.props.onClickFunction(picked);
    // The slot it was opened for stays as it was.
    assert.deepEqual(updates, [{ your_language: false, target_language: false, target_key: "2" }]);
    assert.deepEqual([yoursSet, targetsSet], [[picked], []]);
});

test("a target language's selector names its slot only while the second target language is on", async () => {
    const one = await section({ your_language: false, target_language: true, target_key: "2" });
    const single = drawSelector(one.runtime, one.handler);
    assert.ok(single);
    assert.deepEqual([single.props.title, single.props.hint],
        ["main_page.language_selector.title_target_language", "main_page.target_language_hint"]);
    const two = await section({ your_language: false, target_language: true, target_key: "2" }, { secondTarget: true });
    assert.equal(drawSelector(two.runtime, two.handler)?.props.title, "main_page.language_selector.title_target_language (2)");
});

test("a pick in a target language's selector closes it and sets the language of the slot it was opened for", async () => {
    const { handler, runtime, updates, yoursSet, targetsSet } = await section({ your_language: false, target_language: true, target_key: "3" });
    const selector = drawSelector(runtime, handler);
    assert.ok(selector);
    updates.length = 0;
    selector.props.onClickFunction({ language: "German", country: "Germany" });
    assert.deepEqual(updates, [{ your_language: false, target_language: false, target_key: "3" }]);
    assert.deepEqual([yoursSet, targetsSet], [[], [{ language: "German", country: "Germany", target_key: "3" }]]);
});

test("while the languages cannot change, a pick in either selector changes nothing and the selector stays open", async () => {
    for (const opened of [{ your_language: true, target_language: false, target_key: "1" }, { your_language: false, target_language: true, target_key: "2" }]) {
        const { handler, runtime, updates, yoursSet, targetsSet } = await section(opened, { canChange: false });
        const selector = drawSelector(runtime, handler);
        assert.ok(selector);
        updates.length = 0;
        selector.props.onClickFunction({ language: "German", country: "Germany" });
        assert.deepEqual([updates, yoursSet, targetsSet], [[], [], []]);
    }
});
