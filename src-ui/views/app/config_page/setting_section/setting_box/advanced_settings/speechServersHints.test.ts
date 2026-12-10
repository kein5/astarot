import assert from "node:assert/strict";
import { Children } from "react";
import { test } from "vitest";
import { hooks, loadModule, find, findIn, nodesIn, kitStandIns, treeNode, unchecked } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import type { SpeechProfile } from "../../../../../../logics/voice/useSpeechServers.ts";
import * as modelCatalog from "../../../../../../logics/voice/modelCatalog.ts";
import { CORE_MODEL_KINDS } from "../../../../../../logics/test/coreAnswers.ts";
import { rebaseDraft } from "../../../../../../logics/voice/draftRebase.ts";

const all = (tree: unknown, predicate: (node: TreeNode) => boolean) => nodesIn(tree).filter(predicate);
// The tests stand in for the form's hook; the page's edits go through the draft's own updater
// (ifDrafted, #1655 ★4), taken from the hook's module.
const draftUpdater = async () => (await loadModule<typeof import("../../../../../../logics/voice/useSettingsDraft.tsx")>(
    new URL("../../../../../../logics/voice/useSettingsDraft.tsx", import.meta.url), hooks(), { "./draftRebase": { rebaseDraft } })).ifDrafted;
// The elements straight inside a node, as React keeps them (no false or null).
const childrenOf = (node: TreeNode) => Children.toArray(node.props.children).map(child => treeNode(child)).filter(child => child !== null);
// The box under a server group's legend, which holds everything else of the group (#1403).
const boxOf = (group: TreeNode) => {
    const box = childrenOf(group).find(node => node.props.className === "group_content");
    assert.ok(box, "the group holds a box under its legend");
    return box;
};

// #614: the speech.cpp servers' descriptions go to the parts that show them as hints on a reviewed
// page (the fold's title, a row's label, the checkbox's name); the readouts and warnings stay.
interface Options {
    cpuBuild?: string;
    gpuBuild?: string;
    devices?: { kind: string; name: string; label: string }[];
    // The saved settings are gone after the draft was made (the core stopped): null.
    unloaded?: boolean;
}

async function render({ cpuBuild = "separate", gpuBuild = "ready", devices = [{ kind: "gpu", name: "gpu0", label: "GPU" }], unloaded = false }: Options = {},
    props: { needed?: boolean; embedded?: boolean } = {}) {
    const runtime = hooks();
    const profile = { model: "", voice_file: "", vad_model: "", diarization_model: "", device: "auto", low_latency: false };
    const settings = { profiles: { japanese: { ...profile }, asr: { ...profile } } };
    const { SpeechServers } = await loadModule<typeof import("./SpeechServers.tsx")>(new URL("./SpeechServers.tsx", import.meta.url), runtime, {
        "../../../../../../logics/transcription/listeningModel": await import("../../../../../../logics/transcription/listeningModel.ts"),
        "../../../../../../logics/voice/useSpeechServers": { useSpeechServers: () => ({ settings: unloaded ? null : settings, state: {}, devices,
            builds: { cpu_build: cpuBuild, gpu_build: gpuBuild }, error: null, send() {}, updateError() {} }) },
        "../../../../../../logics/voice/useSettingsDraft": { ifDrafted: await draftUpdater(),
            useSettingsDraft: () => ({ draft: settings, setDraft() {}, saving: false, dirty: false, submit() {}, navigationDialog: null }) },
        "./ModelDownloads": { ModelDownloads: "downloads", HardwareReadout: "hardware" },
        // The kinds the core sends with the catalog (#1579): its voices are the TTS servers.
        "../../../../../../logics/voice/useModelDownloads": { useModelKinds: () => CORE_MODEL_KINDS },
        "../../../../../../logics/voice/modelCatalog": modelCatalog,
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/setup_section/SetupSection": { SetupSection: "setup" },
        "../_components/form_row/FormRow": { FormRow: "form-row" },
        "../_components/path_field/PathField": { PathField: "path-field" },
        "../_components/hint/HintCheck": { HintCheck: "hint-check" },
        "../_components/custom_model_link/CustomModelLink": { CustomModelLink: "custom-model" },
        "../_components/fold/Fold": { Fold: "fold" },
        "../../../../../../logics/common/pathExample": { pathExample: (name: string) => name },
        "@logics_configs": { useAdvancedSettings: () => ({ currentStartSpeechServersAtLaunch: { data: false, state: "ok" },
            toggleStartSpeechServersAtLaunch() {} }) },
    });
    return runtime.render(SpeechServers, { profiles: ["japanese", "asr"], ...props });
}

