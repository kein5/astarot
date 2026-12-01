import assert from "node:assert/strict";
import { test } from "vitest";
import { StrictMode } from "react";
import { hooks, loadModule, stubGlobals, windowState } from "../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../logics/test/hookHarness.ts";

// The main window's page: it keeps its Tauri window in the store, puts the saved theme in place,
// and draws the app into #root. Every window's page puts its theme first (themedEntries.test.ts).

// The app the page draws, and the window Tauri gives it: stand-ins.
const App = () => null;
const appWindow = { label: "main" };

async function start() {
    const store: { appWindow?: unknown } = {}, roots: unknown[] = [], drawn: TreeNode[] = [], steps: string[] = [];
    await loadModule(new URL("./index.tsx", import.meta.url), hooks(), {
        "react-dom/client": { createRoot: (element: unknown) => { roots.push(element); return { render: (tree: TreeNode) => { steps.push("render"); drawn.push(tree); } }; } },
        "../../logics/theme/startWithSavedTheme.ts": { startWithSavedTheme: () => { steps.push("theme"); } },
        "@root/locales/config.ts": {},
        "./_index_css/root.css": {},
        "@tauri-apps/api/window": { getCurrentWindow: () => appWindow },
        "@store": windowState(store),
        "./App": { App },
    });
    return { store, roots, drawn, steps };
}

test("the main window's page keeps its window and draws the app in strict mode into #root", async context => {
    const root = { id: "root" }, asked: string[] = [];
    stubGlobals(context, { document: { getElementById: (id: string) => { asked.push(id); return id === "root" ? root : null; } } });
    const page = await start();
    assert.equal(page.store.appWindow, appWindow);
    assert.deepEqual([asked, page.roots], [["root"], [root]]);
    assert.equal(page.drawn.length, 1);
    const [tree] = page.drawn;
    assert.equal(tree.type, StrictMode);
    assert.equal(tree.props.children.type, App);
    assert.deepEqual(page.steps, ["theme", "render"]);
});

test("without #root the main window's page draws nothing", async context => {
    stubGlobals(context, { document: { getElementById: () => null } });
    const page = await start();
    assert.equal(page.store.appWindow, appWindow);
    assert.deepEqual([page.roots, page.drawn, page.steps], [[], [], ["theme"]]);
});
