import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, kitStandIns, loadModule, find, nodesIn, stubGlobals, unchecked } from "../../../logics/test/hookHarness.ts";
import { localeAt, readLocale } from "../../../logics/test/locales.ts";
import type { FocusOcrModelsOptions } from "../../../logics/ocr/useOcrSetup.ts";
import type { IpcReply } from "../../../logics/common/inFlightRequests.ts";

type OcrSetupModule = typeof import("../../../logics/ocr/useOcrSetup.ts");

// What the dialog reads: the models the reading language needs and those missing, and the
// downloads' jobs, with the state's observation, which counts up as the core answers.
interface FixtureState {
    readiness: { required_models: string[]; missing_models: string[] } | null;
    jobs: Record<string, { job_id: string; phase: string }>;
    observation: string;
}

// The core's answer to a start the dialog made (#1820): the downloads' state with the job it accepted
// for the model, which the wait then follows, and no other.
const accepted = (model: string, job_id: string, observation_id = "10"): Promise<IpcReply> => Promise.resolve({ ok: true,
    endpoint: "/run/start_model_download", status: 200, result: { observation_id, jobs: { [model]: { job_id, phase: "queued" } } } });
// The answers the requests waited for have come: what was queued after them runs.
const settled = () => new Promise(resolve => setTimeout(resolve, 0));

async function fixture(context: TestContext, readiness: FixtureState["readiness"] = { required_models: ["base", "korean"], missing_models: ["base", "korean"] }) {
    const runtime = hooks(), events: unknown[][] = [];
    const state: FixtureState = { readiness, jobs: {}, observation: "1" };
    const setup = await loadModule<OcrSetupModule>(new URL("../../../logics/ocr/useOcrSetup.ts", import.meta.url), runtime);
    const { OcrSetupController } = await loadModule<typeof import("./OcrSetupController.tsx")>(new URL("./OcrSetupController.tsx", import.meta.url), runtime, {
        "@store": {
            useStore_IsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: (value: unknown) => events.push(["config_page", value]) }),
            useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (value: unknown) => events.push(["tab", value]) }),
        },
        "@logics_common": { useNotificationStatus: () => ({ showNotification_Success: (message: unknown) => events.push(["success", message]),
            showNotification_Warning: (message: unknown, options?: { category_id?: unknown }) => events.push(["warning", message, options?.category_id]) }) },
        "@logics_configs": { useOcr: () => ({ currentOcrModelReadiness: { data: state.readiness },
            getOcrModelReadiness: () => events.push(["readiness"]) }) },
        "@logics_main": { useMainFunction: () => ({ switches: { ocr: { set: (on: unknown) => events.push(["chat reading", on]) } } }) },
        "../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ state: { observation_id: state.observation, jobs: state.jobs } }) },
        "../config_page/setting_section/setting_box/ocr/OcrModels": { OcrModels: "ocr-models" },
        "../../../logics/ocr/useOcrSetup": { ...setup, focusOcrModels: () => events.push(["focus_models"]) },
        "../../../logics/common/useConsentDialog": { useConsentDialog: () => ({ dialog: { current: null }, close: () => events.push(["close"]) }) },
    });
    context.onTestFinished(() => runtime.unmount());
    const render = () => runtime.render(OcrSetupController);
    const click = (key: string) => {
        const button = find(render(), node => node.type === kitStandIns.Button && node.props.children === `ocr_setup.${key}`);
        assert.ok(button);
        return button.props.onClick();
    };
    const show = () => { runtime.render(setup.useOcrSetup).show(); return render(); };
    const models = () => find(render(), node => node.type === "ocr-models")?.props;
    const waiting = () => runtime.render(setup.useOcrSetup).waiting;
    const store = () => runtime.render(setup.useOcrSetup);
    // A download started from the dialog's card, and the answer of its start; then the answer has come.
    const start = async (id: string, answer: Promise<IpcReply | null>) => {
        const models = s.models();
        assert.ok(models);
        models.onStart(id, answer);
        await settled();
        render();
    };
    const s = { render, click, show, models, waiting, setup: store, start, events, state };
    return s;
}

test("the dialog is hidden until chat reading is turned on without its models", async context => {
    const s = await fixture(context);
    assert.equal(s.render(), null);
    const tree = s.show();
    // In the forms' section (the words) and the shared host, which takes no room of its own.
    assert.deepEqual(String(tree?.props.className).split(" ").sort(), ["container", "host"]);
    // The kit's Dialog, shown while the dialog is open and named by its title alone, as before (D-43).
    const dialog = find(tree, node => node.type === kitStandIns.Dialog);
    assert.ok(dialog);
    assert.deepEqual([dialog.props.open, "aria-describedby" in dialog.props, dialog.props["aria-describedby"]], [true, true, undefined]);
    assert.equal(find(dialog, node => node.type === kitStandIns.DialogTitle)?.props.children, "ocr_setup.title");
    assert.deepEqual(nodesIn(find(dialog, node => node.type === kitStandIns.DialogHeader)).filter(node => node.type === "p").map(node => node.props.children),
        ["ocr_setup.body", "ocr_setup.next"]);
    const focused = find(tree, node => node.props?.autoFocus);
    assert.ok(focused);
    assert.equal(focused.props.children, "ocr_setup.close", "initial focus is the safe action");
    // Close, then the way to the settings, in the footer in that order (D-24). The download is the
    // models' own action, after its review, so no footer button is the primary one.
    const footer = find(dialog, node => node.type === kitStandIns.DialogFooter);
    assert.deepEqual(nodesIn(footer).filter(node => node.type === kitStandIns.Button).map(node => [node.props.children, node.props.tone]),
        [["ocr_setup.close", undefined], ["ocr_setup.review", undefined]]);
});

