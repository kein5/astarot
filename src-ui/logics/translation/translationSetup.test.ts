import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, windowState } from "../test/hookHarness.ts";
import type { HookRuntime, TreeNode } from "../test/hookHarness.ts";
import type { BackendErrorReport } from "../_useBackendErrorHandling.ts";
import * as translatorLabel from "../main/translatorLabel.ts";
import { TOGGLED_SWITCHES } from "../catalog/index.ts";
import { switchStoreStandIn } from "../test/mainSwitches.ts";
import type { IpcReply } from "../common/inFlightRequests.ts";
import * as switchBlocksModule from "../main/switchBlocks.ts";

const noop = () => {};
const api = <T extends object>(values: T) => new Proxy(values, { get: (object, name) => Reflect.get(object, name) ?? noop });

interface SwitchState {
    data: unknown;
    state: string;
}
interface WeightRow {
    id: string;
    is_downloaded: boolean;
}
// A download of the catalog, as /get/data/model_download_state lists it by model.
interface CatalogJob {
    job_id: string;
    phase: string;
}
type Call = [string, ...unknown[]];
const applies = (calls: Call[]) => calls.filter(([path]) => path === "/run/apply_model_download");
// The core's answer to the review's start (#1820): the downloads' state with the job it accepted for
// the model, which the wait then follows, and no other.
const accepted = (job_id: string, observation_id = "10", model = "small-onnx-int8"): Promise<IpcReply> => Promise.resolve({ ok: true,
    endpoint: "/run/start_model_download", status: 200, result: { observation_id, jobs: { [model]: { job_id, phase: "queued" } } } });
// The answers the requests waited for have come: what was queued after them runs.
const settled = () => new Promise(resolve => setTimeout(resolve, 0));

