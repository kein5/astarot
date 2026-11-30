import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, stubGlobals, windowState } from "../logics/test/hookHarness.ts";

// Every window that follows the theme puts the theme the shell gave it in place before its first
// render (#1259): the main window, the settings window and the VR panel through their Appearance
// setting (startWithSavedTheme), the tray panel, Quick Chat and the Talk AI pill on their root
// (applyStartupTheme). The VR panel's page has its own test (vr/index.test.ts), and what the small
// windows draw is in windowEntries.test.ts.

const Stand = () => null;
const entries: { name: string; url: URL; theme: string; dependencies: Record<string, unknown> }[] = [
    { name: "the main window", url: new URL("./app/index.tsx", import.meta.url), theme: "../../logics/theme/startWithSavedTheme.ts",
        dependencies: { "@root/locales/config.ts": {}, "./_index_css/root.css": {}, "@tauri-apps/api/window": { getCurrentWindow: () => ({}) },
            "@store": { ...windowState({}) }, "./App": { App: Stand } } },
    { name: "the settings window", url: new URL("./settings_window/index.tsx", import.meta.url), theme: "../../logics/theme/startWithSavedTheme.ts",
        dependencies: { "@root/locales/config.ts": {}, "../app/_index_css/root.css": {}, "@tauri-apps/api/window": { getCurrentWindow: () => ({}) },
            "@store": { ...windowState({}) }, "./SettingsWindowApp": { SettingsWindowApp: Stand } } },
    { name: "the tray panel", url: new URL("./companion_panel/index.tsx", import.meta.url), theme: "../../logics/theme/startupTheme.ts",
        dependencies: { "../../../locales/config": {}, "../app/_index_css/root.css": {}, "./CompanionPanel.tsx": { CompanionPanel: Stand } } },
    { name: "Quick Chat", url: new URL("./quick_chat/index.tsx", import.meta.url), theme: "../../logics/theme/startupTheme.ts",
        dependencies: { "../../../locales/config": {}, "../app/_index_css/root.css": {}, "./QuickChat": { QuickChat: Stand } } },
    { name: "the Talk AI pill", url: new URL("./talk_ai_pill/index.tsx", import.meta.url), theme: "../../logics/theme/startupTheme.ts",
        dependencies: { "../../../locales/config": {}, "../app/_index_css/root.css": {}, "./TalkAiPill.tsx": { TalkAiPill: Stand } } },
];

for (const entry of entries) test(`${entry.name} puts the shell's theme in place before its first render`, async context => {
    const steps: string[] = [];
    stubGlobals(context, { document: { getElementById: (id: string) => (id === "root" ? { id } : null) } });
    const record = () => { steps.push("theme"); };
    await loadModule(entry.url, hooks(), {
        ...entry.dependencies,
        "react-dom/client": { createRoot: () => ({ render: () => { steps.push("render"); } }) },
        [entry.theme]: { startWithSavedTheme: record, applyStartupTheme: record },
    });
    assert.deepEqual(steps, ["theme", "render"]);
});

// A page without #root: the window draws nothing, as the VR panel's page does (vr/index.test.ts).
// Its theme is still put in place first.
const WITHOUT_ROOT = ["the settings window", "the tray panel", "Quick Chat"];
for (const entry of entries.filter(({ name }) => WITHOUT_ROOT.includes(name))) test(`without #root ${entry.name} draws nothing`, async context => {
    const steps: string[] = [], asked: string[] = [];
    stubGlobals(context, { document: { getElementById: (id: string) => { asked.push(id); return null; } } });
    const record = () => { steps.push("theme"); };
    await loadModule(entry.url, hooks(), {
        ...entry.dependencies,
        "react-dom/client": { createRoot: () => { steps.push("root"); return { render: () => { steps.push("render"); } }; } },
        [entry.theme]: { startWithSavedTheme: record, applyStartupTheme: record },
    });
    assert.deepEqual([asked, steps], [["root"], ["theme"]]);
});
