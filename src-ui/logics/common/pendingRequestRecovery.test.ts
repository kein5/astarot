import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { readFileSync } from "node:fs";
import { createPendingRequestRecovery, restorePendingValue, settingPendingControl, staticPendingControls, featureResyncReads, restoreDownloadPending, sendWithRecovery } from "./pendingRequestRecovery.ts";
import type { PendingControlSpec, PendingDownloadRequest, PendingRestore } from "./pendingRequestRecovery.ts";
import type { SettingDefinition, SettingLogicsTemplateId } from "./initializationFields.ts";
import { isRecord, unchecked } from "../test/hookHarness.ts";

// The templates a setting can name; the type checker keeps this list whole.
const TEMPLATES = { get_only: true, get_list: true, get_set: true, get_set_delete: true, toggle_enable_disable: true,
    weight_download_status: true } satisfies Record<SettingLogicsTemplateId, true>;
const isTemplate = (value: string): value is SettingLogicsTemplateId => Object.keys(TEMPLATES).includes(value);
// A weight download's request, as the store checks it before restoring.
const isDownloadRequest = (request: unknown): request is PendingDownloadRequest => request === null || request === undefined
    || typeof request === "string" || (isRecord(request) && (request.weight_type === undefined || typeof request.weight_type === "string"));

// On purpose: a restore that reports nothing (undefined), as some of these tests' restores always
// did; the recovery reads that as "nothing changed".
const quietRestore = (restore: (request: PendingDownloadRequest) => void) => unchecked<PendingRestore>(restore);

const setup = (spec: PendingControlSpec = settingPendingControl({ base_endpoint_name: "osc_port", logics_template_id: "get_set" })) => {
    const recovery = createPendingRequestRecovery(), reads: string[] = [];
    let value = { state: "pending", data: 9000 };
    recovery.register({ ...spec, restore: () => {
        const next = restorePendingValue(value), changed = next !== value;
        value = next;
        return changed;
    } });
    return { recovery, reads, get value() { return value; }, send: (endpoint: string) => { reads.push(endpoint); return Promise.resolve(true); } };
};

for (const status of [404, 423, 500]) test(`${status} restores only the failed control; only 500 reads confirmed state`, () => {
    const subject = setup();
    let other = { state: "pending", data: true };
    subject.recovery.register({ endpoints: ["/set/disable/logger_feature"], restore: quietRestore(() => { other = restorePendingValue(other); }) });
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status }, subject.send);
    assert.deepEqual(subject.value, { state: "ok", data: 9000 });
    assert.equal(other.state, "pending");
    assert.deepEqual(subject.reads, status === 500 ? ["/get/data/osc_port"] : []);
});

test("success and feature-specific errors stay with their existing handlers", () => {
    const subject = setup();
    for (const status of [200, 400, 409, 348]) subject.recovery.receive({ endpoint: "/set/data/osc_port", status }, subject.send);
    assert.equal(subject.value.state, "pending");
    assert.deepEqual(subject.reads, []);
});

test("500 on a read, or failed resync transport, cannot loop or re-lock the control", async () => {
    for (const send of [() => false, () => { throw Error("sync"); }, () => Promise.reject(Error("async"))]) {
        const subject = setup();
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, send);
        subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 500 }, subject.send);
        assert.deepEqual(subject.value, { state: "ok", data: 9000 });
        assert.deepEqual(subject.reads, []);
    }
    await Promise.resolve();
});

test("no read endpoint is invented for runtime switches", () => {
    for (const name of ["TranslationStatus", "TranscriptionSendStatus", "TranscriptionReceiveStatus", "OcrCaptureStatus", "MicThresholdCheckStatus", "SpeakerThresholdCheckStatus"] as const) {
        for (const endpoint of staticPendingControls[name].endpoints) {
            const subject = setup(staticPendingControls[name]);
            subject.recovery.receive({ endpoint, status: 500 }, subject.send);
            assert.equal(subject.value.state, "ok");
            assert.deepEqual(subject.reads, []);
        }
    }
});