test("the servers' descriptions are the fold's, the rows' and the checkbox's; no paragraph is left", async () => {
    const tree = await render();
    assert.equal(findIn(tree, node => node.type === "setup").props.desc, "speech_servers.help");
    const rows = all(tree, node => node.type === "form-row").map(node => [node.props.label, node.props.description]);
    assert.deepEqual(rows, [
        // Each path is a row of its own (#1231); which GPUs the choices use, then what "CPU" runs on this platform.
        ["speech_servers.model", undefined], ["speech_servers.voice_file", undefined],
        ["speech_servers.device", "speech_servers.device_help\nspeech_servers.cpu_build_separate"],
        ["speech_servers.model", undefined], ["speech_servers.vad_model", undefined],
        ["speech_servers.diarization_model", "speech_servers.diarization_help"],
        ["speech_servers.device", "speech_servers.device_help\nspeech_servers.cpu_build_separate"],
    ]);
    const checks = all(tree, node => node.type === "hint-check").map(node => [node.props.label, node.props.description, node.props.checked]);
    assert.deepEqual(checks, [["speech_servers.low_latency", "speech_servers.low_latency_help", false],
        ["speech_servers.start_at_launch", "speech_servers.start_at_launch_help", false]]);
    assert.ok(!find(tree, node => node.type === "description"));
});

// #1230: the page says when its feature needs a model set here, and the fold starts open then. On
// the TTS page the servers sit inside the voice settings' section, which frames them.
test("the fold is needed as the page says, and an embedded part has no frame of its own", async () => {
    const plain = await render();
    assert.equal(findIn(plain, node => node.type === "setup").props.needed, false);
    assert.equal(plain.props.className, "container");
    const embedded = await render({}, { needed: true, embedded: true });
    assert.equal(findIn(embedded, node => node.type === "setup").props.needed, true);
    assert.deepEqual([embedded.type, embedded.props.className, embedded.props["aria-label"]], ["section", undefined, "speech_servers.title"]);
});

test("a device row has no description to show when nothing applies; the missing GPU build stays a warning", async () => {
    const tree = await render({ cpuBuild: "none", gpuBuild: "unavailable", devices: [] });
    assert.equal(findIn(tree, node => node.type === "form-row" && node.props.label === "speech_servers.device").props.description, undefined);
    const warnings = all(tree, node => node.type === "readout" && node.props.tone === "warning");
    assert.equal(warnings.length, 2, "one per server");
    assert.equal(findIn(warnings[0], node => node.type === "p").props.children, "speech_servers.gpu_build_unavailable");
});

// A server's paths are the kit's monospaced fields, start and stop are the kit's primary and quiet
// buttons, and reload is its plain button. Each waits as before: start for a saved model (and the
// VAD model for speech recognition), stop for something to stop, reload for no unsaved edit.
interface Server { state?: Record<string, unknown>; dirty?: boolean; saving?: boolean;
    model?: string; vad?: string; listening?: string; atLaunch?: { data?: unknown; state?: string } }