async function fixture(context: TestContext) {
    const runtime = hooks(), calls: Call[] = [], notices: [string, unknown][] = [];
    const setup = await loadModule<typeof import("./useTranslationSetup.ts")>(new URL("./useTranslationSetup.ts", import.meta.url), runtime);
    // The main switches by the catalog's id (#1580), all off, and the window kept on top.
    const states: Record<string, SwitchState> = Object.fromEntries(TOGGLED_SWITCHES.map(feature => [feature.id, { data: false, state: "ok" }]));
    const switchStore = switchStoreStandIn(states, runtime.jotai);
    const foreground: SwitchState = { data: false, state: "ok" };
    const mainStore: Record<string, unknown> = { ...windowState({ backend_subprocess: {} }), ...switchStore.store,
        useStore_ForegroundStatus: () => ({ currentForegroundStatus: foreground, pendingForegroundStatus: () => {}, updateForegroundStatus: () => {} }) };
    const main = await loadModule<typeof import("../main/useMainFunction.ts")>(new URL("../main/useMainFunction.ts", import.meta.url), runtime, {
        "@store": mainStore, jotai: switchStore.jotai,
        "../common/ipcClient.ts": { sendCommand: async (...args: Call) => { calls.push(args); return true; } },
    });
    const weightRows: WeightRow[] = [{ id: "small", is_downloaded: false }];
    const translationValues = {
        currentCTranslate2WeightTypeStatus: { data: weightRows },
        currentSelectedCTranslate2WeightType: { data: "small", state: "ok" },
    };
    const translation = api(translationValues);
    const weight = (values: Partial<WeightRow>) => { translation.currentCTranslate2WeightTypeStatus = { data: [{
        ...translation.currentCTranslate2WeightTypeStatus.data[0], ...values }] }; };
    const configs: Record<string, unknown> = { useTranslation: () => translation, ocrStartErrorKey: () => null, ocrShouldRestoreSharedWindow: () => false };
    for (const name of ["Transcription", "Others", "Ocr", "OcrSharedWindow", "AdvancedSettings"]) configs[`use${name}`] = () => api({});
    const common: Record<string, unknown> = { useNotificationStatus: () => api({
        showNotification_Error: (_message: unknown, options?: { category_id?: unknown }) => notices.push(["error", options?.category_id]),
        showNotification_Success: (message: unknown) => notices.push(["success", message]),
        showNotification_Warning: (message: unknown, options?: { category_id?: unknown }) => notices.push(["warning", `${message} ${options?.category_id}`]),
    }) };
    for (const name of ["Volume", "LLMConnection", "IsSoftwareUpdating"]) common[`use${name}`] = () => api({});
    const errors = await loadModule<typeof import("../_useBackendErrorHandling.ts")>(new URL("../_useBackendErrorHandling.ts", import.meta.url), runtime, { "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { exists: () => true } }) },
        "@logics_common": common, "@logics_configs": configs, "@logics_main": main,
        "./ui_configs": {}, "./configs/cloudTranscription": { CLOUD_TRANSCRIPTION_ENGINES: [] },
        "./transcription/useTranscriptionConsent": { useTranscriptionConsent: () => ({ setRequest: noop }) },
        "./translation/useTranslationSetup": setup,
        "./main/translatorLabel": translatorLabel,
        "./ocr/useOcrSetup": { useOcrSetup: () => ({ show: noop }) },
        "./transcription/useRecognitionFix": { useRecognitionFix: () => ({ open: noop }) },
        "./transcription/recognitionFix": { recognitionFixOf: () => null },
    });
    const errorHandling = errors._useBackendErrorHandling().errorHandling_Backend;
    // A 400 answer as the tests report it: no message and no result, as before.
    const error = (report: Pick<BackendErrorReport, "error_code" | "endpoint" | "data">) =>
        errorHandling({ message: undefined, result: undefined, ...report });
    let selector = false;
    const expanded: boolean[] = [];
    // The catalog's downloads (#1015): "small" is made into the catalog's small-onnx-* models. The
    // state's observation counts up as the core answers.
    const jobs: Record<string, CatalogJob> = {};
    const observed = { id: "1" };
    // The answer the apply gets: the core takes it, unless a test gives another.
    const applyReply: { value: IpcReply | Promise<IpcReply> | null } = { value: null };
    // Why the main switches are held off, as the core answered it (switchBlocks.ts); none unless a test says.
    const switchBlocks: { value: Record<string, unknown> } = { value: {} };
    const catalogIds = (weightType: unknown) => weightType === "small" ? ["small-onnx-float32", "small-onnx-int8"] : [];
    const controller = async (owner: HookRuntime) => loadModule<typeof import("../../views/app/_app_controllers/TranslationSetupController.tsx")>(
        new URL("../../views/app/_app_controllers/TranslationSetupController.tsx", import.meta.url), owner, {
        "@logics_configs": configs, "@logics_common": common,
        "@logics_main": { ...main, useIsMainPageCompactMode: () => ({ expandSidebar: () => expanded.push(true) }) },
        "@store": { useStore_IsOpenedTranslatorSelector: () => ({ updateIsOpenedTranslatorSelector: (value: boolean) => { selector = value; } }),
            useStore_SwitchBlocks: () => ({ currentSwitchBlocks: { data: switchBlocks.value } }) },
        "../../../logics/main/switchBlocks.ts": switchBlocksModule,
        "../../../logics/translation/useTranslationSetup": setup,
        "../../../logics/translation/useOpenTranslatorList": await loadModule(new URL("./useOpenTranslatorList.ts", import.meta.url), owner, {
            "@logics_main": { useIsMainPageCompactMode: () => ({ expandSidebar: () => expanded.push(true) }) },
            "@store": { useStore_IsOpenedTranslatorSelector: () => ({ updateIsOpenedTranslatorSelector: (value: boolean) => { selector = value; } }) },
        }),
        "../../../logics/main/setupNeeds": { translationCatalogIds: catalogIds },
        "../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ state: { jobs, observation_id: observed.id },
            // The core takes each request (the apply's answer says it went through).
            send: async (...args: Call) => { calls.push(args); return applyReply.value ?? { ok: true, endpoint: args[0], status: 200, result: null }; } }) },
        "../config_page/setting_section/setting_box/_components/download_models/TranslationModelReviewDialog": { TranslationModelReviewDialog: "review" },
    });
    let { TranslationSetupController } = await controller(runtime);
    let owner = runtime;
    const render = () => owner.render(TranslationSetupController);
    // The engine starting again draws the controller again (the start-up lock takes it away), as a
    // change of the UI language did until #904.
    const remount = async () => {
        owner.unmount();
        const next = hooks();
        next.store = runtime.store;
        ({ TranslationSetupController } = await controller(next));
        owner = next;
        return render();
    };
    // The review a press opens; none fails here, as reading its props would.
    const press = () => {
        main.useMainFunction().switches.translation.toggle();
        error({ error_code: "TRANSLATION_MODEL_MISSING", endpoint: "/set/enable/translation", data: false });
        const review = render();
        assert.ok(review);
        return review;
    };
    // The download of a variant of the model the review is about, started on its card, and the
    // answer of its start, which names the job the core accepted.
    const accept = async (review: TreeNode | null, answer: Promise<IpcReply | null> = accepted("j1")) => {
        assert.ok(review);
        review.props.onCatalogStart("small-onnx-int8", answer); review.props.onCancel(); render();
        await settled();
        render();
    };
    const enables = () => calls.filter(([path]) => path === "/set/enable/translation").length;
    // The model the switch waits for, as the store keeps it.
    const waiting = () => setup.useTranslationSetup().waiting;
    context.onTestFinished(() => runtime.unmount());
    render();
    // Another model selected in the settings (the translation stand-in's selected weight).
    const select = (weightType: string) => { translation.currentSelectedCTranslate2WeightType = { data: weightType, state: "ok" }; };
    return { render, remount, press, accept, enables, waiting, calls, notices, states, weight, setup, error, expanded, jobs, observed, applyReply, switchBlocks, select,
        selector: () => selector };
}