test("run connection checks use their actual get names", () => {
    for (const [base, name] of [["IsLMStudioConnected", "lmstudio"], ["IsOllamaConnected", "ollama"]] as const) {
        const subject = setup(staticPendingControls[base]);
        subject.recovery.receive({ endpoint: `/run/${name}_connection`, status: 500 }, subject.send);
        assert.deepEqual(subject.reads, [`/get/data/connected_${name}`]);
    }
    const hotkeys = setup(staticPendingControls.Hotkeys);
    hotkeys.recovery.receive({ endpoint: "/set/data/hotkeys", status: 500 }, hotkeys.send);
    assert.deepEqual(hotkeys.reads, ["/get/data/hotkeys"]);
});

test("delete and both toggle directions restore without synthesizing a success", () => {
    for (const [template, name, prefix] of [["get_set_delete", "deepl_auth_key", "/delete/data/"],
        ["toggle_enable_disable", "logger_feature", "/set/enable/"], ["toggle_enable_disable", "logger_feature", "/set/disable/"]] as const) {
        const subject = setup(settingPendingControl({ base_endpoint_name: name, logics_template_id: template }));
        subject.recovery.receive({ endpoint: prefix + name, status: 500 }, subject.send);
        assert.equal(subject.value.data, 9000);
        assert.equal(subject.value.state, "ok");
        assert.deepEqual(subject.reads, [`/get/data/${name}`]);
    }
});

test("transport false, sync throw and rejection restore, never resend", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    for (const failure of [() => false, () => { throw Error("sync"); }, () => Promise.reject(Error("async"))]) {
        const subject = setup();
        let calls = 0, failures = 0;
        assert.equal(await sendWithRecovery(() => { calls++; return failure(); }, () => {
            failures++;
            subject.recovery.failSend("/set/data/osc_port", undefined, undefined);
        }), false);
        assert.deepEqual(subject.value, { state: "ok", data: 9000 });
        assert.equal(calls, 1);
        assert.equal(failures, 1);
    }
});

test("successful send stays pending; elapsed time cannot release it", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const subject = setup();
    assert.equal(await sendWithRecovery(() => true, () => assert.fail("unexpected failure")), true);
    vi.advanceTimersByTime(600000);
    assert.equal(subject.value.state, "pending");
    assert.deepEqual(subject.reads, []);
});

test("process exit restores all pending atoms, preserving confirmed values and errors", () => {
    const subject = setup();
    let second = { state: "pending", data: { device: "confirmed" } };
    const failed = { state: "error", data: false };
    subject.recovery.register({ restore: quietRestore(() => { second = restorePendingValue(second); }) });
    subject.recovery.stop();
    assert.deepEqual(subject.value, { state: "ok", data: 9000 });
    assert.deepEqual(second, { state: "ok", data: { device: "confirmed" } });
    assert.equal(restorePendingValue(failed), failed);
    subject.recovery.stop();
    assert.deepEqual(subject.reads, []);
});

test("language, voice and download generations are not registered as generic settings", () => {
    const download = settingPendingControl({ base_endpoint_name: "ctranslate2_weight", logics_template_id: "weight_download_status" });
    assert.equal(download.download, true);
    assert.equal(download.read, "/get/data/selectable_ctranslate2_weight_type_dict");
    const subject = setup();
    for (const endpoint of ["/set/data/selected_target_languages", "/run/enable_tts", "/run/stop_direct_voice", "/run/start_model_download"])
        subject.recovery.receive({ endpoint, status: 500 }, subject.send);
    assert.deepEqual(subject.reads, []);
    assert.equal(subject.value.state, "pending");
});