// #1241: the models in the dialog, as the speech recognition fix offers its model (#1232).
// The dialog can open before the core has said which models the language needs.
test("before the core says which models are missing, the dialog lists none and waits for nothing", async context => {
    const s = await fixture(context, null);
    const tree = s.show();
    assert.equal(find(tree, node => node.type === "ocr-models"), null);
    assert.deepEqual(nodesIn(tree).filter(node => node.type === kitStandIns.Button).map(node => node.props.children),
        ["ocr_setup.close", "ocr_setup.review"]);
    assert.deepEqual(s.events, [["readiness"]]);
    // The answer: nothing missing. A download started then is no wait, and chat reading stays as it is.
    s.state.readiness = { required_models: ["base"], missing_models: [] };
    await s.start("base", accepted("base", "1"));
    assert.equal(s.waiting(), null);
    s.render(); s.render();
    assert.deepEqual(s.events, [["readiness"]]);
    assert.ok(s.render(), "the dialog stays open");
});

test("the dialog offers the models the language needs, each with its review, and asks which are missing", async context => {
    const s = await fixture(context, { required_models: ["base", "korean"], missing_models: ["korean"] });
    s.show();
    s.render();
    const models = s.models();
    assert.ok(models);
    assert.deepEqual([models.inFix, models.ids, models.missing], [true, ["base", "korean"], ["korean"]]);
    assert.deepEqual([models.title, models.note], ["config_page.ocr.models.title", "config_page.ocr.models.required"]);
    // Asked once as it opens, and again by the models' part when one is ready, with the same function.
    assert.deepEqual(s.events, [["readiness"]]);
    assert.equal(s.models()?.onChanged, models.onChanged);
    // Nothing is downloaded by the dialog itself, and nothing is waited for until a download starts.
    assert.equal(s.waiting(), null);
});

test("once every missing model started from the dialog is here, chat reading turns on and the dialog closes", async context => {
    const s = await fixture(context);
    s.show();
    s.events.length = 0;
    await s.start("base", accepted("base", "1"));
    assert.deepEqual(s.waiting(), [{ id: "base", job: "1", observed: "10" }, { id: "korean", job: null }]);
    s.state.jobs = { base: { job_id: "1", phase: "ready" } };
    s.render();
    // One download at a time: the second model is started once the first is ready.
    await s.start("korean", accepted("korean", "2", "11"));
    assert.deepEqual(s.waiting(), [{ id: "base", job: "1", observed: "10" }, { id: "korean", job: "2", observed: "11" }]);
    s.state.jobs.korean = { job_id: "2", phase: "downloading" };
    s.render();
    assert.deepEqual(s.events, [], "one of them is still on its way");
    s.state.jobs.korean = { job_id: "2", phase: "ready" };
    s.render();
    s.render();
    assert.deepEqual(s.events, [["close"], ["success", "ocr_setup.models_ready"], ["chat reading", true]]);
    assert.equal(s.waiting(), null);
    assert.equal(s.render(), null, "done, the dialog closed");
});

test("a failed or cancelled download ends the wait and leaves chat reading off", async context => {
    for (const phase of ["failed", "cancelled"]) {
        const s = await fixture(context);
        s.show();
        await s.start("base", accepted("base", "1"));
        s.state.jobs = { base: { job_id: "1", phase } };
        s.render();
        s.render();
        assert.equal(s.waiting(), null, phase);
        assert.equal(s.events.some(event => event[0] === "chat reading"), false, phase);
    }
});

// #1332, #1820: a download of the model that failed or was stopped before the wait began, or a job it
// had then, says nothing of the download started now: only the job the core accepted for it does.
test("a download that ended before the wait began neither ends it nor counts as here", async context => {
    const s = await fixture(context);
    s.state.jobs = { base: { job_id: "old", phase: "failed" }, korean: { job_id: "older", phase: "cancelled" } };
    s.show();
    await s.start("base", accepted("base", "new"));
    assert.deepEqual(s.waiting(), [{ id: "base", job: "new", observed: "10" }, { id: "korean", job: null }]);
    s.render(); s.render();
    assert.notEqual(s.waiting(), null, "the earlier failures are not this download's");
    s.state.jobs = { base: { job_id: "new", phase: "ready" }, korean: { job_id: "older", phase: "cancelled" } };
    s.render();
    // Starting the second keeps the first one's job.
    await s.start("korean", accepted("korean", "newer", "11"));
    assert.deepEqual(s.waiting(), [{ id: "base", job: "new", observed: "10" }, { id: "korean", job: "newer", observed: "11" }]);
    s.state.jobs = { base: { job_id: "new", phase: "ready" }, korean: { job_id: "newer", phase: "ready" } };
    s.render(); s.render();
    assert.deepEqual(s.events.filter(event => event[0] === "chat reading"), [["chat reading", true]]);
    assert.equal(s.waiting(), null);
});

test("closing waits on only while every missing model is on its way from the dialog", async context => {
    // A model not started: closing ends the wait, so a download started later elsewhere does not turn chat reading on.
    const left = await fixture(context);
    left.show();
    await left.start("base", accepted("base", "1"));
    left.state.jobs = { base: { job_id: "1", phase: "downloading" } };
    left.click("close");
    assert.equal(left.waiting(), null);
    // #1820: a download of the missing model started elsewhere is not the dialog's, so it keeps no wait.
    const elsewhere = await fixture(context);
    elsewhere.show();
    await elsewhere.start("base", accepted("base", "1"));
    elsewhere.state.jobs = { base: { job_id: "1", phase: "downloading" }, korean: { job_id: "2", phase: "queued" } };
    elsewhere.click("close");
    assert.equal(elsewhere.waiting(), null);
    // Both on their way from the dialog: the wait outlives it, and chat reading turns on when they are here.
    const both = await fixture(context);
    both.show();
    await both.start("base", accepted("base", "1"));
    both.state.jobs = { base: { job_id: "1", phase: "ready" } };
    both.render();
    await both.start("korean", accepted("korean", "2", "11"));
    both.state.jobs = { base: { job_id: "1", phase: "ready" }, korean: { job_id: "2", phase: "queued" } };
    both.click("close");
    assert.deepEqual(both.waiting(), [{ id: "base", job: "1", observed: "10" }, { id: "korean", job: "2", observed: "11" }]);
    assert.equal(both.render(), null);
    both.state.jobs = { base: { job_id: "1", phase: "ready" }, korean: { job_id: "2", phase: "ready" } };
    both.render();
    both.render();
    assert.deepEqual(both.events.filter(event => event[0] !== "close" && event[0] !== "readiness"), [["success", "ocr_setup.models_ready"], ["chat reading", true]]);
    // A model that came to be missing after the wait began (the reading language changed) has no
    // download from the dialog: closing ends the wait.
    const changed = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
    changed.show();
    await changed.start("base", accepted("base", "1"));
    changed.state.jobs = { base: { job_id: "1", phase: "downloading" } };
    changed.state.readiness = { required_models: ["base", "korean"], missing_models: ["base", "korean"] };
    changed.click("close");
    assert.equal(changed.waiting(), null);
});

