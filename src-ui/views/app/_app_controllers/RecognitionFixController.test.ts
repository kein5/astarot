import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, kitStandIns, loadModule, find, nodesIn } from "../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../logics/test/hookHarness.ts";
import * as fixes from "../../../logics/transcription/recognitionFix.ts";
import type { RecognitionFix } from "../../../logics/transcription/recognitionFix.ts";
import { localeAt, readLocale } from "../../../logics/test/locales.ts";

type Realtime = { server: string; mic: { language: string }; speaker: { language: string } };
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
        jobs: {} as Record<string, { job_id?: string; phase?: string } | undefined>,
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
    const hook = await loadModule<typeof import("../../../logics/transcription/useRecognitionFix.ts")>(new URL("../../../logics/transcription/useRecognitionFix.ts", import.meta.url), runtime);
    const { RecognitionFixController } = await loadModule<typeof import("./RecognitionFixController.tsx")>(new URL("./RecognitionFixController.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: unknown) => { words.push([key, values]); return key; }, i18n: { language: "ja" } }) },
        "@logics_main": { useMainFunction: () => ({ switches: {
            transcription_send: { set: (value: unknown) => events.push(["send", value]) },
            transcription_receive: { set: (value: unknown) => events.push(["receive", value]) },
        } }) },
        "@logics_common": { useNotificationStatus: () => ({
            showNotification_Success: (text: unknown) => events.push(["success", text]),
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
            settings: state.speechRead ? { profiles: { asr: { model: state.saved, listening_model: state.listening } } } : null,
            send: (endpoint: string, value: unknown) => events.push([endpoint, value]) }) },
        "../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ catalog: state.catalog, state: { jobs: state.jobs, downloaded: state.downloaded, unreadable: state.unreadable }, error: state.error, pending: state.pending,
            send: (endpoint: string, value?: unknown) => events.push(value === undefined ? [endpoint] : [endpoint, value]) }) },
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
    return { runtime, hook, state, events, words, render, open, buttons, click };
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
    // For Listening it is Listening's own model (#1242): the field it fills is Listening's.
    assert.deepEqual([offer.props.targets, offer.props.only, offer.props.expected], [["asr"], ["qwen3-asr-06b-q8"], { asr: { model: "" } }]);
    assert.equal(find(tree, node => node.type === "h3")?.props.children, "recognition_fix.detect_heading");
    // Not when the language is merely unsupported, nor on a server of the user's own.
    assert.equal(find(s.open(RECEIVE, { reason: "realtime_language_unsupported", languages: ["ja"] }), node => node.type === "model-downloads"), null);
    s.state.realtime = { server: "external", mic: { language: "ja" }, speaker: { language: "auto" } };
    assert.equal(find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads"), null);
});

test("the downloaded model is applied once, and the switch turns on when its path is saved", async context => {
    const s = await fixture(context);
    const offer = find(s.open(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "old", phase: "applied" } };
    offer?.props.onStart("qwen3-asr-06b-q8");
    s.events.length = 0;
    // An earlier job is not this download.
    s.render();
    assert.deepEqual(s.events, []);
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "downloading" } };
    s.render();
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.render();
    // Applied for Listening alone: Mic input keeps its model (#1242).
    assert.deepEqual(s.events, [["/run/apply_model_download", { id: "qwen3-asr-06b-q8", job_id: "new", expected: { model: "" }, source: "speaker" }]]);
    s.state.listening = "/models/qwen3-asr.gguf";
    s.render();
    s.render();
    assert.deepEqual(s.events.slice(1), [["success", "recognition_fix.model_ready"], ["receive", true]]);
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null);
});

test("an apply refused while the ASR server runs says how to go on and turns nothing on", async context => {
    const s = await fixture(context);
    const offer = find(s.open(SEND, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }), node => node.type === "model-downloads");
    offer?.props.onStart("qwen3-asr-06b-q8");
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.state.error = "model_target_busy";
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
    assert.deepEqual(s.events, [["close"], ["/set/data/speech_server_settings",
        { profiles: { asr: { model: "/models/reazonspeech.gguf", listening_model: "" } } }]]);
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
    assert.deepEqual(offer?.props.expected, { asr: { model: "/models/reazonspeech.gguf" } });
    offer?.props.onStart("qwen3-asr-06b-q8");
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready" } };
    s.events.length = 0;
    s.render();
    assert.deepEqual(s.events, [["/run/apply_model_download", { id: "qwen3-asr-06b-q8", job_id: "new", expected: { model: "/models/reazonspeech.gguf" } }]]);
});