test("all configured recovery reads exist in the backend mapping and have UI routes", () => {
    // The specification's endpoints: the Python backend's and the core's own.
    const mappedEndpoints = backendEndpoints();
    const settings = readFileSync(new URL("../configs/config_page_setter/ui_config_setter.ts", import.meta.url), "utf8").split("for (const setting_data")[0];
    // The UI's routes, the domains' among them (ipc/route_manifest.json, #1326).
    const routes: unknown = JSON.parse(readFileSync(new URL("../ipc/route_manifest.json", import.meta.url), "utf8")).routes;
    assert.ok(routes && typeof routes === "object");
    for (const read of [...Object.values(staticPendingControls).map(control => "read" in control ? control.read : undefined), ...Object.values(featureResyncReads)]) if (read) {
        assert.ok(mappedEndpoints.has(read), read);
        assert.ok(Object.hasOwn(routes, read), read);
    }
    // Extract only the declarative settings fields; no React / Vite alias imports.
    for (const match of settings.matchAll(/logics_template_id: "([^"]+)"[^}]*?base_endpoint_name: "([^"]+)"/g)) {
        // The template and the endpoint as the source writes them.
        const [, template, endpoint] = match;
        assert.ok(isTemplate(template), template);
        const { read } = settingPendingControl({ logics_template_id: template, base_endpoint_name: endpoint });
        if (read) assert.ok(mappedEndpoints.has(read), read);
        else assert.equal(mappedEndpoints.has(`/get/data/${match[2]}`), false, `Do not omit existing getter: ${match[2]}`);
    }
});

test("a late recovery GET cannot overwrite or release a newer write", () => {
    const subject = setup();
    subject.recovery.beginSend("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.recovery.beginSend("/set/data/osc_port");
    assert.equal(subject.recovery.acceptResponse("/get/data/osc_port"), false);
    assert.equal(subject.recovery.acceptResponse("/set/data/osc_port"), true);
});

test("two failing writes serialize recovery reads, then accept the current read", () => {
    const subject = setup();
    for (let i = 0; i < 2; i++) {
        subject.recovery.beginSend("/set/data/osc_port");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    }
    assert.equal(subject.reads.length, 1);
    assert.equal(subject.recovery.acceptResponse("/get/data/osc_port"), false);
    assert.equal(subject.reads.length, 2);
    assert.equal(subject.recovery.acceptResponse("/get/data/osc_port"), true);
    assert.ok(subject.reads.every(endpoint => endpoint.startsWith("/get/")));
});

test("late failed sends do not release a newer generic request", () => {
    const subject = setup();
    const first = subject.recovery.beginSend("/set/data/osc_port");
    const second = subject.recovery.beginSend("/set/data/osc_port");
    assert.equal(subject.recovery.failSend("/set/data/osc_port", 8000, first), false);
    assert.equal(subject.value.state, "pending");
    assert.equal(subject.recovery.failSend("/set/data/osc_port", 8001, second), true);
    assert.equal(subject.value.data, 9000);
});

test("legacy download failure restores only its item and resyncs the actual downloaded dictionary", () => {
    const recovery = createPendingRequestRecovery(), reads: string[] = [];
    let value = { state: "ok", data: [
        { id: "small", is_pending: true, is_downloaded: false, progress: 12 },
        { id: "large", is_pending: true, is_downloaded: true, progress: 5 },
    ] };
    recovery.register({ ...settingPendingControl({ base_endpoint_name: "whisper_weight", logics_template_id: "weight_download_status" }),
        restore: quietRestore(request => { value = restoreDownloadPending(value, request); }),
        stop: () => { value = restoreDownloadPending(value, undefined, true); } });
    recovery.receive({ endpoint: "/run/download_whisper_weight", status: 500, result: { data: { weight_type: "small" } } },
        (read: string) => { reads.push(read); return true; });
    assert.deepEqual(value.data[0], { id: "small", is_pending: false, is_downloaded: false, progress: null });
    assert.equal(value.data[1].is_pending, true);
    assert.deepEqual(reads, ["/get/data/selectable_whisper_weight_type_dict"]);
    recovery.stop();
    assert.deepEqual(value.data[1], { id: "large", is_pending: false, is_downloaded: true, progress: null });
});

test("failed send identifies a legacy download even with another weight outstanding", () => {
    const recovery = createPendingRequestRecovery();
    let value = { state: "ok", data: ["small", "large"].map(id => ({ id, is_pending: true, is_downloaded: false, progress: null })) };
    recovery.register({ ...settingPendingControl({ base_endpoint_name: "ctranslate2_weight", logics_template_id: "weight_download_status" }),
        restore: quietRestore(request => { value = restoreDownloadPending(value, request); }) });
    const first = recovery.beginSend("/run/download_ctranslate2_weight");
    recovery.beginSend("/run/download_ctranslate2_weight");
    recovery.failSend("/run/download_ctranslate2_weight", { weight_type: "small", accept_non_commercial_license: true }, first);
    assert.equal(value.data[0].is_pending, false);
    assert.equal(value.data[1].is_pending, true);
});

test("terminal failures republish confirmed atoms for a VR-only pending control", () => {
    const recovery = createPendingRequestRecovery(), publications: unknown[] = [];
    recovery.register({ ...staticPendingControls.TranslationStatus,
        // On purpose: the restore answers with the publish flag it is given, which may be undefined.
        restore: unchecked<PendingRestore>((_request: unknown, _all: unknown, publish: unknown) => { publications.push(publish); return publish; }) });
    recovery.receive({ endpoint: "/set/enable/translation", status: 404 }, () => assert.fail("no read exists"));
    assert.equal(recovery.failSend("/set/enable/translation", undefined, undefined), true);
    assert.deepEqual(publications, [true, true]);
});

test("exit cancels queued recovery reads, including late send rejections", async () => {
    const subject = setup();
    // Called before the read was sent, it stops with a TypeError, as calling undefined did.
    let reject: (reason: unknown) => void = () => { throw new TypeError("reject is not a function"); };
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, () => new Promise((_, fail) => { reject = fail; }));
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.recovery.stop();
    reject(Error("sidecar exited"));
    await Promise.resolve();
    assert.deepEqual(subject.reads, []);
});

