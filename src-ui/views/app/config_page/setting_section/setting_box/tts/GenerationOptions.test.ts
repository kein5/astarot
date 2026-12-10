import * as routeState from "../../../../../../logics/voice/routeState.ts";
import * as directVoiceDraft from "../../../../../../logics/voice/directVoiceDraft.ts";
import * as rvcStartOptions from "../../../../../../logics/voice/rvcStartOptions.ts";
import * as voiceAudition from "../../../../../../logics/voice/voiceAudition.ts";
import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { hooks, loadModule, find, findIn, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import type { HookRuntime, TreeNode } from "../../../../../../logics/test/hookHarness.ts";

interface Options {
    seed?: string;
    instructions?: string;
    modelOptions?: Record<string, unknown>;
    // The speech servers' rows (useSpeechServers().state), by role.
    servers?: Record<string, unknown>;
    // The page's words; the harness's own gives the key alone.
    t?: (key: string, values?: Record<string, unknown>) => string;
}

async function setup({ seed = "invalid", instructions = "\u0001", modelOptions = {}, servers = {}, t }: Options = {}) {
    const runtime = hooks();
    const draft: Record<string, string> = { japanese_seed: seed, japanese_instructions: instructions, japanese_server: "external", japanese_url: "" };
    // What the page asks the core for.
    const sent: unknown[][] = [];
    const send = (...request: unknown[]) => { sent.push(request); };
    const { GenerationOptions, validGenerationOptions, currentModelOptions } = await loadModule<typeof import("./GenerationOptions.tsx")>(new URL("./GenerationOptions.tsx", import.meta.url), runtime, {
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ settings: draft, modelOptions, send }) },
        "../../../../../../logics/voice/useSpeechServers": { useSpeechServers: () => ({ state: servers }) },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/form_row/FormRow": { FormRow: "row" },
        "../_components/page_pointer/PagePointer": { PageLinkButton: "page-link", PagePointer: "page-pointer" }, "../_components/fold/Fold": { Fold: "fold" },
        ...(t ? { "@useI18n": { useI18n: () => ({ t }) } } : {}),
    });
    return { runtime, draft, sent, GenerationOptions, validGenerationOptions, currentModelOptions,
        render: () => runtime.render(GenerationOptions, { role: "japanese", draft, field: () => {}, errorId: "options-error" }) };
}
type Setup = Awaited<ReturnType<typeof setup>>;
// The seed is the kit's TextField and the instruction the kit's Textarea; both take invalid.
const kind = (type: string) => type === "input" ? kitStandIns.TextField : kitStandIns.Textarea;
const invalidOf = (field: TreeNode) => field.props.invalid;

test("invalid TTS seed and instruction point to the shared form error and clear after correction", async () => {
    const s = await setup();
    let tree = s.render();
    // The instruction's field also says how many characters it holds (its count under it).
    const countId = () => findIn(s.render(), node => node.type === "row").props.actions.props.id;
    const described = (field: TreeNode) => String(field.props["aria-describedby"] ?? "").split(" ").filter(Boolean);
    for (const type of ["input", "textarea"]) {
        const field = findIn(tree, node => node.type === kind(type));
        assert.equal(invalidOf(field), true);
        assert.deepEqual(described(field), type === "textarea" ? [countId(), "options-error"] : ["options-error"]);
    }
    assert.equal(s.validGenerationOptions(s.draft), false);
    s.draft.japanese_seed = "42"; s.draft.japanese_instructions = "話す速さをゆっくりに";
    tree = s.render();
    for (const type of ["input", "textarea"]) {
        const field = findIn(tree, node => node.type === kind(type));
        assert.equal(invalidOf(field), false);
        assert.deepEqual(described(field), type === "textarea" ? [countId()] : []);
    }
    assert.equal(s.validGenerationOptions(s.draft), true);
    s.runtime.unmount();
});

test("the seed and instruction fields show an example while they are empty", async () => {
    const s = await setup({ seed: "", instructions: "" });
    s.draft.japanese_seed = "0";
    const tree = s.render();
    for (const type of ["input", "textarea"]) assert.equal(findIn(tree, node => node.type === kind(type)).props.placeholder, "voice_ui.example");
    s.runtime.unmount();
});

