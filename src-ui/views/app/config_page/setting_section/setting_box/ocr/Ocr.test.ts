import assert from "node:assert/strict";
import { test } from "vitest";
import { drawWith, findIn, hooks, loadModule } from "../../../../../../logics/test/hookHarness.ts";
import type { HookRuntime, TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import * as ocrReadiness from "../../../../../../logics/configs/ocrReadiness.ts";
import * as languageNames from "../../../../../../logics/common/languageNames.ts";

const MODEL = "vrct-vox-chatbox-detector";
const STATES = ["on", "ready", "restart", "paused", "off", "missing"].map(state => `config_page.ocr.detector.status_${state}`);
const readiness = (installed: boolean) => ({ engine: true, detector_model: MODEL, detector_installed: installed, detector_enabled: true,
    runtime: { active: false, state: "stopped" } });

// #912: the chatbox detector's part has one size from the page's opening on: before the readiness
// arrives it is drawn as it will be (its switch as saved, unavailable), its line keeps the lines of
// its longest state, and its model's bar stays once the model is on the PC.
test("the chatbox detector's part keeps one size before and after the readiness arrives", async () => {
    const runtime = hooks();
    let answer: object | null = null, startup: object | null = null;
    let saved = true;
    const toggleOcrChatboxFilter = () => undefined;
    const { OcrChatboxDetector_Box, Main_Container, Ocr } = await loadModule<typeof import("./Ocr.tsx")>(new URL("./Ocr.tsx", import.meta.url), runtime, {
        "../../../../../../logics/common/languageNames.ts": { createLanguageNames: () => ({ language: (id: string) => id }) },
        "@logics_configs": {
            useOcr: () => ({ currentOcrReadiness: { state: "ok", data: answer }, currentOcrModelReadiness: { state: "ok", data: startup },
                getOcrReadiness: () => undefined, currentOcrSourceLanguage: { state: "ok", data: "Japanese" }, currentOcrWindowTitle: { state: "ok", data: "VRChat" },
                currentOcrCaptureStatus: { state: "ok", data: null }, currentOcrUseChatboxDetector: { state: "ok", data: saved },
                toggleOcrUseChatboxDetector: () => undefined,
                currentOcrChatboxFilter: { state: "ok", data: true }, toggleOcrChatboxFilter,
                currentOcrPollIntervalMs: { state: "ok", data: 1000 }, currentOcrMinConfidence: { state: "ok", data: 0.5 } }),
            useSaveButtonLogic: () => ({}),
        },
        "../../../../../../logics/configs/ocrReadiness": ocrReadiness,
        "../_templates/Templates": { SwitchContainer: "switch", DropdownMenuContainer: "dropdown", EntryWithSaveButtonContainer: "entry", SliderContainer: "slider" },
        "../_components": { SectionLabelComponent: "label" },
        "./OcrRegions": { OcrRegions: "regions" },
        "./OcrModels": { OcrModels: "models" },
        "../../../../../../logics/ocr/useOcrSetup": { OCR_MODELS_SETTING_ID: "ocr_models" },
        "./OcrStatus": { OcrStatus: "status" },
        "./OcrSharedWindow": { OcrSharedWindow: "shared-window" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
    });
    const part = (value: object | null) => {
        answer = value;
        const tree = runtime.render(OcrChatboxDetector_Box, {});
        const pick = (type: string) => findIn(tree, (node: TreeNode) => node.type === type, type).props;
        const { variable, is_available, toggleFunction } = pick("switch");
        const { current, words, align } = pick("stable-words");
        const { ids, missing, checking, required } = pick("models");
        // The detector is optional: its part stays folded while its model is missing (#1230).
        assert.equal(required, undefined);
        return { checked: variable.data, is_available, toggles: !!toggleFunction, current, words, align, ids, missing, checking };
    };
    const line = { words: STATES, align: "start" };
    assert.deepEqual(part(null), { checked: true, is_available: false, toggles: false, current: "config_page.ocr.readiness.checking", ...line,
        ids: [], missing: [], checking: true });
    // Until the answer, the switch says what was saved: on above, off here.
    saved = false;
    assert.equal(part(null).checked, false);
    saved = true;
    assert.deepEqual(part(readiness(false)), { checked: false, is_available: false, toggles: false, current: "config_page.ocr.detector.status_missing", ...line,
        ids: [MODEL], missing: [MODEL], checking: false });
    assert.deepEqual(part(readiness(true)), { checked: true, is_available: true, toggles: true, current: "config_page.ocr.detector.status_ready", ...line,
        ids: [MODEL], missing: [], checking: false });
    // The start-up answer already says whether the model is on the PC: the part is drawn as it is.
    answer = null;
    startup = { required_models: [], missing_models: [], detector_model: MODEL, detector_installed: true, detector_enabled: true };
    assert.deepEqual(part(null), { checked: true, is_available: true, toggles: true, current: "config_page.ocr.detector.status_ready", ...line,
        ids: [MODEL], missing: [], checking: false });
    startup = null;
    // The models' part takes the models from the start-up answer until the page's own one comes,
    // so its cards are there from the start; with neither, it says it is checking.
    const models = () => {
        const { ids, missing, checking, required } = findIn(runtime.render(Main_Container, {}), (node: TreeNode) => node.type === "models", "models").props;
        // The language's models are what chat reading needs: their part opens while one is missing (#1230).
        assert.equal(required, true);
        return { ids, missing, checking };
    };
    assert.deepEqual(models(), { ids: [], missing: [], checking: true });
    startup = { required_models: ["ppocrv6-small"], missing_models: ["ppocrv6-small"] };
    assert.deepEqual(models(), { ids: ["ppocrv6-small"], missing: ["ppocrv6-small"], checking: false });
    answer = { required_models: ["ppocrv6-small"], missing_models: [] };
    assert.deepEqual(models(), { ids: ["ppocrv6-small"], missing: [], checking: false });
    startup = null;
    // The chatbox filter is a switch of its own row, after the detector's part (K-02).
    const named = (name: string) => (node: TreeNode) => typeof node.type === "function" && node.type.name === name;
    const detection = findIn(runtime.render(Ocr, {}), named("Detection_Container"));
    const filterPart = findIn(drawWith(runtime, detection), named("OcrChatboxFilter_Box"));
    const filter = findIn(drawWith(runtime, filterPart), (node: TreeNode) => node.type === "switch").props;
    assert.deepEqual([filter.setting_id, filter.label, filter.desc, filter.variable.data, filter.toggleFunction],
        ["ocr_chatbox_filter", "config_page.ocr.chatbox_filter.label", "config_page.ocr.chatbox_filter.desc", true, toggleOcrChatboxFilter]);
    // A core whose readiness names no detector has none to offer.
    answer = { engine: true };
    assert.equal(runtime.render(OcrChatboxDetector_Box, {}), null);
    runtime.unmount();
});

// #1111: the window name saves by itself, and an empty one is said under the field, not sent.
test("the window name saves by itself and refuses an empty name in words", async () => {
    const runtime = hooks();
    let options: { autoSave?: boolean; validate?: (value: string) => string | null } = {};
    const { OcrWindowTitle_Box } = await loadModule<typeof import("./Ocr.tsx")>(new URL("./Ocr.tsx", import.meta.url), runtime, {
        "../../../../../../logics/common/languageNames.ts": { createLanguageNames: () => ({ language: (id: string) => id }) },
        "@logics_configs": {
            useOcr: () => ({ currentOcrWindowTitle: { state: "ok", data: "VRChat" }, setOcrWindowTitle: () => undefined }),
            useSaveButtonLogic: (given: typeof options) => {
                options = given;
                return { variable: "VRChat", onChangeFunction: () => undefined, saveFunction: () => undefined, revert: () => "reverted", error: "problem" };
            },
        },
        "../../../../../../logics/configs/ocrReadiness": {},
        "../_templates/Templates": { SwitchContainer: "switch", DropdownMenuContainer: "dropdown", EntryWithSaveButtonContainer: "entry", SliderContainer: "slider" },
        "../_components": { SectionLabelComponent: "label" },
        "./OcrRegions": { OcrRegions: "regions" },
        "./OcrModels": { OcrModels: "models" },
        "../../../../../../logics/ocr/useOcrSetup": { OCR_MODELS_SETTING_ID: "ocr_models" },
        "./OcrStatus": { OcrStatus: "status" },
        "./OcrSharedWindow": { OcrSharedWindow: "shared-window" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
    });
    const entry = findIn(runtime.render(OcrWindowTitle_Box, {}), (node: TreeNode) => node.type === "entry", "entry").props;
    assert.equal(entry.error, "problem");
    assert.equal(entry.onRevert(), "reverted");
    assert.equal(options.validate?.("   "), "config_page.ocr.window_title.errors.empty");
    assert.equal(options.validate?.("VRChat Launcher"), null);
    runtime.unmount();
});

// The page's parts on a runtime of their own, with the real language names in the UI's language
// (Japanese here) and the OCR settings the test hands in.
async function ocrPage(runtime: HookRuntime, useOcr: () => Record<string, unknown>) {
    return loadModule<typeof import("./Ocr.tsx")>(new URL("./Ocr.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key, i18n: { language: "ja" } }) },
        "../../../../../../logics/common/languageNames.ts": languageNames,
        "@logics_configs": { useOcr, useSaveButtonLogic: () => ({}) },
        "../../../../../../logics/configs/ocrReadiness": ocrReadiness,
        "../_templates/Templates": { SwitchContainer: "switch", DropdownMenuContainer: "dropdown", EntryWithSaveButtonContainer: "entry", SliderContainer: "slider" },
        "../_components": { SectionLabelComponent: "label" },
        "./OcrRegions": { OcrRegions: "regions" },
        "./OcrModels": { OcrModels: "models" },
        "../../../../../../logics/ocr/useOcrSetup": { OCR_MODELS_SETTING_ID: "ocr_models" },
        "./OcrStatus": { OcrStatus: "status" },
        "./OcrSharedWindow": { OcrSharedWindow: "shared-window" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
    });
}
// What the main part reads besides the language, before the page's readiness arrives.
const mainSettings = { currentOcrReadiness: { state: "ok", data: null }, currentOcrModelReadiness: { state: "ok", data: null },
    currentOcrWindowTitle: { state: "ok", data: "VRChat" } };
const named = (name: string) => (node: TreeNode) => typeof node.type === "function" && node.type.name === name;

// The core offers the languages its automatic model does not read (languages.rs, OCR_SOURCE_LANGUAGES).
test("the OCR language list names each language in the UI's language, and a saved one it no longer offers", async context => {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    let saved = "Korean";
    const chosen: unknown[] = [];
    const { Main_Container } = await ocrPage(runtime, () => ({ ...mainSettings, getOcrReadiness: () => undefined,
        currentSelectableOcrSourceLanguageList: { state: "ok", data: { auto: "auto", Korean: "Korean", Thai: "Thai" } },
        currentOcrSourceLanguage: { state: "ok", data: saved }, setOcrSourceLanguage: (id: unknown) => chosen.push(id) }));
    const dropdown = () => {
        const box = findIn(runtime.render(Main_Container, {}), named("OcrSourceLanguage_Box"), "the language's row");
        return findIn(drawWith(runtime, box), (node: TreeNode) => node.type === "dropdown", "dropdown").props;
    };
    const offered = { auto: "config_page.ocr.source_language.auto", Korean: "韓国語", Thai: "タイ語" };
    let row = dropdown();
    assert.deepEqual([row.setting_id, row.selected_id, row.state, row.list], ["ocr_source_language", "Korean", "ok", offered]);
    row.selectFunction({ selected_id: "Thai" });
    assert.deepEqual(chosen, ["Thai"]);
    // An old config keeps a language the automatic model now reads: it is named, not shown raw.
    saved = "Japanese";
    row = dropdown();
    assert.deepEqual([row.selected_id, row.list], ["Japanese", { ...offered, Japanese: "日本語" }]);
});

test("the OCR language saved shows by its name before the list arrives", async context => {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const { Main_Container } = await ocrPage(runtime, () => ({ ...mainSettings, getOcrReadiness: () => undefined,
        currentSelectableOcrSourceLanguageList: { state: "pending", data: {} }, currentOcrSourceLanguage: { state: "pending", data: "auto" } }));
    const box = findIn(runtime.render(Main_Container, {}), named("OcrSourceLanguage_Box"), "the language's row");
    const row = findIn(drawWith(runtime, box), (node: TreeNode) => node.type === "dropdown", "dropdown").props;
    assert.deepEqual([row.selected_id, row.state, row.list], ["auto", "pending", { auto: "config_page.ocr.source_language.auto" }]);
});

// The models a language needs and whether VRChat is open change with the language and the window
// name: the page asks again when either changes, and not on every render.
test("the main part asks for the readiness again when the language or the window name changes", async context => {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const asked: string[] = [];
    let language = "auto", title = "VRChat", ask = () => asked.push("first");
    const { Main_Container } = await ocrPage(runtime, () => ({ ...mainSettings,
        currentOcrWindowTitle: { state: "ok", data: title }, currentOcrSourceLanguage: { state: "ok", data: language },
        currentSelectableOcrSourceLanguageList: { state: "ok", data: {} }, getOcrReadiness: ask }));
    const draw = () => runtime.render(Main_Container, {});
    draw();
    assert.deepEqual(asked, ["first"], "when the page opens");
    draw();
    assert.deepEqual(asked, ["first"], "a render alone asks nothing");
    language = "Korean";
    draw();
    title = "VRChat Launcher";
    draw();
    assert.deepEqual(asked, ["first", "first", "first"]);
    // useOcr hands out a new function on every render: a new one does not ask by itself, and the
    // refresh the readout and the models' part call uses the newest.
    ask = () => asked.push("newest");
    const tree = draw();
    assert.equal(asked.length, 3);
    findIn(tree, (node: TreeNode) => node.type === "status", "status").props.onRefresh();
    findIn(tree, (node: TreeNode) => node.type === "models", "models").props.onChanged();
    assert.deepEqual(asked.slice(3), ["newest", "newest"]);
});

test("the chatbox detector's line says when it is reading", async context => {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    let capture: object | null = null;
    const { OcrChatboxDetector_Box } = await ocrPage(runtime, () => ({ currentOcrReadiness: { state: "ok", data: readiness(true) },
        currentOcrModelReadiness: { state: "ok", data: null }, getOcrReadiness: () => undefined,
        currentOcrCaptureStatus: { state: "ok", data: capture }, currentOcrUseChatboxDetector: { state: "ok", data: true },
        toggleOcrUseChatboxDetector: () => undefined }));
    const line = () => {
        const status = findIn(runtime.render(OcrChatboxDetector_Box, {}), (node: TreeNode) => node.props?.role === "status", "the line").props;
        return [status["data-state"], status.children.props.current];
    };
    assert.deepEqual(line(), ["off", "config_page.ocr.detector.status_ready"]);
    // The capture's own status wins over the readiness's copy of it.
    capture = { active: true, state: "reading", detector: "vrct-vox-chatbox" };
    assert.deepEqual(line(), ["on", "config_page.ocr.detector.status_on"]);
    capture = { active: true, state: "waiting", detector: "vrct-vox-chatbox" };
    assert.deepEqual(line(), ["off", "config_page.ocr.detector.status_paused"]);
});

// The parts of 「詳細設定」 after detection: the window chat reading captures, and how often and how
// surely it reads. Each slider saves through the page's own setter.
test("the advanced settings name the capture window and set the interval, the confidence and the bubble length", async () => {
    const runtime = hooks();
    const setters = { setOcrPollIntervalMs: () => undefined, setOcrMinConfidence: () => undefined, setOcrBubbleMinTextLength: () => undefined };
    const { Ocr, OcrWindowTitle_Box } = await loadModule<typeof import("./Ocr.tsx")>(new URL("./Ocr.tsx", import.meta.url), runtime, {
        "../../../../../../logics/common/languageNames.ts": { createLanguageNames: () => ({ language: (id: string) => id }) },
        "@logics_configs": {
            useOcr: () => ({ currentOcrPollIntervalMs: { state: "ok", data: 1000 }, currentOcrMinConfidence: { state: "pending", data: 0.5 },
                currentOcrBubbleMinTextLength: { state: "ok", data: 4 }, ...setters }),
            useSaveButtonLogic: () => ({}),
        },
        "../../../../../../logics/configs/ocrReadiness": {},
        "../_templates/Templates": { SwitchContainer: "switch", DropdownMenuContainer: "dropdown", EntryWithSaveButtonContainer: "entry", SliderContainer: "slider" },
        "../_components": { SectionLabelComponent: "label" },
        "./OcrRegions": { OcrRegions: "regions" },
        "./OcrModels": { OcrModels: "models" },
        "../../../../../../logics/ocr/useOcrSetup": { OCR_MODELS_SETTING_ID: "ocr_models" },
        "./OcrStatus": { OcrStatus: "status" },
        "./OcrSharedWindow": { OcrSharedWindow: "shared-window" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
    });
    const named = (name: string) => (node: TreeNode) => typeof node.type === "function" && node.type.name === name;
    const page = runtime.render(Ocr, {});
    const capture = drawWith(runtime, findIn(page, named("CaptureTarget_Container")));
    assert.deepEqual(capture.props.children.map((node: TreeNode) => [node.type, node.props.label, node.props.sub]),
        [["label", "config_page.ocr.capture_target", true], [OcrWindowTitle_Box, undefined, undefined]]);
    const performance = drawWith(runtime, findIn(page, named("Performance_Container")));
    const [heading, ...boxes] = performance.props.children;
    assert.deepEqual([heading.type, heading.props.label, heading.props.sub], ["label", "config_page.ocr.performance", true]);
    const sliders: TreeNode[] = boxes.map((box: TreeNode) => drawWith(runtime, box));
    assert.deepEqual(sliders.map(slider => slider.type), ["slider", "slider", "slider"]);
    assert.deepEqual(sliders.map(slider => {
        const { label, desc, state, variable, setterFunction, min, max, step, marks_step, show_label_values, remove_border_bottom } = slider.props;
        return { label, desc, state, variable, setterFunction, min, max, step, marks_step, show_label_values, remove_border_bottom };
    }), [
        { label: "config_page.ocr.poll_interval_ms.label", desc: "config_page.ocr.poll_interval_ms.desc", state: "ok", variable: 1000,
            setterFunction: setters.setOcrPollIntervalMs, min: 100, max: 5000, step: 50, marks_step: undefined,
            show_label_values: [100, 1000, 2000, 3000, 4000, 5000], remove_border_bottom: undefined },
        { label: "config_page.ocr.min_confidence.label", desc: "config_page.ocr.min_confidence.desc", state: "pending", variable: 0.5,
            setterFunction: setters.setOcrMinConfidence, min: 0.1, max: 0.99, step: 0.01, marks_step: 0.1,
            show_label_values: [0.1, 0.3, 0.5, 0.7, 0.9], remove_border_bottom: undefined },
        { label: "config_page.ocr.bubble_min_text_length.label", desc: "config_page.ocr.bubble_min_text_length.desc", state: "ok", variable: 4,
            setterFunction: setters.setOcrBubbleMinTextLength, min: 1, max: 50, step: 1, marks_step: undefined,
            show_label_values: [1, 10, 20, 30, 40, 50], remove_border_bottom: true },
    ]);
    // The interval is read in milliseconds; the other two show their numbers as they are.
    assert.equal(sliders[0].props.valueLabelFormat(250), "250 ms");
    assert.deepEqual([sliders[1].props.valueLabelFormat, sliders[2].props.valueLabelFormat], [undefined, undefined]);
    runtime.unmount();
});