function backendEndpoints() {
    // The core's endpoints as the specification takes them (native/core/tests/spec_catalog.rs).
    const core = JSON.parse(readFileSync(new URL("../../../tools/spec_core_catalog.json", import.meta.url), "utf8"));
    return new Set(core.endpoints.map((entry: { endpoint: string }) => entry.endpoint));
}

test("each kind of setting is released by its own writes and read back with its getter", () => {
    const control = (template: SettingDefinition["logics_template_id"]) => settingPendingControl({ base_endpoint_name: "osc_port", logics_template_id: template });
    assert.deepEqual(control("get_only"), { endpoints: ["/get/data/osc_port"], read: "/get/data/osc_port" });
    assert.deepEqual(control("get_list"), { endpoints: ["/get/data/osc_port"], read: "/get/data/osc_port" });
    assert.deepEqual(control("get_set"), { endpoints: ["/get/data/osc_port", "/set/data/osc_port"], read: "/get/data/osc_port" });
    assert.deepEqual(control("get_set_delete").endpoints, ["/get/data/osc_port", "/set/data/osc_port", "/delete/data/osc_port"]);
    assert.deepEqual(control("toggle_enable_disable").endpoints, ["/get/data/osc_port", "/set/enable/osc_port", "/set/disable/osc_port"]);
    assert.deepEqual(control("weight_download_status"), { endpoints: ["/run/download_osc_port", "/get/data/selectable_osc_port_type_dict"],
        read: "/get/data/selectable_osc_port_type_dict", download: true, parallel: true });
});