async function server({ state = {}, dirty = false, saving = false, model = "m.gguf", vad = "v.gguf", listening = "",
    atLaunch = { data: false, state: "ok" } }: Server) {
    const runtime = hooks(), sent: [string, unknown][] = [], edits: unknown[] = [], toggled: unknown[] = [];
    const profile = { model, voice_file: "", vad_model: vad, diarization_model: "", device: "auto", low_latency: false };
    const settings = { profiles: { japanese: { ...profile }, asr: { ...profile, listening_model: listening } } };
    const { SpeechServers } = await loadModule<typeof import("./SpeechServers.tsx")>(new URL("./SpeechServers.tsx", import.meta.url), runtime, {
        // A label that carries a server's state shows it, so each readout says whose state is whose.
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: { state?: string }) => values?.state ? `${key} ${values.state}` : key }) },
        "../../../../../../logics/transcription/listeningModel": await import("../../../../../../logics/transcription/listeningModel.ts"),
        "../../../../../../logics/voice/useSpeechServers": { useSpeechServers: () => ({ settings, state, devices: [],
            builds: { cpu_build: "separate", gpu_build: "ready" }, error: null,
            send: (endpoint: string, body?: unknown) => sent.push([endpoint, body]), updateError() {} }) },
        "../../../../../../logics/voice/useSettingsDraft": { ifDrafted: await draftUpdater(), useSettingsDraft: () => ({ draft: settings, setDraft: (next: unknown) => edits.push(next),
            saving, dirty, submit() {}, navigationDialog: null }) },
        "./ModelDownloads": { ModelDownloads: "downloads", HardwareReadout: "hardware" },
        // The kinds the core sends with the catalog (#1579): its voices are the TTS servers.
        "../../../../../../logics/voice/useModelDownloads": { useModelKinds: () => CORE_MODEL_KINDS },
        "../../../../../../logics/voice/modelCatalog": modelCatalog,
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/setup_section/SetupSection": { SetupSection: "setup" },
        "../_components/form_row/FormRow": { FormRow: "form-row" },
        "../_components/path_field/PathField": { PathField: "path-field" },
        "../_components/hint/HintCheck": { HintCheck: "hint-check" },
        "../_components/custom_model_link/CustomModelLink": { CustomModelLink: "custom-model" },
        "../_components/fold/Fold": { Fold: "fold" },
        "../../../../../../logics/common/pathExample": { pathExample: (name: string) => name },
        "@logics_configs": { useAdvancedSettings: () => ({ currentStartSpeechServersAtLaunch: atLaunch,
            toggleStartSpeechServersAtLaunch: () => toggled.push(true) }) },
    });
    const tree = runtime.render(SpeechServers, { profiles: ["japanese", "asr"] });
    const buttons = all(tree, node => node.type === kitStandIns.Button);
    const named = (words: string) => buttons.filter(node => node.props.children === words);
    // A row's readouts (0 Japanese TTS, 1 ASR + VAD): each one's first line, the state, and its tone.
    const readoutsOf = (index: number) => all(all(tree, node => node.type === "fieldset")[index], node => node.type === "readout")
        .map(node => [findIn(node, child => child.type === "p").props.children, node.props.tone]);
    const setup = findIn(tree, node => node.type === "setup").props;
    // The starts and stops sent, without the page's reads.
    const runs = () => sent.filter(([endpoint]) => endpoint.startsWith("/run/"));
    const atLaunchCheck = findIn(tree, node => node.type === "hint-check" && node.props.label === "speech_servers.start_at_launch").props;
    return { tree, sent, runs, edits, toggled, named, fields: all(tree, node => node.type === "path-field"), readouts: readoutsOf(1), readoutsOf,
        summary: setup.status, attention: setup.attention, atLaunchCheck };
}

// #1231: each path is a path field, the kit's monospaced field with the button that picks a GGUF
// file beside it; a picked path is an edit, as a typed one is.
test("a server's paths are path fields that pick GGUF files, and they wait while the server is busy", async () => {
    const idle = await server({ state: { japanese: { state: "stopped", generation: 1 }, asr: { state: "stopped", generation: 2 } } });
    assert.deepEqual(idle.fields.map(field => field.props.label), ["speech_servers.model", "speech_servers.voice_file",
        "speech_servers.model", "speech_servers.vad_model", "speech_servers.diarization_model"]);
    assert.ok(idle.fields.every(field => field.props.disabled === false && field.props.maxLength === 4096));
    assert.ok(idle.fields.every(field => JSON.stringify(field.props.pick) === JSON.stringify({ kind: "file", extensions: ["gguf"] })));
    assert.ok(idle.fields.some(field => field.props.value === "m.gguf"));
    idle.fields[0].props.onChange("other.gguf");
    assert.equal(idle.edits.length, 1);
    for (const busy of [{ state: { japanese: { state: "ready" }, asr: { state: "ready" } } }, { state: {} },
        { state: { japanese: { state: "stopping" }, asr: { state: "preparing" } } }]) {
        assert.ok((await server(busy)).fields.every(field => field.props.disabled === true), JSON.stringify(busy));
    }
    // A save that waits leaves the fields usable, so focus stays where it was (#1111).
    const saving = await server({ saving: true, state: { japanese: { state: "stopped" }, asr: { state: "stopped" } } });
    assert.ok(saving.fields.every(field => field.props.disabled === false));
});

// #1266 (decided on 2026-11-27): in each server group the default models' download comes first,
// and the paths of a model of one's own follow in a closed fold, with the guide to them.
test("each server group offers the default models first and keeps the paths of one's own in a closed fold", async () => {
    const s = await server({ state: { japanese: { state: "stopped", generation: 1 }, asr: { state: "stopped", generation: 2 } } });
    const groups = all(s.tree, node => node.type === "fieldset");
    assert.equal(groups.length, 2);
    for (const [group, name] of groups.map((group, i) => [group, ["japanese", "asr"][i]] as const)) {
        const parts = Children.toArray(boxOf(group).props.children).map(child => treeNode(child)?.type);
        assert.ok(parts.indexOf("downloads") >= 0 && parts.indexOf("downloads") < parts.indexOf("fold"), name);
        const fold = all(group, node => node.type === "fold")[0];
        assert.deepEqual([fold.props.summary, fold.props.size, fold.props.open, fold.props["data-own-model"]], ["speech_servers.own_model", "link", undefined, name]);
        assert.equal(all(fold, node => node.type === "custom-model").length, 1, "the guide to one's own model");
        assert.deepEqual(all(fold, node => node.type === "path-field").map(field => field.props.label),
            name === "asr" ? ["speech_servers.model", "speech_servers.vad_model", "speech_servers.diarization_model"] : ["speech_servers.model", "speech_servers.voice_file"]);
    }
    // No path field and no guide outside the folds.
    assert.equal(all(s.tree, node => node.type === "path-field").length, 5);
    assert.equal(all(s.tree, node => node.type === "custom-model").length, 2);
});