test("turning Translation on without its model opens the review instead of a notice", async context => {
    const s = await fixture(context);
    assert.equal(s.render(), null);
    const review = s.press();
    assert.equal(review.type, "review");
    assert.equal(review.props.weightType, "small");
    assert.equal(review.props.note, "studio.setup_translation_resume", "the review says the switch will be turned on");
    assert.deepEqual(s.notices, []);
    assert.deepEqual(s.states.translation, { data: false, state: "ok" }, "the switch settles off");
    assert.ok(!s.calls.some(([path]) => path.startsWith("/run/download")), "opening the review does not download");
});

test("changing the UI language while the model downloads still turns the switch on when it arrives", async context => {
    const s = await fixture(context);
    await s.accept(s.press());
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "downloading" };
    assert.equal(await s.remount(), null);
    assert.equal(s.enables(), 1);
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    assert.equal(applies(s.calls).length, 1);
    await settled();
    s.weight({ is_downloaded: true });
    s.render();
    assert.equal(s.enables(), 2);
    assert.deepEqual(s.notices, [["success", "studio.setup_translation_ready"]]);
});

// #1971: once the model has arrived, a switch that safe mode holds is not turned on by itself; the
// model stays, and the notice says why.
test("the model that arrives does not turn Translation on while safe mode holds it", async context => {
    const s = await fixture(context);
    await s.accept(s.press());
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    await settled();
    s.switchBlocks.value = { translation: { reason: "resource_budget", action: "advanced_settings",
        budget: { resource: "ram", predicted_bytes: 2 * 1024 ** 3, limit_bytes: 1024 ** 3 } } };
    s.weight({ is_downloaded: true });
    s.render();
    assert.equal(s.enables(), 1, "only the press that asked for the model");
    assert.deepEqual(s.notices[0], ["success", "studio.setup_translation_downloaded"], "it is not said to turn on");
    assert.equal(s.notices.at(-1)?.[0], "warning");
    assert.match(String(s.notices.at(-1)?.[1]), /main_page\.switch_blocked\.resource_budget_ram/);
});

// Another model selected while the first downloads: its arrival ends the wait and turns nothing on,
// so the core's answer about the other model, and a third chosen later, never start translation.
test("a model that arrives after another was selected ends the wait and turns nothing on", async context => {
    const s = await fixture(context);
    await s.accept(s.press());
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    await settled();
    s.select("other");
    s.switchBlocks.value = { translation: { reason: "translation_model", action: "translation" } };
    s.weight({ is_downloaded: true });
    s.render();
    assert.equal(s.waiting(), null, "the wait is over");
    s.switchBlocks.value = {};
    s.select("third");
    s.render();
    assert.equal(s.enables(), 1, "only the press that asked for the model");
    assert.deepEqual(s.notices, [["success", "studio.setup_translation_downloaded"]], "it is not said to turn on");
});

