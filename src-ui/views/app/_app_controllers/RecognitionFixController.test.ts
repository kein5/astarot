import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, kitStandIns, loadModule, find, nodesIn } from "../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../logics/test/hookHarness.ts";
import * as fixes from "../../../logics/transcription/recognitionFix.ts";
import type { RecognitionFix } from "../../../logics/transcription/recognitionFix.ts";
import { localeAt, readLocale } from "../../../logics/test/locales.ts";
import type { IpcReply } from "../../../logics/common/inFlightRequests.ts";

type Realtime = { server: string; mic: { language: string }; speaker: { language: string } };
// The core's answer to a start or a check (#517, decision 5 of PR #1781): the downloads' state with
// the job it accepted for the model, which the fix then follows, and no other.
const accepted = (model: string, job_id: string, observation_id = "10"): Promise<IpcReply> => Promise.resolve({ ok: true,
    endpoint: "/run/start_model_download", status: 200, result: { observation_id, jobs: { [model]: { job_id, phase: "queued", received_bytes: 0, total_bytes: 1 } } } });
// The answers the requests waited for have come: what was queued after them runs.
const settled = () => new Promise(resolve => setTimeout(resolve, 0));
const QWEN = { id: "qwen3-asr-06b-q8", target: "asr", name: "Qwen3-ASR 0.6B · Q8_0", total_bytes: 841502336,
    speech: { name: "qwen3-asr-0.6b", label: "Qwen3-ASR 0.6B", type: "q8_0", default: true, detects: true, languages: ["ja", "en"] },
    profile: { recommended_for: ["en"] } };

async function fixture(context: TestContext) {
    const runtime = hooks(), events: unknown[][] = [];
    const state = {
        realtime: { server: "bundled", mic: { language: "ja" }, speaker: { language: "auto" } } as Realtime | null,
        saved: "/models/reazonspeech.gguf",
        // Listening's own model (#1242): none, so Listening shares Mic input's.
        listening: "",
        catalog: { models: [QWEN] } as unknown,
        jobs: {} as Record<string, { job_id?: string; phase?: string; paths?: Record<string, string> } | undefined>,
        // The downloads' state's observation, which counts up as the core answers.
        observation: "1",
        // The answers the applies get, in turn; then the core takes each (null: the sender did not send it).
        applyReplies: [] as (IpcReply | null)[],
        error: null as string | null,
        // In the app's window, the browser opens the user guide; in a browser, there is no app to open it.
        tauri: true,
        openFails: false,
        // The download state's models on the PC, none until the first state arrives; and whether the
        // speech servers' settings have arrived.
        downloaded: { "reazonspeech-v2-q8": { model: "/models/reazonspeech.gguf" } } as Record<string, { model: string }> | undefined,
        // The models on the PC a server could not use (#517).
        unreadable: [] as string[],
        // The downloads' requests still waiting for their answer.
        pending: null as unknown[] | null,
        speechRead: true,
    };
    // What the words were asked for with.
    const words: [string, unknown][] = [];
    // The speech servers' saved settings, a new value only when they change, as the store keeps its value.
    let saved: { key: string; asr: { model: string; listening_model: string } } | null = null;
    const asrOf = () => {
        const key = `${state.saved}\n${state.listening}`;
        if (saved?.key !== key) saved = { key, asr: { model: state.saved, listening_model: state.listening } };
        return saved.asr;
    };
    const hook = await loadModule<typeof import("../../../logics/transcription/useRecognitionFix.ts")>(new URL("../../../logics/transcription/useRecognitionFix.ts", import.meta.url), runtime,
        { "./recognitionFix": fixes });
    const controller = await loadModule<typeof import("./RecognitionFixController.tsx")>(new URL("./RecognitionFixController.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: unknown) => { words.push([key, values]); return key; }, i18n: { language: "ja" } }) },
        "@logics_main": { useMainFunction: () => ({ switches: {
            transcription_send: { set: (value: unknown) => events.push(["send", value]) },
            transcription_receive: { set: (value: unknown) => events.push(["receive", value]) },
        } }) },
        "@logics_common": { useNotificationStatus: () => ({
            showNotification_Success: (text: unknown) => events.push(["success", text]),
            showNotification_Warning: (text: unknown) => events.push(["warning", text]),
            showNotification_Error: (text: unknown) => events.push(["error", text]),
        }) },
        "@store": {
            useStore_IsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: (value: unknown) => events.push(["config_page", value]) }),
            useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (value: unknown) => events.push(["tab", value]) }),
        },
        "../../../logics/transcription/useRecognitionFix": hook,
        "../../../logics/transcription/recognitionFix": fixes,
        "../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({ settings: state.realtime,
            send: (endpoint: string, value: unknown) => events.push([endpoint, value]) }) },
        "../../../logics/voice/useSpeechServers": { useSpeechServers: () => ({
            settings: state.speechRead ? { profiles: { asr: asrOf() } } : null,
            send: (endpoint: string, value: unknown) => events.push([endpoint, value]) }) },
        "../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ catalog: state.catalog,
            state: { observation_id: state.observation, jobs: state.jobs, downloaded: state.downloaded, unreadable: state.unreadable }, error: state.error, pending: state.pending,
            send: (endpoint: string, value?: unknown) => {
                events.push(value === undefined ? [endpoint] : [endpoint, value]);
                const taken: IpcReply = { ok: true, endpoint, status: 200, result: null };
                return Promise.resolve(endpoint === "/run/apply_model_download" && state.applyReplies.length ? state.applyReplies.shift() ?? null : taken);
            } }) },
        "../../../logics/voice/modelCatalog": { familyLabel: (entry: { speech?: { label?: string } }) => entry.speech?.label },
        "../../../logics/setup/useFirstRunSetup": { useFirstRunSetup: () => ({ openSetup: () => events.push(["setup"]) }) },
        "../../../logics/common/useConsentDialog": { useConsentDialog: () => ({ dialog: { current: null }, close: () => events.push(["close"]) }) },
        "../../../logics/common/languageNames.ts": { createLanguageNames: () => ({ fromCode: (code: string) => `name:${code}` }) },
        "../../../logics/configs/revealSetting.ts": { revealSetting: (target: unknown) => events.push(["reveal", target]) },
        "../config_page/setting_section/setting_box/advanced_settings/ModelDownloads": { ModelDownloads: "model-downloads" },
        "@tauri-apps/api/core": { isTauri: () => state.tauri },
        "@tauri-apps/plugin-opener": { openUrl: async (url: string) => { events.push(["open_url", url]); if (state.openFails) throw new Error("no browser"); } },
        "@ui_configs": { generateLocalizedDocumentUrl: (language: string) => ({ vrct_document_install_url: `guide:${language}/install` }) },
    });
    context.onTestFinished(() => runtime.unmount());
    const { RecognitionFixController } = controller;
    const render = () => runtime.render(RecognitionFixController);
    const open = (endpoint: string, details: unknown) => {
        const fix = fixes.recognitionFixOf(endpoint, details) as RecognitionFix;
        runtime.render(hook.useRecognitionFix).open(fix);
        return render();
    };
    const buttons = (tree: TreeNode | null) => nodesIn(find(tree, node => node.type === kitStandIns.DialogFooter))
        .filter(node => node.type === kitStandIns.Button).map(node => [node.props.children, node.props.tone]);
    const click = (key: string) => {
        const button = find(render(), node => node.type === kitStandIns.Button && node.props.children === `recognition_fix.${key}`);
        assert.ok(button, key);
        button.props.onClick();
    };
    // How often, and how far apart, a file failure with nothing to offer reads the downloads again.
    const reread = { times: controller.FILE_STATE_READS, ms: controller.FILE_STATE_READ_MS };
    return { runtime, hook, state, events, words, render, open, buttons, click, reread };
}