test("the way to the settings opens the chat reading tab and focuses the models; nothing is downloaded", async context => {
    const s = await fixture(context);
    s.show();
    s.events.length = 0;
    s.click("review");
    assert.equal(s.render(), null);
    assert.deepEqual(s.events, [["close"], ["tab", "ocr"], ["config_page", true], ["focus_models"]]);
});

test("closing, or Escape, leaves everything as it was", async context => {
    const s = await fixture(context);
    s.show();
    s.events.length = 0;
    s.click("close");
    assert.equal(s.render(), null);
    // Escape: the kit's Dialog asks its owner to close it (Dialog.test.ts).
    const dialog = find(s.show(), node => node.type === kitStandIns.Dialog);
    assert.ok(dialog);
    dialog.props.onOpenChange(false);
    assert.equal(s.render(), null);
    assert.deepEqual(s.events.filter(event => event[0] !== "readiness"), [["close"], ["close"]]);
    assert.equal(s.waiting(), null);
});

test("focusing the models waits for the section, opens its part and lands on a model's first enabled action", async () => {
    const { focusOcrModels } = await loadModule<OcrSetupModule>(new URL("../../../logics/ocr/useOcrSetup.ts", import.meta.url), hooks());
    const focused: string[] = [], timers: (() => void)[] = [];
    // The models' part, closed at first as every catalog's part: open by the time the focus lands.
    const part = { open: false };
    const button = (disabled: boolean) => ({ disabled, focus: () => focused.push(disabled ? "disabled" : `review, part ${part.open ? "open" : "closed"}`) });
    // The section's other buttons (the catalog's layout above the cards, the dialog's) are not where
    // the download starts.
    const layout = { disabled: false, focus: () => focused.push("layout") };
    let section: object | null = null;
    const doc = { querySelector: (selector: string) => selector === '[data-setting-id="ocr_models"]' ? section : null };
    // Test data: a page with only the section the code looks for, standing in for the document.
    focusOcrModels({ doc: unchecked<FocusOcrModelsOptions["doc"]>(doc), wait: callback => timers.push(callback) });
    const first = timers.shift();
    assert.ok(first);
    first();
    assert.equal(focused.length, 0);
    const found: Record<string, object[]> = { "details[data-catalog-fold]": [part], "[data-model-download] button": [button(true), button(false)] };
    section = { querySelectorAll: (selector: string) => found[selector] ?? [layout, button(false)],
        scrollIntoView: () => focused.push("scrolled"),
        focus: () => focused.push("section") };
    const second = timers.shift();
    assert.ok(second);
    second();
    assert.deepEqual(focused, ["scrolled", "review, part open"]);
});

test("focusing the models gives up once its attempts are used and the section never came", async () => {
    const { focusOcrModels } = await loadModule<OcrSetupModule>(new URL("../../../logics/ocr/useOcrSetup.ts", import.meta.url), hooks());
    const timers: [() => void, number][] = [], looked: string[] = [];
    const doc = { querySelector: (selector: string) => { looked.push(selector); return null; } };
    // Test data: a page that never shows the section, standing in for the document.
    focusOcrModels({ doc: unchecked<FocusOcrModelsOptions["doc"]>(doc), wait: (callback, delay) => timers.push([callback, delay]),
        attempts: 2, delay: 15 });
    const delays: number[] = [];
    for (let next = timers.shift(); next; next = timers.shift()) { delays.push(next[1]); next[0](); }
    // The first look, then one more for each attempt left, each after the delay; then no more.
    assert.equal(looked.length, 3);
    assert.deepEqual(delays, [15, 15, 15]);
});

test("with no model action to press, focus lands on the section, scrolled at once when motion is reduced", async context => {
    const { focusOcrModels } = await loadModule<OcrSetupModule>(new URL("../../../logics/ocr/useOcrSetup.ts", import.meta.url), hooks());
    stubGlobals(context, { matchMedia: (query: string) => ({ matches: query === "(prefers-reduced-motion: reduce)" }) });
    const events: unknown[] = [];
    // Every model is downloaded or on its way: its buttons are disabled.
    const section = { querySelectorAll: (selector: string) => selector === "[data-model-download] button"
        ? [{ disabled: true, focus: () => events.push("disabled") }] : [],
    scrollIntoView: (options: unknown) => events.push(options),
    focus: (options: unknown) => events.push(["section", options]) };
    const doc = { querySelector: () => section };
    // Test data: a page with only the section the code looks for, standing in for the document.
    focusOcrModels({ doc: unchecked<FocusOcrModelsOptions["doc"]>(doc), wait: callback => callback() });
    assert.deepEqual(events, [{ behavior: "instant", block: "center" }, ["section", { preventScroll: true }]]);
});

for (const language of ["en", "ja"]) test(`${language}: the dialog says chat reading stayed off, that downloading asks first, and that it turns on`, async () => {
    const messages = readLocale(language);
    for (const key of ["title", "body", "next", "close", "review", "models_ready"]) assert.ok(localeAt(messages, `ocr_setup.${key}`), key);
    const next = localeAt(messages, "ocr_setup.next");
    assert.ok(typeof next === "string");
    assert.match(next, language === "ja" ? /ライセンス/ : /license/);
    // Where the settings are is the name of the button under it (#614): the sentence says what the
    // models below ask and that chat reading then turns on by itself (#1241).
    assert.doesNotMatch(next, language === "ja" ? /設定の「/ : /settings/i);
    assert.match(next, language === "ja" ? /同意したときだけ/ : /only when you agree/);
    assert.match(next, language === "ja" ? /オンにします/ : /turns on/);
});

