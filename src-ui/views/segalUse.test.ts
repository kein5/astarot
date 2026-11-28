import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "vitest";
import { hooks, loadModule } from "../logics/test/hookHarness.ts";

// How the app uses Segal, its kit (packages/segal, imported as astarot-segal): the rules that hold
// the app's files and the kit's together. The kit's own rules are its tests
// (packages/segal/src/kit.test.ts and the others beside it).
const segal = new URL("../../packages/segal/src/", import.meta.url);
const readSegal = (name: string) => readFileSync(new URL(name, segal), "utf8");
const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("where the engine draws the list itself, the kit's select opens it in the forms' look", () => {
    // Decided on 2026-11-25: on WebView2 (base-select) every kit Select opens the list as the
    // settings forms' selects did, and wraps a long value.
    const css = readSegal("Field.css.ts");
    const forms = read("./app/config_page/setting_section/setting_box/advanced_settings/VoiceSettings.css.ts");
    // The list, its motion, its rows and the chosen row carry the forms' values.
    // The block a rule gives under base-select, its braces matched (a template's ${} included).
    const body = (text: string, rule: string) => {
        const at = text.indexOf(rule);
        assert.notEqual(at, -1, rule);
        const open = text.indexOf("{", text.indexOf("[BASE_SELECT]:", at));
        let depth = 0, end = open;
        do { depth += text[end] === "{" ? 1 : text[end] === "}" ? -1 : 0; end += 1; } while (depth > 0);
        return text.slice(open, end).replace(/\s+/g, " ");
    };
    // A rule of the kit's file as written there, where ${select} is the select's selector.
    const sel = ["$", "{select}"].join("");
    const kitRule = (rest: string) => `globalStyle(\`${sel}${rest}`;
    for (const [kit, form] of [[kitRule("::picker(select)`, {"), 'globalStyle(inForm("select::picker(select)"), {'],
        [kitRule(" option`,"), 'globalStyle(inForm("option"),'],
        [kitRule(` option:hover, ${sel} option:focus-visible\``), 'globalStyle(inForm("option:hover", "option:focus-visible")'],
        [kitRule(" option:checked`"), 'globalStyle(inForm("option:checked")'],
        [kitRule(" option::checkmark`"), 'globalStyle(inForm("option::checkmark")']]) {
        assert.equal(body(css, kit), body(forms, form), kit);
    }
    assert.match(body(css, kitRule("::picker(select)`, {")), /positionTryOrder: "normal",/);
    // The forms' own rules, for the selects that are still theirs, leave the kit's select alone.
    assert.match(forms, /globalStyle\(inForm\("select:open::picker\(select\)"\), \{\s*"@supports": \{ \[BASE_SELECT\]: \{ "@starting-style"/);
    assert.doesNotMatch(forms, /`\$\{container\} select/);
});

test("the gallery is served by the dev server only", () => {
    assert.doesNotMatch(read("../../vite.config.js"), /kit-lab/);
    assert.match(read("../kit-lab.html"), /views\/kit_lab\/index\.tsx/);
});

test("the kit's popovers lie under the app's tooltips", () => {
    // A panel lies over every layer the screens draw (the rail opened over the conversation is 40)
    // and under the tooltips (1500).
    assert.match(readSegal("Popover.css.ts"), /zIndex: 1000,/);
    assert.match(read("./common_components/tooltip/Tooltip.css.ts"), /zIndex: 1500,/);
});

// #1378: Motion moves the kit's surfaces, and the screens take its motion from the kit. A screen
// that imported Motion would skip the kit's reduced-motion rule (packages/segal/src/motion.ts).
test("no screen imports Motion: the screens take their motion from the kit", () => {
    const sources = (directory: URL): URL[] => readdirSync(directory, { withFileTypes: true }).flatMap(entry =>
        entry.isDirectory() ? sources(new URL(`${entry.name}/`, directory))
            : /\.(ts|tsx|js|jsx)$/.test(entry.name) ? [new URL(entry.name, directory)] : []);
    const root = new URL("../", import.meta.url);
    const importing = sources(root).filter(file => /from\s+["'](motion|framer-motion|motion-dom|motion-utils)(\/[^"']*)?["']|import\(\s*["'](motion|framer-motion)/
        .test(readFileSync(file, "utf8"))).map(file => file.pathname.slice(root.pathname.length));
    assert.deepEqual(importing, []);
});

test("the kit moves things with variables.css's motion tokens", async () => {
    const motion = await loadModule<typeof import("../../packages/segal/src/motion.ts")>(new URL("motion.ts", segal), hooks(),
        { "motion/mini": { animate: () => ({}) } });
    const css = read("./app/_index_css/variables.css");
    assert.match(css, /--vox_motion_fast: 120ms;/);
    assert.match(css, /--vox_motion: 220ms;/);
    assert.match(css, /--vox_ease: cubic-bezier\(\.2, 0, 0, 1\);/);
    assert.deepEqual([motion.MOTION_FAST, motion.MOTION, [...motion.EASE]], [0.12, 0.22, [0.2, 0, 0, 1]]);
});

test("the settings window's pages fade in when they are first drawn", () => {
    const settings = read("./settings_window/SettingsWindowApp.tsx");
    assert.match(settings, /useAppear\(pages, drawn\.current, "window"\);/);
    assert.match(settings, /<div ref=\{pages\} className=\{styles\.pages_wrapper\} inert=\{disconnected\}>/);
});