const RECEIVE = "/set/enable/transcription_receive", SEND = "/set/enable/transcription_send";

test("nothing is shown until a speech recognition switch is refused", async context => {
    const s = await fixture(context);
    assert.equal(s.render(), null);
});

test("missing models lead to the setup, which reviews and downloads them; nothing starts here", async context => {
    const s = await fixture(context);
    const tree = s.open(SEND, { reason: "realtime_asr_model_missing" });
    const dialog = find(tree, node => node.type === kitStandIns.Dialog);
    assert.ok(dialog);
    assert.equal(find(dialog, node => node.type === kitStandIns.DialogTitle)?.props.children, "recognition_fix.title");
    assert.deepEqual(nodesIn(find(dialog, node => node.type === kitStandIns.DialogHeader)).filter(node => node.type === "p").map(node => node.props.children),
        ["recognition_fix.models_body"]);
    assert.equal(find(tree, node => node.props?.autoFocus)?.props.children, "recognition_fix.close", "the safe action takes focus");
    assert.deepEqual(s.buttons(tree), [["recognition_fix.close", undefined], ["recognition_fix.open_setting", undefined],
        ["recognition_fix.get_models", "primary"]]);
    assert.equal(find(tree, node => node.type === "model-downloads"), null);
    s.click("get_models");
    assert.equal(s.render(), null);
    assert.deepEqual(s.events, [["close"], ["setup"]]);
});

test("the setting leads to the speech.cpp models, or to the source's language", async context => {
    const s = await fixture(context);
    s.open(RECEIVE, { reason: "realtime_vad_model_missing" });
    s.click("open_setting");
    assert.deepEqual(s.events, [["close"], ["tab", "transcription"], ["config_page", true], ["reveal", { setting_id: "speechcpp_section" }]]);
    s.events.length = 0;
    s.open(SEND, { reason: "realtime_language_unsupported", languages: ["ja"] });
    s.click("open_setting");
    assert.deepEqual(s.events, [["close"], ["tab", "transcription"], ["config_page", true], ["reveal", { setting_id: "realtime_mic_language" }]]);
});

// #1298: Listening refused on "auto": each button of the dialog goes on for Listening alone. The
// setting it opens is Listening's language, which offers "auto" again for a model that tells it.
test("for Listening on auto, the setting it opens is Listening's language", async context => {
    const s = await fixture(context);
    const tree = s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] });
    assert.deepEqual(s.buttons(tree), [["recognition_fix.close", undefined], ["recognition_fix.open_setting", undefined]]);
    s.click("open_setting");
    assert.deepEqual(s.events, [["close"], ["tab", "transcription"], ["config_page", true], ["reveal", { setting_id: "realtime_speaker_language" }]]);
    s.events.length = 0;
    s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] });
    s.click("close");
    assert.equal(s.render(), null);
    assert.equal(s.events.some(event => ["receive", "/set/data/realtime_asr_settings"].includes(String(event[0]))), false, "closing changes nothing");
});

test("a language is chosen here, saved, and the switch is turned on again once it is saved", async context => {
    const s = await fixture(context);
    const tree = s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["en", "ja"] });
    assert.deepEqual(nodesIn(find(tree, node => node.type === kitStandIns.DialogHeader)).filter(node => node.type === "p").map(node => node.props.children),
        ["recognition_fix.language_auto_body"]);
    const select = find(s.render(), node => node.type === "select");
    assert.ok(select);
    assert.equal(select.props.value, "ja", "the UI's language first");
    assert.deepEqual(nodesIn(select).filter(node => node.type === "option").map(node => [node.props.value, node.props.children]),
        [["en", "name:en"], ["ja", "name:ja"]]);
    select.props.onChange({ target: { value: "en" } });
    // The language's action is under its field, before the model offer; the footer closes or leads to the setting.
    const action = find(find(s.render(), node => node.props?.["data-recognition-fix-language"] === true), node => node.type === kitStandIns.Button);
    assert.deepEqual([action?.props.children, action?.props.tone], ["recognition_fix.use_language", "primary"]);
    assert.deepEqual(s.buttons(s.render()), [["recognition_fix.close", undefined], ["recognition_fix.open_setting", undefined]]);
    s.click("use_language");
    assert.equal(s.render(), null);
    assert.deepEqual(s.events, [["close"], ["/set/data/realtime_asr_settings", { server: "bundled", mic: { language: "ja" }, speaker: { language: "en" } }]]);
    // Not before the settings come back with it.
    s.render();
    assert.equal(s.events.some(event => event[0] === "receive"), false);
    s.state.realtime = { server: "bundled", mic: { language: "ja" }, speaker: { language: "en" } };
    s.render();
    s.render();
    assert.deepEqual(s.events.filter(event => event[0] === "receive"), [["receive", true]], "turned on once");
});

test("on the bundled server, a model that tells the language is offered through its review", async context => {
    const s = await fixture(context);
    const tree = s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] });
    const offer = find(tree, node => node.type === "model-downloads");
    assert.ok(offer);
    // For Listening it is Listening's own model (#1242): the field it fills is Listening's, and the
    // card's own Apply writes that field too (#517).
    assert.deepEqual([offer.props.targets, offer.props.only, offer.props.expected, offer.props.applySource],
        [["asr"], ["qwen3-asr-06b-q8"], { asr: { model: "" } }, "speaker"]);
    assert.equal(find(tree, node => node.type === "h3")?.props.children, "recognition_fix.detect_heading");
    // Not when the language is merely unsupported, nor on a server of the user's own.
    assert.equal(find(s.open(RECEIVE, { reason: "realtime_language_unsupported", languages: ["ja"] }), node => node.type === "model-downloads"), null);
    s.state.realtime = { server: "external", mic: { language: "ja" }, speaker: { language: "auto" } };
    assert.equal(find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads"), null);
});

test("the downloaded model is applied once, and the switch turns on once that apply has gone through", async context => {
    const s = await fixture(context);
    const offer = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "old", phase: "applied" } };
    offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    s.events.length = 0;
    // An earlier job is not this download.
    s.render();
    await settled();
    s.render();
    assert.deepEqual(s.events, []);
    s.state.observation = "11";
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "downloading" } };
    s.render();
    const paths = { model: "/models/qwen3-asr.gguf" };
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready", paths } };
    s.render();
    s.render();
    // Applied for Listening alone: Mic input keeps its model (#1242).
    assert.deepEqual(s.events, [["/run/apply_model_download", { id: "qwen3-asr-06b-q8", job_id: "new", expected: { model: "" }, source: "speaker" }]]);
    // A path saved does not say whose apply saved it: this one has gone through once its job says so.
    s.state.listening = paths.model;
    s.render();
    s.render();
    assert.equal(s.events.length, 1);
    // The job shows the apply the dialog sent went through: that apply named Listening, so it is
    // done, whether the saved settings, read again after the apply's answer, are back yet or not.
    s.state.listening = "";
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "applied", paths } };
    s.render();
    s.render();
    s.render();
    assert.deepEqual(s.events.slice(1), [["success", "recognition_fix.model_ready"], ["receive", true]]);
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null);
});

