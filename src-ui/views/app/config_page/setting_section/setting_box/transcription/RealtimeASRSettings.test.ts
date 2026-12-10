import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, find, findIn, nodesIn, isRecord, stubGlobals, componentName } from "../../../../../../logics/test/hookHarness.ts";
import * as realtimeSource from "../../../../../../logics/transcription/realtimeSourceInUse.ts";
import { rebaseDraft } from "../../../../../../logics/voice/draftRebase.ts";
import { requestClock } from "../../../../../../logics/test/featureAnswers.ts";
import type { WriteOptions } from "../../../../../../logics/common/ipcClient.ts";
import * as vocabularyTerms from "../../../../../../logics/transcription/vocabularyTerms.ts";
import type { RealtimeAsrSettings } from "../../../../../../logics/transcription/useRealtimeASR.ts";
import * as recognitionFix from "../../../../../../logics/transcription/recognitionFix.ts";
import { readLocale, textAt } from "../../../../../../logics/test/locales.ts";

// The settings the page writes, read back as far as the tests read them: a source for each input,
// and the vocabulary's terms when it is there.
const isSettings = (value: unknown): value is RealtimeAsrSettings => isRecord(value) && isRecord(value.mic) && isRecord(value.speaker)
    && (value.vocabulary === undefined || (isRecord(value.vocabulary) && Array.isArray(value.vocabulary.terms)));

// The realtime ASR hook, as far as the page reads it in these tests.
interface Asr {
    settings: RealtimeAsrSettings;
    state: Record<string, unknown>;
    endpoints: Record<string, unknown>;
    models: Record<string, unknown>;
    error: string | null;
    builtinVocabulary: readonly string[] | null;
    send: (endpoint: string, data?: unknown, write?: WriteOptions) => unknown;
    updateError: (error: string | null) => void;
}
interface Listener {
    type: string;
    fn: (event: unknown) => void;
    capture: boolean;
}
type Reply = (answer: { status: number; result: unknown }) => void;

