import { test } from "vitest";
import assert from "node:assert/strict";
import { formatBytes, gpuRows, readGpuMemory, shownGpus } from "./gpuMemory.ts";
import type { GpuMemory } from "./gpuMemory.ts";
import type { Translate } from "./flowText.ts";
import { unchecked } from "../test/hookHarness.ts";

const t: Translate = (key, options) => options ? `${key}:${JSON.stringify(options)}` : key;
const GB = 1024 ** 3;
const MB = 1024 ** 2;
const gpu = (extra: Record<string, unknown> = {}) => ({ name: "Test GPU", total: 8 * GB, used: 3 * GB,
    app: { speech: GB, conversion: 512 * MB, other: 256 * MB }, app_shared: 0, ...extra });
// On purpose: the backend's answer as the test writes it, some of them malformed, which
// readGpuMemory turns away; the rows are drawn from well-formed ones.
const answer = (gpus: unknown[], extra: Record<string, unknown> = {}) => unchecked<GpuMemory>({ state: "ready", gpus, age_ms: 300, ...extra });

test("only a well-formed answer is read", () => {
    // An answer that does not say whether a GPU is integrated is told by its size: 8 GB is not.
    assert.deepEqual(readGpuMemory(answer([gpu()])), answer([{ ...gpu(), integrated: false }]));
    assert.equal(readGpuMemory(null), null);
    assert.equal(readGpuMemory({ state: "busy", gpus: [] }), null);
    assert.equal(readGpuMemory({ state: "ready", gpus: null }), null);
    assert.equal(readGpuMemory(answer([gpu({ app: { speech: -1, conversion: 0, other: 0 } })])), null);
    assert.equal(readGpuMemory(answer([gpu({ name: 3 })])), null);
    // A GPU that is not an object turns the whole answer away.
    assert.equal(readGpuMemory(answer([gpu(), null])), null);
    assert.equal(readGpuMemory(answer(["Test GPU"])), null);
    // Numbers the driver does not tell are null, not zero.
    const read = readGpuMemory(answer([gpu({ total: null, used: "x", app_shared: undefined })]));
    assert.ok(read);
    const unknown = read.gpus[0];
    assert.deepEqual([unknown.total, unknown.used, unknown.app_shared], [null, null, null]);
});

test("before the backend has measured, the answer has no age and is shown as it is", () => {
    // The backend has not read the GPUs yet (gpu_memory.rs: no measurement, no age).
    assert.deepEqual(readGpuMemory(answer([], { state: "measuring", age_ms: null })), { state: "measuring", gpus: [], age_ms: null });
    assert.equal(readGpuMemory(answer([gpu()], { age_ms: undefined }))?.age_ms, null);
});

test("on Linux, where the driver does not tell the shared memory, an integrated GPU counts only the app's own parts", () => {
    // The Linux readers leave app_shared out (null): it counts as none.
    const igpu = gpu({ name: "Integrated", total: 128 * MB, used: 0, app: { speech: 0, conversion: 0, other: 0 }, app_shared: null, integrated: true });
    assert.deepEqual(shownGpus(answer([igpu])), []);
    const busy = { ...igpu, app: { speech: 96 * MB, conversion: 0, other: 0 } };
    const [row] = gpuRows(answer([busy]), t);
    assert.deepEqual([row.memory, row.app], ["shared", "96 MB"]);
});