// An Apply that names no input (the catalog page's) writes Mic input's model. Its job is applied all
// the same, and that alone does not say that Listening has the model that tells the language. An
// apply the dialog did not send is decided once, when the job shows it applied: the fix is done only
// when the input holds the job's file then, and otherwise ends without turning anything on, so a
// later, separate choice of that file turns nothing on.
test("the model applied into Mic input's field by an Apply that names no input does not turn Listening on", async context => {
    const s = await fixture(context);
    const offer = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    await settled();
    // Another request waits for its answer: the dialog's own apply waits as well.
    s.state.pending = [{ endpoint: "/run/apply_model_download" }];
    const paths = { model: "/models/qwen3-asr.gguf" };
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready", paths } };
    s.render();
    s.events.length = 0;
    s.state.pending = null;
    s.state.saved = paths.model;
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "applied", paths } };
    s.render();
    s.render();
    assert.deepEqual(s.events, []);
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null);
    s.state.listening = paths.model;
    s.render();
    s.render();
    assert.deepEqual(s.events, [], "a later choice of that file turns nothing on");
});

// An apply the dialog did not send (the dialog's card's, which names Listening) whose job is applied
// while Listening holds its file: the fix is done.
test("an apply the dialog did not send finishes the fix when the input holds the job's file", async context => {
    const s = await fixture(context);
    const offer = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    await settled();
    s.state.pending = [{ endpoint: "/run/apply_model_download" }];
    const paths = { model: "/models/qwen3-asr.gguf" };
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready", paths } };
    s.render();
    s.events.length = 0;
    s.state.pending = null;
    s.state.listening = paths.model;
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "applied", paths } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["success", "recognition_fix.model_ready"], ["receive", true]]);
    assert.equal(waitingOf(s), null);
});