test("nothing missing, nothing to wait for; a model not missing is here whatever its job", async () => {
    const setup = await loadModule<OcrSetupModule>(new URL("../../../logics/ocr/useOcrSetup.ts", import.meta.url), hooks());
    assert.equal(setup.ocrWaitFor([], null, "base"), null);
    assert.equal(setup.ocrWaitOutcome(null, { jobs: {} }, []), null);
    assert.equal(setup.ocrWaitOnItsWay(null, { jobs: {} }, []), false);
    const waiting = [{ id: "base", job: "new", observed: "10" }];
    const state = (jobs: Record<string, { job_id: string; phase: string }>, observation_id = "12") => ({ observation_id, jobs });
    assert.equal(setup.ocrWaitOutcome(waiting, state({ base: { job_id: "old", phase: "failed" } }, "9"), []), "arrived", "on the PC already");
    // #1820: a later job of the model took the place of the dialog's: how that went is not known, so
    // the wait ends, even when the readiness says the model is on the PC.
    assert.equal(setup.ocrWaitOutcome(waiting, state({ base: { job_id: "later", phase: "ready" } }), []), "abandoned");
    // So does a download the dialog started that failed or was stopped, whether the readiness still
    // lists its model as missing or not.
    for (const phase of ["failed", "cancelled"]) {
        assert.equal(setup.ocrWaitOutcome(waiting, state({ base: { job_id: "new", phase } }), []), "abandoned", phase);
        assert.equal(setup.ocrWaitOutcome(waiting, state({ base: { job_id: "new", phase } }), ["base"]), "abandoned", phase);
    }
    assert.equal(setup.ocrWaitOutcome([...waiting, { id: "korean", job: "k", observed: "10" }],
        state({ base: { job_id: "later", phase: "ready" }, korean: { job_id: "k", phase: "ready" } }), []), "abandoned", "one of them is enough");
    assert.equal(setup.ocrWaitOutcome(waiting, state({ base: { job_id: "old", phase: "ready" } }, "9"), ["base"]), null, "the job from before is not it");
    assert.equal(setup.ocrWaitOutcome(waiting, state({ base: { job_id: "new", phase: "ready" } }), ["base"]), "arrived", "its own job is ready");
    // A start without an answer, or with its answer still to come, is not taken as arrived, even
    // with nothing missing.
    assert.equal(setup.ocrWaitOutcome([{ id: "base", job: null, answering: true }], state({}), []), null);
    // A start the core did not take: the wait goes once no other start's answer is to come.
    assert.equal(setup.ocrWaitOutcome([{ id: "base", job: null, ended: true }, { id: "korean", job: null, answering: true }], state({}), []), null);
    assert.equal(setup.ocrWaitOutcome([{ id: "base", job: null, ended: true }, { id: "korean", job: "k", observed: "10" }],
        state({ korean: { job_id: "k", phase: "ready" } }), []), "abandoned");
    assert.equal(setup.ocrWaitOnItsWay([{ id: "base", job: null, answering: true }], state({}), ["base"]), false, "its start's answer is to come: no download yet");
    // A later download or check of the model took the place of the dialog's: how that went is not known.
    assert.equal(setup.ocrWaitOutcome(waiting, state({ base: { job_id: "later", phase: "downloading" } }), ["base"]), "abandoned");
    assert.equal(setup.ocrWaitOnItsWay(waiting, state({ base: { job_id: "later", phase: "downloading" } }), ["base"]), false);
    for (const phase of ["queued", "downloading", "verifying"])
        assert.equal(setup.ocrWaitOnItsWay(waiting, state({ base: { job_id: "new", phase } }), ["base"]), true, phase);
    assert.equal(setup.ocrWaitOnItsWay(waiting, state({ base: { job_id: "new", phase: "failed" } }), ["base"]), false);
    // A model that came to be missing after the wait began (the reading language changed) is not on
    // its way from the dialog, whatever the models the wait has.
    assert.equal(setup.ocrWaitOnItsWay(waiting, state({ base: { job_id: "new", phase: "downloading" } }), ["base", "korean"]), false);
    assert.equal(setup.ocrWaitOnItsWay(waiting, state({ base: { job_id: "new", phase: "ready" } }), ["korean"]), false);
    // A model started again from the dialog waits anew; another model keeps its wait.
    const both = [{ id: "base", job: "new", observed: "10" }, { id: "korean", job: "k", observed: "11" }];
    assert.deepEqual(setup.ocrWaitFor(["base", "korean"], both, "base"), [{ id: "base", job: null, answering: true }, both[1]]);
    assert.equal(setup.ocrWaitFor(["base", "korean"], both, "korean")?.[0], both[0]);
    // A start whose answer is still to come, or never came, stays once its model is no longer missing.
    const pending = [{ id: "base", job: null, answering: true }, { id: "korean", job: null }];
    assert.deepEqual(setup.ocrWaitFor(["korean"], pending, "korean"), [{ id: "korean", job: null, answering: true }, pending[0]]);
    assert.deepEqual(setup.ocrWaitFor([], [{ id: "base", job: null, answering: true }], "korean"),
        [{ id: "korean", job: null, answering: true }, { id: "base", job: null, answering: true }]);
    // A model the dialog started stays once it is no longer missing, as its job may still be taken
    // over; one it never started goes.
    assert.deepEqual(setup.ocrWaitFor(["korean"], both, "korean"), [{ id: "korean", job: null, answering: true }, both[0]]);
    assert.deepEqual(setup.ocrWaitFor(["korean"], [{ id: "base", job: null }, both[1]], "korean"), [{ id: "korean", job: null, answering: true }]);
    // A model started while the readiness no longer lists it as missing is waited for all the same.
    assert.deepEqual(setup.ocrWaitFor(["korean"], null, "base"), [{ id: "korean", job: null }, { id: "base", job: null, answering: true }]);
    // A refused start stays too, so that nothing arrives; starting that model again gives it a new wait.
    const endedWait = [{ id: "base", job: null, ended: true }, { id: "korean", job: null, answering: true }];
    assert.deepEqual(setup.ocrWaitFor(["detector"], endedWait, "detector"), [{ id: "detector", job: null, answering: true }, ...endedWait]);
    assert.deepEqual(setup.ocrWaitFor(["base"], endedWait, "base"), [{ id: "base", job: null, answering: true }, endedWait[1]]);
    // A model waited for once only: started again, or still missing.
    assert.deepEqual(setup.ocrWaitFor(["base"], [pending[0]], "base"), [{ id: "base", job: null, answering: true }]);
    assert.deepEqual(setup.ocrWaitFor(["korean"], [pending[0]], "base"), [{ id: "korean", job: null }, { id: "base", job: null, answering: true }]);
    assert.deepEqual(setup.ocrWaitFor(["base", "korean"], [pending[0]], "korean"), [pending[0], { id: "korean", job: null, answering: true }]);
});