// #1398 ★2 (decided on 2026-11-28): no server has a start or a stop in Settings; the reload of the
// whole fold stays, and waits for an unsaved edit or a save as before.
test("the fold's reload is the kit's plain button and waits for an edit or a save", async () => {
    const stopped = { japanese: { state: "stopped", generation: 7 }, asr: { state: "stopped", generation: 8 } };
    const s = await server({ state: stopped });
    // Opening the page reads the servers' settings, their state and the devices.
    assert.deepEqual(s.sent, [["/get/data/speech_server_settings", undefined], ["/get/data/speech_server_state", undefined],
        ["/get/data/speech_server_devices", undefined]]);
    const [reload] = s.named("speech_servers.reload");
    assert.deepEqual([reload.props.tone, reload.props.disabled], [undefined, false]);
    reload.props.onClick();
    assert.deepEqual(s.sent.slice(-3), [["/get/data/speech_server_settings", undefined], ["/get/data/speech_server_state", undefined],
        ["/get/data/speech_server_devices", { refresh: true }]]);
    assert.ok(!s.sent.some(([endpoint]) => endpoint === "/run/start_speech_server" || endpoint === "/run/stop_speech_server"), "the page started or stopped a server");
    for (const held of [{ dirty: true }, { saving: true }]) {
        const h = await server({ ...held, state: stopped });
        assert.equal(h.named("speech_servers.reload")[0].props.disabled, true, JSON.stringify(held));
    }
});

// A server's readout takes its tone from the server's phase: a change on its way warns. Its
// progress is the start, which runs while the server prepares and is done once it is ready.
test("each server's readout takes its tone and progress from the server's phase", async () => {
    const phases = [["stopped", "neutral", undefined], ["preparing", "warning", "working"], ["ready", "active", "done"],
        ["stopping", "warning", undefined], ["failed", "failed", undefined]] as const;
    for (const [phase, tone, progress] of phases) {
        const s = await server({ state: { japanese: { state: phase, generation: 1 }, asr: { state: "stopped", generation: 2 } } });
        const readout = findIn(all(s.tree, node => node.type === "fieldset")[0], node => node.type === "readout");
        assert.deepEqual([readout.props.tone, readout.props.progress], [tone, progress], phase);
    }
});