test("an apply refused while the ASR server runs says how to go on and turns nothing on", async context => {
    const s = await fixture(context);
    const offer = find(s.open(SEND, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    await settled();
    s.state.applyReplies = [{ ok: false, reason: "refused", endpoint: "/run/apply_model_download", status: 409, result: { error_code: "model_target_busy" } }];
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready" } };
    s.render();
    await settled();
    s.render();
    s.render();
    assert.deepEqual(s.events.filter(event => ["error", "send", "receive"].includes(String(event[0]))), [["error", "recognition_fix.server_running"]]);
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null);
});

// #1242 (decided on 2026-11-27): Listening's own model that does not fit beside Mic input's is
// offered one model for both. Listening's own model is taken away, and Listening turns on once the
// saved settings come back without it; Mic input's model is named, as the catalog names it.
test("when the two models do not fit, Listening is offered Mic input's model and turns on once it is saved", async context => {
    const s = await fixture(context);
    s.state.listening = "/models/qwen3-asr.gguf";
    const tree = s.open(RECEIVE, { reason: "realtime_asr_models_do_not_fit" });
    assert.equal(find(tree, node => node.type === "p")?.props.children, "recognition_fix.share_body");
    assert.deepEqual(s.buttons(tree), [["recognition_fix.close", undefined], ["recognition_fix.open_setting", undefined], ["recognition_fix.use_shared", "primary"]]);
    const share = find(find(tree, node => node.type === kitStandIns.DialogFooter), node => node.type === kitStandIns.Button && node.props.children === "recognition_fix.use_shared");
    s.events.length = 0;
    share?.props.onClick();
    // Only the field it changes: the core keeps the others as saved (AR-07).
    assert.deepEqual(s.events, [["close"], ["/set/data/speech_server_settings", { profiles: { asr: { listening_model: "" } } }]]);
    s.render();
    assert.equal(s.events.some(event => event[0] === "receive"), false, "not before the settings come back");
    s.state.listening = "";
    s.render();
    s.render();
    assert.deepEqual(s.events.filter(event => event[0] === "receive"), [["receive", true]]);
});

// Mic input's fix still changes Mic input's model, and only Mic input's.
test("for Mic input, the model that tells the language becomes Mic input's", async context => {
    const s = await fixture(context);
    const offer = find(s.open(SEND, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    assert.deepEqual([offer?.props.expected, offer?.props.applySource], [{ asr: { model: "/models/reazonspeech.gguf" } }, undefined]);
    offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    await settled();
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready" } };
    s.events.length = 0;
    s.render();
    assert.deepEqual(s.events, [["/run/apply_model_download", { id: "qwen3-asr-06b-q8", job_id: "new", expected: { model: "/models/reazonspeech.gguf" } }]]);
});

// The notice of a start without an answer names the switch it fixes, also once the dialog is put away
// (the wait outlives the dialog): Listening's, for a Listening fix.
test("a start without an answer says so for the switch it fixes, after the dialog is put away", async context => {
    const s = await fixture(context);
    let answer!: (reply: IpcReply) => void;
    const offer = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    offer?.props.onStart("qwen3-asr-06b-q8", new Promise<IpcReply>(done => { answer = done; }));
    s.click("close");
    assert.equal(s.render(), null);
    s.events.length = 0;
    s.words.length = 0;
    answer({ ok: false, reason: "unconfirmed" });
    await settled();
    s.render();
    s.render();
    assert.deepEqual(s.events, [["warning", "recognition_fix.start_unanswered"]]);
    assert.deepEqual(s.words.find(([key]) => key === "recognition_fix.start_unanswered"), ["recognition_fix.start_unanswered", { name: "main_page.transcription_receive" }]);
    assert.equal(waitingOf(s), null);
});

// The wait of an earlier fix may still be on (its download runs): a fix opened meanwhile offers its
// model for its own input, with that input's saved path.
test("a fix opened while another fix still waits offers its model for its own input", async context => {
    const s = await fixture(context);
    const mic = find(s.open(SEND, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    mic?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    await settled();
    s.state.listening = "/models/listening.gguf";
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "downloading" } };
    s.render();
    assert.notEqual(s.runtime.render(s.hook.useRecognitionFix).waiting, null, "Mic input's download still runs");
    const listening = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    assert.deepEqual([listening?.props.expected, listening?.props.applySource], [{ asr: { model: "/models/listening.gguf" } }, "speaker"]);
});

test("the words exist in both languages with the same names to fill in", () => {
    for (const language of ["en", "ja"]) {
        const locale = readLocale(language);
        for (const key of ["title", "models_body", "get_models", "language_auto_body", "language_body", "language_label", "use_language",
            "detect_heading", "detect_body", "detect_body_listening", "open_setting", "close", "model_ready", "server_running",
            "share_body", "use_shared", "mic_model", "turn_on_again", "bundle_body", "open_install_guide", "damaged_heading", "damaged_body", "model_back",
            "start_unanswered"]) {
            assert.equal(typeof localeAt(locale, `recognition_fix.${key}`), "string", `${language} ${key}`);
        }
        assert.match(String(localeAt(locale, "recognition_fix.title")), /\{\{name\}\}/);
        assert.match(String(localeAt(locale, "recognition_fix.detect_body")), /\{\{model\}\}.*\{\{count\}\}.*\{\{name\}\}/);
        assert.match(String(localeAt(locale, "recognition_fix.use_shared")), /\{\{model\}\}/);
        assert.match(String(localeAt(locale, "recognition_fix.start_unanswered")), /\{\{name\}\}/);
    }
});

// #1308 N-14: the bundled server that did not start is said in the switch's words, with the action that
// fixes it: another try for a server that was busy, slow or gone, its settings otherwise.
test("a server that was busy is tried again from the dialog; one whose model failed opens its settings", async context => {
    const s = await fixture(context);
    let tree = s.open(RECEIVE, { reason: "speech_server_busy" });
    assert.deepEqual(nodesIn(find(tree, node => node.type === kitStandIns.DialogHeader)).filter(node => node.type === "p").map(node => node.props.children),
        ["realtime_toggle.speech_server_busy"]);
    assert.deepEqual(s.buttons(tree), [["recognition_fix.close", undefined], ["recognition_fix.open_setting", undefined], ["recognition_fix.turn_on_again", "primary"]]);
    s.click("turn_on_again");
    assert.equal(s.render(), null);
    assert.deepEqual(s.events, [["close"], ["receive", true]]);
    s.events.length = 0;
    tree = s.open(SEND, { reason: "speech_server_model_invalid" });
    // A file the server could not use (#517): the download state is read, which may name it.
    assert.deepEqual(s.events, [["/get/data/model_download_state"]]);
    s.events.length = 0;
    assert.deepEqual(s.buttons(tree), [["recognition_fix.close", undefined], ["recognition_fix.open_setting", "primary"]]);
    s.click("open_setting");
    assert.deepEqual(s.events, [["close"], ["tab", "transcription"], ["config_page", true], ["reveal", { setting_id: "speechcpp_section" }]]);
    // A server that was gone is tried again too, and its setting is the servers' (#1396: a switch
    // always starts its server, so no setting decides whether it may).
    s.events.length = 0;
    s.open(SEND, { reason: "speech_server_not_ready" });
    s.click("open_setting");
    assert.deepEqual(s.events.at(-1), ["reveal", { setting_id: "speechcpp_section" }]);
});

// #1314 (M-3): a missing or broken bundle is not fixed in the settings. The dialog says so and opens
// the user guide's steps to install the app again; where the browser cannot be opened, the address
// is shown.
test("a missing or broken bundle says so and opens the steps to install again, not the settings", async context => {
    const s = await fixture(context);
    let tree = s.open(SEND, { reason: "speech_bundle_missing_or_invalid" });
    assert.deepEqual(nodesIn(find(tree, node => node.type === kitStandIns.DialogHeader)).filter(node => node.type === "p").map(node => node.props.children),
        ["recognition_fix.bundle_body"]);
    assert.deepEqual(s.buttons(tree), [["recognition_fix.close", undefined], ["recognition_fix.open_install_guide", "primary"]]);
    s.click("open_install_guide");
    await Promise.resolve();
    assert.deepEqual(s.events, [["open_url", "guide:ja/install"]]);
    tree = s.render();
    assert.equal(find(tree, node => node.props?.role === "alert"), null);
    s.state.openFails = true;
    s.click("open_install_guide");
    await new Promise(resolve => setTimeout(resolve, 0));
    tree = s.render();
    const alert = find(tree, node => node.props?.role === "alert");
    assert.ok(alert, "the address is shown when the browser cannot be opened");
    assert.equal(find(alert, node => node.type === "code")?.props.children, "guide:ja/install");
});

// Mic input's fixes turn Mic input back on, as Listening's turn Listening on.
test("for Mic input, the switch turned on again is Mic input's", async context => {
    const s = await fixture(context);
    s.open(SEND, { reason: "realtime_language_unsupported", languages: ["en", "ja"] });
    const select = find(s.render(), node => node.type === "select");
    select?.props.onChange({ target: { value: "en" } });
    s.click("use_language");
    assert.deepEqual(s.events.at(-1), ["/set/data/realtime_asr_settings", { server: "bundled", mic: { language: "en" }, speaker: { language: "auto" } }]);
    s.state.realtime = { server: "bundled", mic: { language: "en" }, speaker: { language: "auto" } };
    s.render();
    s.render();
    assert.deepEqual(s.events.filter(event => event[0] === "send" || event[0] === "receive"), [["send", true]]);
    s.open(SEND, { reason: "speech_server_busy" });
    s.click("turn_on_again");
    assert.deepEqual(s.events.at(-1), ["send", true]);
});

test("the model offer asks for the catalog once when it has not come yet", async context => {
    const s = await fixture(context);
    s.state.catalog = null;
    const asked = () => s.events.filter(event => event[0] === "/get/data/model_download_catalog").length;
    // Not for a language that is merely unsupported, nor on a server of the user's own.
    s.open(RECEIVE, { reason: "realtime_language_unsupported", languages: ["ja"] });
    s.state.realtime = { server: "external", mic: { language: "ja" }, speaker: { language: "auto" } };
    s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] });
    assert.equal(asked(), 0);
    s.state.realtime = { server: "bundled", mic: { language: "ja" }, speaker: { language: "auto" } };
    let tree = s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] });
    assert.equal(asked(), 1);
    assert.equal(find(tree, node => node.type === "model-downloads"), null, "nothing to offer before it comes");
    s.render();
    assert.equal(asked(), 1, "asked once");
    s.state.catalog = { models: [QWEN] };
    tree = s.render();
    assert.ok(find(tree, node => node.type === "model-downloads"));
    assert.equal(asked(), 1);
});

test("a download that failed or was cancelled stops the wait without a word or a switch; its card says why", async context => {
    for (const phase of ["failed", "cancelled"]) {
        const s = await fixture(context);
        const offer = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
        offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
        await settled();
        assert.ok(s.runtime.render(s.hook.useRecognitionFix).waiting, phase);
        s.events.length = 0;
        s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase } };
        s.render();
        s.render();
        assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null, phase);
        assert.deepEqual(s.events, [], phase);
    }
});

