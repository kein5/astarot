import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";

// #1325: one state says whether the settings are open, in their window (the app) or as a page (a
// browser, and the settings window itself); what follows the settings reads only it.
test("the settings are open in their window or as a page, and either one says so", async () => {
    for (const [page, window, open] of [[false, false, false], [true, false, true], [false, true, true], [true, true, true]]) {
        const runtime = hooks();
        const { useSettingsOpen } = await loadModule<typeof import("./useSettingsOpen.ts")>(new URL("./useSettingsOpen.ts", import.meta.url), runtime, {
            "@store": {
                useStore_IsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: page } }),
                useStore_IsOpenedSettingsWindow: () => ({ currentIsOpenedSettingsWindow: { data: window } }),
            },
        });
        assert.equal(runtime.render(useSettingsOpen).settingsOpen, open, `page ${page}, window ${window}`);
    }
});
