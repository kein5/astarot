import assert from "node:assert/strict";
import { test } from "vitest";
import { readFileSync } from "node:fs";
import { hooks, loadModule, find, fieldOf, treeNode } from "../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../logics/test/hookHarness.ts";
import * as languageNames from "../../../../../logics/common/languageNames.ts";
import { styleOf } from "../../../../../logics/test/styleSource.ts";

interface Entry {
    language: string;
    country: string;
    enable: boolean;
}
interface ReadoutSetup {
    ui?: string;
    yours?: Entry | null;
    targets?: Record<number, Entry> | null;
    preset?: string;
}

const entry = (language: string, country: string, enable = true): Entry => ({ language, country, enable });
const t = (key: string, options?: { from: string; to: string }) => options ? `${options.from} → ${options.to}` : key;

// node?.props?.[key], for a rendered node of any kind.
const propOf = (node: unknown, key: string): unknown => fieldOf(node, "props", key);

async function setup({ ui = "ja", yours = entry("Japanese", "Japan"), targets = { 1: entry("English", "United States"), 2: entry("Korean", "South Korea", false), 3: entry("French", "France", false) }, preset = "1" }: ReadoutSetup = {}) {
    const runtime = hooks(), toggled: boolean[] = [];
    const { LanguageReadout } = await loadModule<typeof import("./LanguageReadout.tsx")>(new URL("./LanguageReadout.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t, i18n: { language: ui } }) },
        "../../../../../logics/common/languageNames.ts": languageNames,
        "@logics_main": {
            useIsMainPageCompactMode: () => ({ toggleIsMainPageCompactMode: () => toggled.push(true) }),
            useLanguageSettings: () => ({ currentSelectedPresetTabNumber: { data: preset },
                currentSelectedYourLanguages: { data: yours && { 1: { 1: yours }, 2: { 1: entry("English", "United States") } } },
                currentSelectedTargetLanguages: { data: targets && { 1: targets, 2: { 1: entry("Japanese", "Japan") } } } }),
        },
    });
    // The readout is drawn inside its tooltip, an element named "tooltip" that keeps the bubble's
    // words in `title` (hookHarness); nothing is drawn before the languages arrive.
    const drawn = runtime.render(LanguageReadout);
    return { tip: drawn, button: drawn ? treeNode(drawn.props.children) : null, toggled };
}
const names = (button: TreeNode | null) => {
    assert.ok(button);
    return button.props.children.filter((child: unknown) => propOf(child, "className") === "name").map((child: unknown) => propOf(child, "children"));
};

test("the icon rail shows your language and the other side's, in the UI language", async () => {
    const s = await setup();
    assert.deepEqual(names(s.button), ["日本語", "英語"]);
    assert.ok(s.button);
    assert.ok(s.tip);
    // The rail cuts long names short: the pair in full is the tooltip, beside the rail.
    assert.deepEqual([s.tip.type, s.tip.props.title, s.tip.props.placement], ["tooltip", "日本語 → 英語", "right"]);
    assert.equal(s.button.props.title, undefined);
    assert.equal(s.button.props["aria-label"], "main_page.language_settings: 日本語 → 英語");
    assert.equal(find(s.button, node => node.props?.className === "more"), null);
    assert.deepEqual(names((await setup({ ui: "en" })).button), ["Japanese", "English"]);
});

test("more languages on the other side are counted, and disabled ones are not", async () => {
    const s = await setup({ targets: { 1: entry("English", "United States"), 2: entry("Korean", "South Korea"), 3: entry("French", "France", false) } });
    assert.deepEqual(names(s.button), ["日本語", "英語"]);
    const more = find(s.button, node => node.props?.className === "more");
    assert.ok(more);
    assert.equal(more.props.children.join(""), "+1");
    assert.ok(s.tip);
    assert.equal(s.tip.props.title, "日本語 → 英語 +1");
});

test("it follows the selected preset and opens the rail when pressed", async () => {
    const s = await setup({ preset: "2" });
    assert.deepEqual(names(s.button), ["英語", "日本語"]);
    assert.ok(s.button);
    s.button.props.onClick();
    assert.deepEqual(s.toggled, [true]);
    assert.equal(s.button.props.type, "button");
});

test("before the languages arrive nothing is drawn", async () => {
    assert.equal((await setup({ yours: null })).button, null);
    assert.equal((await setup({ targets: null })).button, null);
    assert.equal((await setup({ targets: { 1: entry("English", "United States", false) } })).button, null);
});

test("long names end in an ellipsis; on is tinted and named in the rail", () => {
    const css = readFileSync(new URL("./LanguageReadout.css.ts", import.meta.url), "utf8");
    assert.match(styleOf(css, "name"), /textOverflow: "ellipsis",\s*whiteSpace: "nowrap",/);
    const switches = readFileSync(new URL("../main_function_switch/MainFunctionSwitch.css.ts", import.meta.url), "utf8");
    assert.match(switches, /\[`&\.\$\{is_active\}`\]: \{ backgroundColor: vars\.vox_highlight_tint \}/);
    assert.match(switches, /\[`&\.\$\{is_active\}:not\(\.\$\{is_pending\}\)`\]: \{ color: vars\.vox_state_active \}/);
    const jsx = readFileSync(new URL("../main_function_switch/MainFunctionSwitch.tsx", import.meta.url), "utf8");
    // The icon rail's tooltip names the switch when nothing else is to be said; a switch that is off
    // adds under those words what turning it on would add (#1925).
    assert.match(jsx, /const words = blockedTitle \?\? \(unavailableTitle \|\| null\) \?\? statusText \?\? \(currentIsMainPageCompactMode\.data \? switchLabel : undefined\);/);
    assert.match(jsx, /const tooltip = outlook \? forecastTooltip\(words, outlook\) : words;/);
    assert.match(jsx, /<Tooltip bare placement="right" title=\{tooltip\} inSight=\{/);
});

test("before the languages arrive the store's slots are empty, and the rail shows no pair", async () => {
    // The store's first value: each slot there, with no language yet (initialLanguages).
    const empty = entry("", "");
    assert.equal((await setup({ yours: empty, targets: { 1: empty } })).tip, null);
    // One side known is not a pair either.
    assert.equal((await setup({ yours: entry("Japanese", "Japan"), targets: { 1: empty } })).tip, null);
});