test("the instruction is the kit's Textarea in a form's shape, with its limit, its rows and its draft field", async () => {
    const s = await setup({ seed: "", instructions: "" });
    const written: string[][] = [];
    const tree = s.runtime.render(s.GenerationOptions, { role: "japanese", draft: s.draft, errorId: "options-error",
        field: (key: string, value: string) => { written.push([key, value]); } });
    const field = findIn(tree, node => node.type === kitStandIns.Textarea).props;
    // Not fill: a form's field starts at 8rem and has an edge to drag (Field.css.ts).
    assert.deepEqual([field.fill, field.mono, field.maxLength, field.rows, field["aria-label"], field.value], [undefined, undefined, 8000, 3, "voice_ui.instruction", ""]);
    // A valid instruction is described by its count alone.
    assert.equal(field["aria-describedby"], findIn(tree, node => node.type === "row").props.actions.props.id);
    field.onChange({ target: { value: "ゆっくり話す" } });
    assert.deepEqual(written, [["japanese_instructions", "ゆっくり話す"]]);
    s.runtime.unmount();
});

test("the count under the instruction counts characters as they are typed, an emoji as one", async () => {
    const s = await setup({ seed: "", instructions: "ゆっくり😀", t: (key, values) => values ? `${key} ${JSON.stringify(values)}` : key });
    const count = findIn(s.render(), node => node.type === "row").props.actions;
    assert.equal(count.props.children, 'voice_ui.instruction_count {"count":5}');
    s.runtime.unmount();
});

test("TTS model-specific seed range error is associated without changing the save contract", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const s = await setup({ seed: "123", instructions: "", modelOptions: { japanese: {
        server: "external", configured_url: "http://local", options: { seed: { minimum: 0, maximum: 100 } },
    } } });
    s.draft.japanese_url = "http://local";
    const tree = s.render(), input = findIn(tree, node => node.type === kitStandIns.TextField), alert = findIn(tree, node => node.props?.role === "alert");
    assert.equal(input.props.invalid, true);
    assert.equal(input.props["aria-describedby"], alert.props.id);
    assert.equal(s.validGenerationOptions(s.draft), true); // Model support is advisory, as before.
    s.runtime.unmount();
});

// Irodori-TTS v5's voice description and tag (#1998), with the model options of the saved server.
const answering = (options: Record<string, unknown>) => ({ japanese: { server: "external", configured_url: "http://local", options } });
const rowLabels = (tree: TreeNode) => {
    const labels: unknown[] = [];
    find(tree, node => { if (node.type === "row") labels.push(node.props.label); return false; });
    return labels;
};
const unusedNote = (node: TreeNode) => node.type === "p" && node.props.children === "voice_ui.voice_caption_unused";

test("the voice description and the tag are offered where the model takes them, or where one is saved", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const cases: [Record<string, unknown> | null, Record<string, string>, string[]][] = [
        // Not known yet, or a model without them (Irodori-TTS v4, Qwen3-TTS): the instruction alone.
        [null, {}, ["voice_ui.instruction"]],
        [{ instructions: true }, {}, ["voice_ui.instruction"]],
        [{ instructions: true, voice_caption: true, tags: true }, {}, ["voice_ui.instruction", "voice_ui.voice_caption", "voice_ui.style_tag"]],
        // Saved under another model: shown, to be read and cleared.
        [{ instructions: true }, { japanese_style_tag: "calm" }, ["voice_ui.instruction", "voice_ui.style_tag"]],
        [null, { japanese_voice_caption: "低い声" }, ["voice_ui.instruction", "voice_ui.voice_caption"]],
    ];
    for (const [options, saved, labels] of cases) {
        const s = await setup({ seed: "", instructions: "", modelOptions: options ? answering(options) : {} });
        Object.assign(s.draft, { japanese_url: "http://local" }, saved);
        assert.deepEqual(rowLabels(s.render()), labels, JSON.stringify([options, saved]));
        s.runtime.unmount();
    }
});

