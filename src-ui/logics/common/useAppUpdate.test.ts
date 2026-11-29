import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import * as appUpdate from "./appUpdate.ts";

// The top bar and the update page read one state of the window's update (useAppUpdate.ts): what a
// check found is what both show.
test("a check's answer is the state every reader of the hook sees", async () => {
    const runtime = hooks(), asked: string[] = [];
    const answers: Record<string, unknown> = {
        app_update_info: { mode: "install", channel: "stable", version: "0.7.0" },
        app_update_check: { available: true, version: "0.7.1", release_url: "https://example.test/release" },
    };
    const module = await loadModule<typeof import("./useAppUpdate.ts")>(new URL("./useAppUpdate.ts", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke: async (command: string) => { asked.push(command); return answers[command]; }, Channel: class {} },
        "./appUpdate.ts": appUpdate,
    });
    const first = runtime.render(module.useAppUpdate);
    assert.deepEqual(first.appUpdate, appUpdate.INITIAL_APP_UPDATE);
    await first.checkAppUpdate();
    assert.deepEqual(asked, ["app_update_info", "app_update_check"]);
    const [top, page] = runtime.render(() => [module.useAppUpdate(), module.useAppUpdate()] as const);
    assert.equal(top.appUpdate, page.appUpdate);
    assert.deepEqual(top.appUpdate, { ...appUpdate.INITIAL_APP_UPDATE, info: answers.app_update_info,
        status: "available", version: "0.7.1", release_url: "https://example.test/release" });
    // The functions are the update's own, the same on every render.
    assert.equal(top.checkAppUpdate, first.checkAppUpdate);
    assert.equal(top.installAppUpdate, page.installAppUpdate);
});
