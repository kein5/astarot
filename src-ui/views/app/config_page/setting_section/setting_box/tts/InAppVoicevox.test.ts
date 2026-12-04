import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, find, findIn, nodesIn, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import type { EngineVoices, VoiceSettings } from "../../../../../../logics/voice/useVoice.ts";
import type { VcRuntimeCatalog } from "../../../../../../logics/voice/useVcRuntimes.ts";
import type { TtsDraftSetter } from "./TtsEngine.tsx";
import { localeAt, readLocale } from "../../../../../../logics/test/locales.ts";
import { coreAnswerOf } from "../../../../../../logics/test/coreAnswers.ts";

// In-app VOICEVOX's voice part (ADR-019), with the voice hook and the readout stubbed. `runtimes`:
// the runtime catalog the page holds (none by default).
async function setup(draft: VoiceSettings, engineVoices: EngineVoices | null, runtimes: VcRuntimeCatalog | null = null) {
    const runtime = hooks();
    const sent: [string, unknown][] = [];
    const state: { draft: VoiceSettings } = { draft: { ...draft } };
    const module = await loadModule<typeof import("./InAppVoicevox.tsx")>(new URL("./InAppVoicevox.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { isTauri: () => false },
        "@tauri-apps/plugin-opener": { openUrl: async () => {} },
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ engineVoices, send: (endpoint: string, data: unknown) => sent.push([endpoint, data]) }) },
        "../../../../../../logics/voice/useVcRuntimes": { useVcRuntimes: () => ({ catalog: runtimes, send: (endpoint: string) => sent.push([endpoint, undefined]) }) },
        "../../../../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ catalog: { catalog_version: "v", models: [{ id: "voicevox-vvm-0", target: "voicevox" }, { id: "irodori-v41-f16", target: "japanese" }] } }) },
        "../../../../../../logics/voice/modelRestrictions": await import("../../../../../../logics/voice/modelRestrictions.ts"),
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/form_row/FormRow": { FormRow: "row" },
        "../_components/description/Description": { Description: "description" },
        "../advanced_settings/VcRuntimeSetup": { VcRuntimeSetup: "runtime-setup" },
        "../advanced_settings/ModelDownloads": { ModelDownloads: "model-downloads" },
    });
    const setDraft: TtsDraftSetter = update => {
        const next = typeof update === "function" ? update(state.draft) : update;
        assert.ok(next);
        state.draft = next;
    };
    const render = () => runtime.render(module.InAppVoicevoxVoice, { draft: state.draft, setDraft });
    const setup = hooks();
    const renderSetup = () => setup.render(module.InAppVoicevoxSetup, {});
    // The hook runs on the runtime the module's hooks are bound to: a setup that renders nothing else.
    const renderOffered = () => runtime.render(() => String(module.useInAppVoicevoxOffered()));
    return { sent, state, render, renderSetup, renderOffered, module, unmount: () => { runtime.unmount(); setup.unmount(); } };
}

const voice = (id: string, speaker: string, style: string, extra: object = {}) => ({ id, speaker, style, model: "voicevox-vvm-0", ...extra });
const zundamon = voice("3", "ずんだもん", "ノーマル", { speaker_uuid: "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9", credit: "VOICEVOX:ずんだもん", terms: "https://zunko.jp/con_ongen_kiyaku.html", restrictions: [] });
const hau = voice("10", "雨晴はう", "ノーマル", { speaker_uuid: "3474ee95-c274-47f9-aa1a-8322163d96f1", credit: "VOICEVOX:雨晴はう", terms: "https://amehau.com/?page_id=225", restrictions: ["no_voice_conversion"] });
const ready = (extra: object = {}): EngineVoices => ({ engine: "voicevox_core", request_id: "r", pending: false, connected: true, version: "0.17.1", voices: [zundamon, hau], error_code: null,
    voicevox: { state: "stopped" }, gpu_route: true, ...extra });
const texts = (tree: unknown) => nodesIn(tree).flatMap(node => typeof node.props?.children === "string" ? [node.props.children] : Array.isArray(node.props?.children) ? node.props.children.filter((c: unknown) => typeof c === "string") : []);
const selects = (tree: unknown) => nodesIn(tree).filter(node => node.type === kitStandIns.Select);

test("the voice part asks for the voices of the downloaded packs at once, without an address", async () => {
    const s = await setup({ japanese_engine: "voicevox_core" }, null);
    s.render();
    assert.deepEqual(s.sent, [["/get/data/tts_engine_voices", { engine: "voicevox_core", url: "" }]]);
    s.unmount();
});