// hints: whether the page keeps descriptions out of sight (#614). part: the captions' form in
// 「詳細設定」, or the server choice first in the page's speech.cpp part (AsrServer, #1266), which
// edits the same settings and holds the address.
// models: the recognition models on the PC and the speech servers' settings, for Listening's model
// (#1242, #1298); none by default.
interface Models {
    catalog: unknown;
    downloaded: Record<string, Record<string, string>>;
    asr: { model: string; listening_model: string };
}
async function fixture(context: TestContext, { hints = false, part = "captions", models }: { hints?: boolean; part?: "captions" | "server"; models?: Models } = {}) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), calls: [string, unknown][] = [], listeners: Listener[] = [], responses: Reply[] = [];
    // What each save makes of the settings saved when it is sent, as the core merges a change
    // (AR-07): an object field in both takes the change's fields, any other field the change's
    // value, and a null takes the default, which the settings leave out (a source's device stays,
    // as null).
    const stored: [string, RealtimeAsrSettings][] = [];
    const merged = (saved: unknown, change: unknown, depth = 1): unknown => {
        if (!isRecord(change) || Array.isArray(change) || !isRecord(saved)) return change;
        const value: Record<string, unknown> = { ...saved };
        for (const [key, field] of Object.entries(change)) {
            if (field === null && key !== "endpoint") delete value[key];
            else value[key] = depth > 0 && isRecord(value[key]) ? merged(value[key], field, depth - 1) : field;
        }
        return value;
    };
    const window = {
        addEventListener(type: string, fn: Listener["fn"], options?: { capture?: boolean }) { listeners.push({ type, fn, capture: !!options?.capture }); },
        removeEventListener(type: string, fn: Listener["fn"]) { const i = listeners.findIndex(row => row.type === type && row.fn === fn); if (i >= 0) listeners.splice(i, 1); },
        dispatch(type: string, event: unknown) { [...listeners].sort((a, b) => Number(b.capture) - Number(a.capture))
            .filter(row => row.type === type).forEach(row => { row.fn(event); }); },
    };
    stubGlobals(context, { window });
    runtime.api.useSyncExternalStore = (_, snapshot) => snapshot();
    const draftHooks = await loadModule(new URL("../../../../../../logics/voice/useSettingsDraft.tsx", import.meta.url), runtime, {
        "./draftRebase": { rebaseDraft }, 
    });
    const asr: Asr = {
        settings: { server: "external", base_url: "http://localhost:8080", model: "asr-model",
            mic: { endpoint: null, follow_default: true, language: "ja" },
            speaker: { endpoint: null, follow_default: true, language: "ja" },
            vocabulary: { builtin: true, terms: [] } },
        state: {}, endpoints: {}, models: {}, error: null, builtinVocabulary: null,
        // A save's request keeps the clock the tracker would (requestClock): its wait runs out unless
        // the test answers first.
        send: (endpoint, data, write) => {
            calls.push([endpoint, data]);
            if (!endpoint.startsWith("/set/")) return true;
            const value = merged(asr.settings, data);
            assert.ok(isSettings(value), endpoint);
            stored.push([endpoint, value]);
            const clock = requestClock(write);
            return new Promise(resolve => responses.push(answer => { clock.end(); resolve(answer); }));
        },
        updateError: error => { asr.error = error; },
    };
    const speech = { settings: models && { profiles: { asr: models.asr } }, state: {}, send: () => {} };
    const { RealtimeASRSettings } = await loadModule<typeof import("./RealtimeASRSettings.tsx")>(new URL("./RealtimeASRSettings.tsx", import.meta.url), runtime, { "../_components/field_problem/FieldProblem": { FieldProblem: "field-problem" },
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: "ja" } }) },
        "../../../../../../logics/common/languageNames.ts": { createLanguageNames: () => ({ fromCode: (code: string) => code }) },
        "../../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => asr },
        "../../../../../../logics/transcription/realtimeSourceInUse": realtimeSource,
        "../../../../../../logics/transcription/recognitionFix": recognitionFix,
        "../../../../../../logics/voice/useSpeechServers": { useSpeechServers: () => speech },
        // Listening's own model (#1242): no model on the PC unless given; listeningModel.test.ts covers the choice.
        "../../../../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ catalog: models?.catalog ?? null,
            state: { jobs: {}, downloaded: models?.downloaded ?? {} }, send: () => true }) },
        "../../../../../../logics/transcription/listeningModel": await import("../../../../../../logics/transcription/listeningModel.ts"),
        "../../../../../../logics/voice/modelCatalog": { familyLabel: (entry: { name?: string }) => entry.name },
        "../../../../../../logics/voice/useSettingsDraft": draftHooks,
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/description/Description": { Description: "description" },
        "../_components/form_row/FormRow": { FormRow: "form-row" },
        "../_components/section_label_component/SectionLabelComponent": { SectionLabelComponent: "section-label" },
        "../_components/hint/Hint": { Hint: "hint", useHintDescriptions: () => hints },
        "../_components/hint/HintCheck": { HintCheck: "hint-check" },
        "./VocabularyFiles.tsx": { VocabularyFiles: "vocabulary-files" },
        "./VocabularyList.tsx": { VocabularyList: "vocabulary-list" },
        "../../../../../../logics/transcription/vocabularyTerms.ts": vocabularyTerms,
    });
    const { AsrServer } = await loadModule<typeof import("./AsrServer.tsx")>(new URL("./AsrServer.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: "ja" } }) },
        "../../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => asr },
        "../../../../../../logics/transcription/realtimeSourceInUse": realtimeSource,
        "../../../../../../logics/voice/useSettingsDraft": draftHooks,
        "../_components/form_row/FormRow": { FormRow: "form-row" },
        "../_components/hint/HintCheck": { HintCheck: "hint-check" },
        "../_components/field_problem/FieldProblem": { FieldProblem: "field-problem" },
    });
    const component = part === "server" ? AsrServer : RealtimeASRSettings;
    // The first drawing makes the draft; the server part draws nothing before it.
    const render = () => {
        runtime.render(component);
        const tree = runtime.render(component);
        assert.ok(tree);
        return tree;
    };
    const field = (label: string) => findIn(render(), node => node.type === "input" && node.props["aria-label"] === label).props;
    const changeURL = () => { field("realtime.url").onChange({ target: { value: "http://localhost:9090" } }); render(); };
    // #1111: the form saves when focus leaves it, on Enter in the address, and a choice at once.
    const form = () => findIn(render(), node => node.type === "form").props;
    const leave = () => { form().onBlur({ relatedTarget: null }); render(); };
    // The page writes nothing but its settings: what each save made of them, and the change it sent.
    const writes = () => stored;
    const patches = () => calls.filter(([endpoint]) => endpoint.startsWith("/set/")).map(([, value]) => value);
    const reply = () => {
        const respond = responses.shift();
        assert.ok(respond);
        return respond;
    };
    const acknowledge = async (value: RealtimeAsrSettings) => {
        asr.settings = value;
        reply()({ status: 200, result: value });
        for (let i = 0; i < 10; i++) await Promise.resolve();
        render();
    };
    // The backend refuses a write with its error code and a non-200 reply to that write.
    const refuse = async (code: string) => {
        asr.error = code;
        reply()({ status: 400, result: { error_code: code } });
        for (let i = 0; i < 10; i++) await Promise.resolve();
        render();
    };
    context.onTestFinished(() => { runtime.unmount(); });
    render();
    return { runtime, asr, render, field, changeURL, form, leave, writes, patches, acknowledge, refuse, window, listeners, calls };
}