// #1820: the wait follows the job the core accepted for each start the dialog made, as the recognition
// fix's does (#517, PR #1806), and no other.
test("a start the core did not take ends the wait, so the model's download from elsewhere turns nothing on", async context => {
    const refused: IpcReply = { ok: false, reason: "refused", endpoint: "/run/start_model_download", status: 409, result: { error_code: "download_busy" } };
    for (const answer of [refused, null, { ok: false, reason: "not_sent" } as const]) {
        const s = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
        s.show();
        // Another download of the model runs, started elsewhere, so the core refuses this one.
        s.state.jobs = { base: { job_id: "elsewhere", phase: "downloading" } };
        await s.start("base", Promise.resolve(answer));
        assert.equal(s.waiting(), null, JSON.stringify(answer));
        s.state.jobs = { base: { job_id: "elsewhere", phase: "ready" } };
        s.render(); s.render();
        assert.equal(s.events.some(event => event[0] === "chat reading" || event[0] === "success"), false, JSON.stringify(answer));
    }
});

test("a start whose answer never came ends the wait and says how to go on; chat reading stays off", async context => {
    const s = await fixture(context);
    s.show();
    await s.start("base", accepted("base", "1"));
    s.state.jobs = { base: { job_id: "1", phase: "ready" } };
    s.render();
    s.events.length = 0;
    // The second model's start: its answer never came, while the first one is here.
    await s.start("korean", Promise.resolve({ ok: false, reason: "unconfirmed" }));
    s.render();
    assert.equal(s.waiting(), null);
    // The dialog closes: the notice says to turn chat reading on, and a start made from it after
    // this would carry on without a new press of the switch.
    assert.deepEqual(s.events.filter(event => event[0] !== "readiness").sort(),
        [["close"], ["warning", "ocr_setup.start_unanswered", "ocr_setup_unanswered"]]);
    assert.equal(s.render(), null);
    s.state.jobs = { base: { job_id: "1", phase: "ready" }, korean: { job_id: "2", phase: "ready" } };
    s.render(); s.render();
    assert.equal(s.events.some(event => event[0] === "chat reading"), false);
});

test("a download of the model started elsewhere neither ends the wait nor counts as the dialog's", async context => {
    const s = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
    s.show();
    await s.start("base", accepted("base", "mine", "10"));
    // A state older than the start's answer shows a job of the model from elsewhere.
    for (const phase of ["failed", "ready"]) {
        s.state.jobs = { base: { job_id: "elsewhere", phase } };
        s.state.observation = "9";
        s.render(); s.render();
        assert.notEqual(s.waiting(), null, phase);
        assert.equal(s.events.some(event => event[0] === "chat reading"), false, phase);
    }
    s.state.jobs = { base: { job_id: "mine", phase: "ready" } };
    s.state.observation = "11";
    s.render(); s.render();
    assert.deepEqual(s.events.filter(event => event[0] === "chat reading"), [["chat reading", true]]);
});

test("an answer that comes after the wait ended leaves it as it is", async context => {
    const s = await fixture(context);
    s.show();
    let answer!: (reply: IpcReply) => void;
    s.models()?.onStart("base", new Promise<IpcReply>(resolve => { answer = resolve; }));
    assert.deepEqual(s.waiting(), [{ id: "base", job: null, answering: true }, { id: "korean", job: null }]);
    s.click("close");
    assert.equal(s.waiting(), null, "the second model is not on its way from the dialog");
    answer({ ok: true, endpoint: "/run/start_model_download", status: 200, result: { observation_id: "10", jobs: { base: { job_id: "1", phase: "queued" } } } });
    await settled();
    assert.equal(s.waiting(), null);
});

// #1820 (decision 1 of PR #1826, decided (a)): a start whose answer never came turns nothing on, even
// once the models are on the PC; nor does one whose answer is still to come.
test("the models on the PC turn chat reading on only once every start's answer named its job", async context => {
    const unanswered = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
    unanswered.show();
    let answer!: (reply: IpcReply) => void;
    unanswered.models()?.onStart("base", new Promise<IpcReply>(resolve => { answer = resolve; }));
    // The readiness says the model is here before the start's answer comes.
    unanswered.state.readiness = { required_models: ["base"], missing_models: [] };
    unanswered.render(); unanswered.render();
    assert.equal(unanswered.events.some(event => event[0] === "chat reading"), false, "the start's answer is still to come");
    assert.notEqual(unanswered.waiting(), null);
    answer({ ok: false, reason: "unconfirmed" });
    await settled();
    unanswered.render(); unanswered.render();
    assert.equal(unanswered.waiting(), null);
    assert.deepEqual(unanswered.events.filter(event => event[0] === "warning" || event[0] === "chat reading" || event[0] === "success"),
        [["warning", "ocr_setup.start_unanswered", "ocr_setup_unanswered"]]);
    // Its answer names the job: the models on the PC turn chat reading on then.
    const answered = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
    answered.show();
    let accept!: (reply: IpcReply) => void;
    answered.models()?.onStart("base", new Promise<IpcReply>(resolve => { accept = resolve; }));
    answered.state.readiness = { required_models: ["base"], missing_models: [] };
    answered.render();
    assert.equal(answered.events.some(event => event[0] === "chat reading"), false);
    accept({ ok: true, endpoint: "/run/start_model_download", status: 200, result: { observation_id: "10", jobs: { base: { job_id: "1", phase: "queued" } } } });
    await settled();
    answered.render(); answered.render();
    assert.deepEqual(answered.events.filter(event => event[0] === "chat reading"), [["chat reading", true]]);
});