// #1396 (decided on 2026-11-28): with a model of Listening's own, the ASR + VAD row runs two servers,
// Mic input's and Listening's own (#1242). The state shows each, with whose it is, so that
// Listening's running server is not read as stopped; each failure is said under its own readout;
// and the row's paths wait while either server runs. With one model for both, the row is Mic
// input's server as before, but Listening's server that still runs is shown.
test("the state of the ASR + VAD row shows each recognition server it runs", async () => {
    const stopped = { japanese: { state: "stopped", generation: 7 }, asr: { state: "stopped", generation: 8 }, asr_listening: { state: "stopped", generation: 3 } };
    const s = await server({ state: stopped, listening: "l.gguf" });
    assert.deepEqual(s.readouts, [["speech_servers.state_of_asr speech_servers.state_stopped", "neutral"],
        ["speech_servers.state_of_asr_listening speech_servers.state_stopped", "neutral"]]);
    assert.equal(s.summary, "speech_servers.japanese: speech_servers.model_set · speech_servers.state_stopped / speech_servers.asr: " +
        "speech_servers.model_set · speech_servers.state_of_asr speech_servers.state_stopped · speech_servers.state_of_asr_listening speech_servers.state_stopped");
    assert.equal(s.attention, false, "nothing to fix");
    // A server the state does not list yet is not confirmed.
    const unlisted = await server({ state: { ...stopped, asr_listening: undefined }, model: "", listening: "l.gguf" });
    assert.deepEqual(unlisted.readouts, [["speech_servers.state_of_asr speech_servers.state_stopped", "neutral"],
        ["speech_servers.state_of_asr_listening speech_servers.state_unknown", "neutral"]]);
    assert.match(unlisted.summary, /speech_servers\.asr: speech_servers\.model_unset · /);

    // Listening's server runs alone, as its switch started it: the state says so and the paths wait.
    const listening = await server({ state: { ...stopped, asr_listening: { state: "ready", generation: 4 } }, listening: "l.gguf" });
    assert.deepEqual(listening.readouts, [["speech_servers.state_of_asr speech_servers.state_stopped", "neutral"],
        ["speech_servers.state_of_asr_listening speech_servers.state_ready", "active"]]);
    assert.ok(listening.fields.slice(2).every(field => field.props.disabled === true), "the asr row's paths wait while one of its servers runs");

    // Listening's failure is said in its own words, under its own readout, and holds the fold open.
    const failed = await server({ state: { ...stopped, asr: { state: "ready", generation: 9 },
        asr_listening: { state: "failed", generation: 4, error_code: "speech_server_out_of_memory" } }, listening: "l.gguf" });
    assert.deepEqual(failed.readouts, [["speech_servers.state_of_asr speech_servers.state_ready", "active"],
        ["speech_servers.state_of_asr_listening speech_servers.state_failed", "failed"]]);
    const asrGroup = all(failed.tree, node => node.type === "fieldset")[1];
    const parts = all(asrGroup, node => node.type === "readout" || node.props?.role === "alert")
        .map(node => node.type === "readout" ? "readout" : node.props.children);
    // In its switch's words, which turn the switch on again, before the server's own (#1396).
    assert.deepEqual(parts, ["readout", "readout", ["realtime_toggle.speech_server_out_of_memory", "speech_servers.errors.speech_server_out_of_memory"]]);
    assert.equal(findIn(failed.tree, node => node.type === "setup").props.attention, true);

    for (const shared of ["", "m.gguf"]) {
        const one = await server({ state: stopped, listening: shared });
        assert.deepEqual(one.readouts, [["speech_servers.state_stopped", "neutral"]], shared);
        assert.match(one.summary, /speech_servers\.asr: speech_servers\.model_set · speech_servers\.state_stopped$/);
    }
    const left = await server({ state: { ...stopped, asr_listening: { state: "ready", generation: 4 } } });
    assert.deepEqual(left.readouts, [["speech_servers.state_of_asr speech_servers.state_stopped", "neutral"],
        ["speech_servers.state_of_asr_listening speech_servers.state_ready", "active"]]);
    assert.deepEqual(left.readoutsOf(0), [["speech_servers.state_stopped", "neutral"]], "the TTS row is its own server alone");

    // Moved under each readout, a server's own lines stay: the low-latency standby, a notice, and
    // the standby's failure.
    const standby = await server({ state: { ...stopped, japanese: { state: "ready", generation: 7, notice: "speech_server_cpu_fallback",
        low_latency: { state: "ready", error_code: "speech_server_low_latency_failed" } } } });
    const japanese = all(standby.tree, node => node.type === "fieldset")[0];
    assert.deepEqual(all(findIn(japanese, node => node.type === "readout"), node => node.type === "p").map(node => node.props.children),
        ["speech_servers.state_ready", "speech_servers.low_latency_ready", "speech_servers.notices.speech_server_cpu_fallback"]);
    assert.deepEqual(all(japanese, node => node.props?.role === "alert").map(node => node.props.children), ["speech_servers.low_latency_failed"]);
    assert.equal(standby.attention, true);
});

// #1403: what a server group holds comes and goes with its servers (Listening's own server, a
// failure, the low-latency standby's failure), always inside the one box under the legend.
// Chromium dropped the layout of the catalog in the group when Listening's state was added straight
// into the <fieldset> (tests/integration/speechServerCatalog.spec.ts).
test("a server group holds its legend and one box, whatever its servers do", async () => {
    const stopped = { japanese: { state: "stopped", generation: 7 }, asr: { state: "stopped", generation: 8 } };
    const cases = [
        await server({ state: stopped }),
        await server({ state: { ...stopped, asr_listening: { state: "stopped", generation: 3 } }, listening: "l.gguf" }),
        await server({ state: { japanese: { state: "ready", generation: 7, low_latency: { state: "ready", error_code: "speech_server_low_latency_failed" } },
            asr: { state: "failed", generation: 8, error_code: "speech_server_out_of_memory" },
            asr_listening: { state: "failed", generation: 3, error_code: "speech_server_out_of_memory" } }, listening: "l.gguf" }),
    ];
    for (const [index, { tree }] of cases.entries()) {
        const groups = all(tree, node => node.type === "fieldset");
        assert.equal(groups.length, 2);
        for (const group of groups) {
            assert.deepEqual(childrenOf(group).map(node => node.type), ["legend", "div"], `case ${index}`);
            assert.ok(all(boxOf(group), node => node.type === "readout").length > 0, "the readouts are in the box");
        }
    }
});