// #792: the page asks for the built-in terms and hands them, with the dictionary, to one list where
// terms are added, changed and taken out. A change from the list goes to the draft and the save bar.
test("the dictionary is one list, with the built-in terms the page asked for", async context => {
    const s = await fixture(context);
    assert.ok(s.calls.some(([endpoint]) => endpoint === "/get/data/builtin_vocabulary"), "the page asks for the built-in terms");
    const list = () => findIn(s.render(), node => node.type === "vocabulary-list");
    assert.equal(list().props.builtin, null, "the list draws the user's terms until the core answers");
    s.asr.builtinVocabulary = ["VRChat=ブイアールチャット,ブイチャ", "Quest=クエスト"];
    s.asr.settings = { ...s.asr.settings, vocabulary: { builtin: true, terms: ["猫丸", "Quest=くえすと"], removed: ["VRChat"] } };
    s.runtime.remount();
    assert.deepEqual(list().props.builtin, s.asr.builtinVocabulary);
    assert.deepEqual(list().props.vocabulary, { builtin: true, terms: ["猫丸", "Quest=くえすと"], removed: ["VRChat"] });
    // No second place to add a term: the list is the one.
    assert.equal(find(s.render(), node => node.type === "button" && node.props.children === "realtime.vocabulary_add"), null);
    list().props.onVocabulary({ builtin: true, terms: ["猫丸"] });
    s.render();
    // A change from the list saves at once (#1111, decided 3); the form is not in the save bar.
    assert.deepEqual(s.writes().map(([, value]) => value.vocabulary), [{ builtin: true, terms: ["猫丸"] }]);
    // The form's listeners go while the window stub is still there.
    s.runtime.unmount();
});

test("the server's address saves by itself when focus leaves the form, not while it moves inside", async context => {
    const s = await fixture(context, { part: "server" });
    s.changeURL();
    assert.deepEqual(s.writes(), [], "typing never submits");
    // Focus moving from the address to another field of the form saves nothing yet.
    s.form().ref({ contains: () => true });
    s.form().onBlur({ relatedTarget: {} }); s.render();
    assert.deepEqual(s.writes(), []);
    s.leave();
    assert.deepEqual(s.writes().map(([, value]) => value.base_url), ["http://localhost:9090"]);
    // Only the address goes: the core keeps the rest as saved (AR-07).
    assert.deepEqual(s.patches(), [{ base_url: "http://localhost:9090" }]);
    s.runtime.unmount();
    assert.equal(s.listeners.length, 0);
});

