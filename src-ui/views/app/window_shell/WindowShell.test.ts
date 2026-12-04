import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, nodesIn } from "../../../logics/test/hookHarness.ts";

// #1335: the main window and the settings window share one shell. It draws, in this order, the
// keys a page must not take, the UI language (waiting for the engine's), size, font, theme,
// transparency and corners, then the window's own contents, then the notices, all inside the error
// screen, whose close button closes what the window says.
test("the shell draws the controllers every window shares around the window's own contents", async () => {
    const runtime = hooks();
    const names = ["KeyEventController", "UiLanguageController", "UiSizeController", "FontFamilyController", "ThemeController",
        "TransparencyController", "CornerRadiusController"];
    const { WindowShell } = await loadModule<typeof import("./WindowShell.tsx")>(new URL("./WindowShell.tsx", import.meta.url), runtime, {
        "../_app_controllers": Object.fromEntries(names.map(name => [name, name])),
        "../others": { SnackbarController: "SnackbarController", AppErrorBoundary: "AppErrorBoundary" },
    });
    for (const closes of ["app", "window"] as const) {
        const tree = runtime.render(WindowShell, { closes, children: "contents" });
        assert.equal(tree.props.className, "container");
        const boundary = nodesIn(tree).find(node => node.type === "AppErrorBoundary");
        assert.ok(boundary);
        assert.equal(boundary.props.closes, closes);
        const inside = [boundary.props.children].flat(2).map(child => typeof child === "string" ? child : child.type);
        assert.deepEqual(inside, [...names, "contents", "SnackbarController"]);
        const language = nodesIn(boundary).find(node => node.type === "UiLanguageController");
        assert.equal(language?.props.waitForEngine, true);
    }
});