test("the voice description and the tag write their own draft fields, and the readout says whether the model takes them", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const modelOptions = answering({ instructions: true, voice_caption: true, tags: true });
    const s = await setup({ seed: "", instructions: "", modelOptions, t: (key, values) => values ? `${key} ${JSON.stringify(values)}` : key });
    s.draft.japanese_url = "http://local";
    const written: string[][] = [];
    const render = () => s.runtime.render(s.GenerationOptions, { role: "japanese", draft: s.draft, errorId: "options-error",
        field: (key: string, value: string) => { written.push([key, value]); } });
    const readout = (tree: TreeNode) => JSON.stringify(findIn(tree, node => node.type === "readout").props.children);
    let tree = render();
    const caption = findIn(tree, node => node.type === kitStandIns.Textarea && node.props["aria-label"] === "voice_ui.voice_caption").props;
    assert.deepEqual([caption.maxLength, caption.rows, caption.invalid], [1000, 2, false]);
    caption.onChange({ target: { value: "落ち着いた低い声" } });
    const tag = findIn(tree, node => node.type === kitStandIns.TextField && node.props["aria-label"] === "voice_ui.style_tag").props;
    assert.deepEqual([tag.mono, tag.invalid, tag["aria-describedby"]], [true, false, undefined]);
    tag.onChange({ target: { value: "calm" } });
    assert.deepEqual(written, [["japanese_voice_caption", "落ち着いた低い声"], ["japanese_style_tag", "calm"]]);
    assert.match(readout(tree), /voice_ui\.option_support_v5 .*caption.*voice_ui\.supported.*tags.*voice_ui\.supported/);
    // A model with a voice caption and without tags: the tag is not offered, and the readout says so.
    modelOptions.japanese.options.tags = false;
    tree = render();
    assert.equal(find(tree, node => node.props?.["aria-label"] === "voice_ui.style_tag"), null);
    assert.match(readout(tree), /tags.*voice_ui\.not_supported/);
    s.runtime.unmount();
});

test("a tag set for a model that does not read tags keeps the warning in sight", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const warning = (node: TreeNode) => node.type === "p" && node.props.children === "voice_ui.options_warning";
    const s = await setup({ seed: "", instructions: "", modelOptions: answering({ instructions: true, voice_caption: true, tags: true }) });
    Object.assign(s.draft, { japanese_url: "http://local", japanese_style_tag: "calm" });
    assert.equal(find(s.render(), warning), null);
    const v4 = await setup({ seed: "", instructions: "", modelOptions: answering({ instructions: true }) });
    Object.assign(v4.draft, { japanese_url: "http://local", japanese_style_tag: "calm" });
    assert.ok(find(v4.render(), warning));
    s.runtime.unmount(); v4.runtime.unmount();
});

test("a voice description with a voice chosen says it is not used, and its field points at that", async () => {
    const s = await setup({ seed: "", instructions: "" });
    Object.assign(s.draft, { japanese_voice_caption: "低い声", japanese_voice: "me" });
    let tree = s.render();
    const note = findIn(tree, unusedNote);
    const field = findIn(tree, node => node.type === kitStandIns.Textarea && node.props["aria-label"] === "voice_ui.voice_caption");
    assert.ok(String(field.props["aria-describedby"]).split(" ").includes(note.props.id));
    s.draft.japanese_voice = "none";
    tree = s.render();
    assert.equal(find(tree, unusedNote), null);
    s.runtime.unmount();
});

test("a voice description or a tag out of its bounds makes the options invalid and points at the form's error", async () => {
    const s = await setup({ seed: "", instructions: "" });
    assert.equal(s.validGenerationOptions(s.draft), true);
    for (const [key, value, valid] of [
        ["japanese_voice_caption", "声".repeat(500), true], ["japanese_voice_caption", "低い声\n\tゆっくり", true],
        ["japanese_voice_caption", "声".repeat(501), false], ["japanese_voice_caption", "a\u001bb", false],
        ["japanese_style_tag", "a".repeat(100), true], ["japanese_style_tag", "calm, measured narration", true],
        ["japanese_style_tag", "a".repeat(101), false], ["japanese_style_tag", "calm]今日は[whisper", false],
        ["japanese_style_tag", "<whisper>", false], ["japanese_style_tag", "calm\tslow", false],
        ["multilingual_style_tag", "[calm]", false], ["multilingual_voice_caption", "\u007f", false],
    ] as const) {
        const draft = { ...s.draft, [key]: value };
        assert.equal(s.validGenerationOptions(draft), valid, `${key}: ${JSON.stringify(value)}`);
    }
    Object.assign(s.draft, { japanese_voice_caption: "声".repeat(501), japanese_style_tag: "<whisper>" });
    const tree = s.render();
    const caption = findIn(tree, node => node.type === kitStandIns.Textarea && node.props["aria-label"] === "voice_ui.voice_caption");
    const tag = findIn(tree, node => node.type === kitStandIns.TextField && node.props["aria-label"] === "voice_ui.style_tag");
    assert.deepEqual([caption.props.invalid, tag.props.invalid, tag.props["aria-describedby"]], [true, true, "options-error"]);
    assert.ok(String(caption.props["aria-describedby"]).split(" ").includes("options-error"));
    s.runtime.unmount();
});