test("a dictionary file read in saves at once, as a term added in the list does", async context => {
    // #792: the file part hands the dictionary it read to the form, which saves it at once (#1111).
    // It writes out the dictionary the page shows, through the page's own requests.
    const s = await fixture(context);
    let tree = s.render();
    const files = findIn(tree, node => node.type === "vocabulary-files");
    assert.deepEqual(files.props.vocabulary, { builtin: true, terms: [] });
    assert.equal(files.props.send, s.asr.send);
    files.props.onVocabulary({ builtin: true, terms: ["VRChat=ブイアールチャット", "Midnight Rooftop"] });
    tree = s.render();
    assert.deepEqual(findIn(tree, node => node.type === "vocabulary-files").props.vocabulary.terms, ["VRChat=ブイアールチャット", "Midnight Rooftop"]);
    assert.deepEqual(s.writes().map(([, value]) => value.vocabulary?.terms), [["VRChat=ブイアールチャット", "Midnight Rooftop"]]);
    await s.acknowledge(s.writes()[0][1]);
    // A term added in the list joins the same terms.
    const list = findIn(s.render(), node => node.type === "vocabulary-list");
    assert.deepEqual(list.props.vocabulary.terms, ["VRChat=ブイアールチャット", "Midnight Rooftop"]);
    list.props.onVocabulary({ ...list.props.vocabulary, terms: [...list.props.vocabulary.terms, "猫丸=ねこまる"] });
    assert.deepEqual(findIn(s.render(), node => node.type === "vocabulary-files").props.vocabulary.terms,
        ["VRChat=ブイアールチャット", "Midnight Rooftop", "猫丸=ねこまる"]);
    assert.equal(s.writes().length, 2);
    // No bulk add and no copy of the terms remain.
    assert.equal(find(s.render(), node => node.type === "textarea"), null);
    // The form's listeners go while the window stub is still there.
    s.runtime.unmount();
});

test("leaving the page with an edit asks nothing first, and Escape puts the saved address back", async context => {
    // #1111, decided 4: an edit not saved yet goes with the page.
    const s = await fixture(context, { part: "server" });
    s.changeURL();
    for (const type of ["vrct:settings-leave", "beforeunload"]) {
        const event = { defaultPrevented: false, detail: { proceed() {} }, preventDefault() { this.defaultPrevented = true; } };
        s.window.dispatch(type, event);
        assert.equal(event.defaultPrevented, false, type);
    }
    assert.equal(find(s.render(), node => node.type === "dialog"), null);
    s.form().onKeyDown({ key: "Escape", target: { tagName: "INPUT", type: "text" }, preventDefault() {} }); s.render();
    assert.equal(s.field("realtime.url").value, "http://localhost:8080");
    assert.deepEqual(s.writes(), []);
});

for (const method of ["Enter", "leaving", "submitting"]) {
    test(`${method} saves the address once and waits for its answer without starting audio`, async context => {
        const s = await fixture(context, { part: "server" });
        s.changeURL();
        const save = () => {
            if (method === "Enter") s.field("realtime.url").onKeyDown({ key: "Enter", preventDefault() {} });
            else if (method === "submitting") s.form().onSubmit({ preventDefault() {} });
            else s.leave();
            s.render();
        };
        save();
        assert.equal(s.field("realtime.url").readOnly, true);
        // No Save button: the form saves by itself.
        assert.equal(find(s.render(), node => node.type === "button" && node.props.type === "submit"), null);
        save();
        assert.equal(s.writes().length, 1);
        assert.equal(s.writes()[0][0], "/set/data/realtime_asr_settings");
        assert.equal(s.writes()[0][1].base_url, "http://localhost:9090");
        await s.acknowledge(s.writes()[0][1]);
        assert.equal(s.field("realtime.url").readOnly, false);
        assert.equal(s.writes().length, 1, "the save asked for while one waited had nothing left to save");
        assert.ok(!s.calls.some(([endpoint]) => endpoint.startsWith("/run/")));
    });
}