test("an apply refused for another reason says that reason", async context => {
    const s = await fixture(context);
    const offer = find(s.open(SEND, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    await settled();
    s.state.applyReplies = [{ ok: false, reason: "refused", endpoint: "/run/apply_model_download", status: 409, result: { error_code: "catalog_changed" } }];
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready" } };
    s.render();
    await settled();
    s.render();
    s.render();
    // The refusal's own words, or the download's general failure where it has none.
    assert.deepEqual(s.events.filter(event => ["error", "success", "send", "receive"].includes(String(event[0]))),
        [["error", ["model_downloads.errors.catalog_changed", "model_downloads.errors.download_failed"]]]);
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null);
});

// "The wait for a download outlives the dialog" (useRecognitionFix.ts): the controller drawn again
// meanwhile, as when the main window draws its contents again, still applies it and turns the switch on.
test("a download started from the fix is followed after the controller is drawn again", async context => {
    const s = await fixture(context);
    const offer = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    s.runtime.remount();
    await settled();
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "downloading" } };
    s.render();
    s.runtime.remount();
    s.events.length = 0;
    assert.equal(s.render(), null, "the dialog was put away");
    assert.deepEqual(s.events, [], "still downloading: nothing to do yet");
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready" } };
    s.render();
    // Its apply is sent once, however often the controller is drawn again meanwhile.
    s.runtime.remount();
    s.render();
    s.state.listening = "/models/qwen3-asr.gguf";
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "applied", paths: { model: "/models/qwen3-asr.gguf" } } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["/run/apply_model_download", { id: "qwen3-asr-06b-q8", job_id: "new", expected: { model: "" }, source: "speaker" }],
        ["success", "recognition_fix.model_ready"], ["receive", true]]);
});

test("outside the app's window the steps to install again are shown as an address", async context => {
    const s = await fixture(context);
    s.state.tauri = false;
    s.open(SEND, { reason: "speech_bundle_missing_or_invalid" });
    s.click("open_install_guide");
    await Promise.resolve();
    assert.equal(s.events.some(event => event[0] === "open_url"), false, "no app to open the browser with");
    const alert = find(s.render(), node => node.props?.role === "alert");
    assert.equal(find(alert, node => node.type === "code")?.props.children, "guide:ja/install");
    // A refusal of another kind says nothing of the address.
    assert.equal(find(s.open(SEND, { reason: "speech_server_busy" }), node => node.props?.role === "alert"), null);
});

// #1242: the offer to share names Mic input's model as the catalog does, or in general words when it
// is not one of the catalog's (a path set by hand) or what is on the PC is not known yet; it waits
// for the speech servers' settings, which it changes.
test("the offer to share names Mic input's model, and waits for the speech servers' settings", async context => {
    const shared = (s: Awaited<ReturnType<typeof fixture>>) => s.words.filter(([key]) => key === "recognition_fix.use_shared").at(-1)?.[1];
    const button = (tree: TreeNode | null) => find(find(tree, node => node.type === kitStandIns.DialogFooter),
        node => node.type === kitStandIns.Button && node.props.children === "recognition_fix.use_shared");
    const REAZON = { id: "reazonspeech-v2-q8", target: "asr", name: "ReazonSpeech v2 · Q8_0", total_bytes: 1, speech: { label: "ReazonSpeech v2" } };
    const s = await fixture(context);
    s.state.listening = "/models/qwen3-asr.gguf";
    s.state.catalog = { models: [QWEN, REAZON] };
    s.open(RECEIVE, { reason: "realtime_asr_models_do_not_fit" });
    assert.deepEqual(shared(s), { model: "ReazonSpeech v2" });
    for (const downloaded of [{ "other-model": { model: "/models/other.gguf" } }, undefined]) {
        s.state.downloaded = downloaded;
        s.render();
        assert.deepEqual(shared(s), { model: "recognition_fix.mic_model" }, JSON.stringify(downloaded));
    }
    s.state.speechRead = false;
    const tree = s.render();
    assert.equal(button(tree)?.props.disabled, true, "nothing to change before the settings come");
    assert.deepEqual(s.buttons(tree).map(([label]) => label), ["recognition_fix.close", "recognition_fix.open_setting", "recognition_fix.use_shared"]);
    s.state.speechRead = true;
    assert.equal(button(s.render())?.props.disabled, false);
});

// #517: a model file the server could not use, which the catalog downloaded and the core marked, is
// offered to download again through the catalog's review; it goes back in the same place, so it is
// done once its apply has gone through, and the switch is turned on.
test("a damaged model the catalog downloaded is downloaded again, applied in place, and the switch turned on", async context => {
    const s = await fixture(context);
    const REAZON = { id: "reazonspeech-v2-q8", target: "asr", name: "ReazonSpeech v2 · Q8_0", total_bytes: 1,
        destination: "/models", artifacts: [{ filename: "reazonspeech.gguf", size: 1 }] };
    s.state.catalog = { models: [QWEN, REAZON] };
    s.state.unreadable = ["reazonspeech-v2-q8"];
    const tree = s.open(SEND, { reason: "speech_server_model_unreadable" });
    assert.deepEqual(nodesIn(find(tree, node => node.type === kitStandIns.DialogHeader)).filter(node => node.type === "p").map(node => node.props.children),
        ["realtime_toggle.speech_server_model_unreadable"]);
    const section = find(tree, node => !!node.props?.["data-recognition-fix-damaged"]);
    assert.ok(section);
    const card = find(section, node => node.type === "model-downloads");
    assert.deepEqual([card?.props.targets, card?.props.only, card?.props.expected],
        [["asr"], ["reazonspeech-v2-q8"], { asr: { model: "/models/reazonspeech.gguf" } }]);
    // Its review is the main action: the setting is not.
    assert.deepEqual(s.buttons(tree), [["recognition_fix.close", undefined], ["recognition_fix.open_setting", undefined]]);
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "old", phase: "applied" } };
    card?.props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    s.events.length = 0;
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["/run/apply_model_download", { id: "reazonspeech-v2-q8", job_id: "new", expected: { model: "/models/reazonspeech.gguf" } }]]);
    // The path does not change: the apply's phase says it is back.
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events.slice(1), [["success", "recognition_fix.model_back"], ["send", true]]);
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null);
});

test("a damaged model of one's own is not offered a download: its setting is the fix", async context => {
    const s = await fixture(context);
    s.state.unreadable = ["reazonspeech-v2-q8"];
    s.state.saved = "/mine/model.gguf";
    const tree = s.open(SEND, { reason: "speech_server_model_unreadable" });
    assert.equal(find(tree, node => !!node.props?.["data-recognition-fix-damaged"]), null);
    assert.deepEqual(s.buttons(tree), [["recognition_fix.close", undefined], ["recognition_fix.open_setting", "primary"]]);
});

// #2006: a model file that a later speech.cpp reads, or of a kind this one does not run, is not
// damaged. The dialog says so in its own words and opens the setting as its main action. A download
// is not offered, even for a catalog file an earlier failure marked, and the downloads are not read.
test("a model file for another speech.cpp is not offered a download: its words and its setting are the fix", async context => {
    const s = await fixture(context);
    s.state.catalog = { models: [QWEN, { id: "reazonspeech-v2-q8", target: "asr", name: "ReazonSpeech v2 · Q8_0", total_bytes: 1,
        destination: "/models", artifacts: [{ filename: "reazonspeech.gguf", size: 1 }] }] };
    s.state.unreadable = ["reazonspeech-v2-q8"];
    for (const reason of ["speech_server_model_too_new", "speech_server_model_unsupported"]) {
        s.events.length = 0;
        const tree = s.open(SEND, { reason });
        assert.deepEqual(nodesIn(find(tree, node => node.type === kitStandIns.DialogHeader)).filter(node => node.type === "p").map(node => node.props.children),
            [`realtime_toggle.${reason}`], reason);
        assert.equal(find(tree, node => !!node.props?.["data-recognition-fix-damaged"]), null, reason);
        assert.deepEqual(s.buttons(tree), [["recognition_fix.close", undefined], ["recognition_fix.open_setting", "primary"]], reason);
        assert.deepEqual(s.events.filter(([endpoint]) => endpoint === "/get/data/model_download_state"), [], reason);
    }
});