// hints: whether the page keeps descriptions out of sight (#614).
const loadVoiceSettings = (s: Setup, runtime: HookRuntime, hints = false) =>
    loadModule<typeof import("../advanced_settings/VoiceSettings.tsx")>(new URL("../advanced_settings/VoiceSettings.tsx", import.meta.url), runtime, {
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ settings: s.draft, status: {}, devices: {}, send: () => {}, modelOptions: {} }) },
        "../../../../../../logics/voice/useSettingsDraft": { useSettingsDraft: () => ({ draft: s.draft }) },
        "../tts/GenerationOptions": { GenerationOptions: s.GenerationOptions, validGenerationOptions: s.validGenerationOptions, currentModelOptions: () => null },
        "../../../../../../logics/voice/useSpeechServers": { useSpeechServers: () => ({ state: {} }) },
        "./EngineCatalog": { EngineCatalog: "engine-catalog" }, "./catalogLayout": { useCatalogLayout: () => "list" },
        "../../../../../../logics/common/languageNames.ts": { createLanguageNames: () => ({ fromCode: (code: string) => code }) },
        "../tts/InAppVoicevox": { InAppVoicevoxSetup: "in-app-voicevox-setup", VOICEVOX_CORE: "voicevox_core", useInAppVoicevoxOffered: () => true }, "../tts/TtsEngine": { TtsEngine: "engine", TTS_ENGINES: {}, AUDIO_QUERY_ENGINES: [], validCoeiroinkOptions: () => true, validAudioQueryOptions: () => true },
        "../device/VoiceRouteSettings": { VoiceRouteSummary: "route" }, "../tts/VirtualMicEntry": { VirtualMicEntry: "virtual-mic" }, "./StopVoiceButton": { StopVoiceButton: "stop-voice" },
        "../_components/section_label_component/SectionLabelComponent": { SectionLabelComponent: "heading" },
        "./StatusLine": { StatusLine: "status" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/description/Description": { Description: "description" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_components/form_row/FormRow": { FormRow: "row" },
        "../_components/page_pointer/PagePointer": { PageLinkButton: "page-link", PagePointer: "page-pointer" }, "../_components/fold/Fold": { Fold: "fold" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/hint/Hint": { Hint: "hint", useHintDescriptions: () => hints },
    });

test("TTS form supplies an existing error ID to both language groups", async () => {
    const s = await setup(), runtime = hooks();
    const { VoiceSettings } = await loadVoiceSettings(s, runtime);
    // The options' error is the alert with an id; a missing output device is said apart (#1266).
    const tree = runtime.render(VoiceSettings), alert = findIn(tree, node => node.props?.role === "alert" && !!node.props.id);
    const groups: TreeNode[] = [];
    find(tree, node => { if (node.type === s.GenerationOptions) groups.push(node); return false; });
    assert.equal(groups.length, 2);
    for (const group of groups) assert.equal(group.props.errorId, alert.props.id);
    runtime.unmount(); s.runtime.unmount();
});

// #614: what the TTS page reads is its heading's hint and what the monitor plays is its legend's;
// the rows' words are their labels'. What the instruction is for is its label's hint too; the count
// of its characters stays in sight under the field, as they are typed.
for (const hints of [false, true]) test(`${hints ? "hints" : "no hints"}: the TTS page's descriptions follow the page`, async () => {
    const s = await setup({ seed: "", instructions: "" }), runtime = hooks();
    const { VoiceSettings } = await loadVoiceSettings(s, runtime, hints);
    const tree = runtime.render(VoiceSettings);
    assert.equal(findIn(tree, node => node.type === "heading").props.desc, "voice_ui.tts_description");
    const descriptions: unknown[] = [];
    find(tree, node => { if (node.type === "description") descriptions.push(node.props.text); return false; });
    assert.deepEqual(descriptions, hints ? [] : ["voice.monitor_hint"]);
    const legend = find(tree, node => node.type === "legend" && JSON.stringify(node.props.children).includes("voice_ui.monitor_heading"));
    const mark = find(legend, node => node.type === "hint");
    assert.equal(Boolean(mark), hints);
    if (hints) {
        assert.ok(mark);
        assert.deepEqual([mark.props.text, mark.props.focusable], ["voice.monitor_hint", true]);
    }
    const rows: unknown[][] = [];
    find(tree, node => { if (node.type === "row") rows.push([node.props.label, node.props.description]); return false; });
    // Each speech.cpp voice is a row too, typed until the server lists its voices (#1266).
    assert.deepEqual(rows, [["voice.output_device", "voice_ui.output_hint"], ["voice.japanese_voice", "voice_ui.voice_list_hint"],
        ["voice.multilingual_voice", "voice_ui.voice_list_hint"], ["voice.mic_mode", "voice.mic_hint"], ["voice.conversion", "voice.conversion_hint"]]);
    const instruction = findIn(s.render(), node => node.type === "row");
    assert.deepEqual([instruction.props.description, instruction.props.keepDescription], ["voice_ui.instruction_desc", undefined]);
    assert.equal(instruction.props.actions.props.children, "voice_ui.instruction_count");
    runtime.unmount(); s.runtime.unmount();
});