// #1396 (decided on 2026-11-28): the main switches start and stop the speech recognition servers,
// and nothing else does. #1398 ★2 (decided on the same day): the TTS rows lose theirs too, since a
// TTS model's sample starts its server. No row has a Start or a Stop, whatever its servers do.
// Reload stays for the whole fold.
test("no row has a start or a stop, whatever its servers do", async () => {
    const states = [{ japanese: { state: "stopped", generation: 7 }, asr: { state: "stopped", generation: 8 } },
        { japanese: { state: "ready", generation: 7 }, asr: { state: "ready", generation: 9 }, asr_listening: { state: "failed", generation: 3 } }];
    for (const state of states) {
        for (const listening of ["", "l.gguf"]) {
            const s = await server({ state, listening });
            const groups = all(s.tree, node => node.type === "fieldset");
            const named = (group: TreeNode) => all(group, node => node.type === kitStandIns.Button).map(node => node.props.children);
            assert.deepEqual([named(groups[0]), named(groups[1])], [[], []], JSON.stringify({ state, listening }));
            assert.deepEqual(s.named("speech_servers.reload").length, 1);
        }
    }
    // A TTS server's failure keeps the server's own words.
    const tts = await server({ state: { japanese: { state: "failed", generation: 7, error_code: "speech_server_exited" }, asr: { state: "stopped", generation: 8 } } });
    const japanese = all(tts.tree, node => node.type === "fieldset")[0];
    assert.deepEqual(all(japanese, node => node.props?.role === "alert").map(node => node.props.children), [["speech_servers.errors.speech_server_exited"]]);
});

// #1334: the page stays when the saved settings are gone under a draft (it stopped with a
// TypeError before): the draft stands in for them, so nothing reads as edited.
test("a draft without its saved settings is drawn as with them, with nothing taken as edited", async () => {
    const parts = (tree: unknown) => all(tree, node => node.type === "downloads")
        .map(node => [node.props.blocked, node.props.expected, node.props.deviceMode]);
    const unloaded = parts(await render({ unloaded: true }));
    assert.equal(unloaded.length, 2);
    assert.deepEqual(unloaded, parts(await render()));
    assert.ok(unloaded.every(([blocked]) => blocked !== "edited"));
});

// #1154: the choice to start the servers at launch is one setting for every server, saved at once
// (not with the servers' form). It shows the saved value, waits while it saves, and a running
// server or an unsaved edit does not hold it back: the launch reads it.
test("the choice to start the servers at launch shows the saved value and saves at once", async () => {
    const off = await server({ state: { japanese: { state: "stopped" }, asr: { state: "stopped" } } });
    assert.deepEqual([off.atLaunchCheck.checked, off.atLaunchCheck.disabled], [false, false]);
    off.atLaunchCheck.onChange({ target: { checked: true } });
    assert.deepEqual([off.toggled.length, off.edits.length, off.sent.filter(([endpoint]) => endpoint.startsWith("/set/")).length], [1, 0, 0]);
    const busy = await server({ dirty: true, state: { japanese: { state: "ready" }, asr: { state: "ready" } }, atLaunch: { data: true, state: "ok" } });
    assert.deepEqual([busy.atLaunchCheck.checked, busy.atLaunchCheck.disabled], [true, false]);
    const saving = await server({ state: {}, atLaunch: { data: false, state: "pending" } });
    assert.deepEqual([saving.atLaunchCheck.disabled, saving.atLaunchCheck["aria-busy"]], [true, true]);
});

// The page with a settings draft of its own: what the form writes, its edits and commits, and the
// words the page has (a list of keys takes the first one that exists, else its defaultValue, as
// i18next does).
interface Form { profiles?: SpeechProfile[]; devices?: { kind: string; name: string; label: string }[]; devicesLoaded?: boolean;
    builds?: { cpu_build: string | null; gpu_build: string | null }; device?: string;
    draftAsr?: Record<string, unknown>; state?: Record<string, unknown>; error?: string | null; words?: string[] }