// The repair's own download (#517, decision 5 of PR #1781, decided (a)): the model the catalog
// downloaded, whose file the server could not use, and the dialog's card for it.
const REAZON = { id: "reazonspeech-v2-q8", target: "asr", name: "ReazonSpeech v2 · Q8_0", total_bytes: 1,
    destination: "/models", artifacts: [{ filename: "reazonspeech.gguf", size: 1 }] };
const damagedCard = (s: Awaited<ReturnType<typeof fixture>>) => {
    s.state.catalog = { models: [QWEN, REAZON] };
    s.state.unreadable = ["reazonspeech-v2-q8"];
    const card = find(find(s.open(SEND, { reason: "speech_server_model_unreadable" }), node => !!node.props?.["data-recognition-fix-damaged"]),
        node => node.type === "model-downloads");
    assert.ok(card);
    return card;
};
const APPLY = "/run/apply_model_download";
const applyOf = (job_id: string) => [APPLY, { id: "reazonspeech-v2-q8", job_id, expected: { model: "/models/reazonspeech.gguf" } }];
const waitingOf = (s: Awaited<ReturnType<typeof fixture>>) => s.runtime.render(s.hook.useRecognitionFix).waiting;

// Listening's own model downloaded again is Listening's: the card's own Apply writes that field (#1242).
test("the card of Listening's own damaged model applies it for Listening, and Mic input's for Mic input", async context => {
    const s = await fixture(context);
    const OWN = { id: "own-asr", target: "asr", name: "Own · Q8_0", total_bytes: 1, destination: "/models/own", artifacts: [{ filename: "own.gguf", size: 1 }] };
    s.state.catalog = { models: [QWEN, REAZON, OWN] };
    s.state.listening = "/models/own/own.gguf";
    s.state.unreadable = ["own-asr", "reazonspeech-v2-q8"];
    const cards = (endpoint: string) => nodesIn(find(s.open(endpoint, { reason: "speech_server_model_unreadable" }), node => !!node.props?.["data-recognition-fix-damaged"]))
        .filter(node => node.type === "model-downloads").map(node => [node.props.only, node.props.applySource]);
    assert.deepEqual(cards(RECEIVE), [[["own-asr"], "speaker"]]);
    assert.deepEqual(cards(SEND), [[["reazonspeech-v2-q8"], undefined]]);
});

// A start that made no job ends the wait without a word: the sender did not send it, it did not
// leave, the core refused it (its card says why), or the session ended. So does one whose answer
// never came, since its job cannot be told from another's; that one says so, and how to go on
// (decision 1 of PR #1806, decided (c)). A later download of the same model (from the catalog,
// say) is not taken for the repair, and turns nothing on.
test("a start that made no job, or whose answer never came, ends the wait, and a later job turns nothing on", async context => {
    const replies: [string, IpcReply | null, unknown[][]][] = [["not sent while another request waited", null, []],
        ["not sent", { ok: false, reason: "not_sent" }, []],
        ["refused", { ok: false, reason: "refused", endpoint: "/run/start_model_download", status: 409, result: { error_code: "download_busy" } }, []],
        ["the session ended", { ok: false, reason: "stopped" }, []],
        ["no answer came", { ok: false, reason: "unconfirmed" }, [["warning", "recognition_fix.start_unanswered"]]]];
    for (const [label, reply, said] of replies) {
        const s = await fixture(context);
        damagedCard(s).props.onStart("reazonspeech-v2-q8", Promise.resolve(reply));
        s.events.length = 0;
        s.words.length = 0;
        await settled();
        s.render();
        s.render();
        assert.equal(waitingOf(s), null, label);
        assert.deepEqual(s.events.filter(event => ["warning", "error", "success"].includes(String(event[0]))), said, label);
        if (said.length) assert.deepEqual(s.words.find(([key]) => key === "recognition_fix.start_unanswered"), ["recognition_fix.start_unanswered", { name: "main_page.transcription_send" }], label);
        s.events.length = 0;
        s.state.observation = "20";
        s.state.jobs = { "reazonspeech-v2-q8": { job_id: "later", phase: "ready" } };
        s.render();
        s.state.jobs = { "reazonspeech-v2-q8": { job_id: "later", phase: "applied" } };
        s.render();
        s.render();
        assert.equal(s.events.some(event => [APPLY, "send", "success"].includes(String(event[0]))), false, `${label}: ${JSON.stringify(s.events)}`);
    }
});

// The core takes one download at a time: a download of the same model started elsewhere just before
// this start runs, and may be done, before the core answers this one. It is not this download: it
// is neither applied nor turns the switch on, before the answer or after it.
test("a download of the same model started elsewhere before the start's answer is not taken for the repair", async context => {
    const s = await fixture(context);
    let answer!: (reply: IpcReply) => void;
    damagedCard(s).props.onStart("reazonspeech-v2-q8", new Promise<IpcReply>(done => { answer = done; }));
    s.events.length = 0;
    s.state.observation = "5";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "elsewhere", phase: "ready" } };
    s.render();
    s.state.observation = "6";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "elsewhere", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [], "the start's answer is still awaited");
    assert.notEqual(waitingOf(s), null);
    answer(await accepted("reazonspeech-v2-q8", "new", "10"));
    await settled();
    // A state older than the answer still shows the other job.
    s.state.observation = "9";
    s.render();
    s.render();
    assert.deepEqual(s.events, []);
    assert.equal(waitingOf(s)?.job, "new");
    s.state.observation = "11";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [applyOf("new")]);
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events.slice(1), [["success", "recognition_fix.model_back"], ["send", true]]);
    assert.equal(waitingOf(s), null);
});

// A completion that is not the repair's download does not end the wait as done: once a later
// download or check of the model took the place of the repair's (the core starts one only after the
// repair's is done), the wait ends without a word, and nothing turns on.
test("once a later job of the model takes the place of the repair's, the wait ends and nothing turns on", async context => {
    const s = await fixture(context);
    damagedCard(s).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new", "10"));
    await settled();
    s.events.length = 0;
    // Ready while another request waits for its answer: its apply waits too.
    s.state.pending = [{ endpoint: "/run/check_model_download" }];
    s.state.observation = "11";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.state.observation = "12";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "checked", phase: "verifying" } };
    s.render();
    s.render();
    assert.equal(waitingOf(s), null);
    s.state.pending = null;
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "checked", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, []);
});

