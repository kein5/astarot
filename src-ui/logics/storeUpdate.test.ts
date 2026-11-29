import assert from "node:assert/strict";
import { test } from "vitest";
import { loadBridgeStore } from "./test/bridgeHarness.ts";
import * as vrPanelTooltip from "./common/vrPanelTooltip.ts";

// The settings and the hotkeys take the core's answers outside React (#1326), through the update
// createAtomWithHook gives with the hook (store.ts). It leaves the atom as the hook's update does.
test("an update outside React leaves the atom as the hook's update does", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const byHook = stores.createAtomWithHook(0, "Count"), outside = stores.createAtomWithHook(0, "Count");
    const hook = () => runtime.render(byHook.useHook);
    hook().updateCount(1);
    outside.update(1);
    hook().updateCount(current => current.data + 1, { set_state: "error" });
    outside.update(current => current.data + 1, { set_state: "error" });
    assert.deepEqual(runtime.store.get(outside.atomInstance), { state: "error", data: 2 });
    assert.deepEqual(runtime.store.get(outside.atomInstance), runtime.store.get(byHook.atomInstance));
});

test("a meter's update outside React keeps the meter's own rule, as the hook's update does", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const byHook = stores.createAtomWithHook<number | string, "MicVolume">(0, "MicVolume");
    const outside = stores.createAtomWithHook<number | string, "MicVolume">(0, "MicVolume");
    for (const level of [12, "0", 30]) {
        runtime.render(byHook.useHook).updateMicVolume(level);
        outside.update(level);
        assert.deepEqual(runtime.store.get(outside.atomInstance), runtime.store.get(byHook.atomInstance), String(level));
    }
});

test("the VR layout's update outside React keeps the newer layout, as the hook's update does", async () => {
    const { runtime, stores } = await loadBridgeStore(undefined, { "./common/vrPanelTooltip": vrPanelTooltip });
    const newer = { tooltip_epoch: 23 }, older = { tooltip_epoch: 22 }, next = { tooltip_epoch: 24 };
    const byHook = stores.createAtomWithHook<object, "VrPanelLayout">(newer, "VrPanelLayout");
    const outside = stores.createAtomWithHook<object, "VrPanelLayout">(newer, "VrPanelLayout");
    runtime.render(byHook.useHook).updateVrPanelLayout(older);
    outside.update(older);
    assert.equal(runtime.store.get(outside.atomInstance).data, newer);
    assert.deepEqual(runtime.store.get(outside.atomInstance), runtime.store.get(byHook.atomInstance));
    outside.update(next);
    assert.deepEqual(runtime.store.get(outside.atomInstance), { state: "ok", data: next });
});