test("a start whose answer is still to come stays in the wait when another model is started", async context => {
    const s = await fixture(context);
    s.show();
    let answer!: (reply: IpcReply) => void;
    s.models()?.onStart("base", new Promise<IpcReply>(resolve => { answer = resolve; }));
    // The readiness says the first model is here before its start's answer comes; the second is started.
    s.state.readiness = { required_models: ["base", "korean"], missing_models: ["korean"] };
    s.render();
    await s.start("korean", accepted("korean", "2", "11"));
    assert.deepEqual(s.waiting(), [{ id: "korean", job: "2", observed: "11" }, { id: "base", job: null, answering: true }]);
    s.state.jobs = { korean: { job_id: "2", phase: "ready" } };
    s.render(); s.render();
    assert.equal(s.events.some(event => event[0] === "chat reading"), false, "the first start's answer is still to come");
    answer({ ok: false, reason: "unconfirmed" });
    await settled();
    s.render(); s.render();
    assert.equal(s.waiting(), null);
    assert.deepEqual(s.events.filter(event => event[0] === "warning" || event[0] === "chat reading"),
        [["warning", "ocr_setup.start_unanswered", "ocr_setup_unanswered"]]);
});

test("a later job of a model that took the place of the dialog's ends the wait, though the model is on the PC", async context => {
    const s = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
    s.show();
    await s.start("base", accepted("base", "mine", "10"));
    s.state.jobs = { base: { job_id: "later", phase: "ready" } };
    s.state.observation = "12";
    s.state.readiness = { required_models: ["base"], missing_models: [] };
    s.render(); s.render();
    assert.equal(s.waiting(), null);
    assert.equal(s.events.some(event => event[0] === "chat reading" || event[0] === "success"), false);
});

test("a model the dialog started is still followed once the readiness no longer lists it as missing", async context => {
    // Its job, accepted and ready, is taken over by a later one after the second model was started:
    // the wait ends, and the second model's arrival turns nothing on.
    const replaced = await fixture(context);
    replaced.show();
    await replaced.start("base", accepted("base", "1"));
    replaced.state.jobs = { base: { job_id: "1", phase: "ready" } };
    replaced.state.readiness = { required_models: ["base", "korean"], missing_models: ["korean"] };
    replaced.render();
    await replaced.start("korean", accepted("korean", "2", "11"));
    assert.deepEqual(replaced.waiting(), [{ id: "korean", job: "2", observed: "11" }, { id: "base", job: "1", observed: "10" }]);
    replaced.state.jobs = { base: { job_id: "later", phase: "verifying" }, korean: { job_id: "2", phase: "ready" } };
    replaced.state.observation = "12";
    replaced.render(); replaced.render();
    assert.equal(replaced.waiting(), null);
    assert.equal(replaced.events.some(event => event[0] === "chat reading"), false);
    // A review left open while the readiness came to call its model present: the start it sends is
    // still waited for, and its answer, never come, ends the wait with the notice.
    const late = await fixture(context);
    late.show();
    late.state.readiness = { required_models: ["base", "korean"], missing_models: ["korean"] };
    late.render();
    await late.start("base", Promise.resolve({ ok: false, reason: "unconfirmed" }));
    late.render(); late.render();
    assert.equal(late.waiting(), null);
    assert.deepEqual(late.events.filter(event => event[0] === "warning" || event[0] === "chat reading"),
        [["warning", "ocr_setup.start_unanswered", "ocr_setup_unanswered"]]);
});

test("closing before a start's answer came ends the wait, and the answer that comes later turns nothing on", async context => {
    const s = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
    s.show();
    let answer!: (reply: IpcReply) => void;
    s.models()?.onStart("base", new Promise<IpcReply>(resolve => { answer = resolve; }));
    s.click("close");
    assert.equal(s.waiting(), null, "no download from the dialog is known yet");
    answer({ ok: true, endpoint: "/run/start_model_download", status: 200, result: { observation_id: "10", jobs: { base: { job_id: "1", phase: "queued" } } } });
    await settled();
    s.state.jobs = { base: { job_id: "1", phase: "ready" } };
    s.state.readiness = { required_models: ["base"], missing_models: [] };
    s.render(); s.render();
    assert.equal(s.waiting(), null);
    assert.equal(s.events.some(event => event[0] === "chat reading"), false);
});

test("a download the dialog started that failed ends the wait though the readiness no longer lists its model", async context => {
    const s = await fixture(context);
    s.show();
    await s.start("base", accepted("base", "1"));
    s.state.jobs = { base: { job_id: "1", phase: "ready" } };
    s.render();
    await s.start("korean", accepted("korean", "2", "11"));
    // The first model's job is now said to have failed, and the readiness (the selected language's)
    // does not list it; the second model downloads.
    s.state.jobs = { base: { job_id: "1", phase: "failed" }, korean: { job_id: "2", phase: "downloading" } };
    s.state.readiness = { required_models: ["korean"], missing_models: ["korean"] };
    s.render(); s.render();
    assert.equal(s.waiting(), null);
    s.state.jobs = { base: { job_id: "1", phase: "failed" }, korean: { job_id: "2", phase: "ready" } };
    s.render(); s.render();
    assert.equal(s.events.some(event => event[0] === "chat reading"), false);
});