// The model may be here before the core's answer has seen it: the switch waits for the answer that
// has, and then turns on, or says why safe mode holds it.
test("the model that arrives before the core's answer waits for it before turning Translation on", async context => {
    for (const then of ["free", "held"] as const) {
        const s = await fixture(context);
        await s.accept(s.press());
        s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
        s.render();
        await settled();
        s.switchBlocks.value = { translation: { reason: "translation_model", action: "translation" } };
        s.weight({ is_downloaded: true });
        s.render();
        assert.equal(s.enables(), 1, `${then}: not before the answer has seen the model`);
        assert.ok(s.waiting(), `${then}: still waiting`);
        s.switchBlocks.value = then === "free" ? {} : { translation: { reason: "resource_budget", action: "advanced_settings",
            budget: { resource: "ram", predicted_bytes: 2 * 1024 ** 3, limit_bytes: 1024 ** 3 } } };
        s.render();
        assert.equal(s.enables(), then === "free" ? 2 : 1, then);
        assert.equal(s.notices.at(-1)?.[0], then === "free" ? "success" : "warning", then);
        assert.deepEqual(s.notices[0], ["success", then === "free" ? "studio.setup_translation_ready" : "studio.setup_translation_downloaded"], then);
    }
});

test("going back, or choosing another translator, downloads nothing and leaves Translation off", async context => {
    const s = await fixture(context);
    s.press().props.onCancel();
    assert.equal(s.render(), null);
    const review = s.press();
    review.props.onCancel();
    review.props.extraAction.onClick();
    assert.equal(s.selector(), true);
    assert.deepEqual(s.expanded, [true], "the icon rail has no translator list; the full rail opens to show it");
    assert.equal(review.props.extraAction.label, "studio.setup_other_translator");
    assert.ok(!s.calls.some(([path]) => path.startsWith("/run/download")));
    assert.equal(s.states.translation.data, false);
});

test("asking for another translator opens the list once, and drawing the page again does not reopen it", async context => {
    const s = await fixture(context);
    s.setup.useTranslationSetup().chooseTranslator();
    assert.equal(s.render(), null, "no review opens");
    assert.equal(s.selector(), true);
    assert.deepEqual(s.expanded, [true]);
    await s.remount();
    assert.deepEqual(s.expanded, [true]);
    assert.ok(!s.calls.some(([path]) => path.startsWith("/run/download")));
});

test("a missing model reported for anything but the switch is a notice, as before", async context => {
    const s = await fixture(context);
    s.error({ error_code: "TRANSLATION_MODEL_MISSING", endpoint: "/run/send_message_box", data: false });
    assert.equal(s.render(), null);
    assert.deepEqual(s.notices, [["error", "TRANSLATION_MODEL_MISSING"]]);
});

// #1015: the review lists the translation models of the catalog; the download starts on a card.

test("a translation model fetched from the catalog is applied once and then turns the switch on", async context => {
    const s = await fixture(context);
    // A failed try of before: its end is not this download's.
    s.jobs["small-onnx-int8"] = { job_id: "before", phase: "failed" };
    await s.accept(s.press());
    assert.equal(s.render(), null);
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "downloading" };
    s.render();
    assert.deepEqual(applies(s.calls), []);
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    s.render();
    assert.deepEqual(applies(s.calls), [["/run/apply_model_download", { id: "small-onnx-int8", job_id: "j1", expected: {} }]], "applied once");
    assert.equal(s.enables(), 1, "the switch waits for the core to have the model");
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "applied" };
    s.weight({ is_downloaded: true });
    s.render();
    assert.equal(s.enables(), 2);
    assert.deepEqual(s.notices, [["success", "studio.setup_translation_ready"]]);
});