test("the core says which GPU is integrated, whatever its size", () => {
    // An APU that the firmware gives 2 GB of the main memory as its own, which the app uses.
    const apu = gpu({ name: "Radeon 610M", total: 2 * GB, used: 256 * MB, app: { speech: 0, conversion: 0, other: 163 * MB }, app_shared: null, integrated: true });
    const [row] = gpuRows(answer([apu]), t);
    assert.deepEqual([row.memory, row.app, row.whole, row.segments], ["shared", "163 MB", null, []]);
    assert.deepEqual(shownGpus(answer([{ ...apu, app: { speech: 0, conversion: 0, other: 0 } }])), [], "idle, it has no row");
    // A separate GPU with 512 MB of its own has its bar.
    const small = gpu({ total: 512 * MB, used: 256 * MB, app: { speech: 0, conversion: 0, other: 128 * MB }, integrated: false });
    const [bar] = gpuRows(answer([small]), t);
    assert.deepEqual([bar.memory, bar.segments], ["dedicated", [{ part: "other", share: 1 / 4 }, { part: "rest", share: 1 / 4 }]]);
});

test("without the core's word, a GPU under 1 GB of its own, or of a size not known, is integrated", () => {
    const told = (gpus: unknown[]) => readGpuMemory(answer(gpus))?.gpus.map(each => each.integrated);
    assert.deepEqual(told([gpu({ total: GB - 1 }), gpu({ total: GB }), gpu({ total: null })]), [true, false, true]);
    // Anything but true or false is not the core's word.
    assert.deepEqual(told([gpu({ integrated: "yes" }), gpu({ total: 128 * MB, integrated: 1 })]), [false, true]);
});

test("a reading left from an earlier opening of the panel is not shown", () => {
    assert.deepEqual(readGpuMemory(answer([gpu()], { age_ms: 60000 })), { state: "measuring", gpus: [], age_ms: 60000 });
    assert.equal(readGpuMemory(answer([gpu()], { age_ms: 4000 }))?.state, "ready");
});

test("sizes read as GB from 1 GB, else whole MB", () => {
    assert.equal(formatBytes(3 * GB), "3.0 GB");
    assert.equal(formatBytes(1.25 * GB), "1.3 GB");
    assert.equal(formatBytes(512 * MB), "512 MB");
    assert.equal(formatBytes(0), "0 MB");
    assert.equal(formatBytes(null), "—");
});

test("a GPU's row gives the app's use by part and the whole GPU's use", () => {
    const [row] = gpuRows(answer([gpu()]), t);
    assert.equal(row.memory, "dedicated");
    assert.equal(row.app, "1.8 GB");
    assert.deepEqual(row.parts, [{ part: "speech", text: 'io_flow.gpu.part.speech:{"size":"1.0 GB"}' },
        { part: "conversion", text: 'io_flow.gpu.part.conversion:{"size":"512 MB"}' }, { part: "other", text: 'io_flow.gpu.part.other:{"size":"256 MB"}' }]);
    assert.equal(row.whole, 'io_flow.gpu.whole:{"used":"3.0 GB","total":"8.0 GB"}');
    assert.deepEqual(row.segments, [{ part: "speech", share: 1 / 8 }, { part: "conversion", share: 1 / 16 }, { part: "other", share: 1 / 32 },
        { part: "rest", share: 1.25 / 8 }]);
    // Parts the app does not use are left out, and nothing exceeds the bar.
    const [idle] = gpuRows(answer([gpu({ used: null, app: { speech: 0, conversion: 0, other: 9 * GB } })]), t);
    assert.deepEqual(idle.segments, [{ part: "other", share: 1 }]);
    assert.equal(idle.whole, 'io_flow.gpu.whole:{"used":"—","total":"8.0 GB"}');
});

test("an integrated GPU shows only while the app works on it, in shared memory", () => {
    const igpu = gpu({ name: "Integrated", total: 128 * MB, used: 0, app: { speech: 0, conversion: 0, other: 0 }, app_shared: 140 * MB, integrated: true });
    const idle = { ...igpu, app_shared: 0 };
    assert.deepEqual(shownGpus(answer([idle, gpu()])).map(row => row.name), ["Test GPU"]);
    const [row] = gpuRows(answer([igpu]), t);
    assert.deepEqual([row.memory, row.app, row.whole, row.segments], ["shared", "140 MB", null, []]);
    assert.deepEqual(gpuRows(null, t), []);
});
