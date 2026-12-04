import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../../../../../logics/test/hookHarness.ts";
import * as computeDeviceOptions from "./computeDeviceOptions.ts";
import type { ComputeDeviceChoice, ComputeDeviceList } from "./computeDeviceOptions.ts";

// The row of a model's compute device (ComputeDevice.tsx): two dropdowns, the device and its
// precision, named by the page's prefix. Choosing a device sends the device the list holds under
// that id; while either choice waits on the engine, both wait.

const cpu = { device: "cpu", device_index: 0, device_name: "cpu", compute_types: ["auto", "int8", "float32"] };
const cuda = { device: "cuda", device_index: 0, device_name: "NVIDIA GPU (CUDA)", compute_types: ["auto", "float16", "float32"] };
interface Row {
    list?: ComputeDeviceList;
    device?: { state: string; data: ComputeDeviceChoice };
    type?: { state: string; data: string };
}

async function row({ list = { 0: cpu, 1: cuda }, device = { state: "ok", data: cuda }, type = { state: "ok", data: "float16" } }: Row = {}) {
    const runtime = hooks(), devices: unknown[] = [], types: unknown[] = [];
    const { ComputeDevice } = await loadModule<typeof import("./ComputeDevice.tsx")>(new URL("./ComputeDevice.tsx", import.meta.url), runtime, {
        "../../_templates/Templates": { MultiDropdownMenuContainer: "multi-dropdown" },
        "./computeDeviceOptions": computeDeviceOptions,
    });
    const tree = runtime.render(ComputeDevice, { label: "Compute device", dropdownIdPrefix: "translation",
        currentDeviceList: { state: "ok", data: list }, currentSelectedDevice: device, setSelectedDevice: (value: unknown) => { devices.push(value); },
        currentSelectedComputeType: type, setSelectedComputeType: (value: unknown) => { types.push(value); } });
    const [deviceMenu, typeMenu] = tree.props.dropdown_settings;
    return { tree, deviceMenu, typeMenu, devices, types };
}

test("the row names its two dropdowns by the page's prefix and lists the devices and the chosen one's precisions", async () => {
    const r = await row();
    assert.equal(r.tree.type, "multi-dropdown");
    assert.deepEqual([r.tree.props.setting_id, r.tree.props.label, r.tree.props.desc],
        ["translation_compute_device", "Compute device", "config_page.common.compute_device.desc"]);
    assert.deepEqual([r.deviceMenu.dropdown_id, r.deviceMenu.secondary_label, r.deviceMenu.selected_id, r.deviceMenu.list, r.deviceMenu.state, r.deviceMenu.is_disabled],
        ["translation_compute_device", "config_page.common.compute_device.label_device", 1, { 0: "CPU", 1: "NVIDIA GPU (CUDA)" }, "ok", false]);
    assert.deepEqual([r.typeMenu.dropdown_id, r.typeMenu.secondary_label, r.typeMenu.selected_id, Object.keys(r.typeMenu.list), r.typeMenu.state, r.typeMenu.is_disabled],
        ["translation_compute_type", "config_page.common.compute_device.label_type", "float16", ["auto", "float16", "float32"], "ok", false]);
});

test("choosing a device sends the device listed under its id, and a precision its own id", async () => {
    const r = await row();
    r.deviceMenu.selectFunction({ selected_id: "0" });
    assert.deepEqual(r.devices, [cpu]);
    // An id the list does not hold sends nothing.
    r.deviceMenu.selectFunction({ selected_id: "5" });
    assert.deepEqual(r.devices, [cpu]);
    r.typeMenu.selectFunction({ selected_id: "int8" });
    assert.deepEqual(r.types, ["int8"]);
});

test("before the devices arrive there is nothing to choose, and nothing is sent", async () => {
    const r = await row({ list: [], device: { state: "ok", data: "" } });
    assert.deepEqual([r.deviceMenu.list, r.deviceMenu.selected_id, r.typeMenu.list], [{}, null, {}]);
    r.deviceMenu.selectFunction({ selected_id: "0" });
    assert.deepEqual(r.devices, []);
});

test("while the device or the precision waits on the engine, both dropdowns wait", async () => {
    for (const [device, type, waiting] of [["pending", "ok", true], ["ok", "pending", true], ["ok", "ok", false]] as const) {
        const r = await row({ device: { state: device, data: cuda }, type: { state: type, data: "float16" } });
        assert.deepEqual([r.deviceMenu.is_disabled, r.typeMenu.is_disabled], [waiting, waiting], `${device} / ${type}`);
        assert.deepEqual([r.deviceMenu.state, r.typeMenu.state], [device, type]);
    }
});