// Translation turned on some other way while the model downloaded (another translator, say): the
// model's arrival is still said, and the switch is not sent again.
test("a model that arrives while Translation is already on is said, and the switch is left as it is", async context => {
    const s = await fixture(context);
    await s.accept(s.press());
    assert.equal(s.enables(), 1);
    s.states.translation = { data: true, state: "ok" };
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "applied" };
    s.render();
    s.weight({ is_downloaded: true });
    s.render();
    s.render();
    assert.deepEqual(s.notices, [["success", "studio.setup_translation_downloaded"]], "it is not said to turn on");
    assert.equal(s.enables(), 1);
    assert.equal(s.setup.useTranslationSetup().waiting, null, "the wait is over");
});

test("a failed or cancelled catalog download leaves Translation off, even if the model arrives later", async context => {
    for (const phase of ["failed", "cancelled"]) {
        const s = await fixture(context);
        s.press().props.onCatalogStart("small-onnx-int8", accepted("j1"));
        await settled();
        s.jobs["small-onnx-int8"] = { job_id: "j1", phase };
        s.render();
        assert.equal(s.waiting(), null, `${phase}: the wait ends`);
        s.weight({ is_downloaded: true });
        s.render();
        assert.equal(s.enables(), 1, phase);
        assert.deepEqual(applies(s.calls), [], phase);
        assert.deepEqual(s.notices, [], phase);
    }
});

test("another model of the catalog, or a review the switch did not open, turns nothing on", async context => {
    const s = await fixture(context);
    // The review lists every translation model when the catalog has none of the selected one.
    const review = s.press();
    review.props.onCatalogStart("other-onnx-int8", accepted("j1", "10", "other-onnx-int8")); review.props.onCancel();
    await settled();
    s.jobs["other-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    assert.deepEqual(applies(s.calls), [], "the user applies it on its card");
    s.setup.useTranslationSetup().open(false);
    const quiet = s.render();
    assert.equal(quiet?.props.note, null, "the review from the empty conversation says nothing is turned on");
    quiet?.props.onCatalogStart("small-onnx-int8", accepted("j2"));
    await settled();
    s.jobs["small-onnx-int8"] = { job_id: "j2", phase: "ready" };
    s.render();
    s.weight({ is_downloaded: true });
    s.render();
    assert.deepEqual(applies(s.calls), []);
    assert.equal(s.enables(), 1);
    assert.deepEqual(s.notices, []);
});

// #1820: the wait follows the job the core accepted for the review's start, as the recognition fix's
// does (#517, PR #1806), and no other.
test("a download of the model started elsewhere is neither applied nor taken for the review's", async context => {
    const s = await fixture(context);
    // The state has not been read yet when the review starts its download: a job of the model,
    // started elsewhere, shows up only after the start's answer.
    await s.accept(s.press(), accepted("j1", "10"));
    s.jobs["small-onnx-int8"] = { job_id: "elsewhere", phase: "ready" };
    s.observed.id = "9";
    s.render(); s.render();
    assert.deepEqual(applies(s.calls), [], "a state older than the answer shows a job from before");
    assert.notEqual(s.setup.useTranslationSetup().waiting, null, "the wait goes on");
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.observed.id = "11";
    s.render(); s.render();
    assert.deepEqual(applies(s.calls), [["/run/apply_model_download", { id: "small-onnx-int8", job_id: "j1", expected: {} }]]);
});

test("a start the core did not take ends the wait, so the same model's download from elsewhere turns nothing on", async context => {
    const refused: IpcReply = { ok: false, reason: "refused", endpoint: "/run/start_model_download", status: 409, result: { error_code: "download_busy" } };
    for (const answer of [refused, null, { ok: false, reason: "not_sent" } as const]) {
        const s = await fixture(context);
        // Another download of the model runs, started elsewhere, so the core refuses this one.
        s.jobs["small-onnx-int8"] = { job_id: "elsewhere", phase: "downloading" };
        await s.accept(s.press(), Promise.resolve(answer));
        assert.equal(s.waiting(), null, JSON.stringify(answer));
        s.jobs["small-onnx-int8"] = { job_id: "elsewhere", phase: "ready" };
        s.render();
        s.weight({ is_downloaded: true });
        s.render();
        assert.deepEqual([applies(s.calls), s.enables(), s.notices], [[], 1, []], JSON.stringify(answer));
    }
});

test("a start whose answer never came ends the wait and says how to go on; nothing is applied or turned on", async context => {
    const s = await fixture(context);
    await s.accept(s.press(), Promise.resolve({ ok: false, reason: "unconfirmed" }));
    s.render();
    assert.equal(s.setup.useTranslationSetup().waiting, null);
    assert.deepEqual(s.notices, [["warning", "studio.setup_translation_unanswered translation_setup_unanswered"]]);
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    s.weight({ is_downloaded: true });
    s.render();
    assert.deepEqual([applies(s.calls), s.enables()], [[], 1]);
});

test("the review's download replaced by a later one of the model ends the wait; the later one is not applied for it", async context => {
    const s = await fixture(context);
    await s.accept(s.press(), accepted("j1", "10"));
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "downloading" };
    s.render();
    // A later download or check of the model, from elsewhere, took its place.
    s.jobs["small-onnx-int8"] = { job_id: "later", phase: "ready" };
    s.observed.id = "12";
    s.render(); s.render();
    assert.equal(s.setup.useTranslationSetup().waiting, null);
    s.weight({ is_downloaded: true });
    s.render();
    assert.deepEqual([applies(s.calls), s.enables(), s.notices], [[], 1, []]);
});