for (const [pitch, rate, threads] of [[25, 0.5, 0], [0, -1, 0], [NaN, NaN, 0], [0, 0, 65], [0, 0, 1.5]]) test(`RVC numeric fields reference their error (${pitch}, ${rate}, ${threads})`, async () => {
    const runtime = hooks();
    const draft = { mode: "converted", engine: "rvc", rvc_pitch: pitch, rvc_index_rate: rate,
        rvc_runtime: "", rvc_model: "", rvc_index: "", rvc_device: "auto", rvc_threads: threads, rvc_highpass: true };
    const { DirectVoiceSettings } = await loadModule<typeof import("../advanced_settings/DirectVoiceSettings.tsx")>(new URL("../advanced_settings/DirectVoiceSettings.tsx", import.meta.url), runtime, {
        "../../../../../../logics/voice/useSettingsDraft": { useSettingsDraft: () => ({ draft }) },
        "../../../../../../logics/voice/routeState": routeState,
        "../../../../../../logics/voice/directVoiceDraft": directVoiceDraft,
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ directState: { settings: draft }, directSources: {},
            settings: { routing: "managed" }, route: {}, send: () => {}, setDirectDraftBlocked: () => {} }), sourceKey: (value: unknown) => value },
        "../device/VoiceRouteSettings": { VoiceRouteSummary: "route", VoiceRouteControls: "controls" }, "../tts/VirtualMicEntry": { VirtualMicEntry: "virtual-mic" },
        "../_components/section_label_component/SectionLabelComponent": { SectionLabelComponent: "heading" },
        "./ModelDownloads": { ModelDownloads: "downloads" }, "./VcRuntimeSetup": { VcRuntimeSetup: "runtime" }, "./StatusLine": { StatusLine: "status" },
        "../_components/setup_section/SetupSection": { SetupSection: "setup" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/description/Description": { Description: "description" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_components/form_row/FormRow": { FormRow: "row" },
        "../_components/path_field/PathField": { PathField: "path-field" },
        "../_components/page_pointer/PagePointer": { PageLinkButton: "page-link", PagePointer: "page-pointer" }, "../_components/fold/Fold": { Fold: "fold" },
        "../_components/custom_model_link/CustomModelLink": { CustomModelLink: "custom-model-link" },
        "../_components/file_drop_zone/FileDropZone": { FileDropZone: "file-drop" },
        "../../../../../../logics/common/fileDrop": { extensionOf: (path: string) => path.slice(path.lastIndexOf(".")).toLowerCase() },
        "../../../../../../logics/voice/conversionLatency": { conversionDelaySeconds: () => null },
        "../../../../../../logics/common/pathExample": { pathExample: (file: string) => `/models/${file}` },
        "../../../../../../logics/voice/rvcStartOptions": rvcStartOptions,
        "../../../../../../logics/voice/useVcRuntimes": { useVcRuntimes: () => ({ catalog: null }) },
        "../../../../../../logics/voice/voiceAudition": voiceAudition,
        "@useI18n": { useI18n: () => ({ t: (key: string, options?: object) => options ? `${key}:${JSON.stringify(options)}` : key }) },
    });
    const tree = runtime.render(DirectVoiceSettings, { variant: "rvc" });
    const alert = findIn(tree, node => node.props?.children === "voice_ui.invalid_rvc_numbers");
    const fields: TreeNode[] = [];
    find(tree, node => { if (node.type === kitStandIns.TextField && node.props.type === "number") fields.push(node); return false; });
    assert.equal(fields.length, 3);
    for (const field of fields) {
        assert.equal(field.props["aria-describedby"], alert.props.id);
        assert.equal(typeof field.props.invalid, "boolean");
    }
    assert.ok(fields.some(field => field.props.invalid));
    // A cleared number field still shows what goes in it.
    assert.deepEqual(fields.map(field => field.props.placeholder),
        [12, 0.75, 4].map(value => `voice_ui.example:${JSON.stringify({ value })}`));
    // Each path field shows an example path, written the way this OS writes paths (pathExample),
    // beside the button that picks it: the runtime's folder, the model's and the index's file (#1231).
    const paths: TreeNode[] = [];
    find(tree, node => { if (node.type === "path-field") paths.push(node); return false; });
    assert.deepEqual(paths.map(field => field.props.placeholder), ["rvc-runtime", "voice.pth", "voice.index"]
        .map(file => `voice_ui.example:${JSON.stringify({ value: `/models/${file}` })}`));
    assert.deepEqual(paths.map(field => field.props.pick), [{ kind: "folder" }, { kind: "file", extensions: ["pth"] }, { kind: "file", extensions: ["index"] }]);
    runtime.unmount();
});