// The sender keeps one request of the downloads at a time and does not send another meanwhile: an
// apply it did not send is sent once none waits. Another request's refusal is that request's: the
// repair's wait goes on.
test("an apply the sender did not send while another request waited is sent once none waits, and another's refusal leaves the wait", async context => {
    const s = await fixture(context);
    damagedCard(s).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    s.events.length = 0;
    s.state.applyReplies = [null];
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    assert.deepEqual(s.events, [applyOf("new")]);
    // Another request had gone first: this apply was not sent.
    s.state.pending = [{ endpoint: "/run/start_model_download" }];
    await settled();
    s.render();
    s.render();
    assert.deepEqual(s.events, [applyOf("new")], "not while that request waits");
    s.state.error = "download_busy";
    s.state.pending = null;
    s.render();
    s.render();
    assert.deepEqual(s.events, [applyOf("new"), applyOf("new")]);
    // Another request's refusal is that request's: this apply's own answer says it went through.
    await settled();
    s.render();
    s.render();
    assert.deepEqual(s.events.slice(2), [["success", "recognition_fix.model_back"], ["send", true]]);
    assert.equal(waitingOf(s), null);
});

// React runs an effect twice when it mounts in a development build, both times with the wait it drew
// with. The apply reads the wait as it is now, so the second run sends nothing.
test("the apply of a ready job is sent once, also when the effect runs again with the wait it drew with", async context => {
    const s = await fixture(context);
    damagedCard(s).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    const drawn = waitingOf(s);
    assert.ok(drawn);
    const sent: string[] = [];
    const send = () => { sent.push("apply"); return new Promise<IpcReply | null>(() => {}); };
    const { apply } = s.runtime.render(s.hook.useRecognitionFix);
    apply(drawn, "new", send);
    apply(drawn, "new", send);
    assert.deepEqual(sent, ["apply"]);
    assert.equal(waitingOf(s)?.applying, "new");
});

// The dialog's own apply names the input, and its answer says the core wrote the file there: the fix
// is done then, before the saved settings come back, and a later job of the model changes nothing.
// Nothing waits on the settings afterwards, so no later, separate choice turns a switch on.
test("the language fix is done once its own apply went through, though a later job of the model followed", async context => {
    const s = await fixture(context);
    const offer = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    await settled();
    s.events.length = 0;
    const paths = { model: "/models/qwen3-asr.gguf" };
    s.state.observation = "11";
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready", paths } };
    s.render();
    assert.deepEqual(s.events, [["/run/apply_model_download", { id: "qwen3-asr-06b-q8", job_id: "new", expected: { model: "" }, source: "speaker" }]]);
    s.state.observation = "12";
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "checked", phase: "verifying" } };
    await settled();
    s.render();
    s.render();
    assert.deepEqual(s.events.slice(1), [["success", "recognition_fix.model_ready"], ["receive", true]]);
    assert.equal(waitingOf(s), null);
});

// The apply's answer is not back, but the job says the apply the dialog sent was applied: the apply
// went through, the fix is done, and a later job of the model changes nothing.
test("an apply the job shows applied before its answer stays done though a later job of the model followed", async context => {
    const s = await fixture(context);
    const offer = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    offer?.props.onStart("qwen3-asr-06b-q8", accepted("qwen3-asr-06b-q8", "new"));
    await settled();
    s.state.applyReplies = [{ ok: false, reason: "unconfirmed" }];
    const paths = { model: "/models/qwen3-asr.gguf" };
    s.state.observation = "11";
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready", paths } };
    s.render();
    s.events.length = 0;
    await settled();
    s.state.observation = "12";
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "applied", paths } };
    s.render();
    s.render();
    s.render();
    s.state.observation = "13";
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "checked", phase: "verifying" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["success", "recognition_fix.model_ready"], ["receive", true]], "no notice that the result is not known");
    assert.equal(waitingOf(s), null);
});

// An apply sent whose answer has not come yet, when a later job of the model takes its place (started
// in another window, say): whether it went through is not known, so the notice says how to go on.
test("an apply still waiting for its answer whose job a later one replaced ends the wait with the notice", async context => {
    const s = await fixture(context);
    damagedCard(s).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    s.state.observation = "11";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.state.applyReplies = [];
    const pendingApply = new Promise<IpcReply | null>(() => {});
    const { apply } = s.runtime.render(s.hook.useRecognitionFix);
    const wait = waitingOf(s);
    assert.ok(wait);
    apply(wait, "new", () => pendingApply);
    s.events.length = 0;
    s.state.observation = "12";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "checked", phase: "ready" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["warning", "recognition_fix.start_unanswered"]]);
    assert.equal(waitingOf(s), null);
});

// The apply's answer never came, and a later job of the model took this one's place before the
// apply showed in the job: the fix cannot tell whether it went through. It ends, and says how to go
// on, as for a start without an answer (decision 1 of PR #1806, decided (c)).
test("an apply without an answer whose job a later one replaced ends the wait with the notice of how to go on", async context => {
    const s = await fixture(context);
    damagedCard(s).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    s.state.applyReplies = [{ ok: false, reason: "unconfirmed" }];
    s.state.observation = "11";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.events.length = 0;
    await settled();
    s.state.observation = "12";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "checked", phase: "ready" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["warning", "recognition_fix.start_unanswered"]]);
    assert.equal(waitingOf(s), null);
});

// The start's answer may come late (the downloads' requests wait for theirs as long as any takes):
// the ready job is applied once that answer names it. A model downloaded again turns the switch on
// only while the switch's server still loads that file.
test("the download again waits for the start's answer, however late, and turns on only the model still used", async context => {
    const s = await fixture(context);
    let answer!: (reply: IpcReply) => void;
    damagedCard(s).props.onStart("reazonspeech-v2-q8", new Promise<IpcReply>(done => { answer = done; }));
    // The page says the answer is late; the request still waits for it.
    s.state.error = "request_unconfirmed";
    s.render();
    assert.notEqual(waitingOf(s), null, "a late answer is not a refusal");
    s.events.length = 0;
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    assert.deepEqual(s.events, [], "the start's answer is still awaited");
    answer(await accepted("reazonspeech-v2-q8", "new"));
    s.state.error = null;
    await settled();
    s.render();
    s.render();
    assert.deepEqual(s.events, [applyOf("new")]);
    // Mic input was given another model while the download ran: back, but nothing turns on.
    s.state.saved = "/models/other.gguf";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events.slice(1), [["success", "recognition_fix.model_back"]]);
    assert.equal(waitingOf(s), null);
});

// An apply without an answer keeps the wait: the poll then shows whether it went through. The
// switch turns on only while the captions still use the bundled server.
test("the download again waits out an apply without an answer, and turns nothing on once the captions use another server", async context => {
    const s = await fixture(context);
    damagedCard(s).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    s.state.applyReplies = [{ ok: false, reason: "unconfirmed" }];
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.events.length = 0;
    await settled();
    s.render();
    s.render();
    assert.notEqual(waitingOf(s), null, "no answer is not a refusal");
    assert.deepEqual(s.events, [], "nor is it sent again");
    // The captions were moved to another server meanwhile: back, but nothing turns on.
    s.state.realtime = { server: "external", mic: { language: "ja" }, speaker: { language: "auto" } };
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["success", "recognition_fix.model_back"]]);
    assert.equal(waitingOf(s), null);
});