test("an answer that comes after the wait was replaced or ended leaves it as it is", async context => {
    const s = await fixture(context);
    let answer!: (reply: IpcReply) => void;
    const late = new Promise<IpcReply>(resolve => { answer = resolve; });
    const review = s.press();
    review.props.onCatalogStart("small-onnx-int8", late);
    const first = s.setup.useTranslationSetup().waiting;
    assert.deepEqual(first, { weightType: "small", model: "small-onnx-int8", job: null });
    // Another start from the review takes the wait's place before the first one's answer comes.
    review.props.onCatalogStart("small-onnx-float32", accepted("f1", "10", "small-onnx-float32"));
    await settled();
    answer({ ok: true, endpoint: "/run/start_model_download", status: 200, result: { observation_id: "11", jobs: { "small-onnx-int8": { job_id: "j1", phase: "queued" } } } });
    await settled();
    assert.deepEqual(s.setup.useTranslationSetup().waiting, { weightType: "small", model: "small-onnx-float32", job: "f1", observed: "10" });
});

// #1820: the switch is turned on once the core has the model after the download's own apply, and
// not because the model came some other way.
test("a model that comes by another download, or after a start without an answer, turns nothing on", async context => {
    // Another variant of the model, applied elsewhere, makes the weight downloaded while the
    // review's own download still runs.
    const other = await fixture(context);
    await other.accept(other.press(), accepted("j1", "10"));
    other.jobs["small-onnx-int8"] = { job_id: "j1", phase: "downloading" };
    other.weight({ is_downloaded: true });
    other.render(); other.render();
    assert.deepEqual([other.enables(), other.notices], [1, []]);
    assert.notEqual(other.waiting(), null, "the review's own download is still awaited");
    other.jobs["small-onnx-int8"] = { job_id: "j1", phase: "applied" };
    other.render(); other.render();
    assert.deepEqual([other.enables(), other.notices], [2, [["success", "studio.setup_translation_ready"]]]);
    // The start's answer never came while the model came another way: the notice says how to go
    // on, and the switch stays off.
    const unanswered = await fixture(context);
    unanswered.weight({ is_downloaded: true });
    await unanswered.accept(unanswered.press(), Promise.resolve({ ok: false, reason: "unconfirmed" }));
    unanswered.render();
    assert.deepEqual([unanswered.enables(), unanswered.notices], [1, [["warning", "studio.setup_translation_unanswered translation_setup_unanswered"]]]);
});