async function form({ profiles = ["japanese", "asr"], devices = [], devicesLoaded = true,
    builds = { cpu_build: "separate", gpu_build: "ready" }, device = "auto", draftAsr = {}, state = {}, error = null, words = [] }: Form = {}) {
    const runtime = hooks(), sent: unknown[][] = [], edits: unknown[] = [], commits: unknown[] = [];
    let options: { patch?: (value: unknown, write?: unknown) => unknown } = {};
    const profile = { model: "m.gguf", voice_file: "", vad_model: "v.gguf", diarization_model: "", listening_model: "", device, low_latency: false };
    const settings = { profiles: { japanese: { ...profile }, asr: { ...profile } } };
    const draft = { profiles: { japanese: { ...profile }, asr: { ...profile, ...draftAsr } } };
    const t = (key: string | string[], values?: { defaultValue?: string }) => {
        if (!Array.isArray(key)) return key;
        return key.find(each => words.includes(each)) ?? values?.defaultValue ?? "";
    };
    const { SpeechServers } = await loadModule<typeof import("./SpeechServers.tsx")>(new URL("./SpeechServers.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t }) },
        "../../../../../../logics/transcription/listeningModel": await import("../../../../../../logics/transcription/listeningModel.ts"),
        "../../../../../../logics/voice/useSpeechServers": { useSpeechServers: () => ({ settings, state, devices, devicesLoaded,
            builds, error,
            send: (...args: unknown[]) => { sent.push(args); return "sent"; }, updateError() {} }) },
        "../../../../../../logics/voice/useSettingsDraft": { ifDrafted: await draftUpdater(), useSettingsDraft: (_saved: unknown, _error: unknown, _update: unknown, given: typeof options) => {
            options = given;
            return { draft, setDraft: (next: unknown) => edits.push(next), saving: false, dirty: false,
                commit: () => commits.push(true), groupProps: { onBlur() {} } };
        } },
        "./ModelDownloads": { ModelDownloads: "downloads", HardwareReadout: "hardware" },
        "../../../../../../logics/voice/useModelDownloads": { useModelKinds: () => CORE_MODEL_KINDS },
        "../../../../../../logics/voice/modelCatalog": modelCatalog,
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/setup_section/SetupSection": { SetupSection: "setup" },
        "../_components/form_row/FormRow": { FormRow: "form-row" },
        "../_components/path_field/PathField": { PathField: "path-field" },
        "../_components/hint/HintCheck": { HintCheck: "hint-check" },
        "../_components/custom_model_link/CustomModelLink": { CustomModelLink: "custom-model" },
        "../_components/fold/Fold": { Fold: "fold" },
        "../../../../../../logics/common/pathExample": { pathExample: (name: string) => name },
        "@logics_configs": { useAdvancedSettings: () => ({ currentStartSpeechServersAtLaunch: { data: false, state: "ok" },
            toggleStartSpeechServersAtLaunch() {} }) },
    });
    const render = () => runtime.render(SpeechServers, { profiles });
    // An edit applied to the draft, as React would apply setDraft's update.
    const applied = (index: number) => {
        const edit = edits[index];
        assert.equal(typeof edit, "function", "an edit is an update of the draft");
        return unchecked<(previous: unknown) => unknown>(edit)(draft);
    };
    return { render, sent, edits, commits, applied, write: (value: unknown, write?: unknown) => options.patch?.(value, write) };
}

// #1111: the form saves itself through the servers' settings write, and each field edits its own
// profile's value only.
test("each field edits its own profile in the draft, and the form saves through the servers' settings", async () => {
    const s = await form({ state: { japanese: { state: "stopped", generation: 1 }, asr: { state: "stopped", generation: 2 } } });
    const tree = s.render();
    const paths = all(tree, node => node.type === "path-field");
    paths.at(-1)?.props.onChange("/models/who.gguf");
    const asrGroup = all(tree, node => node.type === "fieldset")[1];
    findIn(asrGroup, node => node.type === "select").props.onChange({ target: { value: "cpu" } });
    findIn(tree, node => node.type === "hint-check" && node.props.label === "speech_servers.low_latency").props.onChange({ target: { checked: true } });
    // Test data: the draft the page edits, with only the fields it reads.
    const [who, device, lowLatency] = unchecked<{ profiles: Record<string, Record<string, unknown>> }[]>([0, 1, 2].map(s.applied));
    assert.deepEqual([who.profiles.asr.diarization_model, who.profiles.asr.model, who.profiles.japanese.diarization_model], ["/models/who.gguf", "m.gguf", ""]);
    assert.deepEqual([device.profiles.asr.device, device.profiles.japanese.device], ["cpu", "auto"]);
    assert.deepEqual([lowLatency.profiles.japanese.low_latency, lowLatency.profiles.asr.low_latency], [true, false]);
    assert.equal(s.write({ profiles: {} }, { quiet: true }), "sent");
    assert.deepEqual(s.sent.at(-1), ["/set/data/speech_server_settings", { profiles: {} }, { quiet: true }]);
    // Enter in a field submits the form: it saves the draft, and the page does not reload.
    const event = { prevented: false, preventDefault: () => { event.prevented = true; } };
    findIn(tree, node => node.type === "form").props.onSubmit(event);
    assert.deepEqual([event.prevented, s.commits.length], [true, 1]);
});