test("the fixed controls and resync reads name endpoints the backend has", () => {
    const mapped = backendEndpoints();
    for (const [name, control] of Object.entries(staticPendingControls)) {
        assert.ok(control.endpoints.length > 0, name);
        for (const endpoint of control.endpoints) assert.ok(mapped.has(endpoint), `${name}: ${endpoint}`);
        if ("read" in control && control.read) assert.ok(control.endpoints.includes(control.read), `${name} is released by its own read`);
    }
    // A switch is released by both directions.
    for (const name of ["TranslationStatus", "TranscriptionSendStatus", "TranscriptionReceiveStatus", "OcrCaptureStatus",
        "MicThresholdCheckStatus", "SpeakerThresholdCheckStatus"] as const) {
        const [enable, disable] = staticPendingControls[name].endpoints;
        assert.equal(disable, enable.replace("/set/enable/", "/set/disable/"), name);
    }
    for (const [write, read] of Object.entries(featureResyncReads)) {
        assert.ok(mapped.has(write), write);
        assert.ok(mapped.has(read), `${write} reads ${read}`);
    }
});

test("a download is released only where it is pending, and nothing else is replaced", () => {
    const idle = { id: "idle", is_pending: false, progress: null };
    const value = { state: "ok", data: [idle, { id: "resumed", is_pending: false, progress: 40 }] };
    const untouched = restoreDownloadPending(value, "idle");
    assert.equal(untouched.data, value.data, "an idle item keeps the list as it is");
    assert.equal(restoreDownloadPending(value, { weight_type: "missing" }), value);
    const released = restoreDownloadPending(value, "resumed");
    assert.deepEqual(released.data[1], { id: "resumed", is_pending: false, progress: null }, "progress alone counts as pending");
    assert.equal(released.data[0], idle);
});

test("the recovery read itself does not count as a newer request", () => {
    const subject = setup();
    subject.recovery.beginSend("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    // The transport sends the read through beginSend like any other request.
    subject.recovery.beginSend("/get/data/osc_port");
    assert.equal(subject.recovery.acceptResponse("/get/data/osc_port"), true);
});

test("a failed read is released without republishing; a failed write republishes", () => {
    const recovery = createPendingRequestRecovery(), calls: unknown[][] = [];
    recovery.register({ ...settingPendingControl({ base_endpoint_name: "osc_port", logics_template_id: "get_set" }),
        restore: (...args: unknown[]) => { calls.push(args); return true; } });
    recovery.failSend("/get/data/osc_port", undefined, undefined);
    recovery.failSend("/set/data/osc_port", 8000, undefined);
    assert.deepEqual(calls, [[undefined, false, false], [8000, false, true]]);
});

test("a recovery read that could not be sent leaves the next failure free to read again", async () => {
    for (const unsent of [() => false, () => { throw Error("sync"); }, () => Promise.reject(Error("async"))]) {
        const subject = setup();
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, unsent);
        await Promise.resolve();
        await Promise.resolve();
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
        assert.deepEqual(subject.reads, ["/get/data/osc_port"]);
    }
});

test("a recovery read that was sent waits for its answer", async () => {
    const subject = setup();
    subject.recovery.beginSend("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    await Promise.resolve();
    await Promise.resolve();
    subject.recovery.beginSend("/set/data/osc_port");
    assert.equal(subject.recovery.acceptResponse("/get/data/osc_port"), false, "a newer write keeps its own state");
});

test("a refused download releases that weight only, with the store's own restore", () => {
    const recovery = createPendingRequestRecovery();
    let value = { state: "ok", data: ["small", "large"].map(id => ({ id, is_pending: true, progress: 10 })) };
    recovery.register({ ...settingPendingControl({ base_endpoint_name: "whisper_weight", logics_template_id: "weight_download_status" }),
        // The request the recovery holds is the download's.
        restore: (request, all) => {
            assert.ok(isDownloadRequest(request));
            value = restoreDownloadPending(value, request, all);
            return true;
        } });
    recovery.failSend("/run/download_whisper_weight", { weight_type: "small" }, undefined);
    assert.deepEqual(value.data.map(item => item.is_pending), [false, true]);
    recovery.receive({ endpoint: "/run/download_whisper_weight", status: 404, result: { data: "medium" } }, () => true);
    assert.deepEqual(value.data.map(item => item.is_pending), [false, true]);
});
