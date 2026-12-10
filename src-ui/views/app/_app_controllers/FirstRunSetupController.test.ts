import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, kitStandIns, loadModule, find, findIn, nodesIn, componentName, draw, drawWith, treeNode, unchecked } from "../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../logics/test/hookHarness.ts";
// A button of the setup: the kit's Button (D-23).
const isButton = (node: TreeNode) => node.type === kitStandIns.Button;
import { branchAt, localeAt, readLocale } from "../../../logics/test/locales.ts";
import * as logic from "../../../logics/setup/firstRunSetup.ts";
import * as needsLogic from "../../../logics/main/setupNeeds.ts";
import * as translationLogic from "../../../logics/setup/translationSetup.ts";
import * as restrictions from "../../../logics/voice/modelRestrictions.ts";
import * as choicesLogic from "../../../logics/setup/setupChoices.ts";
import * as catalogLogic from "../../../logics/voice/modelCatalog.ts";
import * as licenseLogic from "../../../logics/configs/ctranslate2License.ts";
import * as warningLogic from "../../../logics/voice/modelHardwareWarning.ts";
import * as runsLogic from "../../../logics/setup/setupRuns.ts";
import * as usesLogic from "../../../logics/setup/setupUses.ts";
import { CORE_MODEL_KINDS } from "../../../logics/test/coreAnswers.ts";

const CATALOG = {
    catalog_version: "2026-11-16.3",
    // The kinds the core sends (#1579): which models are voices of text to speech.
    kinds: CORE_MODEL_KINDS,
    models: [
        { id: "reazonspeech-v2-q8", target: "asr", name: "ReazonSpeech v2 · Q8_0", provider: "Reazon Research / sakasegawa",
            license: "Apache-2.0", licenses: ["https://example.invalid/card"], total_bytes: 660910656,
            speech: { name: "reazonspeech-v2", default: true }, profile: { recommended_for: ["ja"] } },
        { id: "silero-vad-v62", target: "vad", name: "Silero VAD v6.2 · F32", provider: "Silero Team / sakasegawa",
            license: "MIT", licenses: ["https://example.invalid/vad"], total_bytes: 1238624, profile: { recommended_for: [] } },
        { id: "m2m100-418m-onnx-int8", target: "translation", name: "M2M100 418M · int8", provider: "Meta / VRCT-VOX",
            license: "MIT", licenses: ["https://example.invalid/mit"], source: "https://example.invalid/m2m100", total_bytes: 500000000, restrictions: [] },
        { id: "nllb-200-distilled-600m-onnx-int8", target: "translation", name: "NLLB-200 distilled 600M · int8", provider: "Meta / VRCT-VOX",
            license: "CC-BY-NC-4.0", licenses: ["https://example.invalid/nc"], total_bytes: 900000000, restrictions: ["non_commercial"] },
        // Another recognition model, and the text to speech's (#955).
        { id: "qwen3-asr-06b-q8", target: "asr", name: "Qwen3-ASR 0.6B · Q8_0", provider: "Qwen / sakasegawa",
            license: "Apache-2.0", licenses: ["https://example.invalid/qwen"], total_bytes: 800000000,
            speech: { name: "qwen3-asr-06b", default: true }, profile: { recommended_for: ["en"] } },
        { id: "irodori-v41-f16", target: "japanese", name: "Irodori-TTS v4.1 Small MF · F16", provider: "Aratako / sakasegawa",
            license: "MIT", licenses: ["https://example.invalid/irodori"], total_bytes: 1900000000,
            profile: { summary: "mf", recommended_for: ["ja"], gpu: "recommended", cpu: "impractical" } },
        { id: "qwen3-06b-q8", target: "multilingual", name: "Qwen3-TTS 12Hz 0.6B CustomVoice · Q8_0", provider: "Qwen / sakasegawa",
            license: "Apache-2.0", licenses: ["https://example.invalid/qwen-tts"], total_bytes: 1200000000, profile: { summary: "qwen", recommended_for: ["en"] } },
    ],
};

// A catalog without translation models: the setup has none to offer.
const NO_TRANSLATION = { ...CATALOG, models: CATALOG.models.filter(model => model.target !== "translation") };

// A world the dialog reads: the saved settings, the download state and what it sent.
interface World {
    notice: boolean;
    // It still opens by itself once (a new install, #1572), and the step it shows.
    autoOpen: boolean;
    step: "uses" | "prepare";
    settled: boolean;
    opened: boolean;
    telemetryPending: boolean;
    engine: string | null;
    server: string;
    // null until the speech servers' settings come.
    paths: { model: string; vad_model: string } | null;
    catalog: object | null;
    jobs: Record<string, object>;
    downloadError: string | null;
    realtimeError: string | null;
    sent: [string, unknown][];
    calls: unknown[];
    // What the findings read: the saved microphone, the VRChat presence, the virtual cables and
    // what the setup needs.
    mic: string;
    vrchat: string;
    cables: object[];
    needs: object[];
    // The uses chosen (USAGE_PRESETS, #1308 ★2); none known counts as both inputs.
    presets?: string[] | null;
    // The catalog's models on the PC (the download state's downloaded, #1308 S-6).
    onPc?: Record<string, object>;
    // The selected translation model (CTRANSLATE2_WEIGHT_TYPE), and the ones on the PC.
    weight: string;
    downloaded: string[];
    // The speech server profiles' models (the text to speech's, #955); null until their settings come.
    speech: Record<string, { model: string }> | null;
    // What the PC has, for the choices' warnings (#955).
    hardware: object;
    // The main screen's switches the setup leads to after "Done" (#955).
    leads: string[];
    // Whether the core is ready; it is unless a test says otherwise.
    backendReady?: boolean;
    // The virtual microphone's status, when not a supported one with the cables above.
    virtualMic?: object | null;
    // In the app's window, the app opens a link in the browser (Tauri); and whether that fails.
    tauri?: boolean;
    openFails?: boolean;
    // The local translation's device (SELECTED_TRANSLATION_COMPUTE_DEVICE), and whether the core
    // refuses to select a translation model.
    device?: unknown;
    selectFails?: boolean;
    // The words asked for, with what they were asked to fill in, when a test reads them.
    words?: [string, unknown][];
}

function world(values: Partial<World> = {}): World {
    return { notice: true, autoOpen: false, step: "prepare", settled: false, opened: true, telemetryPending: false,
        engine: null, server: "external", paths: { model: "", vad_model: "" }, catalog: CATALOG, jobs: {},
        downloadError: null, realtimeError: null, sent: [], calls: [],
        mic: "Microphone (USB)", vrchat: "found", cables: [], needs: [], weight: "m2m100_418M-ct2-int8", downloaded: [], speech: { japanese: { model: "" }, multilingual: { model: "" } }, hardware: { phase: "unknown", devices: [] }, leads: [], ...values };
}

async function setup(context: TestContext, w = world()) {
    const runtime = hooks();
    const record = (endpoint: string, data: unknown) => { w.sent.push([endpoint, data]); };
    // The setup's runs and their runners (#1335), on the dialog's own hooks.
    const runHooks = await loadModule<typeof import("../../../logics/setup/useSetupRuns.ts")>(new URL("../../../logics/setup/useSetupRuns.ts", import.meta.url), runtime, {
        "./firstRunSetup.ts": logic, "./translationSetup.ts": translationLogic, "./setupRuns.ts": runsLogic,
        "../voice/modelRestrictions.ts": restrictions, "../configs/ctranslate2License.ts": licenseLogic,
    });
    const { FirstRunSetupController } = await loadModule<typeof import("./FirstRunSetupController.tsx")>(new URL("./FirstRunSetupController.tsx", import.meta.url), runtime, {
        "../../../logics/setup/setupRuns.ts": runsLogic,
        "../../../logics/setup/useSetupRuns.ts": runHooks,
        "@useI18n": { useI18n: () => ({ t: (keys: string | string[], values?: unknown) => {
            const key = Array.isArray(keys) ? keys[0] : keys;
            w.words?.push([key, values]);
            return key;
        }, i18n: { language: "ja" } }) },
        "@tauri-apps/api/core": { isTauri: () => w.tauri === true },
        "@tauri-apps/plugin-opener": { openUrl: async (url: string) => { w.calls.push(["open_url", url]); if (w.openFails) throw new Error("no browser"); } },
        "@logics_configs": {
            useOthers: () => ({ currentTelemetryNotice: { state: "ok", data: { pending: w.telemetryPending } } }),
            useTranscription: () => ({ setSelectedTranscriptionEngine: async (engine: unknown) => { record("/set/data/selected_transcription_engine", engine); return true; } }),
            useSettingValue: () => ({ state: "ok", data: w.mic }),
            useUsagePresets: () => ({ currentUsagePresets: { state: "ok", data: w.presets ?? null } }),
            useTranslation: () => ({ currentSelectedCTranslate2WeightType: { state: "ok", data: w.weight },
                currentCTranslate2WeightTypeStatus: { state: "ok", data: w.downloaded.map(id => ({ id, is_downloaded: true })) },
                currentSelectedTranslationComputeDevice: { state: "ok", data: w.device },
                setSelectedCTranslate2WeightType: (value: unknown) => { w.calls.push(["weight", value]); return !w.selectFails; } }),
        },
        "@store": {
            useStore_IsBackendReady: () => ({ currentIsBackendReady: { data: w.backendReady ?? true } }),
            useStore_IsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: (value: unknown) => w.calls.push(["opened", value]) }),
            useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (value: unknown) => w.calls.push(["tab", value]) }),
        },
        "../../../logics/common/useConsentDialog": { useConsentDialog: (open: unknown) => ({ dialog: { current: null, open }, close: () => w.calls.push("closed") }) },
        "../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({
            settings: { version: 1, server: w.server, base_url: "http://127.0.0.1:8080" }, error: w.realtimeError,
            send: async (endpoint: string, data: unknown) => { record(endpoint, data); w.realtimeError = null; return true; } }) },
        "../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({
            catalog: w.catalog, state: { jobs: w.jobs, downloaded: w.onPc ?? {} }, error: w.downloadError, hardware: w.hardware, ensureHardware: () => w.calls.push("hardware"),
            send: async (endpoint: string, data: unknown) => { record(endpoint, data); if (endpoint.startsWith("/run/")) w.downloadError = null; } }) },
        "../../../logics/voice/useVirtualMic": { useVirtualMic: () => ({ status: w.virtualMic === undefined ? { supported: true, cables: w.cables, error: null } : w.virtualMic,
            openGuide: () => w.calls.push("guide") }) },
        "../../../logics/main/useSetupNeeds": { useSetupNeeds: () => ({ needs: w.needs, start: (id: string) => w.calls.push(["start", id]) }) },
        "../../../logics/main/setupNeeds": needsLogic,
        "../../../logics/setup/translationSetup.ts": translationLogic,
        "../../../logics/voice/modelRestrictions": restrictions,
        "../../../logics/setup/setupChoices.ts": choicesLogic,
        "../../../logics/voice/modelCatalog": catalogLogic,
        "../../../logics/configs/ctranslate2License": licenseLogic,
        "../../../logics/voice/modelHardwareWarning": warningLogic,
        "../../../logics/setup/useSetupLeads": { useSetupLeads: () => ({ leads: w.leads, lead: (ids: string[]) => { w.leads = [...ids]; }, settle: () => {} }) },
        "../../../logics/voice/useSpeechServers": { useSpeechServers: () => ({ settings: w.speech && { profiles: w.speech, profile_order: Object.keys(w.speech) } }) },
        "../../../logics/setup/useFirstRunSetup": { useFirstRunSetup: () => ({
            notice: w.notice, autoOpen: w.autoOpen, opened: w.opened, step: w.step, settled: w.settled,
            openByItself: () => { w.calls.push("opened by itself"); w.autoOpen = false; w.opened = true; w.step = "uses"; },
            showStep: (step: "uses" | "prepare") => { w.calls.push(["step", step]); w.step = step; },
            dismissNotice: () => { w.calls.push("dismiss"); w.notice = false; },
            closeSetup: () => { w.calls.push("close"); w.opened = false; w.settled = true; },
            markSettled: () => { w.settled = true; } }) },
        "../../../logics/setup/useRecognitionState": { useRecognitionState: () => {
            const state = logic.recognitionState({ engine: w.engine, server: w.server, paths: w.paths });
            return { state, engine: w.engine, server: w.server, paths: w.paths };
        } },
        "../../../logics/setup/firstRunSetup.ts": logic,
        "../../../logics/setup/setupUses.ts": usesLogic,
        // The usage data notice (#1572): settled once it is not pending.
        "./TelemetryNoticeController": { useTelemetryNoticeSettled: () => !w.telemetryPending },
        "./FirstRunUsesStep": { FirstRunUsesStep: "uses-step" },
        "../config_page/setting_section/setting_box/_components/fold/Fold": { Fold: "fold" },
        "../config_page/setting_section/setting_box/_components/hint/Hint": { Hint: "hint" },
        // A button to a settings page names the page and what is done there (#537).
        "../config_page/setting_section/setting_box/_components/page_pointer/PagePointer": {
            pageLinkLabel: (_t: unknown, tab: string, action: string | null = null) => action ? `page_link.do ${tab} ${action}` : `page_link.open ${tab}` },
        "../others/vrchat_presence/VrchatPresence": { useVrchatPresence: () => ({ state: w.vrchat, tone: "neutral",
            lines: [`vrchat_presence.${w.vrchat}`, ...(w.vrchat === "not_found" ? ["vrchat_presence.not_found_hint"] : [])] }) },
    });
    context.onTestFinished(() => runtime.unmount());
    // Renders until the effects stop changing what is drawn (each effect may set state).
    const render = () => { let tree: unknown; for (let i = 0; i < 4; i += 1) tree = runtime.render(FirstRunSetupController); return tree; };
    const buttons = (tree: unknown) => nodesIn(tree).filter(node => isButton(node));
    const button = (tree: unknown, label: string) => {
        const found = buttons(tree).find(node => [node.props.children].flat().includes(label));
        assert.ok(found, label);
        return found;
    };
    // A part the dialog draws from a function of its own, found by that function's name.
    const part = (tree: unknown, name: string) => findIn(tree, node => componentName(node) === name, name);
    // A one-model section (#955), by its words: the translation's or the text to speech's.
    const modelPart = (tree: unknown, words: string) => findIn(tree, node => componentName(node) === "ModelSetup" && node.props.words === words, words);
    // The setup's one consent and start for every feature chosen (#1266): what is consented to among
    // the sections (StartPreparation), the checkboxes at the dialog's foot (StartConsent) and the
    // footer's Start setup beside Later (#1525).
    const start = (tree: unknown = render()) => part(tree, "StartPreparation");
    const consentPart = (tree: unknown = render()) => part(tree, "StartConsent");
    const startButton = (tree: unknown = render()) => buttons(tree).find(node => node.props.children === "first_run_setup.start") ?? null;
    const canBegin = (tree: unknown = render()) => startButton(tree)?.props.disabled === false;
    const consent = () => { consentPart().props.setConsent(true); };
    const begin = () => {
        const shown = startButton();
        assert.equal(shown?.props.disabled, false, "it can start");
        shown?.props.onClick();
    };
    return { render, button, buttons, part, modelPart, start, consentPart, startButton, canBegin, consent, begin };
}

