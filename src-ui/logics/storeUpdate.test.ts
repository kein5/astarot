import assert from "node:assert/strict";
import { test } from "vitest";
import { loadBridgeStore } from "./test/bridgeHarness.ts";
import * as vrPanelTooltip from "./common/vrPanelTooltip.ts";
import { pendingRequestRecovery, settingPendingControl } from "./common/pendingRequestRecovery.ts";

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

// A setting's hook marks its value as waiting while its read or its save is under way
// (useSettingsLogics.ts calls pending<name> first): the value stays as it was.
test("a setting marked as waiting keeps its value", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const setting = stores.createAtomWithHook("ja", "UiWord");
    runtime.render(setting.useHook).pendingUiWord();
    assert.deepEqual(runtime.store.get(setting.atomInstance), { state: "pending", data: "ja" });
});

// The requests that wait on a value release it (pendingRequestRecovery.ts). A read that could not
// be sent, with nothing waiting, writes nothing; a refused one publishes the value again, so a VR
// control that waits on it lets go.
test("a read that could not be sent, with nothing waiting, leaves the value as it is", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const control = settingPendingControl({ base_endpoint_name: "store_test_word", logics_template_id: "get_set" });
    const setting = stores.createAtomWithHook("ja", "StoreTestWord", { is_state_ok: true, pending_control: control });
    const read = "/get/data/store_test_word";
    const before = runtime.store.get(setting.atomInstance);
    const line = pendingRequestRecovery.beginSend(read);
    assert.ok(line);
    assert.equal(pendingRequestRecovery.failSend(line, undefined, false), false);
    assert.equal(runtime.store.get(setting.atomInstance), before, "not written");
});

test("a weights' list read the core refused publishes the list again as it was", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const control = settingPendingControl({ base_endpoint_name: "store_test_weight", logics_template_id: "weight_download_status" });
    const list = [{ id: "small", is_downloaded: true, progress: null }, { id: "large", is_downloaded: false, progress: null }];
    const weights = stores.createAtomWithHook(list, "StoreTestWeights", { is_state_ok: true, pending_control: control });
    const before = runtime.store.get(weights.atomInstance), reads: string[] = [];
    pendingRequestRecovery.receive({ endpoint: "/get/data/selectable_store_test_weight_type_dict", status: 404, result: { message: "Not found" } },
        endpoint => { reads.push(endpoint); return null; });
    const after = runtime.store.get(weights.atomInstance);
    assert.notEqual(after, before, "published again");
    assert.deepEqual(after, before);
    assert.deepEqual(reads, [], "a refused read is not asked again");
});