test("keys that type in the address save nothing, and submitting the form keeps the page where it is", async context => {
    const s = await fixture(context, { part: "server" });
    s.changeURL();
    let prevented = 0;
    for (const key of ["a", "Tab", "ArrowLeft"]) s.field("realtime.url").onKeyDown({ key, preventDefault: () => { prevented++; } });
    s.render();
    assert.deepEqual([s.writes(), prevented], [[], 0]);
    assert.equal(s.field("realtime.url").value, "http://localhost:9090");
    s.form().onSubmit({ preventDefault: () => { prevented++; } });
    s.render();
    assert.equal(prevented, 1, "the browser does not send the form away");
    assert.deepEqual(s.writes().map(([, value]) => value.base_url), ["http://localhost:9090"]);
});

test("canonical vocabulary acknowledgement enables realtime Start", async context => {
    const s = await fixture(context);
    s.asr.state = { mic: { requested: false }, speaker: { requested: false } };
    s.asr.models = { server: "external", configured_url: s.asr.settings.base_url, base_url: s.asr.settings.base_url,
        models: [{ id: "asr-model", languages: ["ja"] }] };
    findIn(s.render(), node => node.type === "vocabulary-list").props.onVocabulary({ builtin: true, terms: ["VRChat=ブイアールチャット"] });
    s.render();
    const sent = s.writes()[0][1];
    await s.acknowledge({ ...sent, vocabulary: { ...sent.vocabulary, terms: ["VRChat=ブイアールチャット"] } });
    assert.equal(s.render().props["data-unsaved"], undefined);
    assert.equal(findIn(s.render(), node => node.type === "button" && node.props.children === "realtime.start_mic").props.disabled, false);
    vi.advanceTimersByTime(5000); s.render();
    assert.equal(s.asr.error, null);
});

test("rejected and unconfirmed saves keep edits visible and say so under the form; refresh does not erase them", async context => {
    const s = await fixture(context, { part: "server" });
    s.changeURL();
    s.asr.settings = { ...s.asr.settings, model: "refreshed-model" };
    s.render();
    assert.equal(s.field("realtime.url").value, "http://localhost:9090");
    s.leave();
    await s.refuse("invalid_settings");
    assert.equal(s.field("realtime.url").value, "http://localhost:9090");
    assert.equal(s.field("realtime.url").readOnly, false);
    const problem = () => find(s.render(), node => node.type === "field-problem");
    assert.ok(problem(), "the refusal is said under the form");
    assert.equal(find(s.render(), node => componentName(node) === "Failure"), null, "and not again below it");
    s.leave();
    vi.advanceTimersByTime(5000);
    s.render();
    assert.equal(s.asr.error, "save_unconfirmed");
    assert.equal(s.writes().length, 2);
});

const silenceSelect = (tree: unknown) => findIn(tree, node => node.type === "select" && node.props["aria-label"] === "realtime.silence");
const optionValues = (node: unknown): unknown[] => nodesIn(node).filter(child => child.type === "option").map(child => child.props.value);

test("the silence that ends an utterance is saved when chosen and left out for the default", async context => {
    const s = await fixture(context);
    const select = () => silenceSelect(s.render()).props;
    assert.equal(select().value, "", "the default by default");
    // The default (0.4 s) comes first; the default before, 0.5 s, can still be chosen.
    assert.deepEqual(optionValues(silenceSelect(s.render())), ["", 300, 500, 700, 1000]);
    // A choice saves at once (#1111, decided 3).
    select().onChange({ target: { value: "300" } });
    assert.equal(select().value, 300);
    assert.equal(s.writes()[0][1].silence_duration_ms, 300);
    await s.acknowledge(s.writes()[0][1]);
    // Back to the default: the field goes, as the backend leaves it out.
    select().onChange({ target: { value: "" } });
    s.render();
    assert.equal("silence_duration_ms" in s.writes()[1][1], false);
    // The default goes as null: a field left out of the change would keep the saved silence.
    assert.deepEqual(s.patches(), [{ silence_duration_ms: 300 }, { silence_duration_ms: null }]);
    await s.acknowledge(s.writes()[1][1]);
    assert.equal(select().value, "");
    assert.equal(s.writes().length, 2);
});