// #1572 (★6 (a), revising #935): on a new install it opens by itself once, after the usage data
// notice, on its first step. Otherwise it never opens by itself; it opens from the first screen.
test("it opens by itself once on a new install, after the usage data notice; otherwise from the first screen", async context => {
    // #936: not with only the translation's model left either.
    const ready = { engine: "SpeechCpp", server: "bundled", paths: { model: "/m/a.gguf", vad_model: "/m/v.gguf" } };
    const translationLeft = { ...ready, needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] };
    for (const values of [{}, { telemetryPending: true }, { engine: "Deepgram" }, { notice: false }, translationLeft])
        assert.equal((await setup(context, world({ ...values, opened: false }))).render(), null, JSON.stringify(values));
    assert.notEqual((await setup(context, world({ opened: true }))).render(), null);
    assert.notEqual((await setup(context, world({ notice: false, opened: true }))).render(), null);
    // A new install: it waits while the usage data notice is shown, and does not settle, so the
    // virtual microphone guide waits for it too.
    const w = world({ autoOpen: true, opened: false, telemetryPending: true });
    const s = await setup(context, w);
    assert.equal(s.render(), null);
    assert.deepEqual([w.calls.includes("opened by itself"), w.settled], [false, false]);
    // The notice answered or put away: it opens by itself, on the uses.
    w.telemetryPending = false;
    const tree = s.render();
    assert.ok(tree);
    assert.deepEqual([w.calls.filter(call => call === "opened by itself").length, w.step, w.autoOpen], [1, "uses", false]);
    assert.equal(w.settled, false, "the guide waits until it is put away");
});

// #1572: the first step asks the UI language, where the app is used and what for; "Next" goes on
// to what those uses need, and "Later" puts the setup away with the choices as they are.
test("it opens on the uses; Next goes on to the preparation, Later puts it away", async context => {
    const w = world({ step: "uses" });
    const s = await setup(context, w);
    let tree = s.render();
    const step = findIn(tree, node => node.type === "uses-step", "uses-step");
    assert.equal(find(tree, node => componentName(node) === "Findings"), null, "nothing is prepared on the first step");
    step.props.onNext();
    assert.deepEqual(w.calls.at(-1), ["step", "prepare"]);
    tree = s.render();
    assert.ok(s.part(tree, "Findings"));
    const later = await setup(context, world({ step: "uses" }));
    findIn(later.render(), node => node.type === "uses-step", "uses-step").props.onLater();
    assert.equal(later.render(), null);
});

// #1572 (3.2): what the setup looks for and offers follows the uses chosen.
test("the findings and the choices follow the uses chosen", async context => {
    const rowsFor = async (presets: string[] | null, values: Partial<World> = {}) => {
        const s = await setup(context, world({ presets, cables: [], ...values }));
        const tree = s.render();
        const rows = nodesIn(draw(s.part(tree, "Findings"))).filter(isFinding).map(node => node.props.id);
        return { s, tree, rows };
    };
    // Everything, or nothing known: every row, as before.
    assert.deepEqual((await rowsFor(null)).rows.sort(), ["mic", "recognition", "translation", "virtual_mic", "vrchat"]);
    // Silent: no microphone, the virtual cable for text to speech; text to speech starts at its
    // recommended model (the download waits for the consent), translation at "do not install".
    const silent = await rowsFor(["nonverbal"]);
    assert.deepEqual(silent.rows.sort(), ["recognition", "virtual_mic", "vrchat"]);
    assert.equal(silent.s.modelPart(silent.tree, "speech").props.offer?.weight, "irodori-v41-f16");
    assert.equal(silent.s.modelPart(silent.tree, "speech").props.offer?.entry?.id, "irodori-v41-f16");
    // The PC known to lack the GPU it needs: not chosen for the user.
    const noGpu = await rowsFor(["nonverbal"], { hardware: { phase: "ready", devices: [], gpu: false, gpus: [] } });
    const speech = find(noGpu.tree, node => componentName(node) === "ModelSetup" && node.props.words === "speech");
    assert.ok(!speech || speech.props.offer === null);
    // The voice changer alone: the microphone and the cable; no recognition, translation or VRChat,
    // and nothing chosen to download for them; its page is pointed to.
    const voice = await rowsFor(["voice_changer"], { needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    assert.deepEqual(voice.rows.sort(), ["mic", "virtual_mic"]);
    assert.equal(find(voice.tree, node => componentName(node) === "StartPreparation"), null, "no download is chosen for it");
    assert.equal(voice.s.modelPart(voice.tree, "translation").props.offer, null);
    assert.ok(find(voice.tree, node => componentName(node) === "PagePart" && node.props.words === "rvc"));
    assert.equal(find(voice.tree, node => componentName(node) === "PagePart" && node.props.words === "ocr"), null);
    // Captions and reading support: Listening only, chat reading's page pointed to.
    const captions = await rowsFor(["accessibility"]);
    assert.deepEqual(captions.rows.sort(), ["recognition"]);
    assert.ok(find(captions.tree, node => componentName(node) === "PagePart" && node.props.words === "ocr"));
    assert.equal(captions.s.part(captions.tree, "Findings").props.missing ?? "speaker", "speaker");
});

// CT-10 (docs/spec/contracts.md): a model is downloaded only after its license and size are shown
// and the user consents. Every model the setup's one consent takes in, for each feature it
// prepares, is listed in its section with its license and size, the total is above the consent,
// and nothing is sent before the consent is given and the setup started.
test("every model the setup's consent takes in is shown with its license and size before anything starts", async context => {
    const w = world({ presets: ["nonverbal", "translation"], words: [],
        needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const tree = s.render();
    assert.deepEqual(s.start(tree).props.models.map((entry: { id: string }) => entry.id),
        ["reazonspeech-v2-q8", "silero-vad-v62", "m2m100-418m-onnx-int8", "irodori-v41-f16"], "recognition, translation and the voice");
    const sections = [s.part(tree, "RecognitionSetup"), ...nodesIn(tree).filter(node => componentName(node) === "ModelSetup")];
    const lines = sections.flatMap(section => nodesIn(drawWith(local, section)).filter(node => componentName(node) === "ModelLines" && node.props.onPc !== true))
        .flatMap(list => nodesIn(draw(list)).filter(node => node.type === "li")
            .map(item => nodesIn(item).filter(node => node.type === "span" && typeof node.props.children === "string").map(node => node.props.children)));
    assert.deepEqual(lines, [["ReazonSpeech v2", "Apache-2.0", "0.62 GiB"], ["Silero VAD v6.2", "MIT", "1.2 MiB"],
        ["M2M100 418M", "MIT", "0.47 GiB"], ["Irodori-TTS v4.1 Small MF", "MIT", "1.77 GiB"]]);
    drawWith(local, s.start(tree));
    assert.deepEqual(w.words?.filter(([key]) => key === "first_run_setup.total").at(-1), ["first_run_setup.total", { size: "2.85 GiB" }]);
    s.startButton(tree)?.props.onClick();
    s.render();
    assert.deepEqual<unknown>(w.sent, [], "nothing is sent before the consent");
    s.consent();
    s.begin();
    s.render();
    assert.deepEqual<unknown>(w.sent[0], ["/run/start_model_download", { id: "reazonspeech-v2-q8", consent: true, catalog_version: "2026-11-16.3" }]);
});

test("once its state is known it settles, so the virtual microphone guide may open", async context => {
    for (const engine of ["Deepgram", null]) {
        const w = world({ engine, opened: false });
        (await setup(context, w)).render();
        assert.equal(w.settled, true, String(engine));
    }
});

// CT-10 (docs/spec/contracts.md): nothing is downloaded before the consent.
test("nothing downloads before the consent; the run downloads, applies and switches in order", async context => {
    const w = world();
    const s = await setup(context, w);
    let tree = s.render();
    const recognition = s.part(tree, "RecognitionSetup");
    assert.deepEqual(logic.planModels(recognition.props.plan).map(entry => entry.id), ["reazonspeech-v2-q8", "silero-vad-v62"]);
    // The setup's one consent and start (#1266): the models it takes in, and the start waits for the consent.
    const start = s.start(tree);
    assert.deepEqual(start.props.models.map((entry: { id: string }) => entry.id), ["reazonspeech-v2-q8", "silero-vad-v62"]);
    assert.deepEqual(s.consentPart(tree).props.models, start.props.models, "the consent is for the same models");
    assert.equal(s.canBegin(tree), false, "the start waits for the consent");
    s.startButton(tree)?.props.onClick();
    s.render();
    // <unknown> keeps the assertion from narrowing w.sent, which the run goes on adding to.
    assert.deepEqual<unknown>(w.sent, []);

    s.consent();
    s.begin();
    s.render();
    assert.deepEqual<unknown>(w.sent, [["/run/start_model_download", { id: "reazonspeech-v2-q8", consent: true, catalog_version: "2026-11-16.3" }]]);

    // Downloading, then verified: applied once against the saved (empty) path. While it runs, Stop
    // is the kit's danger Button, as every stop (D-10).
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "downloading", received_bytes: 1, total_bytes: 2 } };
    assert.equal(s.button(s.render(), "first_run_setup.stop").props.tone, "danger");
    assert.equal(w.sent.length, 1);
    // The step that downloads a known size has a bar, named after the step; no bar while the size
    // is not known or once it is checked; before its first bytes it stands at 0.
    const local = hooks();
    context.onTestFinished(() => local.unmount());
    const bar = () => find(drawWith(local, s.part(s.render(), "RecognitionSetup")), node => node.type === kitStandIns.Progress)?.props;
    assert.deepEqual([bar()?.["aria-label"], bar()?.value, bar()?.max], ["first_run_setup.recognition.step_model", 1, 2]);
    for (const job of [{ received_bytes: 1, total_bytes: 0 }, { phase: "verifying", received_bytes: 2, total_bytes: 2 }]) {
        w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "downloading", ...job } };
        assert.equal(bar(), undefined, JSON.stringify(job));
    }
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "downloading", total_bytes: 2 } };
    assert.equal(bar()?.value, 0);
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "ready" } };
    s.render();
    s.render();
    assert.deepEqual(w.sent.at(-1), ["/run/apply_model_download", { id: "reazonspeech-v2-q8", job_id: "j1", expected: { model: "" } }]);
    assert.equal(w.sent.filter(([endpoint]) => endpoint === "/run/apply_model_download").length, 1);

    // The saved path comes back; the VAD model follows, then the server and the engine.
    w.paths = { model: "/m/reazon.gguf", vad_model: "" };
    w.jobs = { ...w.jobs, "reazonspeech-v2-q8": { job_id: "j1", phase: "applied" } };
    s.render();
    assert.deepEqual(w.sent.at(-1), ["/run/start_model_download", { id: "silero-vad-v62", consent: true, catalog_version: "2026-11-16.3" }]);
    w.jobs = { ...w.jobs, "silero-vad-v62": { job_id: "v1", phase: "ready" } };
    s.render();
    const last = w.sent.at(-1);
    assert.ok(last);
    assert.deepEqual(last[0], "/run/apply_model_download");
    w.paths = { model: "/m/reazon.gguf", vad_model: "/m/vad.gguf" };
    s.render();
    // Only the server: the core keeps the rest as saved (AR-07).
    assert.deepEqual(w.sent.at(-1), ["/set/data/realtime_asr_settings", { server: "bundled" }]);
    w.server = "bundled";
    s.render();
    assert.deepEqual(w.sent.at(-1), ["/set/data/selected_transcription_engine", "SpeechCpp"]);
    w.engine = "SpeechCpp";
    tree = s.render();
    // No microphone, no recognition turned on: only these requests were sent.
    assert.deepEqual(w.sent.map(([endpoint]) => endpoint), ["/run/start_model_download", "/run/apply_model_download",
        "/run/start_model_download", "/run/apply_model_download", "/set/data/realtime_asr_settings", "/set/data/selected_transcription_engine"]);
    const done = s.button(tree, "first_run_setup.done");
    assert.deepEqual([done.props.tone, done.props.autoFocus], ["primary", true]);
    // Once it is all settled there is nothing left for later: Done is the only button (#1314, M-11).
    assert.deepEqual(s.buttons(tree).filter(node => ["first_run_setup.later", "first_run_setup.done"].includes(node.props.children))
        .map(node => node.props.children), ["first_run_setup.done"]);
    done.props.onClick();
    assert.ok(w.calls.includes("dismiss"));
});