test("a start whose answer never came is said whatever became of the wait in the meantime", async context => {
    const refused: IpcReply = { ok: false, reason: "refused", endpoint: "/run/start_model_download", status: 409, result: { error_code: "download_busy" } };
    const warnings = (s: { events: unknown[][] }) => s.events.filter(event => event[0] === "warning" || event[0] === "chat reading");
    const pending = (s: Awaited<ReturnType<typeof fixture>>, id: string) => {
        let answer!: (reply: IpcReply) => void;
        s.models()?.onStart(id, new Promise<IpcReply>(resolve => { answer = resolve; }));
        return (reply: IpcReply) => answer(reply);
    };
    const UNANSWERED = ["warning", "ocr_setup.start_unanswered", "ocr_setup_unanswered"];
    // Another model's start was refused first: the wait stays for the first start's answer alone.
    const afterRefusal = await fixture(context);
    afterRefusal.show();
    const first = pending(afterRefusal, "base");
    await afterRefusal.start("korean", Promise.resolve(refused));
    assert.deepEqual(afterRefusal.waiting(), [{ id: "base", job: null, answering: true }, { id: "korean", job: null, ended: true }]);
    first({ ok: false, reason: "unconfirmed" });
    await settled();
    afterRefusal.render();
    assert.deepEqual(warnings(afterRefusal), [UNANSWERED]);
    assert.equal(afterRefusal.waiting(), null);
    // The dialog closed before the answer, with the other model not on its way.
    const afterClose = await fixture(context);
    afterClose.show();
    const closed = pending(afterClose, "base");
    afterClose.click("close");
    assert.equal(afterClose.waiting(), null);
    closed({ ok: false, reason: "unconfirmed" });
    await settled();
    afterClose.render();
    assert.deepEqual(warnings(afterClose), [UNANSWERED]);
    // With no other start's answer to come, a refused start ends the wait at once.
    const alone1 = await fixture(context);
    alone1.show();
    alone1.models()?.onStart("base", Promise.resolve(refused));
    await settled();
    assert.equal(alone1.waiting(), null);
    // Another download the dialog started failed and ended the wait.
    const afterFailure = await fixture(context);
    afterFailure.show();
    await afterFailure.start("base", accepted("base", "1"));
    afterFailure.state.jobs = { base: { job_id: "1", phase: "ready" } };
    afterFailure.render();
    const second = pending(afterFailure, "korean");
    afterFailure.state.jobs = { base: { job_id: "1", phase: "failed" } };
    afterFailure.render(); afterFailure.render();
    assert.deepEqual(afterFailure.waiting(), [{ id: "korean", job: null, answering: true }, { id: "base", job: null, ended: true }],
        "the failure ends the wait but for the start still waiting for its answer");
    second({ ok: false, reason: "unconfirmed" });
    await settled();
    afterFailure.render();
    assert.deepEqual(warnings(afterFailure), [UNANSWERED]);
    // Nothing was missing, so there was nothing to wait for.
    const nothing = await fixture(context, { required_models: ["base"], missing_models: [] });
    nothing.show();
    const alone = pending(nothing, "base");
    assert.equal(nothing.waiting(), null);
    alone({ ok: false, reason: "unconfirmed" });
    await settled();
    nothing.render();
    assert.deepEqual(warnings(nothing), [UNANSWERED]);
    // An answer that names its job after the wait ended says nothing, and turns nothing on.
    const answered = await fixture(context);
    answered.show();
    const named = pending(answered, "base");
    await answered.start("korean", Promise.resolve(refused));
    named({ ok: true, endpoint: "/run/start_model_download", status: 200, result: { observation_id: "10", jobs: { base: { job_id: "1", phase: "queued" } } } });
    await settled();
    answered.state.jobs = { base: { job_id: "1", phase: "ready" } };
    answered.render(); answered.render();
    assert.deepEqual(warnings(answered), []);
});

test("a start whose answer never came is said once, however often the dialog is drawn", async context => {
    const s = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
    s.show();
    await s.start("base", Promise.resolve({ ok: false, reason: "unconfirmed" }));
    s.render(); s.render(); s.render();
    assert.equal(s.events.filter(event => event[0] === "warning").length, 1);
});

test("a start whose answer never came while the dialog was not drawn is said once it is", async context => {
    const s = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
    s.show();
    let answer!: (reply: IpcReply) => void;
    s.models()?.onStart("base", new Promise<IpcReply>(resolve => { answer = resolve; }));
    answer({ ok: false, reason: "unconfirmed" });
    await settled();
    const store = s.setup();
    assert.equal(store.unanswered, 1, "kept until the controller says it");
    s.render(); s.render();
    assert.equal(s.setup().unanswered, 0);
    assert.deepEqual(s.events.filter(event => event[0] === "warning"), [["warning", "ocr_setup.start_unanswered", "ocr_setup_unanswered"]]);
});

test("a refused start keeps the wait for another start's answer, also when it is started again", async context => {
    const refused: IpcReply = { ok: false, reason: "refused", endpoint: "/run/start_model_download", status: 409, result: { error_code: "download_busy" } };
    const s = await fixture(context);
    s.show();
    let answer!: (reply: IpcReply) => void;
    s.models()?.onStart("base", new Promise<IpcReply>(resolve => { answer = resolve; }));
    await s.start("korean", Promise.resolve(refused));
    // The first model is reported here before its start's answer comes, and the refused one is
    // started again, this time taken, and downloaded.
    s.state.readiness = { required_models: ["base", "korean"], missing_models: ["korean"] };
    s.render();
    await s.start("korean", accepted("korean", "2", "11"));
    assert.deepEqual(s.waiting(), [{ id: "korean", job: "2", observed: "11" }, { id: "base", job: null, answering: true }]);
    s.state.jobs = { korean: { job_id: "2", phase: "ready" } };
    s.state.readiness = { required_models: ["base", "korean"], missing_models: [] };
    s.render(); s.render();
    assert.equal(s.events.some(event => event[0] === "chat reading"), false, "the first start's answer is still to come");
    answer({ ok: false, reason: "unconfirmed" });
    await settled();
    s.render(); s.render();
    assert.equal(s.waiting(), null);
    assert.deepEqual(s.events.filter(event => event[0] === "warning" || event[0] === "chat reading"),
        [["warning", "ocr_setup.start_unanswered", "ocr_setup_unanswered"]]);
});