// #1111: the captions' form says a refusal of its own save under it, in the setting's words, and
// keeps the choice to be put right; the form's error is not said again below it.
test("a refused choice in the captions' form is said under it once, and goes with the next save that is taken", async context => {
    const s = await fixture(context);
    silenceSelect(s.render()).props.onChange({ target: { value: "300" } });
    s.render();
    await s.refuse("invalid_settings");
    const problem = findIn(s.render(), node => node.type === "field-problem", "the refusal").props;
    assert.deepEqual([problem.id, problem.text], ["realtime_asr_problem", ["backend_errors.invalid_settings", "config_page.auto_save.save_failed"]]);
    assert.equal(find(s.render(), node => componentName(node) === "Failure"), null, "not said again below the form");
    assert.equal(silenceSelect(s.render()).props.value, 300, "the choice stays");
    silenceSelect(s.render()).props.onChange({ target: { value: "500" } });
    s.render();
    const last = s.writes().at(-1);
    assert.ok(last);
    assert.equal(last[1].silence_duration_ms, 500);
    await s.acknowledge(last[1]);
    assert.equal(find(s.render(), node => node.type === "field-problem"), null);
    assert.equal(find(s.render(), node => componentName(node) === "Failure"), null);
});

const thresholdSelect = (tree: unknown) => findIn(tree, node => node.type === "select" && node.props["aria-label"] === "realtime.vad_threshold");

test("the speech detection threshold is saved when chosen and left out for the server's own", async context => {
    // #392: none chosen sends none; a chosen one is saved as a number.
    const s = await fixture(context);
    const select = () => thresholdSelect(s.render()).props;
    assert.equal(select().value, "", "the server's own by default");
    assert.deepEqual(optionValues(thresholdSelect(s.render())), ["", 0.2, 0.3, 0.4, 0.5, 0.6, 0.7]);
    select().onChange({ target: { value: "0.3" } });
    assert.equal(select().value, 0.3);
    assert.equal(s.writes()[0][1].vad_threshold, 0.3);
    await s.acknowledge(s.writes()[0][1]);
    select().onChange({ target: { value: "" } });
    s.render();
    assert.equal("vad_threshold" in s.writes()[1][1], false);
    assert.deepEqual(s.patches(), [{ vad_threshold: 0.3 }, { vad_threshold: null }]);
    await s.acknowledge(s.writes()[1][1]);
    assert.equal(select().value, "");
});

test("a silence saved before the default became 0.4 s stays chosen", async context => {
    // 0.4 s was a choice of its own before it became the default: a saved 400 stays saved and
    // shows as itself, so the setting does not move when the default changes again.
    const s = await fixture(context);
    s.asr.settings = { ...s.asr.settings, silence_duration_ms: 400 };
    s.render();
    const select = silenceSelect(s.render());
    assert.equal(select.props.value, 400);
    assert.deepEqual(optionValues(select), ["", 400, 300, 500, 700, 1000]);
    assert.equal(s.render().props["data-unsaved"], undefined);
    assert.deepEqual(s.writes(), []);
});