// A changed path the catalog would replace holds its downloads' Apply, as an edited model does.
test("an edited diarization path holds the recognition catalog's Apply, and leaves the TTS catalog alone", async () => {
    const s = await form({ draftAsr: { diarization_model: "/models/who.gguf" },
        state: { japanese: { state: "stopped", generation: 1 }, asr: { state: "stopped", generation: 2 } } });
    assert.deepEqual(all(s.render(), node => node.type === "downloads").map(node => node.props.blocked), [false, "edited"]);
});

// A saved GPU that is gone, or an integrated one an older version saved, stays the choice shown,
// so saving never changes it silently; the integrated one cannot be picked again.
test("a saved device not among the separate GPUs stays in the list: an integrated GPU kept but not offered, a missing one kept", async () => {
    const devices = [{ kind: "gpu", name: "Vulkan0", label: "Radeon" }, { kind: "igpu", name: "Vulkan1", label: "Intel UHD" }];
    const options = async (device: string) => all(findIn((await form({ devices, device, profiles: ["japanese"],
        state: { japanese: { state: "stopped", generation: 1 } } })).render(), node => node.type === "select"), node => node.type === "option")
        .map(node => [node.props.value, node.props.children, node.props.disabled]);
    assert.deepEqual(await options("Vulkan1"), [["auto", "speech_servers.auto", undefined], ["cpu", "speech_servers.cpu", undefined],
        ["gpu", "speech_servers.gpu", undefined], ["Vulkan0", "speech_servers.device_named", false], ["Vulkan1", "speech_servers.device_integrated", true]]);
    assert.deepEqual((await options("Vulkan7")).slice(3), [["Vulkan0", "speech_servers.device_named", false], ["Vulkan7", "speech_servers.device_missing", false]]);
    assert.deepEqual((await options("Vulkan0")).slice(3), [["Vulkan0", "speech_servers.device_named", false]]);
});

// Before the lazy device list arrives, a saved named GPU stays as-is instead of flashing "not found".
test("before the device list loads, a saved named GPU is kept without showing missing and marks select busy", async () => {
    const pendingTree = (await form({ devices: [], devicesLoaded: false, builds: { cpu_build: null, gpu_build: null },
        device: "Vulkan0", profiles: ["japanese"], state: { japanese: { state: "stopped", generation: 1 } } })).render();
    const pendingSelect = findIn(pendingTree, node => node.type === "select");
    assert.equal(pendingSelect.props["aria-busy"], true);
    assert.deepEqual(all(pendingSelect, node => node.type === "option").map(node => [node.props.value, node.props.children, node.props.disabled]),
        [["auto", "speech_servers.auto", undefined], ["cpu", "speech_servers.cpu", undefined],
            ["gpu", "speech_servers.gpu", undefined], ["Vulkan0", "Vulkan0", false]]);

    const loadedTree = (await form({ devices: [], devicesLoaded: true, device: "Vulkan0", profiles: ["japanese"],
        state: { japanese: { state: "stopped", generation: 1 } } })).render();
    const loadedSelect = findIn(loadedTree, node => node.type === "select");
    assert.equal(loadedSelect.props["aria-busy"], undefined);
    assert.deepEqual(all(loadedSelect, node => node.type === "option").map(node => [node.props.value, node.props.children, node.props.disabled]),
        [["auto", "speech_servers.auto", undefined], ["cpu", "speech_servers.cpu", undefined], ["Vulkan0", "speech_servers.device_missing", false]]);
});

// The recognition page has no TTS server: no shared GPU reading, and the guide is the recognition one.
test("a page without a TTS server reads no GPU for engines and guides to a recognition model of one's own", async () => {
    const tree = (await form({ profiles: ["asr"], state: { asr: { state: "stopped", generation: 2 } } })).render();
    assert.equal(find(tree, node => node.type === "hardware"), null);
    assert.deepEqual(all(tree, node => node.type === "custom-model").map(node => node.props.section), ["asr"]);
});

// A server's failure and the page's error are said in the screen's words; a code with none says itself.
test("a server's failure without words of its own says its code, and the page's error is said in its words", async () => {
    const failed = { japanese: { state: "failed", generation: 1, error_code: "speech_server_new_code" }, asr: { state: "stopped", generation: 2 } };
    const known = await form({ state: failed, error: "speech_server_settings_invalid", words: ["voice_ui.errors.speech_server_settings_invalid"] });
    const tree = known.render();
    const alerts = all(tree, node => node.props?.role === "alert").map(node => node.props.children);
    assert.deepEqual(alerts, ["speech_server_new_code", "voice_ui.errors.speech_server_settings_invalid"]);
    // A page error with no words names its code.
    const unknown = await form({ state: { japanese: { state: "stopped", generation: 1 }, asr: { state: "stopped", generation: 2 } }, error: "brand_new" });
    assert.deepEqual(all(unknown.render(), node => node.props?.role === "alert").map(node => node.props.children), ["brand_new"]);
});