// #1820: a start whose answer never came stops every automatic turn-on, whatever wait there is by then.
test("a start whose answer never came ends whatever wait there is and closes the dialog", async context => {
    // Another download of the dialog failed first, and the dialog stays open.
    const failed = await fixture(context);
    failed.show();
    await failed.start("base", accepted("base", "1"));
    let answer!: (reply: IpcReply) => void;
    failed.models()?.onStart("korean", new Promise<IpcReply>(resolve => { answer = resolve; }));
    failed.state.jobs = { base: { job_id: "1", phase: "failed" } };
    failed.render(); failed.render();
    assert.deepEqual(failed.waiting(), [{ id: "korean", job: null, answering: true }, { id: "base", job: null, ended: true }]);
    assert.notEqual(failed.render(), null, "the dialog stays open after a failed download");
    answer({ ok: false, reason: "unconfirmed" });
    await settled();
    failed.render();
    assert.equal(failed.render(), null, "the notice closes it");
    assert.deepEqual(failed.events.filter(event => event[0] === "warning"), [["warning", "ocr_setup.start_unanswered", "ocr_setup_unanswered"]]);
    // The failed model started again: its new wait keeps waiting for the other start's answer, and
    // turns nothing on before it, even with every model here; the answer found missing ends it.
    const rebuilt = await fixture(context);
    rebuilt.show();
    await rebuilt.start("korean", accepted("korean", "k1"));
    let late!: (reply: IpcReply) => void;
    rebuilt.models()?.onStart("base", new Promise<IpcReply>(resolve => { late = resolve; }));
    rebuilt.state.readiness = { required_models: ["base", "korean"], missing_models: ["korean"] };
    rebuilt.state.jobs = { korean: { job_id: "k1", phase: "failed" } };
    rebuilt.render(); rebuilt.render();
    assert.deepEqual(rebuilt.waiting(), [{ id: "base", job: null, answering: true }, { id: "korean", job: null, ended: true }]);
    await rebuilt.start("korean", accepted("korean", "k2", "12"));
    assert.deepEqual(rebuilt.waiting(), [{ id: "korean", job: "k2", observed: "12" }, { id: "base", job: null, answering: true }]);
    rebuilt.state.jobs = { korean: { job_id: "k2", phase: "ready" } };
    rebuilt.state.readiness = { required_models: ["base", "korean"], missing_models: [] };
    rebuilt.render(); rebuilt.render();
    assert.equal(rebuilt.events.some(event => event[0] === "chat reading"), false, "the other start's answer is still to come");
    late({ ok: false, reason: "unconfirmed" });
    await settled();
    rebuilt.render();
    assert.equal(rebuilt.waiting(), null);
    rebuilt.state.jobs = { korean: { job_id: "k2", phase: "ready" } };
    rebuilt.state.readiness = { required_models: ["base", "korean"], missing_models: [] };
    rebuilt.render(); rebuilt.render();
    assert.equal(rebuilt.events.some(event => event[0] === "chat reading"), false);
});

test("a wait a failed download ended goes once the start it kept gets its answer, and turns nothing on", async context => {
    const s = await fixture(context);
    s.show();
    await s.start("base", accepted("base", "1"));
    let answer!: (reply: IpcReply) => void;
    s.models()?.onStart("korean", new Promise<IpcReply>(resolve => { answer = resolve; }));
    s.state.jobs = { base: { job_id: "1", phase: "failed" } };
    s.render(); s.render();
    assert.deepEqual(s.waiting(), [{ id: "korean", job: null, answering: true }, { id: "base", job: null, ended: true }]);
    answer({ ok: true, endpoint: "/run/start_model_download", status: 200, result: { observation_id: "12", jobs: { korean: { job_id: "2", phase: "queued" } } } });
    await settled();
    s.state.jobs = { base: { job_id: "1", phase: "failed" }, korean: { job_id: "2", phase: "ready" } };
    s.state.readiness = { required_models: ["base", "korean"], missing_models: [] };
    s.render(); s.render();
    assert.equal(s.waiting(), null);
    assert.equal(s.events.some(event => event[0] === "chat reading" || event[0] === "warning"), false);
});

test("a model started again waits for the answer of its earlier start before chat reading turns on", async context => {
    const later = async (first: IpcReply) => {
        const s = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
        s.show();
        let answer!: (reply: IpcReply) => void;
        s.models()?.onStart("base", new Promise<IpcReply>(resolve => { answer = resolve; }));
        // Started again before the first answer came: its wait takes the first one's place.
        await s.start("base", accepted("base", "b2", "11"));
        s.state.jobs = { base: { job_id: "b2", phase: "ready" } };
        s.state.readiness = { required_models: ["base"], missing_models: [] };
        s.render(); s.render();
        assert.equal(s.events.some(event => event[0] === "chat reading"), false, "the first start's answer is still to come");
        answer(first);
        await settled();
        s.render(); s.render();
        return s;
    };
    // The first answer names a job (one the second start took over): the wait arrives then.
    const goes = await later({ ok: true, endpoint: "/run/start_model_download", status: 200, result: { observation_id: "10", jobs: { base: { job_id: "b1", phase: "queued" } } } });
    assert.deepEqual(goes.events.filter(event => event[0] === "chat reading"), [["chat reading", true]]);
    // The first answer never came: nothing turns on, and the notice says how to go on.
    const stops = await later({ ok: false, reason: "unconfirmed" });
    assert.equal(stops.events.some(event => event[0] === "chat reading"), false);
    assert.deepEqual(stops.events.filter(event => event[0] === "warning"), [["warning", "ocr_setup.start_unanswered", "ocr_setup_unanswered"]]);
});

test("a start that could not be sent at all ends the wait, and holds nothing back", async context => {
    const s = await fixture(context, { required_models: ["base"], missing_models: ["base"] });
    s.show();
    s.models()?.onStart("base", Promise.reject(new Error("no bridge")));
    await settled();
    s.render();
    assert.deepEqual([s.waiting(), s.setup().outstanding], [null, 0]);
    assert.equal(s.events.some(event => event[0] === "warning" || event[0] === "chat reading"), false);
});