// #614: on the speech recognition page the captions' words are hints: what they are is the
// heading's, a field's its label's. What to do before Start and the states stay in sight.
for (const hints of [false, true]) test(`${hints ? "hints" : "no hints"}: the captions' descriptions follow the page`, async context => {
    const s = await fixture(context, { hints });
    s.asr.settings = { ...s.asr.settings, server: "bundled" };
    const tree = s.render();
    const heading = findIn(tree, node => node.type === "section-label");
    assert.equal(heading.props.sub, true);
    assert.equal(heading.props.desc, "realtime.scope");
    const row = (label: string) => findIn(tree, node => node.type === "form-row" && node.props.label === label).props;
    // The ASR model is an external server's: not shown for the bundled one (#1308 ★4).
    assert.equal(find(tree, node => node.type === "form-row" && node.props.label === "realtime.model"), null);
    assert.equal(row("realtime.silence").description, "realtime.silence_help");
    // Following the Device page, the default (#1510), says what that does; the game audio says which
    // output to pick.
    assert.equal(row("realtime.mic_input").description, "realtime.follow_devices_help_mic");
    assert.equal(row("realtime.speaker_input").description, "realtime.speaker_help\nrealtime.follow_devices_help_speaker");
    // The server and whether a main switch starts it are chosen in the page's speech.cpp part (#1266).
    assert.equal(find(tree, node => node.type === "hint-check"), null);
    const descriptions: unknown[] = [];
    find(tree, node => { if (node.type === "description") descriptions.push(node.props.text); return false; });
    // Saving before Start is what the disabled Start waits for: it stays in sight.
    assert.deepEqual(descriptions, hints ? ["realtime.save_help"] : ["realtime.vocabulary_help", "realtime.save_help"]);
    const legend = find(tree, node => node.type === "legend" && JSON.stringify(node.props.children).includes("realtime.vocabulary\""));
    const mark = find(legend, node => node.type === "hint");
    assert.equal(Boolean(mark), hints);
    if (hints) {
        assert.ok(mark);
        assert.deepEqual([mark.props.text, mark.props.focusable], ["realtime.vocabulary_help", true]);
    }
});

// #1298: on the bundled server, each input's languages are those of the model it uses, as the
// catalog lists them (Mic input's too, decided on 2026-11-28): there while the server is stopped and
// the listed models are none, with "auto" for a model that tells the language. Listening's is its own
// model, or Mic input's when it shares it.
test("each input's languages come from the model it uses while the server is stopped", async context => {
    const row = (id: string, languages: string[], detects: boolean) =>
        ({ id, target: "asr", name: id, speech: { name: id, label: id, type: "q8_0", default: true, languages, detects } });
    const catalog = { catalog_version: "v7", models: [row("reazon-q8", ["ja"], false), row("qwen-q8", ["ja", "en"], true)] };
    const downloaded = { "reazon-q8": { model: "/m/reazon.gguf" }, "qwen-q8": { model: "/m/qwen.gguf" } };
    const languagesOf = async (asr: Models["asr"], server = "bundled") => {
        const s = await fixture(context, { models: { catalog, downloaded, asr } });
        s.asr.settings = { ...s.asr.settings, server };
        const tree = s.render();
        const options = (source: string) => nodesIn(findIn(tree, node => node.type === "select" && node.props["aria-label"] === `realtime.${source}_language`))
            .filter(node => node.type === "option").map(node => node.props.value);
        return { mic: options("mic"), speaker: options("speaker") };
    };
    // One model for both.
    assert.deepEqual(await languagesOf({ model: "/m/qwen.gguf", listening_model: "" }), { mic: ["auto", "ja", "en"], speaker: ["auto", "ja", "en"] });
    // Listening's own, beside Mic input's that cannot tell the language: no "auto" for Mic input,
    // whose saved language is still shown.
    assert.deepEqual(await languagesOf({ model: "/m/reazon.gguf", listening_model: "/m/qwen.gguf" }), { mic: ["ja"], speaker: ["auto", "ja", "en"] });
    assert.deepEqual(await languagesOf({ model: "/m/reazon.gguf", listening_model: "" }), { mic: ["ja"], speaker: ["ja"] });
    // A server of one's own lists its models itself: nothing comes from the catalog (none listed here).
    assert.deepEqual(await languagesOf({ model: "/m/qwen.gguf", listening_model: "" }, "external"), { mic: ["ja"], speaker: ["ja"] });
});

// #1299: since #1242 Listening may have a model of its own. The texts on which model the inputs use
// lead to the row where it is chosen, in both languages, instead of saying one model serves both.
test("the texts on the inputs' model lead to Listening's model, in both languages", () => {
    for (const language of ["en", "ja"]) {
        const locale = readLocale(language);
        const row = textAt(locale, "realtime.listening_model");
        for (const key of ["realtime.auto_help", "model_downloads.asr_choice"]) assert.ok(textAt(locale, key).includes(row), `${language} ${key}`);
    }
});