test("a failed download stops the run at its step; Try again continues from there", async context => {
    const w = world();
    const s = await setup(context, w);
    s.consent();
    s.begin();
    s.render();
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "failed", error_code: "insufficient_space" } };
    const tree = s.render();
    const recognition = s.part(tree, "RecognitionSetup");
    assert.deepEqual(recognition.props.run.failure, { step: 0, code: "insufficient_space" });
    assert.equal(w.sent.filter(([endpoint]) => endpoint === "/run/start_model_download").length, 1, "it does not retry by itself");
    // Nothing was applied: the settings stay as they were.
    assert.equal(w.sent.some(([endpoint]) => endpoint === "/run/apply_model_download"), false);

    assert.equal(s.button(tree, "first_run_setup.retry").props.tone, "primary");
    s.button(tree, "first_run_setup.retry").props.onClick();
    s.render();
    assert.equal(w.sent.filter(([endpoint]) => endpoint === "/run/start_model_download").length, 2);
    // An outcome of the earlier job is not the new run's.
    assert.equal(s.part(s.render(), "RecognitionSetup").props.run.phase, "running");
});

test("a refused request stops the run with its reason, and a stale error does not", async context => {
    const stale = world({ downloadError: "download_busy" });
    const s = await setup(context, stale);
    s.consent();
    s.begin();
    let tree = s.render();
    assert.equal(s.part(tree, "RecognitionSetup").props.run.phase, "running", "an error from before the run is not its own");
    const local = hooks();
    context.onTestFinished(() => local.unmount());
    const bar = () => find(drawWith(local, s.part(s.render(), "RecognitionSetup")), node => node.type === kitStandIns.Progress);
    stale.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "downloading", received_bytes: 1, total_bytes: 2 } };
    assert.ok(bar(), "the step downloads");
    stale.downloadError = "catalog_changed";
    tree = s.render();
    assert.deepEqual(s.part(tree, "RecognitionSetup").props.run.failure, { step: 0, code: "catalog_changed" });
    // The step failed: it says why, and its bar is gone even while the job still reports bytes.
    assert.equal(bar(), null);
});

test("Later puts it away for this run without dismissing it; Don't show again does", async context => {
    const w = world();
    let s = await setup(context, w);
    s.button(s.render(), "first_run_setup.later").props.onClick();
    assert.deepEqual(w.calls.filter(call => call === "dismiss" || call === "close"), ["close"]);
    const v = world();
    s = await setup(context, v);
    const tree = s.render();
    // The kit's Dialog (D-23): named by its title alone, as before (D-43), with no description under
    // it: the sections' headings say what it is for (#1266). Later is the footer's plain Button, and
    // ending the suggestion the kit's quiet Button on a line of its own under it (D-24, decided on
    // 2026-11-25), with where the setup opens again in its bubble (#1266).
    const dialog = findIn(tree, node => node.type === kitStandIns.Dialog);
    assert.deepEqual([dialog.props.open, dialog.props.className, "aria-describedby" in dialog.props, dialog.props["aria-describedby"]],
        [true, "dialog", true, undefined]);
    const header = findIn(dialog, node => node.type === kitStandIns.DialogHeader);
    assert.equal(findIn(header, node => node.type === kitStandIns.DialogTitle).props.children, "first_run_setup.title");
    assert.equal(find(header, node => node.type === kitStandIns.DialogDescription), null);
    // The footer is pinned to the dialog's foot (#1525): the consent, Later and the start beside it,
    // and the quiet line under them.
    const footer = findIn(dialog, node => node.type === kitStandIns.DialogFooter);
    assert.equal(footer.props.className, "footer");
    assert.ok(find(footer, node => componentName(node) === "StartConsent"), "the consent is in the footer");
    assert.deepEqual(nodesIn(footer).filter(node => node.type === kitStandIns.Button).map(node => [node.props.children, node.props.tone]),
        [["first_run_setup.later", undefined], ["first_run_setup.start", "primary"], ["first_run_setup.dont_show", "quiet"]]);
    const line = findIn(footer, node => node.props?.className === "footerLine");
    const dontShow = findIn(line, node => node.type === kitStandIns.Button);
    assert.equal(dontShow.props.children, "first_run_setup.dont_show");
    const hint = findIn(line, node => node.type === "hint");
    assert.deepEqual([line.props["data-hint-host"], hint.props.text, dontShow.props["aria-describedby"]], [true, "first_run_setup.dont_show_hint", hint.props.id]);
    dontShow.props.onClick();
    assert.ok(v.calls.includes("dismiss"));
    // Escape puts it away for this run, as Later does: the kit's Dialog asks the setup (Dialog.test.ts).
    const e = world();
    s = await setup(context, e);
    findIn(s.render(), node => node.type === kitStandIns.Dialog).props.onOpenChange(false);
    assert.deepEqual(e.calls.filter(call => call === "dismiss" || call === "close"), ["close"]);
});

// What was found reads at a glance (#557): each row is marked ready, needs the user, being checked
// or neither, its words stay beside the mark, and its button sits under its words, never inside them.
// One row of what was found, as Findings hands it to Finding.
interface FindingRow {
    name: string;
    state: string;
    live?: boolean;
    action?: TreeNode | false;
    children: string | TreeNode[];
}
const isFinding = (node: TreeNode) => componentName(node) === "Finding";
const shortName = (row: FindingRow) => row.name.split(".").at(-1) ?? row.name;

test("each finding is marked by its state, with its words and its action apart", async context => {
    const rowsOf = async (values: Partial<World>) => {
        const w = world(values);
        const s = await setup(context, w);
        // The element the dialog drew for Findings, which the harness does not draw by itself (it
        // draws one level): drawn here with the props it was given, as the dialog would.
        const list = draw(s.part(s.render(), "Findings"));
        const rows: FindingRow[] = nodesIn(list).filter(isFinding).map(node => node.props);
        // Where each row is drawn: the cards of what needs the user (the kit's ItemGroup as it is),
        // or the quiet list after them (its outline).
        const placed = (variant: string | undefined) => {
            const group = find(list, node => node.type === kitStandIns.ItemGroup && node.props.variant === variant);
            return nodesIn(group).filter(isFinding).map(node => shortName(node.props));
        };
        return { rows: Object.fromEntries(rows.map(row => [shortName(row), row])), urgent: placed(undefined), settled: placed("outline"), list, calls: w.calls };
    };
    const states = (rows: Record<string, FindingRow>) => Object.fromEntries(Object.entries(rows).map(([name, row]) => [name, row.state]));

    const needing = await rowsOf({ mic: "NoDevice", vrchat: "not_found", cables: [], catalog: NO_TRANSLATION,
        weight: "m2m100_1.2B-ct2-int8", needs: [{ id: "translation", action: "choose" }] });
    // No virtual cable needs the user too (decided in #759).
    assert.deepEqual(states(needing.rows),
        { mic: "attention", vrchat: "attention", virtual_mic: "attention", translation: "attention", recognition: "attention" });
    // The layout says it before the words (#614): what needs the user comes first, as cards;
    // the rest follow in the quiet list. Each keeps its order within its place.
    assert.deepEqual(needing.urgent, ["mic", "vrchat", "virtual_mic", "translation", "recognition"]);
    assert.deepEqual(needing.settled, []);
    assert.equal(find(needing.list, node => node.type === kitStandIns.ItemGroup && node.props.variant === "outline"), null, "no empty frame");
    assert.equal(needing.rows.mic.children, "first_run_setup.found.mic_missing");
    const lines = needing.rows.vrchat.children;
    assert.ok(Array.isArray(lines));
    assert.deepEqual(lines.map(line => line.props.children), ["vrchat_presence.not_found", "vrchat_presence.not_found_hint"]);
    assert.equal(needing.rows.vrchat.live, true, "the VRChat words change by themselves and are announced");
    // The buttons are the rows' actions; the words around them are only the finding.
    assert.equal(needing.rows.translation.children, "first_run_setup.found.translation_missing");
    const choose = needing.rows.translation.action, guide = needing.rows.virtual_mic.action;
    assert.ok(choose && guide);
    assert.equal(choose.props.children, "page_link.open translation");
    assert.equal(guide.props.children, "first_run_setup.found.virtual_mic_open");

    const ready = await rowsOf({ engine: "SpeechCpp", server: "bundled", paths: { model: "/m/a.gguf", vad_model: "/m/v.gguf" }, opened: true,
        cables: [{ playback: "CABLE Input", recording: "CABLE Output" }] });
    assert.deepEqual(states(ready.rows),
        { mic: "ready", vrchat: "ready", virtual_mic: "ready", translation: "ready", recognition: "ready" });
    // Nothing to do: no card at all, only the quiet list.
    assert.equal(find(ready.list, node => node.type === kitStandIns.ItemGroup && node.props.variant === undefined), null);
    assert.deepEqual(ready.settled, ["mic", "vrchat", "virtual_mic", "translation", "recognition"]);
    assert.equal(ready.rows.mic.children, "Microphone (USB)");
    assert.ok(!ready.rows.translation.action, "nothing to do: no button");

    // Not known yet, or a choice made elsewhere: neither ready nor needing the user here. The
    // cards and the quiet list then share the findings by state, each in its order.
    // #936: the selected translator's model can be fetched (a new install): the setup's own
    // section prepares it, so the row says where and has no button that leaves the setup.
    const fetchable = await rowsOf({ needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    assert.deepEqual([fetchable.rows.translation.state, fetchable.rows.translation.children, fetchable.rows.translation.action],
        ["attention", "first_run_setup.found.translation_model_missing", undefined]);
    // The model's list not read yet: the row waits for it, and still leads nowhere else.
    const unread = await rowsOf({ catalog: null, needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    assert.deepEqual([unread.rows.translation.state, unread.rows.translation.children, unread.rows.translation.action],
        ["checking", "first_run_setup.recognition.loading", undefined]);
    // Nothing the setup can prepare: the Translation settings, where an API key or another model
    // is set up (decided in #938), not the translator list, which has nothing to choose without them.
    const before2 = needing.calls.length;
    choose.props.onClick();
    assert.deepEqual(needing.calls.slice(before2), ["closed", "close", ["tab", "translation"], ["opened", true]]);
    // Another model selected that the catalog does not have: the section below offers the default
    // model, and the row also leads to the Translation settings.
    const other = await rowsOf({ weight: "m2m100_1.2B-ct2-int8", needs: [{ id: "translation", action: "choose" }] });
    assert.deepEqual([other.rows.translation.state, other.rows.translation.children], ["attention", "first_run_setup.found.translation_switch_here"]);
    const otherAction = other.rows.translation.action;
    assert.ok(otherAction);
    assert.equal(otherAction.props.children, "page_link.open translation");

    const elsewhere = await rowsOf({ vrchat: "checking", engine: "Deepgram", opened: true,
        cables: [{ playback: "CABLE Input", recording: "CABLE Output" }], needs: [{ id: "translation", action: "choose" }] });
    assert.deepEqual([elsewhere.rows.vrchat.state, elsewhere.rows.recognition.state], ["checking", "neutral"]);
    assert.deepEqual(elsewhere.urgent, ["translation"]);
    assert.deepEqual(elsewhere.settled, ["mic", "vrchat", "virtual_mic", "recognition"]);
});

// The rows are the kit's Item (U-08): the attention card for what needs the user, quiet rows in the
// outline group for the rest; the mark of the row's state, the name over the words, and the action.
test("a finding is drawn as the kit's Item, its look and mark from its state", async context => {
    const s = await setup(context, world({ mic: "NoDevice", vrchat: "checking", cables: [{ playback: "CABLE Input", recording: "CABLE Output" }],
        catalog: NO_TRANSLATION, weight: "m2m100_1.2B-ct2-int8", needs: [{ id: "translation", action: "choose" }] }));
    const list = draw(s.part(s.render(), "Findings"));
    assert.equal(findIn(list, node => node.type === "h4", "the heading").props.children, "first_run_setup.found.heading");
    const drawn = Object.fromEntries(nodesIn(list).filter(isFinding).map(node => [shortName(node.props), draw(node)]));
    const look = (name: string) => {
        const row = drawn[name];
        const media = findIn(row, node => node.type === kitStandIns.ItemMedia, "the mark");
        const content = findIn(row, node => node.type === kitStandIns.ItemContent, "the content");
        const description = findIn(content, node => node.type === kitStandIns.ItemDescription, "the words");
        const actions = find(row, node => node.type === kitStandIns.ItemActions);
        return [row.type === kitStandIns.Item, row.props.variant, row.props["data-state"], media.props.state,
            findIn(content, node => node.type === kitStandIns.ItemTitle, "the name").props.children, description.props.role, !!actions];
    };
    assert.deepEqual(look("mic"), [true, "attention", "attention", "attention", "first_run_setup.found.mic", undefined, false]);
    // The VRChat words change by themselves, so they are announced.
    assert.deepEqual(look("vrchat"), [true, "default", "checking", "checking", "first_run_setup.found.vrchat", "status", false]);
    assert.deepEqual(look("virtual_mic"), [true, "default", "ready", "ready", "first_run_setup.found.virtual_mic", undefined, true]);
    assert.deepEqual(look("translation"), [true, "attention", "attention", "attention", "first_run_setup.found.translation", undefined, true]);
    // The action is the row's own button, under its words: the kit's plain Button (D-23).
    const action = findIn(findIn(drawn.translation, node => node.type === kitStandIns.ItemActions), node => node.type === kitStandIns.Button, "the button");
    assert.deepEqual([action.props.children, action.props.tone], ["page_link.open translation", undefined]);
});

test("every string it uses is in both languages", () => {
    const source = readFileSync(new URL("./FirstRunSetupController.tsx", import.meta.url), "utf8");
    const keys = new Set([...source.matchAll(/"(first_run_setup\.[a-z_.]+)"/g)].map(match => match[1]));
    for (const state of ["waiting", "working", "done", "failed"]) keys.add(`first_run_setup.recognition.state_${state}`);
    for (const state of ["ready", "cloud", "own_server", "needs_setup", "unknown", "missing_mic_speaker", "missing_mic", "missing_speaker", "missing_vad"]) {
        keys.add(`first_run_setup.found.recognition_${state}`);
    }
    for (const step of ["server", "engine", "model_on_pc", "listening_model_on_pc"]) keys.add(`first_run_setup.recognition.step_${step}`);
    for (const sources of ["mic", "speaker"]) keys.add(`first_run_setup.next.switch_recognition_${sources}`);
    for (const option of ["option", "option_recommended", "option_on_pc", "option_on_pc_recommended"]) keys.add(`first_run_setup.choice.${option}`);
    for (const language of ["en", "ja"]) {
        const messages = readLocale(language);
        for (const key of keys) assert.equal(typeof localeAt(messages, key), "string", `${language}: ${key}`);
        // Japanese text never says "this PC" (このPC); it names the user's own PC (お使いのPC).
        if (language === "ja") for (const word of ["このPC", "お使いのコンピューター"])
            assert.ok(!JSON.stringify(branchAt(messages, "first_run_setup")).includes(word), word);
    }
});

// #936: the translation's model is prepared in the setup itself: shown in its section (one line:
// name, license, size), consented to with the setup's one consent (the provider and the model's
// card in the breakdown), downloaded and applied without leaving it, and the setup then says the
// translation is ready.
// CT-10 (docs/spec/contracts.md): the translation's model is shown with its license and size before
// the consent.
test("the translation's model is reviewed, downloaded and applied in the setup, which then says it is ready", async context => {
    // A cloud recognition: the translation is the only feature to prepare.
    const w = world({ engine: "Deepgram", needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const section = () => drawWith(local, s.modelPart(s.render(), "translation"));
    let drawn = section();
    // One line per model (decided on 2026-11-27, #1266): the name without its file's kind, the license, the size.
    const lines = findIn(drawn, node => componentName(node) === "ModelLines", "the model's line");
    assert.deepEqual(nodesIn(draw(lines)).filter(node => node.type === "span" && typeof node.props.children === "string").map(node => node.props.children),
        ["M2M100 418M", "MIT", "0.47 GiB"]);
    assert.equal(find(drawn, node => node.type === "a"), null, "the model's card is in the breakdown");
    assert.equal(nodesIn(drawn).filter(node => node.type === "input").length, 0, "the consent is the setup's one");
    assert.ok(find(drawn, node => node.props?.tab === "translation" && node.props?.label === "page_link.do translation first_run_setup.choose_other"));
    assert.equal(find(drawn, node => node.type === "p" && node.props.children === "first_run_setup.translation.what")?.type, "p");
    // The setup's one consent: the total and the breakdown with the provider and the card among the
    // sections, one checkbox at the dialog's foot (#1525).
    const consented = drawWith(local, s.start());
    assert.equal(find(consented, node => node.type === "p" && node.props.children === "first_run_setup.total")?.type, "p");
    const breakdown = findIn(consented, node => node.type === "fold", "the breakdown");
    assert.equal(breakdown.props.summary, "first_run_setup.breakdown");
    assert.equal(find(breakdown, node => node.type === "a")?.props.href, "https://example.invalid/m2m100", "the model's card is linked");
    assert.ok(nodesIn(breakdown).some(node => node.props?.children === "first_run_setup.recognition.model_provider"));
    assert.equal(nodesIn(consented).filter(node => node.type === "input").length, 0, "no checkbox among the sections");
    assert.equal(nodesIn(drawWith(local, s.consentPart())).filter(node => node.type === "input" && node.props.type === "checkbox").length, 1);
    const startButton = () => s.startButton();
    assert.deepEqual([startButton()?.props.disabled, startButton()?.props.tone], [true, "primary"], "nothing starts before the consent");
    s.consent();
    assert.equal(startButton()?.props.disabled, false);
    startButton()?.props.onClick();
    s.render();
    assert.deepEqual(w.sent.at(-1), ["/run/start_model_download", { id: "m2m100-418m-onnx-int8", consent: true, catalog_version: "2026-11-16.3" }]);
    // Its download, in the setup; the row above says it is being prepared.
    w.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "downloading", received_bytes: 100, total_bytes: 500000000 } };
    drawn = section();
    const bar = () => find(section(), node => node.type === kitStandIns.Progress)?.props;
    assert.deepEqual([bar()?.["aria-label"], bar()?.value, bar()?.max], ["first_run_setup.translation.step_model", 100, 500000000]);
    // No bar while the size is not known or once it is checked; before its first bytes it stands at 0.
    for (const job of [{ received_bytes: 100, total_bytes: 0 }, { phase: "verifying", received_bytes: 500000000, total_bytes: 500000000 }]) {
        w.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "downloading", ...job } };
        assert.equal(bar(), undefined, JSON.stringify(job));
    }
    w.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "downloading", total_bytes: 500000000 } };
    assert.equal(bar()?.value, 0);
    const rows = () => nodesIn(draw(s.part(s.render(), "Findings"))).filter(node => node.props?.id === "translation" || node.props?.name === "first_run_setup.found.translation");
    assert.equal(rows()[0]?.props.children, "first_run_setup.found.translation_preparing");
    // Verified: applied once, with nothing expected in the settings (a translation holds no path).
    w.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "ready" } };
    s.render(); s.render();
    assert.deepEqual(w.sent.filter(([endpoint]) => endpoint === "/run/apply_model_download"),
        [["/run/apply_model_download", { id: "m2m100-418m-onnx-int8", job_id: "j1", expected: {} }]]);
    // The model counts as downloaded: the setup says the translation is ready, the row reads ready.
    w.needs = [];
    s.render(); s.render();
    drawn = section();
    assert.equal(find(drawn, node => node.props?.role === "status")?.props.children, "first_run_setup.translation.finished");
    assert.equal(rows()[0]?.props.state, "ready");
});