test("the voices are grouped by character, and choosing one saves its id and names", async () => {
    const s = await setup({ japanese_engine: "voicevox_core" }, ready());
    const voiceSelect = selects(s.render()).find(node => node.props["aria-label"] === "voice_ui.engine.voice");
    assert.ok(voiceSelect);
    const groups = nodesIn(voiceSelect).filter(node => node.type === kitStandIns.SelectOptGroup).map(node => node.props.label);
    assert.deepEqual(groups, ["ずんだもん", "雨晴はう"]);
    voiceSelect.props.onChange({ target: { value: "10" } });
    assert.deepEqual([s.state.draft.engine_voice_id, s.state.draft.engine_voice_speaker, s.state.draft.engine_voice_style], ["10", "雨晴はう", "ノーマル"]);
    s.unmount();
});

test("the chosen character's credit, terms and conditions are under the voice, with the VRChat hint", async () => {
    const s = await setup({ japanese_engine: "voicevox_core", engine_voice_id: "3", conversion: "off" }, ready());
    let tree = s.render();
    const link = findIn(tree, node => node.type === "a");
    assert.equal(link.props.href, "https://zunko.jp/con_ongen_kiyaku.html");
    const hint = nodesIn(tree).find(node => node.type === "description" && String(node.props.text).startsWith("voice_ui.voicevox.credit_hint"));
    assert.ok(hint, "the hint to put the credit in the VRChat profile (★4 (a))");
    assert.equal(find(tree, node => node.props?.role === "note"), null, "Zundamon has no conditions of her own here");
    // Amehare Hau: her own terms' conditions, and why her voice skips the conversion.
    s.state.draft = { ...s.state.draft, engine_voice_id: "10" };
    tree = s.render();
    assert.ok(texts(tree).includes("voice_ui.voicevox.conditions.amehare_hau"));
    assert.ok(texts(tree).includes("voice_ui.voicevox.no_conversion"));
    s.state.draft = { ...s.state.draft, conversion: "on" };
    tree = s.render();
    assert.ok(texts(tree).includes("voice_ui.voicevox.no_conversion_active"), "said as a status while the conversion is on");
    s.unmount();
});

// Issue #1747: a character whose terms limit how the voice may be used says so under the chosen
// voice, with the same words its pack's review used, naming the character.
test("the uses a character's terms limit are under the chosen voice", async () => {
    const mochiko = voice("20", "もち子さん", "ノーマル", { model: "voicevox-vvm-15", speaker_uuid: "9f3ee141-26ad-437e-97bd-d22298d02ad2", credit: "VOICEVOX:もち子(cv 明日葉よもぎ)",
        terms: "https://vtubermochio.wixsite.com/mochizora/利用規約", restrictions: ["company_use_needs_permission", "no_audio_works"] });
    const s = await setup({ japanese_engine: "voicevox_core", engine_voice_id: "20", conversion: "on" }, ready({ voices: [zundamon, hau, mochiko] }));
    const tree = s.render();
    const notes = nodesIn(tree).filter(node => node.props?.role === "note").map(node => node.props.children);
    // The clauses of her own terms first (decision ★4 (b) of PR #1778), then the limits of
    // TERMS.txt; the words name her (the integration test reads them), here the keys.
    assert.deepEqual(notes, ["voice_ui.voicevox.conditions.mochiko", "model_downloads.restriction.company_use_needs_permission.note",
        "model_downloads.restriction.no_audio_works.note"]);
    // Her voice may go through the voice changer: her terms do not forbid it.
    assert.ok(!texts(tree).includes("voice_ui.voicevox.no_conversion_active"));
    s.unmount();
});

// Every character with conditions of its own terms has words for them in both languages, and its
// id is VOICEVOX's (the catalog's speaker_uuid).
test("each character's conditions have words in both languages", async () => {
    const s = await setup({}, null);
    const { CONDITIONS } = s.module;
    assert.deepEqual(Object.values(CONDITIONS), ["amehare_hau", "goki", "mochiko", "nurse_robo", "satoishi_yuka"]);
    for (const language of ["en", "ja"]) {
        const locale = readLocale(language);
        for (const key of Object.values(CONDITIONS)) assert.equal(typeof localeAt(locale, `voice_ui.voicevox.conditions.${key}`), "string", `${language}: ${key}`);
    }
    const catalog = coreAnswerOf("/get/data/model_download_catalog") as { models: { voices?: { speaker_uuid: string; name: string }[] }[] };
    const named = Object.fromEntries(catalog.models.flatMap(model => model.voices ?? []).map(voice => [voice.speaker_uuid, voice.name]));
    assert.deepEqual(Object.keys(CONDITIONS).map(uuid => named[uuid]), ["雨晴はう", "後鬼", "もち子さん", "ナースロボ＿タイプＴ", "里石ユカ"]);
    s.unmount();
});