// The seed field is the kit's TextField, labelled and with an example; Check is the kit's plain
// button, which needs a saved URL (or the bundled server running) and says so while it waits.
test("the seed field and the check of the model's options are the kit's parts", async () => {
    const s = await setup({ seed: "", instructions: "" });
    s.draft.japanese_seed = "0";
    let tree = s.render();
    const seed = findIn(tree, node => node.type === kitStandIns.TextField);
    assert.deepEqual([seed.props.inputMode, seed.props.placeholder, seed.props.invalid], ["numeric", "voice_ui.example", false]);
    assert.ok(find(tree, node => node.type === "label" && [node.props.children].flat().includes("voice_ui.seed_value")));
    let check = findIn(tree, node => node.type === kitStandIns.Button);
    assert.equal(check.props.children, "voice_ui.check_options");
    assert.equal(check.props.disabled, true, "no URL yet");
    const reason = findIn(tree, node => node.type === "p" && node.props.id === check.props["aria-describedby"]);
    assert.equal(reason.props.children, "voice_ui.check_needs_url");
    s.draft.japanese_url = "http://local";
    tree = s.render();
    check = findIn(tree, node => node.type === kitStandIns.Button);
    assert.deepEqual([check.props.disabled, check.props["aria-describedby"]], [false, undefined]);
    s.runtime.unmount();
});

test("the seed's mode is the kit's Select: random clears the seed and fixed starts it at 0", async () => {
    // D-14 (decided on 2026-11-25): the settings' select fields are the kit's Select.
    const s = await setup({ seed: "42", instructions: "" });
    const set: [string, string][] = [];
    const tree = s.runtime.render(s.GenerationOptions, { role: "japanese", draft: s.draft, errorId: "options-error",
        field: (key: string, value: string) => { set.push([key, value]); } });
    const mode = findIn(tree, node => node.type === kitStandIns.Select);
    assert.deepEqual([mode.props["aria-label"], mode.props.value], ["voice_ui.seed_mode", "fixed"]);
    const label = findIn(tree, node => node.type === "label" && find(node, inner => inner.type === kitStandIns.Select) !== null);
    assert.equal([label.props.children].flat()[0], "voice_ui.seed_mode");
    const options: unknown[][] = [];
    find(mode, node => { if (node.type === kitStandIns.SelectOption) options.push([node.props.value, node.props.children]); return false; });
    assert.deepEqual(options, [["random", "voice_ui.seed_random"], ["fixed", "voice_ui.seed_fixed"]]);
    assert.equal(find(tree, node => node.type === "select" || node.type === "option"), null, "no native list");
    mode.props.onChange({ target: { value: "random" } });
    mode.props.onChange({ target: { value: "fixed" } });
    assert.deepEqual(set, [["japanese_seed", ""], ["japanese_seed", "0"]]);
    // No seed: the mode is random.
    s.draft.japanese_seed = "";
    const random = s.runtime.render(s.GenerationOptions, { role: "japanese", draft: s.draft, errorId: "options-error", field: () => {} });
    assert.equal(findIn(random, node => node.type === kitStandIns.Select).props.value, "random");
    s.runtime.unmount();
});