// #517 (on a real PC, 2026-12-04): once the model was back, the switch turned on behind the dialog,
// which stayed open with the reason it could not turn on, over the notice that it was back. The fix's
// dialog closes once it is done; a refusal of the other switch shown meanwhile is that switch's, and
// stays.
test("the dialog closes once the model is back, and a refusal of the other switch shown meanwhile stays", async context => {
    const s = await fixture(context);
    damagedCard(s).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.render();
    s.events.length = 0;
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["success", "recognition_fix.model_back"], ["send", true]]);
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).request, null);
    assert.equal(s.render(), null, "nothing is drawn over the switch and the notice");

    // The dialog is taken away, not closed: a closed <dialog> says so a task later, and a refusal drawn
    // in it by then, here Listening's, would take that for its own dismissal.
    const drawn = await fixture(context);
    damagedCard(drawn).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    drawn.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    drawn.render();
    drawn.render();
    drawn.events.length = 0;
    drawn.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    drawn.render();
    const tree = drawn.open(RECEIVE, { reason: "realtime_language_unsupported", languages: ["ja"] });
    assert.equal(drawn.events.some(([event]) => event === "close"), false, "the dialog element is never closed by the repair");
    assert.ok(find(tree, node => node.type === kitStandIns.Dialog), "Listening's refusal is shown");

    const other = await fixture(context);
    damagedCard(other).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    // Listening is refused meanwhile, for its language: its dialog takes the repair's place.
    other.open(RECEIVE, { reason: "realtime_language_unsupported", languages: ["ja"] });
    other.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    other.render();
    other.render();
    other.events.length = 0;
    other.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    other.render();
    other.render();
    assert.deepEqual(other.events, [["success", "recognition_fix.model_back"], ["send", true]]);
    assert.equal(other.runtime.render(other.hook.useRecognitionFix).request?.source, "speaker");
    assert.ok(other.render(), "Listening's dialog stays");

    // Mic input is refused again meanwhile, for its language: the switch turned on answers that too.
    const again = await fixture(context);
    damagedCard(again).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    again.open(SEND, { reason: "realtime_language_unsupported", languages: ["ja"] });
    again.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    again.render();
    again.render();
    again.events.length = 0;
    again.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    again.render();
    again.render();
    assert.deepEqual(again.events, [["success", "recognition_fix.model_back"], ["send", true]]);
    assert.equal(again.render(), null);
});

// A language chosen for Listening closes its dialog and turns Listening on once the setting is saved.
// A repair of Mic input's model that is done meanwhile, over a newer refusal of Mic input, closes
// that refusal only: Listening still turns on once its language is saved.
test("a repair done meanwhile leaves the other switch's language choice to turn it on", async context => {
    const s = await fixture(context);
    damagedCard(s).props.onStart("reazonspeech-v2-q8", accepted("reazonspeech-v2-q8", "new"));
    await settled();
    s.open(RECEIVE, { reason: "realtime_language_unsupported", languages: ["en", "ja"] });
    find(s.render(), node => node.type === "select")?.props.onChange({ target: { value: "en" } });
    s.click("use_language");
    s.open(SEND, { reason: "speech_server_busy" });
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.render();
    s.events.length = 0;
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["success", "recognition_fix.model_back"], ["send", true]]);
    assert.equal(s.render(), null);
    s.state.realtime = { server: "bundled", mic: { language: "ja" }, speaker: { language: "en" } };
    s.render();
    s.render();
    assert.deepEqual(s.events.filter(event => event[0] === "receive"), [["receive", true]]);
});

// Dismissing a dialog of a switch drops a language choice of that switch, which would otherwise turn
// it on once saved; a choice of the other switch is not this dialog's.
test("dismissing a dialog drops a language choice of its own switch only", async context => {
    for (const [label, endpoint, receive] of [["the other switch's", SEND, 1], ["its own switch's", RECEIVE, 0]] as const) {
        const s = await fixture(context);
        s.open(RECEIVE, { reason: "realtime_language_unsupported", languages: ["en", "ja"] });
        find(s.render(), node => node.type === "select")?.props.onChange({ target: { value: "en" } });
        s.click("use_language");
        s.open(endpoint, { reason: "speech_server_busy" });
        s.click("close");
        assert.equal(s.render(), null, label);
        s.state.realtime = { server: "bundled", mic: { language: "ja" }, speaker: { language: "en" } };
        s.render();
        s.render();
        assert.equal(s.events.filter(event => event[0] === "receive").length, receive, label);
    }
});

// #517 (on a real PC, 2026-12-04): with the model's file removed, the offer said it was on the PC,
// against the reason above it. A file the download state does not list as on the PC is said to be
// missing, or not its size.
test("the offer for a file that is no longer on the PC says so", async context => {
    for (const [label, downloaded, body] of [["on the PC", { "reazonspeech-v2-q8": { model: "/models/reazonspeech.gguf" } }, "recognition_fix.damaged_body"],
        ["removed", {}, "recognition_fix.damaged_body_missing"]] as const) {
        const s = await fixture(context);
        s.state.catalog = { models: [QWEN, REAZON] };
        s.state.unreadable = ["reazonspeech-v2-q8"];
        s.state.downloaded = downloaded;
        const section = find(s.open(SEND, { reason: "speech_server_model_invalid" }), node => !!node.props?.["data-recognition-fix-damaged"]);
        assert.deepEqual(nodesIn(section).filter(node => node.type === "p").map(node => node.props.children), [body], label);
        assert.deepEqual(s.words.find(([key]) => key === body), [body, { name: "main_page.transcription_send" }], label);
    }
});

// #517 (on a real PC, 2026-12-04): after a file was removed, the offer came about a minute after the
// dialog, though the core listed the download at once. The dialog read the downloads' state once,
// when it opened, and nothing read it again until something else did. While it has nothing to offer
// for a model file the server could not use, it reads the state again every second, ten times at
// most, and stops once the offer shows. Other failures read nothing.
test("a file failure with nothing to offer yet reads the downloads again every second, for a while", async context => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const reads = (s: Awaited<ReturnType<typeof fixture>>) => s.events.filter(([endpoint]) => endpoint === "/get/data/model_download_state").length;

    const s = await fixture(context);
    s.state.catalog = { models: [QWEN, REAZON] };
    s.open(SEND, { reason: "speech_server_model_invalid" });
    assert.equal(reads(s), 1, "read when it opens");
    vi.advanceTimersByTime(s.reread.ms * 3);
    assert.equal(reads(s), 4);
    // The state lists the model now: the offer shows, and the reads stop.
    s.state.unreadable = ["reazonspeech-v2-q8"];
    assert.ok(find(s.render(), node => !!node.props?.["data-recognition-fix-damaged"]));
    vi.advanceTimersByTime(s.reread.ms * 5);
    assert.equal(reads(s), 4);

    // A file of one's own is never listed: the reads end after a while.
    const own = await fixture(context);
    own.state.saved = "/mine/model.gguf";
    own.open(SEND, { reason: "speech_server_model_invalid" });
    vi.advanceTimersByTime(own.reread.ms * (own.reread.times + 5));
    assert.equal(reads(own), 1 + own.reread.times);
    assert.equal(vi.getTimerCount(), 0, "no timer is left running");

    const other = await fixture(context);
    other.open(SEND, { reason: "speech_server_out_of_memory" });
    vi.advanceTimersByTime(other.reread.ms * 5);
    assert.equal(reads(other), 0);
});