test("the device is chosen only where the GPU route exists, GPU first", async () => {
    const s = await setup({ japanese_engine: "voicevox_core" }, ready());
    const device = selects(s.render()).find(node => node.props["aria-label"] === "voice_ui.voicevox.device");
    assert.ok(device);
    assert.equal(device.props.value, "gpu", "the default is the GPU (★2 (c))");
    device.props.onChange({ target: { value: "cpu" } });
    assert.equal(s.state.draft.voicevox_core_device, "cpu");
    s.unmount();
    const linux = await setup({ japanese_engine: "voicevox_core" }, ready({ gpu_route: false }));
    const tree = linux.render();
    assert.equal(selects(tree).find(node => node.props["aria-label"] === "voice_ui.voicevox.device"), undefined);
    assert.ok(texts(tree).includes("voice_ui.voicevox.cpu_only"));
    linux.unmount();
});

test("the readout says what is missing, how the worker reads, or why it failed", async () => {
    const s = await setup({}, null);
    const { inAppReadout } = s.module;
    assert.equal(inAppReadout(null).key, "voice_ui.voicevox.checking");
    assert.equal(inAppReadout(ready({ connected: false, error_code: "voicevox_runtime_missing" })).key, "voice_ui.voicevox.voicevox_runtime_missing");
    assert.equal(inAppReadout(ready()).key, "voice_ui.voicevox.ready");
    assert.deepEqual(inAppReadout(ready({ voicevox: { state: "ready", gpu: true, synthesis: "parts", speed: 1.65 } })), { key: "voice_ui.voicevox.parts_gpu", values: { speed: "1.65" }, tone: "active" });
    assert.equal(inAppReadout(ready({ voicevox: { state: "ready", gpu: false, synthesis: "whole", speed: 0.7 } })).key, "voice_ui.voicevox.whole_cpu");
    assert.deepEqual(inAppReadout(ready({ voicevox: { state: "failed", error_code: "voicevox_gpu_unavailable" } })), { key: "voice_ui.errors.voicevox_gpu_unavailable", tone: "failed" });
    s.unmount();
});

test("the setup part is the VOICEVOX runtime, then the voice packs, every downloaded pack ready to use", async () => {
    const s = await setup({}, null);
    const tree = s.renderSetup();
    assert.equal(findIn(tree, node => node.type === "runtime-setup").props.engine, "voicevox");
    const downloads = findIn(tree, node => node.type === "model-downloads");
    assert.deepEqual([downloads.props.targets, downloads.props.usable], [["voicevox"], ["voicevox-vvm-0"]]);
    s.unmount();
});

// Decision ★5 (a) of 2026-11-29: a package without the worker, such as the Microsoft Store version
// until its handling is decided, leaves in-app VOICEVOX out. The core offers the VOICEVOX runtime
// only where the worker ships.
test("in-app VOICEVOX is offered only where the core offers its runtime, which it does only with the worker", async () => {
    const entry = (id: string) => ({ id, name: id, version: "1", license: "MIT", licenses: [], notice: id, download_bytes: 1, disk_bytes: 1, destination: id, gpu_ready: false, requires_gpu: false, device: "cpu" });
    const catalog = (...ids: string[]): VcRuntimeCatalog => ({ roles: { onnx_cuda: "", onnx_directml: "", translation_llm: "" }, runtimes: ids.map(entry) });
    const s = await setup({}, null);
    const { offersInAppVoicevox } = s.module;
    assert.equal(offersInAppVoicevox(catalog("rvc", "voicevox")), true);
    assert.equal(offersInAppVoicevox(catalog("rvc", "llamacpp")), false, "a package without the worker");
    assert.equal(offersInAppVoicevox(null), false, "not before the core answers");
    // Without a catalog the page asks the core for one, and offers nothing until it answers.
    assert.equal(s.renderOffered(), "false");
    assert.deepEqual(s.sent, [["/get/data/vc_runtime_catalog", undefined]]);
    s.unmount();
    const held = await setup({}, null, catalog("voicevox"));
    assert.equal(held.renderOffered(), "true");
    assert.deepEqual(held.sent, [], "a catalog the page holds is not asked for again");
    held.unmount();
});