// The bundled server has no saved URL: the model's options are asked of it once it runs, and the
// check says it waits for the server until then.
test("on the bundled server the options are asked for once the server runs, and the check waits for it", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const servers: Record<string, unknown> = { japanese: { generation: 1, state: "preparing" } };
    const s = await setup({ seed: "", instructions: "", servers });
    s.draft.japanese_server = "bundled";
    let tree = s.render(), check = findIn(tree, node => node.type === kitStandIns.Button);
    assert.deepEqual(s.sent, []);
    assert.equal(check.props.disabled, true);
    const reason = findIn(tree, node => node.type === "p" && node.props.id === check.props["aria-describedby"]);
    assert.equal(reason.props.children, "voice_ui.check_needs_server");
    servers.japanese = { generation: 1, state: "ready", base_url: "http://127.0.0.1:5000" };
    tree = s.render();
    check = findIn(tree, node => node.type === kitStandIns.Button);
    assert.deepEqual([check.props.disabled, check.props["aria-describedby"]], [false, undefined]);
    const asked = ["/get/data/tts_model_options", { role: "japanese" }];
    assert.deepEqual(s.sent, [asked]);
    // It asks again every 10 seconds while the server runs, and when the check is pressed.
    vi.advanceTimersByTime(10000);
    check.props.onClick();
    assert.deepEqual(s.sent, [asked, asked, asked]);
    s.runtime.unmount();
    vi.advanceTimersByTime(10000);
    assert.equal(s.sent.length, 3, "no asking once the page is gone");
});

test("the bundled server's options answer only for the run that is up and the request that came back", async () => {
    const s = await setup();
    const saved = { japanese_server: "bundled", japanese_url: "" };
    const owner = { generation: 2, state: "ready" as const, base_url: "http://127.0.0.1:5000" };
    const options = { seed: { minimum: 0, maximum: 10 }, instructions: true };
    const row = { server: "bundled", configured_url: "", server_generation: 2, base_url: "http://127.0.0.1:5000", options };
    const current = (change: { row?: object; owner?: object }) => s.currentModelOptions({ role: "japanese", saved, draft: saved,
        row: { ...row, ...change.row }, owner: { ...owner, ...change.owner } });
    assert.equal(current({}), options);
    assert.equal(current({ row: { server_generation: 1 } }), null, "an answer from the run before a restart");
    assert.equal(current({ row: { base_url: "http://127.0.0.1:5001" } }), null, "an answer from another address");
    assert.equal(current({ owner: { state: "stopping" } }), null, "the server is going");
    assert.equal(current({ row: { options: null } }), null, "the request still waits for its answer");
    s.runtime.unmount();
});

test("the readout names the model, and the warning says when the model cannot take the instruction", async () => {
    const modelOptions = { japanese: { server: "external", configured_url: "http://local",
        options: { model: "kokoro-v1", seed: { minimum: 0, maximum: 100 }, instructions: false } } };
    const s = await setup({ seed: "", instructions: "ゆっくり話す", modelOptions, t: (key, values) => values ? `${key} ${JSON.stringify(values)}` : key });
    s.draft.japanese_url = "http://local";
    const warning = (tree: unknown) => find(tree, node => node.type === "p" && node.props.children === "voice_ui.options_warning");
    let tree = s.render();
    const readout = findIn(tree, node => node.type === "readout");
    assert.deepEqual(findIn(readout, node => node.type === "p").props.children,
        [`voice_ui.option_support ${JSON.stringify({ seed: "voice_ui.supported", instruction: "voice_ui.not_supported" })}`, " · kokoro-v1"]);
    assert.ok(warning(tree), "the instruction is kept but this model does not take it");
    modelOptions.japanese.options.instructions = true;
    tree = s.render();
    assert.equal(warning(tree), null);
    s.runtime.unmount();
});

test("a seed typed into its field goes to the draft", async () => {
    const s = await setup({ seed: "0", instructions: "" });
    const written: string[][] = [];
    const tree = s.runtime.render(s.GenerationOptions, { role: "japanese", draft: s.draft, errorId: "options-error",
        field: (key: string, value: string) => { written.push([key, value]); } });
    findIn(tree, node => node.type === kitStandIns.TextField).props.onChange({ target: { value: "42" } });
    assert.deepEqual(written, [["japanese_seed", "42"]]);
    s.runtime.unmount();
});