test("an apply that went through is kept when a later job of the model takes its place before the model is here", async context => {
    const s = await fixture(context);
    await s.accept(s.press(), accepted("j1", "10"));
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    assert.equal(applies(s.calls).length, 1);
    // The apply's answer says it went through; then a later check of the model takes its job's place.
    await settled();
    s.jobs["small-onnx-int8"] = { job_id: "later", phase: "verifying" };
    s.observed.id = "12";
    s.render(); s.render();
    assert.notEqual(s.waiting(), null, "the model is still awaited");
    s.weight({ is_downloaded: true });
    s.render();
    assert.deepEqual([s.enables(), s.notices], [2, [["success", "studio.setup_translation_ready"]]]);
});

test("an apply the job shows done is kept as well, when its answer did not say so", async context => {
    const s = await fixture(context);
    s.applyReply.value = { ok: false, reason: "unconfirmed" };
    await s.accept(s.press(), accepted("j1", "10"));
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    await settled();
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "applied" };
    s.render();
    assert.equal(s.waiting()?.applied, true, "the job's phase says the apply went through");
    s.jobs["small-onnx-int8"] = { job_id: "later", phase: "verifying" };
    s.observed.id = "12";
    s.render(); s.render();
    s.weight({ is_downloaded: true });
    s.render();
    assert.deepEqual([s.enables(), s.notices], [2, [["success", "studio.setup_translation_ready"]]]);
});

test("an apply the core refused is not taken for one that went through", async context => {
    const s = await fixture(context);
    s.applyReply.value = { ok: false, reason: "refused", endpoint: "/run/apply_model_download", status: 409, result: { error_code: "model_target_busy" } };
    await s.accept(s.press(), accepted("j1", "10"));
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    await settled();
    assert.equal(s.waiting()?.applied, undefined);
    // A later check of the model takes its job's place, and the model comes that way.
    s.jobs["small-onnx-int8"] = { job_id: "later", phase: "applied" };
    s.observed.id = "12";
    s.weight({ is_downloaded: true });
    s.render(); s.render();
    assert.deepEqual([s.waiting(), s.enables(), s.notices], [null, 1, []]);
});

test("an apply's answer that comes once another start took the wait's place is not that start's", async context => {
    const s = await fixture(context);
    let answer!: (reply: IpcReply) => void;
    s.applyReply.value = new Promise<IpcReply>(resolve => { answer = resolve; });
    const review = s.press();
    review.props.onCatalogStart("small-onnx-int8", accepted("j1", "10"));
    await settled();
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    s.render();
    assert.equal(applies(s.calls).length, 1);
    // Another start from the review takes the wait's place before the apply's answer comes.
    review.props.onCatalogStart("small-onnx-float32", accepted("f1", "11", "small-onnx-float32"));
    await settled();
    answer({ ok: true, endpoint: "/run/apply_model_download", status: 200, result: null });
    await settled();
    assert.deepEqual(s.waiting(), { weightType: "small", model: "small-onnx-float32", job: "f1", observed: "11" });
    s.weight({ is_downloaded: true });
    s.render();
    assert.equal(s.enables(), 1);
});

// #1820: a start whose answer never came is said whatever became of the wait in the meantime.
test("a start whose answer never came is said after a later start took the wait's place, and after the controller came back", async context => {
    const s = await fixture(context);
    let answer!: (reply: IpcReply) => void;
    const review = s.press();
    review.props.onCatalogStart("small-onnx-int8", new Promise<IpcReply>(resolve => { answer = resolve; }));
    // A later start from the review takes the wait's place before the first answer comes.
    review.props.onCatalogStart("small-onnx-float32", accepted("f1", "10", "small-onnx-float32"));
    await settled();
    // The engine starting again takes the controller away while the first answer is missing.
    answer({ ok: false, reason: "unconfirmed" });
    await settled();
    assert.deepEqual(s.notices, [], "not said while the controller is away");
    await s.remount();
    s.render();
    assert.deepEqual(s.notices, [["warning", "studio.setup_translation_unanswered translation_setup_unanswered"]]);
    // The notice says to apply the model and turn Translation on: the later start's wait ends, so
    // nothing carries on by itself.
    assert.equal(s.waiting(), null);
    s.jobs["small-onnx-float32"] = { job_id: "f1", phase: "ready" };
    s.render();
    assert.deepEqual(applies(s.calls), []);
    await s.remount();
    s.render();
    assert.equal(s.notices.length, 1, "said once, also when the controller comes back again");
});

