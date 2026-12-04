import assert from "node:assert/strict";
import { test } from "vitest";
import { eventTarget, hooks, loadModule, stubGlobals } from "../../../logics/test/hookHarness.ts";

// The window is the app's, not a browser tab: the keys that would reload the page, open the
// developer tools or move to the window menu do nothing, and neither does the right-click menu.
test("only the reload, developer tools and menu keys and the right-click menu are held back, until it is put away", async context => {
    const runtime = hooks(), document = eventTarget();
    stubGlobals(context, { document });
    const { KeyEventController } = await loadModule<typeof import("./KeyEventController.tsx")>(new URL("./KeyEventController.tsx", import.meta.url), runtime);
    assert.equal(runtime.render(KeyEventController), null);
    // Whether each key's default was prevented.
    const held = (key: string, modifiers: { ctrlKey?: boolean; metaKey?: boolean } = {}) => {
        let prevented = false;
        document.dispatch("keydown", { key, ctrlKey: false, metaKey: false, ...modifiers, preventDefault: () => { prevented = true; } });
        return prevented;
    };
    for (const key of ["F5", "F10", "F12"]) assert.equal(held(key), true, key);
    assert.equal(held("r", { ctrlKey: true }), true, "Ctrl+R");
    assert.equal(held("r", { metaKey: true }), true, "Cmd+R");
    // Typing and the other keys reach the page: an "r" alone, other shortcuts and function keys.
    for (const [key, modifiers] of [["r", {}], ["s", { ctrlKey: true }], ["c", { metaKey: true }], ["F11", {}], ["Enter", {}], ["Escape", {}]] as const) {
        assert.equal(held(key, modifiers), false, `${JSON.stringify(modifiers)} ${key}`);
    }
    let menu = false;
    document.dispatch("contextmenu", { preventDefault: () => { menu = true; } });
    assert.equal(menu, true, "the right-click menu");

    // Put away, it takes back the two listeners it added, and the keys reach the page again.
    runtime.unmount();
    assert.deepEqual(document.removed, document.added);
    assert.deepEqual(document.added.map(([type]) => type), ["keydown", "contextmenu"]);
    assert.equal(held("F5"), false);
});

// With Shift held or Caps Lock on, the browser reports the R key as "R", and WebView2 still
// reloads the window on it (#1705). Reloading the main window starts the core's run anew.
test("Ctrl+R and Cmd+R are held back with Shift held or Caps Lock on", async context => {
    const runtime = hooks(), document = eventTarget();
    stubGlobals(context, { document });
    const { KeyEventController } = await loadModule<typeof import("./KeyEventController.tsx")>(new URL("./KeyEventController.tsx", import.meta.url), runtime);
    runtime.render(KeyEventController);
    const held = (key: string, modifiers: { ctrlKey?: boolean; metaKey?: boolean; shiftKey?: boolean; capsLock?: boolean }) => {
        const { capsLock = false, ...flags } = modifiers;
        let prevented = false;
        document.dispatch("keydown", {
            key, ctrlKey: false, metaKey: false, shiftKey: false, ...flags,
            getModifierState: (name: string) => name === "CapsLock" && capsLock,
            preventDefault: () => { prevented = true; },
        });
        return prevented;
    };
    assert.equal(held("R", { ctrlKey: true, shiftKey: true }), true, "Ctrl+Shift+R");
    assert.equal(held("R", { ctrlKey: true, capsLock: true }), true, "Ctrl+R with Caps Lock on");
    assert.equal(held("r", { ctrlKey: true, shiftKey: true, capsLock: true }), true, "Ctrl+Shift+R with Caps Lock on");
    assert.equal(held("R", { metaKey: true, shiftKey: true }), true, "Cmd+Shift+R");
    assert.equal(held("R", { metaKey: true, capsLock: true }), true, "Cmd+R with Caps Lock on");
    // A capital R typed without Ctrl or Cmd still reaches the page.
    assert.equal(held("R", { shiftKey: true }), false, "Shift+R");
    assert.equal(held("R", { capsLock: true }), false, "R with Caps Lock on");
});