test("with another model selected, the setup downloads the default model and then selects it", async context => {
    // A model with a restricted license selected and not on the PC: the setup recommends the default
    // (its license allows any use), as the recognition's section recommends its model.
    const w = world({ engine: "Deepgram", weight: "nllb-200-distilled-600M-ct2-int8",
        needs: [{ id: "translation", action: "review", weight: { id: "nllb-200-distilled-600M-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const section = () => drawWith(local, s.modelPart(s.render(), "translation"));
    let drawn = section();
    assert.equal(find(drawn, node => node.type === "p" && node.props.children === "first_run_setup.translation.what_switch")?.type, "p");
    assert.deepEqual(findIn(drawn, node => componentName(node) === "ModelLines").props.models.map((entry: { id: string }) => entry.id), ["m2m100-418m-onnx-int8"]);
    assert.deepEqual(s.start().props.restrictions, [], "no restriction to acknowledge");
    const boxes = nodesIn(drawWith(local, s.consentPart())).filter(node => node.type === "input" && node.props.type === "checkbox");
    assert.equal(boxes.length, 1, "one consent");
    boxes[0].props.onChange({ target: { checked: true } });
    s.begin();
    s.render();
    assert.deepEqual(w.sent.at(-1), ["/run/start_model_download", { id: "m2m100-418m-onnx-int8", consent: true, catalog_version: "2026-11-16.3" }]);
    // The steps: the download, then the choice, waiting for it.
    drawn = section();
    const steps = nodesIn(drawn).filter(node => node.type === "li" && node.props["data-state"]).map(node => node.props["data-state"]);
    assert.deepEqual(steps, ["working", "waiting"]);
    w.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "ready" } };
    s.render(); s.render();
    assert.ok(!w.calls.some(call => Array.isArray(call) && call[0] === "weight"), "not selected before it is on the PC");
    // On the PC: selected once.
    w.downloaded = ["m2m100_418M-ct2-int8"];
    s.render(); s.render(); s.render();
    assert.deepEqual(w.calls.filter(call => Array.isArray(call) && call[0] === "weight"), [["weight", "m2m100_418M-ct2-int8"]]);
    // Selected and on the PC: the need ends and the setup says the translation is ready.
    w.weight = "m2m100_418M-ct2-int8"; w.needs = [];
    s.render(); s.render();
    assert.equal(find(section(), node => node.props?.role === "status")?.props.children, "first_run_setup.translation.finished");
});

test("the default model on the PC already: nothing is downloaded and no consent is asked; only the choice changes", async context => {
    const w = world({ engine: "Deepgram", weight: "m2m100_1.2B-ct2-int8", downloaded: ["m2m100_418M-ct2-int8"],
        needs: [{ id: "translation", action: "choose", weight: { id: "m2m100_1.2B-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const drawn = drawWith(local, s.modelPart(s.render(), "translation"));
    assert.equal(find(drawn, node => node.type === "p" && node.props.children === "first_run_setup.translation.what_switch_only")?.type, "p");
    assert.equal(nodesIn(drawn).filter(node => node.type === "input").length, 0);
    assert.deepEqual(s.start().props.models, []);
    assert.equal(nodesIn(drawWith(local, s.consentPart())).filter(node => node.type === "input").length, 0, "no consent to give");
    s.begin();
    s.render(); s.render();
    assert.ok(!w.sent.some(([endpoint]) => endpoint === "/run/start_model_download"));
    assert.deepEqual(w.calls.filter(call => Array.isArray(call) && call[0] === "weight"), [["weight", "m2m100_418M-ct2-int8"]]);
});

// #955: each feature is chosen on its own, in the setup: a model, or none.
const choiceIn = (tree: unknown, label = "first_run_setup.choice.label") =>
    nodesIn(tree).filter(node => componentName(node) === "ModelChoice" && node.props.label === label);

test("the recognition's model is chosen in the setup, the recommended one first, or none", async context => {
    const w = world();
    const s = await setup(context, w);
    const [choice] = choiceIn(s.render());
    assert.ok(choice);
    assert.deepEqual(choice.props.choices.map((entry: { id: string }) => entry.id), ["reazonspeech-v2-q8", "qwen3-asr-06b-q8"]);
    assert.deepEqual([choice.props.recommended, choice.props.value], ["reazonspeech-v2-q8", "reazonspeech-v2-q8"]);
    // Under the choice, whether the model chosen is the recommended one, with why (#1514): speech.cpp's
    // model for the screen's language.
    assert.deepEqual(choice.props.reason, { kind: "language", language: "ja", screen: true });
    const status = (value: string) => find(draw(choice, { ...choice.props, value }), node => node.type === "recommended-status")?.props;
    assert.deepEqual(status("reazonspeech-v2-q8"), { reason: choice.props.reason, name: "ReazonSpeech v2", current: true });
    assert.equal(status("qwen3-asr-06b-q8")?.current, false);
    assert.equal(find(draw(choice, { ...choice.props, reason: null }), node => node.type === "recommended-status"), null, "no reason, no status");
    // Another model: the plan downloads it instead.
    choice.props.onChange("qwen3-asr-06b-q8");
    const steps = s.part(s.render(), "RecognitionSetup").props.plan.flatMap((step: { kind: string; entry?: { id: string } }) => step.entry ? [step.entry.id] : []);
    assert.deepEqual(steps, ["qwen3-asr-06b-q8", "silero-vad-v62"]);
    // None: the section says the recognition is not used, and nothing is left to start.
    choiceIn(s.render())[0].props.onChange("skip");
    const tree = s.render();
    assert.ok(nodesIn(tree).some(node => node.props?.children === "first_run_setup.recognition.skipped"));
    assert.equal(find(tree, node => componentName(node) === "StartPreparation"), null);
    assert.equal(s.startButton(tree), null);
});

test("text to speech starts at none; a model chosen is downloaded and written into its profile", async context => {
    const w = world({ engine: "Deepgram" });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const section = () => drawWith(local, s.modelPart(s.render(), "speech"));
    const drawn = section();
    assert.ok(nodesIn(drawn).some(node => node.props?.children === "first_run_setup.speech.skipped"), "none at first: it needs a GPU");
    const choice = choiceIn(drawn)[0];
    assert.deepEqual(choice.props.choices.map((entry: { id: string }) => entry.id), ["irodori-v41-f16", "qwen3-06b-q8"]);
    assert.equal(choice.props.value, "skip");
    // None is chosen: the status names the voice recommended for the screen's language (#1514).
    assert.deepEqual(choice.props.reason, { kind: "language", language: "ja", screen: true });
    assert.deepEqual(find(draw(choice, choice.props), node => node.type === "recommended-status")?.props,
        { reason: choice.props.reason, name: "Irodori-TTS v4.1 Small MF", current: false });
    assert.deepEqual(["irodori-v41-f16", "qwen3-06b-q8"].map(id => choice.props.groupOf(CATALOG.models.find(model => model.id === id))),
        ["first_run_setup.speech.group_japanese", "first_run_setup.speech.group_multilingual"]);
    choice.props.onChange("irodori-v41-f16");
    assert.equal(s.canBegin(), false, "nothing starts before the consent");
    s.consent();
    s.begin();
    s.render();
    assert.deepEqual(w.sent.at(-1), ["/run/start_model_download", { id: "irodori-v41-f16", consent: true, catalog_version: "2026-11-16.3" }]);
    // Verified: applied once, with the profile's path it replaces.
    w.jobs = { "irodori-v41-f16": { job_id: "j1", phase: "ready" } };
    s.render(); s.render();
    assert.deepEqual(w.sent.filter(([endpoint]) => endpoint === "/run/apply_model_download"),
        [["/run/apply_model_download", { id: "irodori-v41-f16", job_id: "j1", expected: { model: "" } }]]);
    w.jobs = { "irodori-v41-f16": { job_id: "j1", phase: "applied" } };
    s.render(); s.render();
    assert.equal(find(section(), node => node.props?.role === "status")?.props.children, "first_run_setup.speech.finished");
});

test("a translation model with a restricted license is acknowledged on its own, and selected with that consent", async context => {
    const w = world({ engine: "Deepgram", needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const section = () => drawWith(local, s.modelPart(s.render(), "translation"));
    choiceIn(section())[0].props.onChange("nllb-200-distilled-600m-onnx-int8");
    // Said and acknowledged with the setup's one consent, on its own (#411).
    // The restriction is said among the sections; its checkbox is at the dialog's foot (#1525).
    assert.ok(find(drawWith(local, s.start()), node => node.type === "strong"), "the restriction is said");
    const boxes = () => nodesIn(drawWith(local, s.consentPart())).filter(node => node.type === "input" && node.props.type === "checkbox");
    assert.equal(boxes().length, 2, "the consent, and one for the restriction");
    boxes()[0].props.onChange({ target: { checked: true } });
    assert.equal(s.canBegin(), false, "the consent alone does not start it");
    boxes()[1].props.onChange({ target: { checked: true } });
    s.begin();
    s.render();
    assert.deepEqual(w.sent.at(-1), ["/run/start_model_download",
        { id: "nllb-200-distilled-600m-onnx-int8", consent: true, catalog_version: "2026-11-16.3", acknowledged: ["non_commercial"] }]);
    w.jobs = { "nllb-200-distilled-600m-onnx-int8": { job_id: "j1", phase: "ready" } };
    s.render(); s.render();
    w.downloaded = ["nllb-200-distilled-600M-ct2-int8"];
    s.render(); s.render(); s.render();
    assert.deepEqual(w.calls.filter(call => Array.isArray(call) && call[0] === "weight"),
        [["weight", { weight_type: "nllb-200-distilled-600M-ct2-int8", accept_non_commercial_license: true }]]);
});

// #955: the end says which switches to turn on for the features prepared, and that the others can
// stay off; "Done" is offered once every feature is ready or not to be installed, and nothing runs.
test("only text to speech: the setup ends with its switch to turn on and the others left off", async context => {
    const w = world({ needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const done = () => s.buttons(s.render()).some(node => node.props.children === "first_run_setup.done");
    assert.equal(done(), false, "the recognition and the translation still to prepare");
    choiceIn(s.render())[0].props.onChange("skip");
    // The translation's choice says why its built-in model is recommended (#1514).
    assert.deepEqual(choiceIn(drawWith(local, s.modelPart(s.render(), "translation")))[0].props.reason, { kind: "built_in" });
    choiceIn(drawWith(local, s.modelPart(s.render(), "translation")))[0].props.onChange("skip");
    assert.equal(done(), true, "the recognition and the translation not used, the text to speech not installed either");
    // The text to speech prepared, the others not used.
    w.speech = { japanese: { model: "C:/models/tts/irodori.gguf" }, multilingual: { model: "" } };
    const next = s.part(s.render(), "NextSteps");
    assert.deepEqual(Object.fromEntries(Object.entries(next.props.features as Record<string, object>).map(([feature, view]) =>
        [feature, choicesLogic.featureOutcome(view as choicesLogic.FeatureView)])), { recognition: "unused", translation: "unused", speech: "use" });
    assert.ok(done());
    // Nothing is turned on: no switch is sent.
    assert.ok(!w.sent.some(([endpoint]) => /enable|toggle/.test(endpoint)));
    // The next steps are the findings' quiet rows (the kit's outline ItemGroup): ready for the
    // feature to turn on, neither for the others, each with its switch's words.
    const steps = draw(next);
    assert.equal(findIn(steps, node => node.type === "h4", "the heading").props.children, "first_run_setup.next.heading");
    const group = findIn(steps, node => node.type === kitStandIns.ItemGroup, "the rows");
    assert.equal(group.props.variant, "outline");
    assert.deepEqual(nodesIn(group).filter(isFinding).map(node => [node.props.id, node.props.state, node.props.name, node.props.children]), [
        ["next-recognition", "neutral", "first_run_setup.next.name_recognition", "first_run_setup.next.unused"],
        ["next-translation", "neutral", "first_run_setup.next.name_translation", "first_run_setup.next.unused"],
        ["next-speech", "ready", "first_run_setup.next.name_speech", "first_run_setup.next.use"],
    ]);
});

// #955: a model that may be too heavy for the PC says so in its choice, as the catalog's file choice does.
test("a model that may be too heavy for the PC says so in its choice", async context => {
    const w = world({ hardware: { phase: "ready", devices: [{ name: "cpu", kind: "cpu", description: "CPU", memory_total: 16 * 1073741824 }] } });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const speech = choiceIn(drawWith(local, s.modelPart(s.render(), "speech")))[0];
    assert.ok(w.calls.includes("hardware"), "what the PC has is read when the dialog opens");
    const byId = (id: string) => CATALOG.models.find(model => model.id === id);
    // No GPU: the voice that needs one is marked; a speech model that runs on the CPU is not.
    assert.equal(speech.props.warned(byId("irodori-v41-f16")), true);
    assert.equal(speech.props.warned(byId("qwen3-06b-q8")), false);
    // Nothing measured: nothing is marked.
    w.hardware = { phase: "unknown", devices: [] };
    const unmeasured = choiceIn(drawWith(local, s.modelPart(s.render(), "speech")))[0];
    assert.equal(unmeasured.props.warned(byId("irodori-v41-f16")), false);
});

// #955 decision 3: "Done" leads to the main screen's switches of the features prepared, which stand
// out until each is turned on; "Don't show again" before the end leads nowhere.
test("Done leads to the switches of the features prepared, and to no other", async context => {
    const w = world({ speech: { japanese: { model: "C:/models/tts/irodori.gguf" }, multilingual: { model: "" } },
        needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    choiceIn(s.render())[0].props.onChange("skip");
    choiceIn(drawWith(local, s.modelPart(s.render(), "translation")))[0].props.onChange("skip");
    s.button(s.render(), "first_run_setup.done").props.onClick();
    assert.deepEqual(w.leads, ["tts"]);
    // Ready speech recognition and translation, no text to speech: their switches.
    const ready = world({ engine: "SpeechCpp", server: "bundled", paths: { model: "/m/a.gguf", vad_model: "/m/v.gguf" } });
    const r = await setup(context, ready);
    r.button(r.render(), "first_run_setup.done").props.onClick();
    assert.deepEqual(ready.leads, ["transcription_send", "transcription_receive", "translation"]);
    // Put away for good before the end: no lead.
    const early = world();
    const e = await setup(context, early);
    e.button(e.render(), "first_run_setup.dont_show").props.onClick();
    assert.deepEqual(early.leads, []);
});

// D-14 (decided on 2026-11-25): a feature's model is chosen with the kit's Select, with the kit's
// options, grouped with the kit's groups where the list holds more than one kind; none comes last.
test("a model choice is the kit's Select with the kit's options and groups, and passes on the model chosen", async context => {
    const w = world({ engine: "Deepgram" });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const chosen: unknown[] = [];
    const choice = choiceIn(drawWith(local, s.modelPart(s.render(), "speech")))[0];
    const drawn = draw(choice, { ...choice.props, onChange: (value: unknown) => { chosen.push(value); } });
    const select = findIn(drawn, node => node.type === kitStandIns.Select);
    assert.equal(select.props.value, "skip");
    const groups = nodesIn(select).filter(node => node.type === kitStandIns.SelectOptGroup);
    assert.deepEqual(groups.map(group => group.props.label), ["first_run_setup.speech.group_japanese", "first_run_setup.speech.group_multilingual"]);
    assert.deepEqual(nodesIn(select).filter(node => node.type === kitStandIns.SelectOption).map(option => option.props.value),
        ["irodori-v41-f16", "qwen3-06b-q8", "skip"]);
    assert.deepEqual(nodesIn(drawn).filter(node => node.type === "select" || node.type === "option" || node.type === "optgroup"), []);
    select.props.onChange({ target: { value: "qwen3-06b-q8" } });
    assert.deepEqual(chosen, ["qwen3-06b-q8"]);
    // Each option says the model and its size, marks the recommended one, adds the hardware warning
    // where the model may be too heavy, and none comes last.
    const marked = draw(choice, { ...choice.props, recommended: "irodori-v41-f16", warned: (entry: { id: string }) => entry.id === "qwen3-06b-q8" });
    assert.deepEqual(nodesIn(marked).filter(node => node.type === kitStandIns.SelectOption).map(option => [option.props.value, option.props.children]),
        [["irodori-v41-f16", "first_run_setup.choice.option_recommended"], ["qwen3-06b-q8", "first_run_setup.choice.option · model_catalog.hardware_warning.option"],
            ["skip", "first_run_setup.choice.skip"]]);
});

// The setup's buttons are the kit's (D-23, D-10): one Start (primary) at the dialog's foot before the
// runs, Stop (danger) while they go, Try again (primary) once one failed, each beside Later (#1525);
// each section keeps its way to its settings except while a run is going (#1266).
test("one Start for the setup, then Stop, then Try again; each section keeps its way to its settings", async context => {
    const offered = (tree: unknown) => nodesIn(tree).flatMap(node => isButton(node) ? [[node.props.children, node.props.tone]]
        : componentName(node) === "OpenSettings" ? [["settings", node.props.tab]] : []);
    // The buttons of the runs, in the footer.
    const footer = (tree: unknown) => findIn(tree, node => node.type === kitStandIns.DialogFooter);
    const runButtons = (tree: unknown) => offered(footer(tree)).filter(([label]) => label === "first_run_setup.stop" || label === "first_run_setup.retry");
    const w = world();
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const recognition = () => findIn(s.render(), node => node.type === "section" && node.props["aria-labelledby"] === "first-run-recognition");
    assert.deepEqual(offered(recognition()), [["settings", "transcription"]]);
    assert.deepEqual(offered(footer(s.render())).slice(0, 2), [["first_run_setup.later", undefined], ["first_run_setup.start", "primary"]]);
    assert.deepEqual(offered(drawWith(local, s.start())), [], "no button among the sections");
    assert.deepEqual(runButtons(s.render()), []);
    s.consent();
    s.begin();
    s.render();
    assert.deepEqual(offered(recognition()), [], "the way to the settings waits for the run");
    assert.equal(find(s.render(), node => componentName(node) === "StartPreparation"), null);
    assert.deepEqual(runButtons(s.render()), [["first_run_setup.stop", "danger"]]);
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "failed", error_code: "insufficient_space" } };
    s.render();
    assert.deepEqual(offered(recognition()), [["settings", "transcription"]]);
    assert.deepEqual(runButtons(s.render()), [["first_run_setup.retry", "primary"]]);

    // The translation's section, drawn by ModelSetup.
    const t = world({ engine: "Deepgram", needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    const r = await setup(context, t);
    const section = () => drawWith(local, r.modelPart(r.render(), "translation"));
    assert.deepEqual(offered(section()), [["settings", "translation"]]);
    r.consent();
    r.begin();
    r.render();
    t.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "downloading", received_bytes: 1, total_bytes: 2 } };
    assert.deepEqual(offered(section()), []);
    assert.deepEqual(runButtons(r.render()), [["first_run_setup.stop", "danger"]]);
    t.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "failed", error_code: "insufficient_space" } };
    r.render();
    assert.deepEqual(offered(section()), [["settings", "translation"]]);
    assert.deepEqual(runButtons(r.render()), [["first_run_setup.retry", "primary"]]);
});

// #1266 (decided on 2026-11-27): one consent and one start for every feature chosen. The runs go one
// after another, as the downloads do; a stop holds the rest, and Try again continues with them.
test("one consent starts every feature chosen, one after another; a stop holds the rest until Try again", async context => {
    // The recognition's models on the PC already: its run only switches the server and the engine.
    const w = world({ paths: { model: "/m/a.gguf", vad_model: "/m/v.gguf" },
        needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    choiceIn(drawWith(local, s.modelPart(s.render(), "speech")))[0].props.onChange("irodori-v41-f16");
    assert.deepEqual(s.start().props.models.map((entry: { id: string }) => entry.id), ["m2m100-418m-onnx-int8", "irodori-v41-f16"]);
    assert.equal(s.canBegin(), false, "one consent for both");
    s.consent();
    s.begin();
    const phases = () => {
        const tree = s.render();
        // A recognition done shows that it is ready in place of its steps.
        const recognition = find(tree, node => componentName(node) === "RecognitionSetup")?.props.run?.phase
            ?? (nodesIn(tree).some(node => [node.props?.children].flat().includes("first_run_setup.recognition.finished")) ? "done" : null);
        return [recognition, s.modelPart(tree, "translation").props.run?.phase, s.modelPart(tree, "speech").props.run?.phase];
    };
    // The recognition first; the others wait, their steps waiting.
    assert.deepEqual(phases(), ["running", "queued", "queued"]);
    assert.deepEqual(w.sent.map(([endpoint]) => endpoint), ["/set/data/realtime_asr_settings"]);
    assert.deepEqual(nodesIn(drawWith(local, s.modelPart(s.render(), "translation"))).filter(node => node.type === "li").map(node => node.props["data-state"]),
        ["waiting"]);
    w.server = "bundled"; s.render();
    w.engine = "SpeechCpp"; s.render();
    // The recognition done: the translation starts, the text to speech still waits.
    assert.deepEqual(phases(), ["done", "running", "queued"]);
    assert.deepEqual(w.sent.at(-1), ["/run/start_model_download", { id: "m2m100-418m-onnx-int8", consent: true, catalog_version: "2026-11-16.3" }]);
    // Stop: the translation's download is cancelled, and the text to speech waits for Try again.
    w.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "downloading", received_bytes: 1, total_bytes: 2 } };
    s.button(s.render(), "first_run_setup.stop").props.onClick();
    assert.deepEqual(w.sent.at(-1), ["/run/cancel_model_download", { id: "m2m100-418m-onnx-int8", job_id: "j1" }]);
    w.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "cancelled" } };
    assert.deepEqual(phases(), ["done", "failed", "queued"]);
    assert.ok(!w.sent.some(([, data]) => (data as { id?: string } | null)?.id === "irodori-v41-f16"), "the rest waits");
    // Held, not going: the ways to the settings are back; Try again continues with the translation,
    // then the text to speech.
    assert.ok(find(s.render(), node => componentName(node) === "OpenSettings" && node.props.tab === "transcription") === null, "the recognition is ready");
    assert.ok(nodesIn(drawWith(local, s.modelPart(s.render(), "speech"))).some(node => componentName(node) === "OpenSettings"));
    s.button(s.render(), "first_run_setup.retry").props.onClick();
    assert.deepEqual(phases(), ["done", "running", "queued"]);
    w.jobs = { "m2m100-418m-onnx-int8": { job_id: "j2", phase: "ready" } };
    s.render(); s.render();
    w.needs = []; w.downloaded = ["m2m100_418M-ct2-int8"];
    assert.deepEqual(phases(), ["done", "done", "running"]);
    assert.deepEqual(w.sent.at(-1), ["/run/start_model_download", { id: "irodori-v41-f16", consent: true, catalog_version: "2026-11-16.3" }]);
});

// #1335: Stop cancels the download under way, and its run ends with it; with nothing downloading
// (the start not answered yet, a step that downloads nothing, or a cancel already asked), the run
// stops at once, "stopped".
test("Stop cancels the recognition's download under way, or stops its run at once when nothing downloads", async context => {
    const w = world();
    const s = await setup(context, w);
    const cancels = () => w.sent.filter(([endpoint]) => endpoint === "/run/cancel_model_download");
    const run = () => s.part(s.render(), "RecognitionSetup").props.run;
    s.consent();
    s.begin();
    s.render();
    // Asked for, not answered yet: nothing to cancel.
    s.button(s.render(), "first_run_setup.stop").props.onClick();
    assert.deepEqual([run().phase, run().failure], ["failed", { step: 0, code: "stopped" }]);
    assert.deepEqual(cancels(), []);
    s.button(s.render(), "first_run_setup.retry").props.onClick();
    s.render();
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "downloading", received_bytes: 1, total_bytes: 2 } };
    s.button(s.render(), "first_run_setup.stop").props.onClick();
    assert.deepEqual(cancels(), [["/run/cancel_model_download", { id: "reazonspeech-v2-q8", job_id: "j1" }]]);
    assert.equal(run().phase, "running", "it ends with its download");
    // The cancel is on its way: it is not asked again, and the run stops now.
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "cancelling" } };
    s.button(s.render(), "first_run_setup.stop").props.onClick();
    assert.equal(cancels().length, 1);
    assert.deepEqual([run().phase, run().failure], ["failed", { step: 0, code: "stopped" }]);
});

test("Stop cancels text to speech's download, and Try again asks for the stopped model again", async context => {
    const w = world({ engine: "Deepgram" });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const starts = () => w.sent.filter(([endpoint]) => endpoint === "/run/start_model_download");
    const speech = () => s.modelPart(s.render(), "speech").props.run;
    choiceIn(drawWith(local, s.modelPart(s.render(), "speech")))[0].props.onChange("irodori-v41-f16");
    s.consent();
    s.begin();
    s.render();
    assert.equal(starts().length, 1);
    // Asked for, not answered yet: nothing to cancel, so it stops at once.
    s.button(s.render(), "first_run_setup.stop").props.onClick();
    assert.deepEqual([speech().phase, speech().failure], ["failed", "stopped"]);
    assert.ok(!w.sent.some(([endpoint]) => endpoint === "/run/cancel_model_download"));
    s.button(s.render(), "first_run_setup.retry").props.onClick();
    assert.deepEqual([speech().phase, speech().failure], ["running", null]);
    assert.deepEqual(starts().at(-1), ["/run/start_model_download", { id: "irodori-v41-f16", consent: true, catalog_version: "2026-11-16.3" }]);
    assert.equal(starts().length, 2);
    w.jobs = { "irodori-v41-f16": { job_id: "j1", phase: "downloading", received_bytes: 1, total_bytes: 2 } };
    s.button(s.render(), "first_run_setup.stop").props.onClick();
    assert.deepEqual(w.sent.at(-1), ["/run/cancel_model_download", { id: "irodori-v41-f16", job_id: "j1" }]);
    assert.equal(speech().phase, "running", "it ends with its download");
});

test("Stop on a translation run that only changes the choice stops it at once", async context => {
    // The default model on the PC already: the run downloads nothing and waits for the choice to count.
    const w = world({ engine: "Deepgram", weight: "m2m100_1.2B-ct2-int8", downloaded: ["m2m100_418M-ct2-int8"],
        needs: [{ id: "translation", action: "choose", weight: { id: "m2m100_1.2B-ct2-int8" } }] });
    const s = await setup(context, w);
    s.begin();
    s.render();
    assert.equal(s.modelPart(s.render(), "translation").props.run.phase, "running");
    s.button(s.render(), "first_run_setup.stop").props.onClick();
    const run = s.modelPart(s.render(), "translation").props.run;
    assert.deepEqual([run.phase, run.failure], ["failed", "stopped"]);
    assert.ok(!w.sent.some(([endpoint]) => endpoint === "/run/cancel_model_download"));
});

test("nothing to download: the setup's Start needs no consent", async context => {
    // The models are on the PC; only the server and the engine are left to set.
    const s = await setup(context, world({ paths: { model: "/m/a.gguf", vad_model: "/m/v.gguf" } })), local = hooks();
    context.onTestFinished(() => local.unmount());
    assert.equal(s.canBegin(), true);
    assert.equal(nodesIn(drawWith(local, s.consentPart())).filter(node => node.type === "input").length, 0);
    assert.equal(drawWith(local, s.start()), null, "nothing to say among the sections");
});

// #1266 (decided on 2026-11-27): with no text-to-speech model to choose, one line instead of the
// section: none offered, or each needs a GPU the PC does not have.
test("no text-to-speech model to choose: one line says it needs a GPU", async context => {
    const line = (tree: unknown) => nodesIn(tree).some(node => node.type === "p" && node.props.children === "first_run_setup.speech.needs_gpu");
    const section = (tree: unknown) => find(tree, node => componentName(node) === "ModelSetup" && node.props.words === "speech");
    const noSpeech = { ...CATALOG, models: CATALOG.models.filter(model => !["japanese", "multilingual"].includes(model.target)) };
    const onlyGpu = { ...CATALOG, models: CATALOG.models.filter(model => model.target !== "multilingual") };
    const cpuOnly = { phase: "ready", devices: [{ name: "cpu", kind: "cpu", description: "CPU", memory_total: 16 * 1073741824 }] };
    for (const values of [{ catalog: noSpeech }, { catalog: onlyGpu, hardware: cpuOnly }]) {
        const tree = (await setup(context, world(values))).render();
        assert.deepEqual([line(tree), section(tree)], [true, null], JSON.stringify(values));
    }
    // A model the CPU runs, or nothing known of the PC: the section with its choice.
    for (const values of [{ hardware: cpuOnly }, { catalog: onlyGpu }]) {
        const tree = (await setup(context, world(values))).render();
        assert.deepEqual([line(tree), !!section(tree)], [false, true], JSON.stringify(values));
    }
    // The catalog not read yet: neither.
    const unread = (await setup(context, world({ catalog: null }))).render();
    assert.deepEqual([line(unread), !!section(unread)], [false, true]);
});

test("the rows' buttons and the way to the settings leave the setup for the place they name", async context => {
    const w = world({ cables: [], catalog: NO_TRANSLATION, weight: "m2m100_1.2B-ct2-int8", needs: [{ id: "translation", action: "choose" }] });
    const s = await setup(context, w);
    const rows = nodesIn(draw(s.part(s.render(), "Findings"))).filter(isFinding).map(node => node.props);
    const action = (id: string) => rows.find(row => row.id === id)?.action;
    action("virtual_mic").props.onClick();
    assert.deepEqual(w.calls.filter(call => call === "close" || call === "guide"), ["close", "guide"]);
    const v = world({ cables: [], catalog: NO_TRANSLATION, weight: "m2m100_1.2B-ct2-int8", needs: [{ id: "translation", action: "choose" }] });
    const r = await setup(context, v), local = hooks();
    context.onTestFinished(() => local.unmount());
    // The recognition's way to its settings: the kit's plain Button.
    const open = findIn(r.render(), node => componentName(node) === "OpenSettings" && node.props.tab === "transcription");
    const button = drawWith(local, open);
    assert.deepEqual([button.type, button.props.tone, button.props.children], [kitStandIns.Button, undefined, open.props.label]);
    button.props.onClick();
    assert.deepEqual(v.calls.filter(call => call === "close" || Array.isArray(call)).slice(-3), ["close", ["tab", "transcription"], ["opened", true]]);
});

test("the setup sits in the forms' section and the shared host, and ending the suggestion shows only while it is suggested and unfinished", async context => {
    const tree = (await setup(context, world())).render();
    assert.deepEqual(String(treeNode(tree)?.props.className).split(" ").sort(), ["container", "host"]);
    const link = (values: Partial<World>) => setup(context, world(values)).then(s => find(s.render(),
        node => node.type === kitStandIns.Button && node.props.children === "first_run_setup.dont_show"));
    assert.ok(await link({}));
    assert.equal(await link({ notice: false }), null, "no longer suggested: nothing to stop highlighting");
    const ready = { engine: "SpeechCpp", server: "bundled", paths: { model: "/m/a.gguf", vad_model: "/m/v.gguf" } };
    assert.equal(await link(ready), null, "finished: Done ends the suggestion");
});

// #1308 (decided on 2026-11-28): the setup prepares what the chosen uses need (★2), says which input
// lacks its model (N-3), uses the models on the PC without downloading them (S-6), and ends by
// saying which switch to turn on (★13's rest).
test("the silent use is prepared one model that tells the language, and Listening's lack is named", async context => {
    // Qwen3-ASR tells the language (the catalog's flag, #1292).
    const telling = { ...CATALOG, models: CATALOG.models.map(model => model.id === "qwen3-asr-06b-q8" ? { ...model, speech: { ...model.speech, detects: true } } : model) };
    const w = world({ presets: ["nonverbal"], catalog: telling });
    const s = await setup(context, w);
    const tree = s.render();
    assert.deepEqual(logic.planModels(s.part(tree, "RecognitionSetup").props.plan).map(entry => entry.id), ["qwen3-asr-06b-q8", "silero-vad-v62"]);
    assert.equal(s.part(tree, "Findings").props.missing, "speaker");
});

test("models on the PC are checked, not downloaded, and are not in the consent", async context => {
    const w = world({ onPc: { "reazonspeech-v2-q8": { model: "/r.gguf" }, "silero-vad-v62": { model: "/s.gguf" } } });
    const s = await setup(context, w);
    const tree = s.render();
    const plan = s.part(tree, "RecognitionSetup").props.plan;
    assert.deepEqual([logic.planModels(plan).map(entry => entry.id), logic.onPcModels(plan).map(entry => entry.id)],
        [[], ["reazonspeech-v2-q8", "silero-vad-v62"]]);
    // Listed apart, each line saying it is on the PC in place of a download's size.
    const local = hooks();
    context.onTestFinished(() => local.unmount());
    const lines = find(drawWith(local, s.part(tree, "RecognitionSetup")), node => componentName(node) === "ModelLines" && node.props.onPc === true);
    assert.deepEqual([lines?.props.label, lines?.props.models.map((entry: { id: string }) => entry.id)],
        ["first_run_setup.recognition.models_on_pc", ["reazonspeech-v2-q8", "silero-vad-v62"]]);
    assert.deepEqual(s.start(tree).props.models, [], "no download, so no consent for it");
    assert.equal(s.canBegin(tree), true);
    s.begin();
    s.render();
    assert.deepEqual<unknown>(w.sent, [["/run/check_model_download", { id: "reazonspeech-v2-q8", catalog_version: "2026-11-16.3" }]]);
});

// #1526: which switch to turn on is said once, in "Next, on the main screen", for the inputs in use;
// the recognition's section only says that it is ready. "Done" leads to those inputs' switches only.
test("a setup that ends says once which switch to turn on, for the inputs in use, and leads to those", async context => {
    const leads = { both: ["transcription_send", "transcription_receive"], speaker: ["transcription_receive"] };
    for (const [presets, key] of [[null, "both"], [["translation"], "both"], [["accessibility"], "speaker"], [["nonverbal"], "speaker"]] as const) {
        const w = world({ presets: presets === null ? null : [...presets], engine: "SpeechCpp", server: "bundled", paths: { model: "/m.gguf", vad_model: "/v.gguf" } });
        const s = await setup(context, w), local = hooks();
        context.onTestFinished(() => local.unmount());
        let tree = s.render();
        // With the silent use, text to speech starts at its recommended model (#1572); it is put
        // back to "do not install" here, so that the setup is at its end as with the other uses.
        if (presets?.[0] === "nonverbal") {
            choiceIn(drawWith(local, s.modelPart(tree, "speech")))[0].props.onChange("skip");
            tree = s.render();
        }
        const finished = nodesIn(tree).find(node => [node.props?.children].flat().includes("first_run_setup.recognition.finished"));
        assert.ok(finished, key);
        assert.deepEqual([finished.props.children].flat(), ["first_run_setup.recognition.finished"], `${key}: said once, below`);
        // The translation is ready and the text to speech not installed: the setup is at its end.
        const next = s.part(tree, "NextSteps");
        const row = nodesIn(drawWith(local, next)).find(node => node.props?.id === "next-recognition");
        assert.ok(row, key);
        // The row names the switches of the inputs in use (switch_recognition, _mic or _speaker).
        assert.equal(row.props.children, "first_run_setup.next.use");
        // The uses here leave Mic input alone or both; none leaves Listening alone (Mic input only is
        // checked in setupChoices.test.ts).
        assert.deepEqual(next.props.sources, { mic: key === "both", speaker: true }, key);
        assert.equal(choicesLogic.recognitionSwitches(next.props.sources), key);
        s.button(s.render(), "first_run_setup.done").props.onClick();
        assert.deepEqual(w.leads, [...leads[key], "translation"], key);
    }
});

test("it does not settle before the core is ready, nor while the recognition's state is not known", async context => {
    for (const [name, values] of [["the core not ready", { backendReady: false }], ["no engine answer yet", { engine: undefined }]] as const) {
        const w = world({ ...values, opened: false });
        (await setup(context, w)).render();
        assert.equal(w.settled, false, name);
    }
});

// A model's name as the setup shows it, for a row of the test's catalog, which has only the fields
// the setup reads.
const familyOf = (entry: unknown) => catalogLogic.familyLabel(unchecked<Parameters<typeof catalogLogic.familyLabel>[0]>(entry));
// The names of a run's steps, and the words of the step in a state with their role.
const stepLabels = (tree: unknown) => nodesIn(tree).filter(node => node.type === "li" && node.props["data-state"])
    .map(step => findIn(step, node => node.props?.className === "stepLabel", "the step's name").props.children);
const stepWords = (tree: unknown, state: string) => {
    const step = findIn(tree, node => node.type === "li" && node.props["data-state"] === state, `a ${state} step`);
    const words = findIn(step, node => node.props?.className === "stepState", "the step's state");
    return [words.props.children, words.props.role];
};

test("the recognition's section waits while the model list or the speech servers' settings are not read", async context => {
    for (const values of [{ catalog: null }, { paths: null }]) {
        const s = await setup(context, world(values)), local = hooks();
        context.onTestFinished(() => local.unmount());
        const drawn = drawWith(local, s.part(s.render(), "RecognitionSetup"));
        assert.deepEqual([drawn.props.role, drawn.props.children], ["status", "first_run_setup.recognition.loading"], JSON.stringify(values));
    }
});

test("the recognition's models on the PC and its settings left: it says nothing is downloaded", async context => {
    const s = await setup(context, world({ paths: { model: "/m/a.gguf", vad_model: "/m/v.gguf" } })), local = hooks();
    context.onTestFinished(() => local.unmount());
    const recognition = () => drawWith(local, s.part(s.render(), "RecognitionSetup"));
    let drawn = recognition();
    assert.ok(find(drawn, node => node.type === "p" && node.props.children === "first_run_setup.recognition.no_download"));
    assert.equal(find(drawn, node => componentName(node) === "ModelLines"), null);
    assert.equal(find(drawn, node => node.props?.children === "first_run_setup.recognition.what"), null, "no models to name");
    s.begin();
    drawn = recognition();
    assert.equal(find(drawn, node => node.props?.children === "first_run_setup.recognition.no_download"), null, "its steps show instead");
    assert.deepEqual(stepLabels(drawn), ["first_run_setup.recognition.step_server", "first_run_setup.recognition.step_engine"]);
});

test("models on the PC say so in place of their size, and their steps are named as checks", async context => {
    const w = world({ onPc: { "reazonspeech-v2-q8": { model: "/r.gguf" }, "silero-vad-v62": { model: "/s.gguf" } } });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const recognition = () => drawWith(local, s.part(s.render(), "RecognitionSetup"));
    const lines = findIn(recognition(), node => componentName(node) === "ModelLines" && node.props.onPc === true, "the models on the PC");
    const words = nodesIn(draw(lines)).filter(node => node.type === "span" && typeof node.props.children === "string").map(node => node.props.children);
    const [reazon, vad] = ["reazonspeech-v2-q8", "silero-vad-v62"].map(id => CATALOG.models.find(model => model.id === id));
    assert.ok(reazon && vad);
    assert.deepEqual(words, [familyOf(reazon), "Apache-2.0", "first_run_setup.recognition.on_pc", familyOf(vad), "MIT", "first_run_setup.recognition.on_pc"]);
    s.begin();
    assert.deepEqual(stepLabels(recognition()), ["first_run_setup.recognition.step_model_on_pc", "first_run_setup.recognition.step_model_on_pc",
        "first_run_setup.recognition.step_server", "first_run_setup.recognition.step_engine"]);
});

// #1242: the model for one's own voice that cannot tell the language brings Listening's own model,
// which tells it; the section says why, and its step is named as Listening's.
test("a second recognition model for Listening says why it comes along, and its step is named as Listening's", async context => {
    const telling = { ...CATALOG, models: CATALOG.models.map(model => model.id === "qwen3-asr-06b-q8" ? { ...model, speech: { ...model.speech, detects: true } } : model) };
    const qwen = telling.models.find(model => model.id === "qwen3-asr-06b-q8");
    assert.ok(qwen);
    const w = world({ catalog: telling, words: [] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const recognition = () => drawWith(local, s.part(s.render(), "RecognitionSetup"));
    assert.ok(find(recognition(), node => node.type === "p" && node.props.children === "first_run_setup.recognition.listening_why"));
    assert.deepEqual(w.words?.filter(([key]) => key === "first_run_setup.recognition.listening_why").at(-1)?.[1], { name: familyOf(qwen) });
    s.consent();
    s.begin();
    assert.deepEqual(stepLabels(recognition()), ["first_run_setup.recognition.step_model", "first_run_setup.recognition.step_listening_model",
        "first_run_setup.recognition.step_model", "first_run_setup.recognition.step_server", "first_run_setup.recognition.step_engine"]);
    // Listening's model on the PC: checked, and named so.
    const onPc = await setup(context, world({ catalog: telling, onPc: { "qwen3-asr-06b-q8": { model: "/q.gguf" } } }));
    onPc.consent();
    onPc.begin();
    assert.equal(stepLabels(drawWith(local, onPc.part(onPc.render(), "RecognitionSetup")))[1], "first_run_setup.recognition.step_listening_model_on_pc");
    // One model that tells the language for one input alone: no word of a second one. Since #1569 no
    // purpose has Mic input alone; captions and reading support listen only.
    const one = await setup(context, world({ catalog: telling, presets: ["accessibility"] }));
    assert.equal(find(drawWith(local, one.part(one.render(), "RecognitionSetup")), node => node.props?.children === "first_run_setup.recognition.listening_why"), null);
});

test("a download whose size is not known yet says it is downloading, without a bar", async context => {
    const local = hooks();
    context.onTestFinished(() => local.unmount());
    const w = world();
    const s = await setup(context, w);
    s.consent();
    s.begin();
    s.render();
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "downloading", received_bytes: 10 } };
    const recognition = drawWith(local, s.part(s.render(), "RecognitionSetup"));
    assert.deepEqual(stepWords(recognition, "working"), ["model_downloads.phase_downloading", undefined]);
    assert.equal(find(recognition, node => node.type === kitStandIns.Progress), null);
    // The translation's section, the same.
    const t = world({ engine: "Deepgram", needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
    const r = await setup(context, t);
    r.consent();
    r.begin();
    r.render();
    t.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "downloading", received_bytes: 10 } };
    const translation = drawWith(local, r.modelPart(r.render(), "translation"));
    assert.deepEqual(stepWords(translation, "working"), ["model_downloads.phase_downloading", undefined]);
    assert.equal(find(translation, node => node.type === kitStandIns.Progress), null);
});

// Stop ends the run where it is: a download under way is cancelled, and the step says it was
// stopped, not that it failed.
test("a stopped recognition run says so at its step, whether a download was cancelled or not", async context => {
    const local = hooks();
    context.onTestFinished(() => local.unmount());
    const w = world();
    const s = await setup(context, w);
    s.consent();
    s.begin();
    s.render();
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "downloading", received_bytes: 1, total_bytes: 2 } };
    s.button(s.render(), "first_run_setup.stop").props.onClick();
    assert.deepEqual(w.sent.at(-1), ["/run/cancel_model_download", { id: "reazonspeech-v2-q8", job_id: "j1" }]);
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "cancelled" } };
    s.render();
    let drawn = drawWith(local, s.part(s.render(), "RecognitionSetup"));
    assert.deepEqual(stepWords(drawn, "failed"), ["first_run_setup.recognition.state_stopped", "alert"]);
    assert.ok(find(drawn, node => node.props?.children === "first_run_setup.recognition.kept"), "the settings stay as they were");
    // Nothing downloading: it stops at once, at the step it was on.
    const n = world({ paths: { model: "/m/a.gguf", vad_model: "/m/v.gguf" } });
    const r = await setup(context, n);
    r.begin();
    r.render();
    assert.deepEqual(n.sent.map(([endpoint]) => endpoint), ["/set/data/realtime_asr_settings"]);
    r.button(r.render(), "first_run_setup.stop").props.onClick();
    drawn = drawWith(local, r.part(r.render(), "RecognitionSetup"));
    assert.deepEqual(stepLabels(drawn)[0], "first_run_setup.recognition.step_server");
    assert.deepEqual(stepWords(drawn, "failed"), ["first_run_setup.recognition.state_stopped", "alert"]);
    assert.ok(r.button(r.render(), "first_run_setup.retry"));
});