test("a start whose answer never came closes the review that is still open", async context => {
    const s = await fixture(context);
    const review = s.press();
    review.props.onCatalogStart("small-onnx-int8", Promise.resolve({ ok: false, reason: "unconfirmed" }));
    await settled();
    s.render();
    assert.equal(s.render(), null, "the review closes with the notice");
    assert.deepEqual(s.notices, [["warning", "studio.setup_translation_unanswered translation_setup_unanswered"]]);
});

test("a later start's model that arrives as an earlier start's answer is found missing turns nothing on", async context => {
    const s = await fixture(context);
    let answer!: (reply: IpcReply) => void;
    const review = s.press();
    review.props.onCatalogStart("small-onnx-float32", new Promise<IpcReply>(resolve => { answer = resolve; }));
    review.props.onCatalogStart("small-onnx-int8", accepted("j1", "10"));
    await settled();
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "applied" };
    s.weight({ is_downloaded: true });
    // The earlier start's answer is found missing before the controller draws the arrival.
    answer({ ok: false, reason: "unconfirmed" });
    await settled();
    s.render(); s.render();
    assert.equal(s.enables(), 1, "the notice says to turn Translation on: it is not turned on by itself");
    assert.deepEqual(s.notices, [["warning", "studio.setup_translation_unanswered translation_setup_unanswered"]]);
    assert.equal(s.waiting(), null);
});

test("a later start's job ready as an earlier start's answer is found missing is not applied", async context => {
    const s = await fixture(context);
    let answer!: (reply: IpcReply) => void;
    const review = s.press();
    review.props.onCatalogStart("small-onnx-float32", new Promise<IpcReply>(resolve => { answer = resolve; }));
    review.props.onCatalogStart("small-onnx-int8", accepted("j1", "10"));
    await settled();
    s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
    answer({ ok: false, reason: "unconfirmed" });
    await settled();
    s.render(); s.render();
    assert.deepEqual(applies(s.calls), [], "the notice says to apply it by hand");
    assert.equal(s.waiting(), null);
    assert.deepEqual(s.notices, [["warning", "studio.setup_translation_unanswered translation_setup_unanswered"]]);
});

// #1820: nothing is applied or turned on by itself while an earlier start's answer is still to come.
test("a later start's job waits for an earlier start's answer before it is applied", async context => {
    const refused: IpcReply = { ok: false, reason: "refused", endpoint: "/run/start_model_download", status: 409, result: { error_code: "download_busy" } };
    const later = async (first: IpcReply) => {
        const s = await fixture(context);
        let answer!: (reply: IpcReply) => void;
        const review = s.press();
        review.props.onCatalogStart("small-onnx-float32", new Promise<IpcReply>(resolve => { answer = resolve; }));
        review.props.onCatalogStart("small-onnx-int8", accepted("j1", "10"));
        await settled();
        s.jobs["small-onnx-int8"] = { job_id: "j1", phase: "ready" };
        s.render(); s.render();
        assert.deepEqual(applies(s.calls), [], "the earlier start's answer is still to come");
        answer(first);
        await settled();
        s.render(); s.render();
        return s;
    };
    // Its answer says it made no job: the later start goes on.
    const goes = await later(refused);
    assert.deepEqual(applies(goes.calls), [["/run/apply_model_download", { id: "small-onnx-int8", job_id: "j1", expected: {} }]]);
    // Its answer never came: nothing is applied, and the notice says how to go on.
    const stops = await later({ ok: false, reason: "unconfirmed" });
    assert.deepEqual(applies(stops.calls), []);
    assert.deepEqual(stops.notices, [["warning", "studio.setup_translation_unanswered translation_setup_unanswered"]]);
});

test("a start that could not be sent at all ends the wait, and holds nothing back", async context => {
    const s = await fixture(context);
    s.press().props.onCatalogStart("small-onnx-int8", Promise.reject(new Error("no bridge")));
    await settled();
    s.render();
    assert.deepEqual([s.waiting(), s.setup.useTranslationSetup().outstanding, s.notices], [null, 0, []]);
});