test("the words exist in both languages with the same names to fill in", () => {
    for (const language of ["en", "ja"]) {
        const locale = readLocale(language);
        for (const key of ["title", "models_body", "get_models", "language_auto_body", "language_body", "language_label", "use_language",
            "detect_heading", "detect_body", "detect_body_listening", "open_setting", "close", "model_ready", "server_running",
            "share_body", "use_shared", "mic_model", "turn_on_again", "bundle_body", "open_install_guide", "damaged_heading", "damaged_body", "model_back"]) {
            assert.equal(typeof localeAt(locale, `recognition_fix.${key}`), "string", `${language} ${key}`);
        }
        assert.match(String(localeAt(locale, "recognition_fix.title")), /\{\{name\}\}/);
        assert.match(String(localeAt(locale, "recognition_fix.detect_body")), /\{\{model\}\}.*\{\{count\}\}.*\{\{name\}\}/);
        assert.match(String(localeAt(locale, "recognition_fix.use_shared")), /\{\{model\}\}/);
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
        offer?.props.onStart("qwen3-asr-06b-q8");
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
    offer?.props.onStart("qwen3-asr-06b-q8");
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.state.error = "catalog_changed";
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
    offer?.props.onStart("qwen3-asr-06b-q8");
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "downloading" } };
    s.render();
    s.runtime.remount();
    s.events.length = 0;
    assert.equal(s.render(), null, "the dialog was put away");
    assert.deepEqual(s.events, [], "still downloading: nothing to do yet");
    s.state.jobs = { "qwen3-asr-06b-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.state.listening = "/models/qwen3-asr.gguf";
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
    card?.props.onStart("reazonspeech-v2-q8");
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

// A start the core refused leaves no job: the wait ends, and a later download of the same model
// (from the catalog, say) is not taken for the repair and turns nothing on.
test("a refused start of the download again ends the wait, and a later job turns nothing on", async context => {
    const s = await fixture(context);
    const REAZON = { id: "reazonspeech-v2-q8", target: "asr", name: "ReazonSpeech v2 · Q8_0", total_bytes: 1,
        destination: "/models", artifacts: [{ filename: "reazonspeech.gguf", size: 1 }] };
    s.state.catalog = { models: [QWEN, REAZON] };
    s.state.unreadable = ["reazonspeech-v2-q8"];
    const card = find(find(s.open(SEND, { reason: "speech_server_model_unreadable" }), node => !!node.props?.["data-recognition-fix-damaged"]),
        node => node.type === "model-downloads");
    card?.props.onStart("reazonspeech-v2-q8");
    s.state.error = "download_busy";
    s.render();
    s.render();
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null);
    s.events.length = 0;
    s.state.error = null;
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "later", phase: "ready" } };
    s.render();
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "later", phase: "applied" } };
    s.render();
    assert.equal(s.events.some(event => ["/run/apply_model_download", "send", "success"].includes(String(event[0]))), false, `${JSON.stringify(s.events)}`);
});

// A start without an answer in time is not a refusal: its job is still awaited. The apply waits for
// the start's answer, since the sender drops a request while another waits. A model downloaded again
// turns the switch on only while the switch's server still loads that file.
test("the download again waits out a slow answer and the start's own, and turns on only the model still used", async context => {
    const s = await fixture(context);
    const REAZON = { id: "reazonspeech-v2-q8", target: "asr", name: "ReazonSpeech v2 · Q8_0", total_bytes: 1,
        destination: "/models", artifacts: [{ filename: "reazonspeech.gguf", size: 1 }] };
    s.state.catalog = { models: [QWEN, REAZON] };
    s.state.unreadable = ["reazonspeech-v2-q8"];
    const card = () => find(find(s.open(SEND, { reason: "speech_server_model_unreadable" }), node => !!node.props?.["data-recognition-fix-damaged"]),
        node => node.type === "model-downloads");
    card()?.props.onStart("reazonspeech-v2-q8");
    s.state.error = "request_unconfirmed";
    s.state.pending = [{ endpoint: "/run/start_model_download" }];
    s.render();
    assert.notEqual(s.runtime.render(s.hook.useRecognitionFix).waiting, null, "no answer in time is not a refusal");
    s.events.length = 0;
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    assert.deepEqual(s.events, [], "the start's answer is still awaited");
    s.state.pending = null;
    s.state.error = null;
    s.render();
    s.render();
    assert.deepEqual(s.events, [["/run/apply_model_download", { id: "reazonspeech-v2-q8", job_id: "new", expected: { model: "/models/reazonspeech.gguf" } }]]);
    // Mic input was given another model while the download ran: back, but nothing turns on.
    s.state.saved = "/models/other.gguf";
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events.slice(1), [["success", "recognition_fix.model_back"]]);
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null);
});

// An apply without an answer in time keeps the wait: the poll then shows whether it went through.
// The switch turns on only while the captions still use the bundled server.
test("the download again waits out a slow apply, and turns nothing on once the captions use another server", async context => {
    const s = await fixture(context);
    const REAZON = { id: "reazonspeech-v2-q8", target: "asr", name: "ReazonSpeech v2 · Q8_0", total_bytes: 1,
        destination: "/models", artifacts: [{ filename: "reazonspeech.gguf", size: 1 }] };
    s.state.catalog = { models: [QWEN, REAZON] };
    s.state.unreadable = ["reazonspeech-v2-q8"];
    find(find(s.open(SEND, { reason: "speech_server_model_unreadable" }), node => !!node.props?.["data-recognition-fix-damaged"]),
        node => node.type === "model-downloads")?.props.onStart("reazonspeech-v2-q8");
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "ready" } };
    s.render();
    s.events.length = 0;
    s.state.error = "request_unconfirmed";
    s.render();
    s.render();
    assert.notEqual(s.runtime.render(s.hook.useRecognitionFix).waiting, null, "no answer in time is not a refusal");
    assert.equal(s.events.some(event => event[0] === "error"), false);
    // The captions were moved to another server meanwhile: back, but nothing turns on.
    s.state.realtime = { server: "external", mic: { language: "ja" }, speaker: { language: "auto" } };
    s.state.error = null;
    s.state.jobs = { "reazonspeech-v2-q8": { job_id: "new", phase: "applied" } };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["success", "recognition_fix.model_back"]]);
    assert.equal(s.runtime.render(s.hook.useRecognitionFix).waiting, null);
});