test("a selection the core refuses is said at the step that selects the model", async context => {
    const w = world({ engine: "Deepgram", weight: "nllb-200-distilled-600M-ct2-int8", selectFails: true,
        needs: [{ id: "translation", action: "review", weight: { id: "nllb-200-distilled-600M-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    s.consent();
    s.begin();
    s.render();
    w.jobs = { "m2m100-418m-onnx-int8": { job_id: "j1", phase: "ready" } };
    s.render(); s.render();
    w.downloaded = ["m2m100_418M-ct2-int8"];
    s.render(); s.render();
    assert.deepEqual(w.calls.filter(call => Array.isArray(call) && call[0] === "weight"), [["weight", "m2m100_418M-ct2-int8"]]);
    await Promise.resolve();
    const section = drawWith(local, s.modelPart(s.render(), "translation"));
    // The model is on the PC; the choice did not change, and the step says why.
    assert.deepEqual(stepWords(section, "done"), ["first_run_setup.recognition.state_done", undefined]);
    assert.deepEqual(stepWords(section, "failed"), ["model_downloads.errors.backend_unavailable", "alert"]);
    assert.ok(find(section, node => node.props?.children === "first_run_setup.translation.kept"));
    assert.ok(s.button(s.render(), "first_run_setup.retry"));
});

// #411: a model on the PC whose license restricts its use needs no download and no consent to one,
// but its restriction is acknowledged before the choice changes to it.
test("a translation model on the PC whose license restricts it is acknowledged on its own, then selected without a download", async context => {
    const w = world({ engine: "Deepgram", weight: "m2m100_1.2B-ct2-int8", downloaded: ["nllb-200-distilled-600M-ct2-int8"],
        needs: [{ id: "translation", action: "choose", weight: { id: "m2m100_1.2B-ct2-int8" } }] });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    choiceIn(drawWith(local, s.modelPart(s.render(), "translation")))[0].props.onChange("nllb-200-distilled-600m-onnx-int8");
    assert.deepEqual(s.start().props.models, [], "nothing to download");
    // The restriction says the license by its name, although no download carries the catalog's entry (#1648).
    assert.deepEqual(s.start().props.restrictions.map((item: { words: string; kind: string; license: string }) => [item.words, item.kind, item.license]),
        [["translation", "non_commercial", "CC-BY-NC-4.0"]]);
    // Its checkbox is at the dialog's foot (#1525).
    const boxes = () => nodesIn(drawWith(local, s.consentPart())).filter(node => node.type === "input" && node.props.type === "checkbox");
    assert.equal(boxes().length, 1, "the restriction's own box, and no consent to a download");
    const acknowledged = () => [s.canBegin(), s.consentPart().props.acknowledged.translation];
    assert.deepEqual(acknowledged(), [false, []]);
    boxes()[0].props.onChange({ target: { checked: true } });
    assert.deepEqual(acknowledged(), [true, ["non_commercial"]]);
    // Ticked again it stays one acknowledgement; unticked, it is taken back.
    s.consentPart().props.onAcknowledge("translation", "non_commercial", true);
    assert.deepEqual(acknowledged(), [true, ["non_commercial"]]);
    boxes()[0].props.onChange({ target: { checked: false } });
    assert.deepEqual(acknowledged(), [false, []]);
    boxes()[0].props.onChange({ target: { checked: true } });
    s.begin();
    s.render(); s.render(); s.render();
    assert.ok(!w.sent.some(([endpoint]) => endpoint === "/run/start_model_download"));
    assert.deepEqual(w.calls.filter(call => Array.isArray(call) && call[0] === "weight"),
        [["weight", { weight_type: "nllb-200-distilled-600M-ct2-int8", accept_non_commercial_license: true }]]);
});

test("a model's card opens in the browser from the app's window, and its address is shown where that fails", async context => {
    const card = async (values: Partial<World>) => {
        const w = world(values);
        const s = await setup(context, w), local = hooks();
        context.onTestFinished(() => local.unmount());
        const consent = () => drawWith(local, s.start());
        const click = async () => {
            const link = findIn(consent(), node => node.type === "a", "the model's card");
            let prevented = false;
            await link.props.onClick({ preventDefault: () => { prevented = true; } });
            return { href: link.props.href, prevented };
        };
        const alert = () => find(consent(), node => node.props?.role === "alert");
        const opened = () => w.calls.filter(call => Array.isArray(call) && call[0] === "open_url");
        return { w, click, alert, opened };
    };
    // In a browser the link opens by itself.
    const browser = await card({});
    assert.deepEqual(await browser.click(), { href: "https://example.invalid/card", prevented: false });
    assert.deepEqual([browser.opened(), browser.alert()], [[], null]);
    // In the app's window the app opens it in the browser.
    const app = await card({ tauri: true });
    assert.deepEqual(await app.click(), { href: "https://example.invalid/card", prevented: true });
    assert.deepEqual([app.opened(), app.alert()], [[["open_url", "https://example.invalid/card"]], null]);
    // Where the browser cannot be opened, the address is shown, until a later try opens it.
    const failing = await card({ tauri: true, openFails: true });
    await failing.click();
    assert.equal(find(failing.alert(), node => node.type === "code")?.props.children, "https://example.invalid/card");
    failing.w.openFails = false;
    await failing.click();
    assert.equal(failing.alert(), null);
});

test("the translation's choice says which model may be too heavy for the device the translation runs on", async context => {
    const GiB = 1073741824;
    const sized = { ...CATALOG, models: CATALOG.models.map(model => model.target !== "translation" ? model
        : { ...model, profile: { recommended_for: [], memory_bytes: (model.id.startsWith("nllb") ? 4 : 0.5) * GiB } }) };
    const cpuOnly = { phase: "ready", devices: [{ name: "cpu", kind: "cpu", description: "CPU", memory_total: 16 * GiB }] };
    const warned = async (device: unknown) => {
        const s = await setup(context, world({ engine: "Deepgram", catalog: sized, hardware: cpuOnly, device,
            needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] })), local = hooks();
        context.onTestFinished(() => local.unmount());
        const choice = choiceIn(drawWith(local, s.modelPart(s.render(), "translation")))[0];
        return Object.fromEntries(choice.props.choices.map((entry: { id: string }) => [entry.id, choice.props.warned(entry)]));
    };
    // On the CPU, the default: the model that needs more memory than the PC has beside the system and VRChat.
    for (const device of [undefined, { device: "cpu", device_index: 0 }]) {
        assert.deepEqual(await warned(device), { "m2m100-418m-onnx-int8": false, "nllb-200-distilled-600m-onnx-int8": true }, JSON.stringify(device));
    }
    // On a GPU the probe did not find: nothing to compare with, nothing said.
    assert.deepEqual(await warned({ device: "cuda", device_index: 0 }), { "m2m100-418m-onnx-int8": false, "nllb-200-distilled-600m-onnx-int8": false });
});

test("a choice of one kind lists its models without groups, the recommended one first, and none last", async context => {
    const s = await setup(context, world());
    const [choice] = choiceIn(s.render());
    const select = findIn(draw(choice), node => node.type === kitStandIns.Select);
    assert.equal(find(select, node => node.type === kitStandIns.SelectOptGroup), null);
    assert.deepEqual(nodesIn(select).filter(node => node.type === kitStandIns.SelectOption).map(option => [option.props.value, option.props.children]), [
        ["reazonspeech-v2-q8", "first_run_setup.choice.option_recommended"], ["qwen3-asr-06b-q8", "first_run_setup.choice.option"], ["skip", "first_run_setup.choice.skip"]]);
});

test("the translation's and the text to speech's ways to their settings leave the setup for their pages", async context => {
    for (const [words, tab] of [["translation", "translation"], ["speech", "tts"]] as const) {
        const w = world({ engine: "Deepgram", needs: [{ id: "translation", action: "review", weight: { id: "m2m100_418M-ct2-int8" } }] });
        const s = await setup(context, w), local = hooks();
        context.onTestFinished(() => local.unmount());
        const open = findIn(drawWith(local, s.modelPart(s.render(), words)), node => componentName(node) === "OpenSettings", words);
        assert.equal(open.props.label, `page_link.do ${tab} first_run_setup.choose_other`);
        drawWith(local, open).props.onClick();
        assert.deepEqual(w.calls.filter(call => call === "closed" || call === "close" || (Array.isArray(call) && ["tab", "opened"].includes(String(call[0])))),
            ["closed", "close", ["tab", tab], ["opened", true]], words);
    }
});

test("a voice prepared before: its section says it is ready, with nothing to choose or start", async context => {
    const s = await setup(context, world({ engine: "Deepgram", speech: { japanese: { model: "C:/models/tts/irodori.gguf" }, multilingual: { model: "" } } }));
    const local = hooks();
    context.onTestFinished(() => local.unmount());
    const section = drawWith(local, s.modelPart(s.render(), "speech"));
    assert.equal(find(section, node => node.props?.role === "status")?.props.children, "first_run_setup.speech.finished");
    assert.deepEqual([choiceIn(section), find(section, node => componentName(node) === "OpenSettings")], [[], null]);
    assert.equal(find(s.render(), node => componentName(node) === "StartPreparation"), null, "nothing left to start");
});

// The text to speech's model is applied against the path of the profile it goes to: the other
// languages' voice against its own, also when a Japanese voice was set meanwhile in the settings.
test("a voice for the other languages is applied against its own profile's path", async context => {
    const w = world({ engine: "Deepgram" });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    choiceIn(drawWith(local, s.modelPart(s.render(), "speech")))[0].props.onChange("qwen3-06b-q8");
    s.consent();
    s.begin();
    s.render();
    assert.deepEqual(w.sent.at(-1), ["/run/start_model_download", { id: "qwen3-06b-q8", consent: true, catalog_version: "2026-11-16.3" }]);
    w.speech = { japanese: { model: "C:/models/tts/irodori.gguf" }, multilingual: { model: "" } };
    w.jobs = { "qwen3-06b-q8": { job_id: "j1", phase: "ready" } };
    s.render(); s.render();
    assert.deepEqual(w.sent.filter(([endpoint]) => endpoint === "/run/apply_model_download"),
        [["/run/apply_model_download", { id: "qwen3-06b-q8", job_id: "j1", expected: { model: "" } }]]);
    // Before the speech servers' settings come, a voice is applied against no path at all.
    const n = world({ engine: "Deepgram", speech: null });
    const r = await setup(context, n);
    choiceIn(drawWith(local, r.modelPart(r.render(), "speech")))[0].props.onChange("irodori-v41-f16");
    r.consent();
    r.begin();
    r.render();
    n.jobs = { "irodori-v41-f16": { job_id: "j1", phase: "ready" } };
    r.render(); r.render();
    assert.deepEqual(n.sent.filter(([endpoint]) => endpoint === "/run/apply_model_download"),
        [["/run/apply_model_download", { id: "irodori-v41-f16", job_id: "j1", expected: { model: "" } }]]);
});

test("the findings show no virtual microphone row where it is not known or not supported", async context => {
    const rows = async (values: Partial<World>) => {
        const s = await setup(context, world(values));
        return nodesIn(draw(s.part(s.render(), "Findings"))).filter(isFinding).map(node => node.props);
    };
    for (const status of [null, { supported: false, cables: [], error: null }, { supported: true, cables: [], error: "virtual_mic_failed" }]) {
        const ids = (await rows({ virtualMic: status })).map(row => row.id);
        assert.deepEqual([...ids].sort(), ["mic", "recognition", "translation", "vrchat"], JSON.stringify(status));
    }
});

// #1525: ending the suggestion says what stops standing out: the first screen's button that opens
// the setup, by the words that button shows, in both languages.
test("the button that ends the suggestion names the first screen's button it stops highlighting", () => {
    for (const language of ["en", "ja"] as const) {
        const locale = readLocale(language);
        const open = localeAt(locale, "studio.setup_first_run_open");
        const dontShow = localeAt(locale, "first_run_setup.dont_show");
        assert.equal(typeof open, "string");
        assert.ok(typeof dontShow === "string" && dontShow.includes(String(open)), `${language}: ${String(dontShow)}`);
    }
});

// #1513: a model on the PC is never said to be missing or to be downloaded. The row of what was found
// says it is on the PC and only selected, its choice names no size, and its step, once started, says
// it is under way, not that it waits for a download.
test("a model on the PC is said to be on the PC: no size, no missing model, no download waited for", async context => {
    const w = world({ onPc: { "reazonspeech-v2-q8": { model: "/r.gguf" }, "silero-vad-v62": { model: "/s.gguf" } } });
    const s = await setup(context, w), local = hooks();
    context.onTestFinished(() => local.unmount());
    const recognitionRow = () => nodesIn(draw(s.part(s.render(), "Findings"))).filter(isFinding).find(node => node.props.id === "recognition");
    assert.equal(recognitionRow()?.props.children, "first_run_setup.found.recognition_on_pc");
    // Its choice: the model on the PC says so in place of its size; one to download keeps its size.
    const options = nodesIn(drawWith(local, choiceIn(s.render())[0])).filter(node => node.type === kitStandIns.SelectOption);
    const words = Object.fromEntries(options.map(node => [node.props.value, [node.props.children].flat().join("")]));
    assert.deepEqual([words["reazonspeech-v2-q8"], words["qwen3-asr-06b-q8"]],
        ["first_run_setup.choice.option_on_pc_recommended", "first_run_setup.choice.option"]);
    // Another model, to download: the row says what is missing again.
    choiceIn(s.render())[0].props.onChange("qwen3-asr-06b-q8");
    assert.equal(recognitionRow()?.props.children, "first_run_setup.found.recognition_missing_mic_speaker");
    choiceIn(s.render())[0].props.onChange("reazonspeech-v2-q8");
    // Started: the check of the files on the PC is under way, never "waiting to download".
    s.begin();
    s.render(); s.render();
    assert.deepEqual(w.sent.at(-1), ["/run/check_model_download", { id: "reazonspeech-v2-q8", catalog_version: "2026-11-16.3" }]);
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "queued" } };
    const state = () => {
        const steps = nodesIn(drawWith(local, s.part(s.render(), "RecognitionSetup"))).filter(node => node.type === "li");
        return [steps[0]?.props["data-state"], [findIn(steps[0], node => node.props?.className === "stepState").props.children].flat().join("")];
    };
    assert.deepEqual(state(), ["working", "first_run_setup.recognition.state_working"]);
    w.jobs = { "reazonspeech-v2-q8": { job_id: "j1", phase: "verifying" } };
    assert.deepEqual(state(), ["working", "model_downloads.phase_verifying"]);
    // While it runs, the row of what was found no longer speaks of the choice.
    assert.notEqual(recognitionRow()?.props.children, "first_run_setup.found.recognition_on_pc");
});

// #517: the recognition the setup recommends can change once the PC's probe is read (a larger model
// fits its GPU). A consent given before is for the models it showed: it no longer counts, and the
// start waits for a new one; a probe that changes nothing keeps it.
test("a consent given before the probe changed the plan does not start the new plan", async context => {
    const catalog = { ...CATALOG, models: CATALOG.models.map(model => model.id === "reazonspeech-v2-q8"
        ? { ...model, profile: { recommended_for: ["ja"], memory_bytes: 790000000, stronger: ["qwen3-asr-06b"] } }
        : model.id === "qwen3-asr-06b-q8" ? { ...model, profile: { recommended_for: ["en"], memory_bytes: 2340000000 } } : model) };
    const w = world({ catalog });
    const s = await setup(context, w);
    const models = () => s.start(s.render()).props.models.map((entry: { id: string }) => entry.id);
    assert.deepEqual(models(), ["reazonspeech-v2-q8", "silero-vad-v62"]);
    s.consent();
    assert.equal(s.canBegin(), true);
    // A probe whose GPU has no room changes nothing: the consent stands.
    const gpu = (total: number) => ({ phase: "ready", measured_at_ms: 1,
        devices: [{ name: "Vulkan0", description: "GPU", kind: "gpu", memory_total: total, memory_free: total }] });
    w.hardware = gpu(4 * 1024 ** 3);
    assert.deepEqual(models(), ["reazonspeech-v2-q8", "silero-vad-v62"]);
    assert.equal(s.canBegin(), true);
    // One with room for the stronger model: the plan changes, and the consent is asked again.
    w.hardware = gpu(12 * 1024 ** 3);
    assert.deepEqual(models(), ["qwen3-asr-06b-q8", "silero-vad-v62"]);
    assert.equal(s.consentPart().props.consent, false);
    assert.equal(s.canBegin(), false);
    s.startButton()?.props.onClick();
    s.render();
    assert.deepEqual<unknown>(w.sent, [], "nothing starts on the old consent");
    // The plan consented to before comes back: its consent does not.
    w.hardware = gpu(4 * 1024 ** 3);
    assert.deepEqual(models(), ["reazonspeech-v2-q8", "silero-vad-v62"]);
    assert.equal(s.consentPart().props.consent, false);
    assert.equal(s.canBegin(), false);
    w.hardware = gpu(12 * 1024 ** 3);
    assert.deepEqual(models(), ["qwen3-asr-06b-q8", "silero-vad-v62"]);
    s.consent();
    s.begin();
    s.render();
    assert.deepEqual<unknown>(w.sent, [["/run/start_model_download", { id: "qwen3-asr-06b-q8", consent: true, catalog_version: "2026-11-16.3" }]]);
});
