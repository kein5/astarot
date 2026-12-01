import assert from "node:assert/strict";
import { test } from "vitest";
import { readFileSync } from "node:fs";
import { hooks, loadModule, find, nodesIn, componentName, draw, drawWith, kitStandIns, treeNode } from "../../../logics/test/hookHarness.ts";
import { readLocale, localeAt, textAt } from "../../../logics/test/locales.ts";
import type { HookRuntime, TreeNode } from "../../../logics/test/hookHarness.ts";
import * as featureLabel from "../../../logics/common/featureLabel.ts";
import * as settingsMenu from "../../../logics/configs/settingsMenu.ts";
import * as usagePresets from "../../../logics/configs/usagePresets.ts";
import * as experimentalFeatures from "../../../logics/configs/experimentalFeatures.ts";
import * as presetSurfaces from "../../../logics/configs/presetSurfaces.ts";
import { DECLARED_SETTINGS, SETTINGS_PAGE_IDS } from "../../../logics/catalog/index.ts";

// The nodes of a tree the predicate picks, in the order find visits them.
const all = (tree: unknown, predicate: (node: TreeNode) => unknown) => nodesIn(tree).filter(predicate);
const icon = (name: string) => Object.assign(() => null, { icon: name });
// The experimental features the menu reads: the saved phrases' page is in it only while they are on.
let menuFeatures: Record<string, boolean> = {};
// The menu's tabs, group by group: SidebarSection draws the groups, each group its tabs.
const menuTabs = (runtime: HookRuntime, tree: unknown) => all(tree, node => node.props?.group?.tabs)
    .flatMap(group => all(drawWith(runtime, group), node => typeof node.props?.tab_id === "string"));

test("chat reading has a page of its own, and search lists it there", async () => {
    const runtime = hooks();
    let tab = "ocr";
    const pages = Object.fromEntries(["Device", "Tts", "Rvc", "Appearance", "Translation", "Transcription", "Vrchat", "Ocr",
        "AdvancedSettings", "Vr", "Hotkeys", "AboutVrct", "Updater", "TalkAi", "SavedPhrases"].map(name => [name, name]));
    const opened: string[] = [];
    let features: Record<string, boolean> = {};
    const box = async (featureTabs: Record<string, string>) => (await loadModule<typeof import("./setting_section/setting_box/SettingBox.tsx")>(new URL("./setting_section/setting_box/SettingBox.tsx", import.meta.url), runtime, {
        "@store": { useStore_SelectedConfigTabId: () => ({ currentSelectedConfigTabId: { data: tab }, updateSelectedConfigTabId: (id: string) => opened.push(id) }) },
        "@setting_box": pages,
        "@logics_configs": { useSettingValue: () => ({ state: "ok", data: features }) },
        "../../../../../logics/configs/experimentalFeatures.ts": { ...experimentalFeatures,
            // The real features on trial, and a made-up one for a page that is not one of theirs.
            isExperimentalFeatureEnabled: (values: unknown, id: string) => experimentalFeatures.isFeatureEnabledAmong(
                new Set(["first_trial", ...experimentalFeatures.EXPERIMENTAL_FEATURES.map(feature => feature.id)]), values, id) },
        "../../../../../logics/configs/settingsMenu.ts": { ...settingsMenu, FEATURE_TABS: featureTabs },
    })).SettingBox;
    const SettingBox = await box(settingsMenu.FEATURE_TABS);
    const ocr = runtime.render(SettingBox);
    assert.ok(ocr);
    assert.equal(ocr.type, "Ocr");
    for (const id of ["vrchat", "others"]) {
        tab = id;
        const page = runtime.render(SettingBox);
        assert.ok(page);
        assert.equal(page.type, "Vrchat");
    }
    // The saved phrases' page is there only while their experimental feature is on (#445).
    tab = "saved_phrases";
    features = { saved_phrases: true };
    const phrases = runtime.render(SettingBox);
    assert.ok(phrases);
    assert.equal(drawWith(runtime, phrases)?.type, "SavedPhrases");
    features = {};
    const phrasesOff = runtime.render(SettingBox);
    assert.ok(phrasesOff);
    assert.equal(drawWith(runtime, phrasesOff), null);
    // Talk AI's page graduated with no switch before it (#388): it is always there.
    tab = "talk_ai";
    assert.equal(settingsMenu.FEATURE_TABS.talk_ai, undefined);
    const talk = runtime.render(SettingBox);
    assert.ok(talk);
    assert.equal(talk.type, "TalkAi");
    // A page of a feature on trial is drawn only while its feature is on (#969, decision 2), as
    // Talk AI's was and the saved phrases' is; a made-up feature tries it on Talk AI's page too.
    const gated = await box({ talk_ai: "first_trial" });
    features = { first_trial: true };
    const on = runtime.render(gated);
    assert.ok(on);
    assert.equal(drawWith(runtime, on)?.type, "TalkAi");
    features = {};
    const off = runtime.render(gated);
    assert.ok(off);
    assert.equal(drawWith(runtime, off), null);

    // The settings search lists each where its page draws it (logics/catalog/settings.ts).
    const pagesOf = (label: string) => DECLARED_SETTINGS.filter(setting => setting.label === label).map(setting => setting.page);
    assert.deepEqual(pagesOf("config_page.ocr.source_language.label"), ["ocr"]);
    assert.deepEqual(pagesOf("config_page.others.send_message_to_vrc.label"), ["vrchat"]);
    // The Device page leads to it on the VRChat page (#554, IA-03).
    assert.deepEqual(pagesOf("config_page.others.vrc_mic_mute_sync.label"), ["vrchat"]);
    assert.deepEqual(pagesOf("config_page.translation.deepl_auth_key.label"), ["translation"]);
});

test("each settings tab draws its own page, and a tab that is no page draws nothing", async () => {
    const runtime = hooks();
    let tab = "translation";
    // Each page of the catalog and the component that draws it.
    const expected: Record<string, string> = { translation: "Translation", transcription: "Transcription", vrchat: "Vrchat", vr: "Vr",
        tts: "Tts", rvc: "Rvc", ocr: "Ocr", saved_phrases: "SavedPhrases", talk_ai: "TalkAi", device: "Device", appearance: "Appearance",
        hotkeys: "Hotkeys", updater: "Updater", advanced_settings: "AdvancedSettings", experimental_features: "ExperimentalFeatures",
        about_vrct: "AboutVrct" };
    const pages = Object.fromEntries(Object.values(expected).map(name => [name, name]));
    const { SettingBox } = await loadModule<typeof import("./setting_section/setting_box/SettingBox.tsx")>(new URL("./setting_section/setting_box/SettingBox.tsx", import.meta.url), runtime, {
        "@store": { useStore_SelectedConfigTabId: () => ({ currentSelectedConfigTabId: { data: tab }, updateSelectedConfigTabId: () => {} }) },
        "@setting_box": pages,
        // Every feature on, so a page behind one is drawn too.
        "@logics_configs": { useSettingValue: () => ({ state: "ok", data: Object.fromEntries(Object.values(settingsMenu.FEATURE_TABS).map(id => [id, true])) }) },
        "../../../../../logics/configs/experimentalFeatures.ts": experimentalFeatures,
        "../../../../../logics/configs/settingsMenu.ts": settingsMenu,
    });
    assert.deepEqual([...SETTINGS_PAGE_IDS].sort(), Object.keys(expected).sort());
    for (const id of SETTINGS_PAGE_IDS) {
        tab = id;
        const drawn = runtime.render(SettingBox);
        assert.ok(drawn, id);
        // A page behind an experimental feature comes wrapped in the feature's check.
        const page = id in settingsMenu.FEATURE_TABS ? drawWith(runtime, drawn) : drawn;
        assert.equal(page?.type, expected[id], id);
    }
    // A tab the catalog no longer has (a page of an older version) draws no page.
    tab = "supporters";
    assert.equal(runtime.render(SettingBox), null);
});

test("the side menu groups its pages in the order a conversation uses them, each page with an icon and a name in both languages", async () => {
    const runtime = hooks();
    const svg = (name: string) => (name.endsWith(".svg?react") ? icon(name) : name);
    const images = ["mic", "tts_speaker", "voice_conversion", "mui_palette", "translation", "mui_graphic_eq", "mui_head_mounted_device",
        "mui_keyboard_alt", "mui_code_blocks", "refresh", "chat_transcribe", "mui_document_scanner", "send_message", "narrow_arrow_down"];
    const sidebar = await loadModule<typeof import("./sidebar_section/SidebarSection.tsx")>(new URL("./sidebar_section/SidebarSection.tsx", import.meta.url), runtime, {
        "@store": { useStore_SelectedConfigTabId: () => ({ currentSelectedConfigTabId: { data: "device" }, updateSelectedConfigTabId() {} }),
            useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: false } }) },
        ...Object.fromEntries(images.map(name => [`@images/${name}.svg?react`, svg(`${name}.svg?react`)])),
        "@images/brand/icon-small.svg": "brand", "../version_label/VersionLabel.tsx": { VersionLabel: "version" },
        "../../../../logics/common/featureLabel.ts": featureLabel, "../../../../logics/configs/settingsMenu.ts": settingsMenu,
        "../../../../logics/configs/usagePresets.ts": usagePresets, "./usage_presets/UsagePresetSelector.tsx": { UsagePresetSelector: "presets" },
        "../../../../logics/configs/presetSurfaces.ts": presetSurfaces,
        "@logics_configs": { useUsagePresets: () => ({ currentUsagePresets: { data: ["all"] } }), useSettingValue: () => ({ state: "ok", data: menuFeatures }) },
        "../../../../logics/configs/experimentalFeatures.ts": experimentalFeatures, "@images/talk_ai.svg?react": icon("talk_ai.svg?react"),
    });
    const tree = runtime.render(sidebar.SidebarSection);
    const groups = all(tree, node => node.props?.group?.tabs).map(node => node.props.group);
    // #554 (Q-02, Q-03): four groups with headings; the devices are with the settings set once.
    assert.deepEqual(groups.map(group => [group.id, group.tabs]), [
        // Talk AI (#388) ends the conversation's group (#1539); it needs no switch since it graduated.
        ["conversation", ["translation", "transcription", "vrchat", "vr", "talk_ai"]],
        ["voice_and_reading", ["tts", "rvc", "ocr"]],
        ["comfort", ["device", "appearance", "hotkeys"]],
        ["app", ["updater", "advanced_settings", "experimental_features", "about_vrct"]],
    ]);
    const tabs = menuTabs(runtime, tree).map(node => node.props.tab_id);
    assert.deepEqual(tabs, groups.flatMap(group => group.tabs));
    // The saved phrases (#445) join the conversation's group, after Talk AI, while their feature is
    // on (#1539, ★2 (b)).
    menuFeatures = { saved_phrases: true };
    const withPhrases = all(runtime.render(sidebar.SidebarSection), node => node.props?.group?.tabs).map(node => node.props.group);
    menuFeatures = {};
    assert.deepEqual(withPhrases.find(group => group.id === "conversation")?.tabs, ["translation", "transcription", "vrchat", "vr", "talk_ai", "saved_phrases"]);
    assert.deepEqual(withPhrases.find(group => group.id === "voice_and_reading")?.tabs, ["tts", "rvc", "ocr"]);
    tabs.push("saved_phrases");
    assert.equal(settingsMenu.FIRST_SETTINGS_TAB, "translation");
    assert.match(readFileSync(new URL("../../../logics/store.ts", import.meta.url), "utf8"),
        /createAtomWithHook\("translation", "SelectedConfigTabId"\)/, "settings open on the first page of the menu");
    const shown = (id: string) => sidebar.TabIcon({ tab_id: id, className: "" });
    assert.ok(shown("ocr"));
    assert.ok(shown("talk_ai"));
    assert.ok(shown("saved_phrases"));
    const ocrIcon = shown("ocr"), vrchatIcon = shown("vrchat");
    assert.ok(ocrIcon && vrchatIcon);
    assert.notEqual(ocrIcon.type, vrchatIcon.type);
    for (const language of ["en", "ja"]) {
        const strings = readLocale(language);
        assert.equal(typeof localeAt(strings, "config_page.side_menu_labels.ocr"), "string");
        // The menu and the settings search both name a page by this key; a missing one showed the raw key.
        for (const id of tabs) assert.equal(typeof localeAt(strings, `config_page.side_menu_labels.${id}`), "string", `${language}: ${id}`);
        for (const group of groups) assert.equal(typeof localeAt(strings, `config_page.side_menu_groups.${group.id}`), "string", `${language}: ${group.id}`);
        for (const key of ["provider_in_use", "provider_ready", "provider_not_set"]) assert.equal(typeof localeAt(strings, `config_page.translation.${key}`), "string");
    }
});

test("a feature's settings menu tab shows its name on one line and keeps the whole name in its tooltip and for screen readers", async () => {
    const runtime = hooks();
    const names: Record<string, string> = { "config_page.side_menu_labels.transcription": "Speech recognition (ASR)" };
    const svg = (name: string) => icon(name);
    const images = ["mic", "tts_speaker", "voice_conversion", "mui_palette", "translation", "mui_graphic_eq", "mui_head_mounted_device",
        "mui_keyboard_alt", "mui_code_blocks", "refresh", "chat_transcribe", "mui_document_scanner", "send_message", "narrow_arrow_down"];
    const sidebar = await loadModule<typeof import("./sidebar_section/SidebarSection.tsx")>(new URL("./sidebar_section/SidebarSection.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => names[key] ?? key }) },
        "@store": { useStore_SelectedConfigTabId: () => ({ currentSelectedConfigTabId: { data: "device" }, updateSelectedConfigTabId() {} }),
            useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: false } }) },
        ...Object.fromEntries(images.map(name => [`@images/${name}.svg?react`, svg(`${name}.svg?react`)])),
        "@images/brand/icon-small.svg": "brand", "../version_label/VersionLabel.tsx": { VersionLabel: "version" },
        "../../../../logics/common/featureLabel.ts": featureLabel, "../../../../logics/configs/settingsMenu.ts": settingsMenu,
        "../../../../logics/configs/usagePresets.ts": usagePresets, "./usage_presets/UsagePresetSelector.tsx": { UsagePresetSelector: "presets" },
        "../../../../logics/configs/presetSurfaces.ts": presetSurfaces,
        "@logics_configs": { useUsagePresets: () => ({ currentUsagePresets: { data: ["all"] } }), useSettingValue: () => ({ state: "ok", data: menuFeatures }) },
        "../../../../logics/configs/experimentalFeatures.ts": experimentalFeatures, "@images/talk_ai.svg?react": icon("talk_ai.svg?react"),
    });
    const [tab] = menuTabs(runtime, runtime.render(sidebar.SidebarSection)).filter(node => node.props.tab_id === "transcription");
    const tree = drawWith(runtime, tab);
    const button = find(tree, node => node.type === "button");
    assert.ok(button);
    assert.equal(button.props["aria-label"], "Speech recognition (ASR)");
    assert.equal(button.props["aria-current"], undefined, "not the page open now");
    // The full name is the app's tooltip beside the rail, not the native title.
    assert.equal(button.props.title, undefined);
    const tip = find(tree, node => node.type === "tooltip");
    assert.ok(tip);
    assert.deepEqual([tip.props.title, tip.props.placement, tip.props.bare], ["Speech recognition (ASR)", "right", true]);
    assert.ok(find(tree, node => node.type === "p" && node.props?.children === "Speech recognition"));
    assert.equal(find(tree, node => node.type === "span"), null, "the short name has no second line");
    // A tab without a short name needs no tooltip: its text is its whole name.
    const [device] = menuTabs(runtime, runtime.render(sidebar.SidebarSection)).filter(node => node.props.tab_id === "device");
    const deviceTree = drawWith(runtime, device);
    const deviceButton = find(deviceTree, node => node.type === "button");
    assert.ok(deviceButton);
    assert.equal(deviceButton.props.title, undefined);
    assert.equal(find(deviceTree, node => node.type === "tooltip")?.props.title, undefined);
    // The page open now is marked as the current page.
    assert.equal(deviceButton.props["aria-current"], "page");
});

// The side menu with the page open, the window's width and the experimental features as given.
interface MenuOptions {
    tab: string;
    small?: boolean;
    features?: { state: string; data: Record<string, boolean> };
    opened?: string[];
}
const loadMenu = async (runtime: HookRuntime, { tab, small = false, features = { state: "ok", data: {} }, opened = [] }: MenuOptions) => {
    const images = ["mic", "tts_speaker", "voice_conversion", "mui_palette", "translation", "mui_graphic_eq", "mui_head_mounted_device",
        "mui_keyboard_alt", "mui_code_blocks", "refresh", "chat_transcribe", "mui_document_scanner", "send_message", "talk_ai", "narrow_arrow_down"];
    return loadModule<typeof import("./sidebar_section/SidebarSection.tsx")>(new URL("./sidebar_section/SidebarSection.tsx", import.meta.url), runtime, {
        "@store": { useStore_SelectedConfigTabId: () => ({ currentSelectedConfigTabId: { data: tab }, updateSelectedConfigTabId: (id: string) => opened.push(id) }),
            useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: small } }) },
        ...Object.fromEntries(images.map(name => [`@images/${name}.svg?react`, icon(`${name}.svg?react`)])),
        "@images/brand/icon-small.svg": "brand", "../version_label/VersionLabel.tsx": { VersionLabel: "version" },
        "../../../../logics/common/featureLabel.ts": featureLabel, "../../../../logics/configs/settingsMenu.ts": settingsMenu,
        "../../../../logics/configs/usagePresets.ts": usagePresets, "./usage_presets/UsagePresetSelector.tsx": { UsagePresetSelector: "presets" },
        "../../../../logics/configs/presetSurfaces.ts": presetSurfaces,
        // The features as given; the other settings the menu reads (presetSurfaces.ts) are not set up.
        "@logics_configs": { useUsagePresets: () => ({ currentUsagePresets: { data: ["all"] } }),
            useSettingValue: (name: string) => name === "ExperimentalFeatures" ? features : { state: "ok", data: undefined } },
        "../../../../logics/configs/experimentalFeatures.ts": experimentalFeatures,
    });
};
const classesOf = (node: TreeNode | undefined) => String(node?.props.className ?? "").split(" ").filter(Boolean);

// A narrow window keeps the menu to its icons: the uses, the group headings, the tabs' names and
// the version give way, and the tabs take the rail's size.
test("in a narrow window the side menu is a rail of icons", async () => {
    for (const small of [false, true]) {
        const runtime = hooks();
        const sidebar = await loadMenu(runtime, { tab: "device", small });
        const tree = runtime.render(sidebar.SidebarSection);
        assert.deepEqual(classesOf(tree).filter(name => name !== "container"), small ? ["is_small"] : [], `small: ${small}`);
        assert.deepEqual([find(tree, node => node.type === "presets")?.props.isCompact, find(tree, node => node.type === "version")?.props.isCompact],
            [small, small]);
        const group = all(tree, node => node.props?.group?.tabs)[0];
        assert.equal(classesOf(find(drawWith(runtime, group), node => node.type === "p") ?? undefined).includes("is_compact"), small);
        const [tab] = menuTabs(runtime, tree);
        const drawn = drawWith(runtime, tab);
        assert.equal(classesOf(find(drawn, node => node.type === "button") ?? undefined).includes("is_small"), small);
        assert.equal(classesOf(find(drawn, node => node.type === "p") ?? undefined).includes("hide"), small);
    }
});

test("pressing a tab of the side menu opens its page", async () => {
    const runtime = hooks(), opened: string[] = [];
    const sidebar = await loadMenu(runtime, { tab: "device", opened });
    const tab = menuTabs(runtime, runtime.render(sidebar.SidebarSection)).find(node => node.props.tab_id === "vr");
    assert.ok(tab);
    find(drawWith(runtime, tab), node => node.type === "button")?.props.onClick();
    assert.deepEqual(opened, ["vr"]);
});

// #969 (decision 2): a page that exists only with its experimental feature goes with it. When it was
// the page open, the menu opens the page with the feature's switch instead, once the features are known.
test("the page open when its experimental feature is turned off gives way to the experimental features", async () => {
    for (const [features, expected] of [
        [{ state: "ok", data: {} }, ["experimental_features"]],
        [{ state: "pending", data: {} }, []],
        [{ state: "ok", data: { saved_phrases: true } }, []],
    ] as const) {
        const runtime = hooks(), opened: string[] = [];
        const sidebar = await loadMenu(runtime, { tab: "saved_phrases", features: { state: features.state, data: { ...features.data } }, opened });
        runtime.render(sidebar.SidebarSection);
        runtime.render(sidebar.SidebarSection);
        assert.deepEqual(opened, expected, JSON.stringify(features));
    }
});

test("speech recognition opens on the engine choice and its two systems; the rest is in 「詳細設定」, the timing numbers folded under a line that shows them", async () => {
    const source = readFileSync(new URL("./setting_section/setting_box/transcription/Transcription.tsx", import.meta.url), "utf8");
    const page = source.split("export const Transcription = () => {")[1].split("\n};")[0];
    const order = [...page.matchAll(/<([A-Z][A-Za-z_]+)/g)].map(match => match[1]);
    // The engine, then its two systems as the translation catalog splits them (#414): speech.cpp
    // on your PC, starting with which server it uses (#1266), then its models and server, then the
    // APIs with their keys. The word filter, the timing and the realtime captions are set once
    // (#554). The old Whisper models' screen went in 0.6.0 (#288). The page keeps its descriptions
    // out of sight, as hints (#614).
    // Captions and reading support brings who speaks beside Listening's model, and an input the uses
    // picked do not use has its settings folded behind its name (#1571).
    assert.deepEqual(order, ["HintDescriptions", "TranscriptionEngine_Container", "EngineGroup", "AsrServer", "SourceModels", "ScopeRevealRow", "SpeechServers", "EngineGroup", "CloudTranscription_Container",
        "AdvancedSection", "Mic_Container", "OutOfScope", "Mic_Container", "Speaker_Container", "OutOfScope", "Speaker_Container", "RealtimeASRSettings"]);
    // The models and servers start open while speech recognition on the bundled server has no model (#1230).
    assert.match(page, /<EngineGroup group="speechcpp" inUse=\{!apiInUse\}>\s*<AsrServer \/>[\s\S]*?<SourceModels \/>[\s\S]*?<SpeechServers profiles=\{\["asr"\]\} needed=\{asrModelsNeeded\} \/>\s*<\/EngineGroup>\s*<EngineGroup group="api">\s*<CloudTranscription_Container \/>\s*<\/EngineGroup>/);
    assert.match(page, /<AdvancedSection [^>]*>\s*\{scope\.micRecognition \? <Mic_Container \/>[\s\S]*?<\/OutOfScope>\}\s*\{scope\.listening \? <Speaker_Container \/>[\s\S]*?<\/OutOfScope>\}\s*<RealtimeASRSettings \/>\s*<\/AdvancedSection>/);
    const section = (name: string) => source.split(`const ${name} = () => {`)[1].split("\n};")[0];
    // The word filter is a list people edit; it stays in sight. The three numbers are folded.
    assert.match(section("Mic_Container"), /<MicWordFilter_Box \/>\s*<TimingFold record=\{currentMicRecordTimeout\.data\} phrase=\{currentMicPhraseTimeout\.data\} queue=\{currentMicMaxWords\.data\}>\s*<MicRecordTimeout_Box \/>\s*<MicPhraseTimeout_Box \/>\s*<MicMaxWords_Box \/>\s*<\/TimingFold>/);
    assert.match(section("Speaker_Container"), /<TimingFold record=\{currentSpeakerRecordTimeout\.data\} phrase=\{currentSpeakerPhraseTimeout\.data\} queue=\{currentSpeakerMaxWords\.data\}>\s*<SpeakerRecordTimeout_Box \/>\s*<SpeakerPhraseTimeout_Box \/>\s*<SpeakerMaxWords_Box \/>\s*<\/TimingFold>/);
    // Whisper's thresholds and model choice went with the engine (#288): the engine choice stands alone.
    assert.doesNotMatch(section("TranscriptionEngine_Container"), /thresholds_title|AvgLogprob|NoSpeechProb|WhisperWeightType|ComputeDevice/);

    const runtime = hooks();
    const SetupSection = () => null;
    const dependencies = Object.fromEntries([...source.matchAll(/from "([^"]+)"/g)].map(match => [match[1], {}]));
    const t = (key: string, options?: Record<string, unknown>) => options ? `${key}:${Object.values(options).join(",")}` : key;
    const transcription = await loadModule<typeof import("./setting_section/setting_box/transcription/Transcription.tsx")>(new URL("./setting_section/setting_box/transcription/Transcription.tsx", import.meta.url), runtime, {
        ...dependencies, react: runtime.api,
        "../../../../../../logics/setup/useRecognitionState": { useRecognitionState: () => ({ state: "ready", server: "bundled" }) }, "@useI18n": { useI18n: () => ({ t }) },
        "@logics_configs": { useTranscription: () => ({ currentMicRecordTimeout: { data: 3 }, currentMicPhraseTimeout: { data: 5 }, currentMicMaxWords: { data: 10 },
            currentSpeakerPhraseTimeout: { data: 4 }, currentSelectableTranscriptionEngines: { data: [] }, currentSelectedTranscriptionEngine: { data: "SpeechCpp" } }) },
        "../../../../../../logics/configs/cloudTranscription": { CLOUD_TRANSCRIPTION_ENGINES: [], cloudTranscriptionEngine: () => null },
        "../_components/setup_section/SetupSection": { SetupSection },
    });
    const drawnPage = runtime.render(transcription.Transcription);
    // The line of 「詳細設定」 shows the pauses that end a message; the APIs are no longer in it.
    const line = find(drawnPage, node => node.props?.status?.startsWith?.("config_page.advanced_status"));
    assert.ok(line);
    assert.equal(line.props.status, "config_page.advanced_status.transcription:5,4");
    const mic = find(drawnPage, node => componentName(node) === "Mic_Container");
    assert.ok(mic);
    const fold = find(draw(mic), node => componentName(node) === "TimingFold");
    assert.ok(fold);
    const drawn = draw(fold);
    assert.ok(drawn);
    assert.equal(drawn.type, SetupSection);
    assert.equal(drawn.props.title, "config_page.transcription.timing_title");
    assert.equal(drawn.props.status, "config_page.transcription.timing_status:3,5,10");
    assert.equal(drawn.props.attention, undefined, "closed until opened");
});

test("each API speech recognition provider is one fold; the selected one stays open, and the user's own server is marked as theirs", async () => {
    const runtime = hooks();
    const SetupSection = () => null;
    const source = readFileSync(new URL("./setting_section/setting_box/transcription/Transcription.tsx", import.meta.url), "utf8");
    const dependencies = Object.fromEntries([...source.matchAll(/from "([^"]+)"/g)].map(match => [match[1], {}]));
    const engines = [{ id: "Groq_Whisper", base: "GroqWhisper", key: "groq_whisper" }, { id: "Deepgram", base: "Deepgram", key: "deepgram" },
        { id: "Custom_Whisper", base: "CustomWhisper", key: "custom_whisper", has_url: true, own: true }];
    const state = { currentSelectedTranscriptionEngine: { data: "Deepgram" }, currentSelectableTranscriptionEngines: { data: ["SpeechCpp", "Groq_Whisper", "Deepgram"] },
        currentCustomWhisperURL: { data: "" }, currentMicPhraseTimeout: { data: 5 }, currentSpeakerPhraseTimeout: { data: 4 },
        getSelectableTranscriptionEngines() {}, getSelectedTranscriptionEngine() {},
        ...Object.fromEntries(engines.map(engine => [`current${engine.base}AuthKey`, { data: null }])) };
    const transcription = await loadModule<typeof import("./setting_section/setting_box/transcription/Transcription.tsx")>(new URL("./setting_section/setting_box/transcription/Transcription.tsx", import.meta.url), runtime, {
        ...dependencies, react: runtime.api,
        "../../../../../../logics/setup/useRecognitionState": { useRecognitionState: () => ({ state: "ready", server: "bundled" }) }, "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
        "@logics_configs": { useTranscription: () => state },
        "../../../../../kit/index.ts": kitStandIns,
        "../../../../../../logics/configs/cloudTranscription": { CLOUD_TRANSCRIPTION_ENGINES: engines,
            cloudTranscriptionEngine: (id: unknown) => engines.find(engine => engine.id === id) ?? null },
        "../_components/setup_section/SetupSection": { SetupSection },
    });
    const page = runtime.render(transcription.Transcription);
    // The folds are in the API group (#414), no longer inside 「詳細設定」.
    const group = find(page, node => node.props?.group === "api");
    assert.ok(group);
    const cloud = find(group, node => componentName(node) === "CloudTranscription_Container");
    assert.ok(cloud);
    // A value's children, read as node?.props?.children reads them.
    const childrenOf = (node: unknown): unknown => typeof node === "object" && node !== null ? Reflect.get(node, "props")?.children : undefined;
    const text = (node: unknown): string => typeof node === "string" ? node : [childrenOf(node)].flat().map(text).join("");
    const folds = all(drawWith(runtime, cloud), node => node.type === SetupSection)
        .map(node => [text(node.props.title), node.props.status.split(".").at(-1), node.props.attention]);
    assert.deepEqual(folds, [
        ["config_page.transcription.select_transcription_engine.engines.groq_whisper", "provider_ready", false],
        ["config_page.transcription.select_transcription_engine.engines.deepgram", "provider_in_use", true],
        ["config_page.transcription.select_transcription_engine.engines.custom_whisper config_page.transcription.select_transcription_engine.badge_own", "provider_not_set", false],
    ]);
    // The mark is the catalogs' badge for what the user added: the kit's Badge with the dashed edge.
    const lastFold = all(drawWith(runtime, cloud), node => node.type === SetupSection).at(-1);
    assert.ok(lastFold);
    const badge = find(lastFold.props.title, node => node.type === kitStandIns.Badge);
    assert.ok(badge);
    assert.deepEqual([badge.props.tone, badge.props.variant], ["strong", "dashed"]);
    const groupDrawn = draw(group);
    assert.ok(groupDrawn);
    assert.equal(groupDrawn.props["data-engine-group"], "api");
    assert.equal(find(groupDrawn, node => node.props?.["data-setting-id"])?.props["data-setting-id"], "cloud_section", "the settings search still leads here");
});

test("the VRChat page no longer carries chat reading; it ends with the way to that page", async () => {
    const runtime = hooks(), opened: string[] = [];
    const source = readFileSync(new URL("./setting_section/setting_box/vrchat/Vrchat.tsx", import.meta.url), "utf8");
    assert.doesNotMatch(source, /ocr\/Ocr/);
    const dependencies = Object.fromEntries([...source.matchAll(/from "([^"]+)"/g)].map(match => [match[1], {}]));
    const ja = readLocale("ja");
    const t = (key: string, values: Record<string, string>) => textAt(ja, key).replace(/\{\{(\w+)\}\}/g, (_, name: string) => values[name]);
    const store = { "@store": { useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (id: string) => opened.push(id) }) } };
    const pagePointer = await loadModule<typeof import("./setting_section/setting_box/_components/page_pointer/PagePointer.tsx")>(new URL("./setting_section/setting_box/_components/page_pointer/PagePointer.tsx", import.meta.url), runtime, {
        ...store, "@useI18n": { useI18n: () => ({ t }) }, "../form_row/FormRow": { FormRow: () => null },
        "../../../../../../../logics/configs/revealSetting.ts": { revealSetting() {} },
        "../../../../sidebar_section/SidebarSection.tsx": { TabIcon: () => null },
    });
    const vrchat = await loadModule<typeof import("./setting_section/setting_box/vrchat/Vrchat.tsx")>(new URL("./setting_section/setting_box/vrchat/Vrchat.tsx", import.meta.url), runtime, {
        ...dependencies, ...store, react: runtime.api, "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
        "@logics_configs": { useOthers: () => ({ currentEnableNotificationVrcSfx: { data: true }, currentEnableVrcMicMuteSync: { data: false } }) },
        "../_components/page_pointer/PagePointer": pagePointer,
        "../_components/hint/Hint": { HintDescriptions: "hints" },
    });
    // The page keeps its rows' descriptions out of sight, as hints (#614).
    const wrapped = runtime.render(vrchat.Vrchat);
    assert.equal(wrapped.type, "hints");
    const page = wrapped.props.children;
    const last = page.props.children.at(-1);
    const pointer = last.type(last.props);
    // The heading and the button that names the page; no sentence repeats where the settings are.
    assert.equal(pointer.props.children.length, 2);
    const link = pointer.props.children[1];
    assert.equal(link.type, pagePointer.PageLinkButton);
    const button = find(runtime.render(link.type, link.props), node => node.type === "button");
    assert.ok(button);
    const words = find(button, node => node.type === "span" && typeof node.props.children === "string");
    assert.ok(words);
    assert.equal(words.props.children, "「チャット読み取り（OCR）」を開く");
    button.props.onClick();
    assert.deepEqual(opened, ["ocr"]);
    for (const language of ["en", "ja"]) {
        const strings = readLocale(language);
        assert.equal(typeof localeAt(strings, "config_page.page_link.open"), "string");
        for (const key of ["timing_title", "timing_status"]) assert.equal(typeof localeAt(strings, `config_page.transcription.${key}`), "string");
    }
});

test("each translation provider is one fold that says whether it can be used; the one in use stays open", async () => {
    const runtime = hooks();
    const engines = [{ id: "DeepL_API", label: "DeepL API", is_available: true }, { id: "Gemini_API", label: "Gemini API", is_available: false },
        { id: "Ollama", label: "Ollama", is_available: true }];
    const selected = { 1: "CTranslate2", 2: "Ollama", 3: "CTranslate2" };
    const SetupSection = () => null;
    const source = readFileSync(new URL("./setting_section/setting_box/translation/Translation.tsx", import.meta.url), "utf8");
    const dependencies = Object.fromEntries([...source.matchAll(/from "([^"]+)"/g)].map(match => [match[1], {}]));
    const translation = await loadModule<typeof import("./setting_section/setting_box/translation/Translation.tsx")>(new URL("./setting_section/setting_box/translation/Translation.tsx", import.meta.url), runtime, {
        ...dependencies, react: runtime.api,
        "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
        "@store": { useStore_TranslationEngines: () => ({ currentTranslationEngines: { data: engines } }),
            useStore_SelectedTranslationEngines: () => ({ currentSelectedTranslationEngines: { data: selected } }) },
        "../_components/setup_section/SetupSection": { SetupSection },
        // The translation catalog (#413) has cards, not provider folds.
        "./TranslationCatalog": { TranslationCatalogGroup: () => null },
        "../../../../../kit/index.ts": { Badge: "badge" },
        // The page asks for the catalog, and reads the line of its 「詳細設定」 (#1266).
        "@logics_configs": { useTranslation: () => ({}) },
        "../../../../../../logics/translation/useTranslationCatalog": { useTranslationCatalog: () => ({ send() {} }) },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/lead/Lead": { Lead: "lead" },
    });
    // Translation's own sections are not exported; draw them through the page.
    const page = runtime.render(translation.Translation);
    // The page shows its descriptions as hints (#614): everything is inside HintDescriptions.
    assert.equal(page.type, "hints");
    const folds: [string, unknown, unknown, unknown][] = [];
    // The APIs and the servers of one's own are the page's API part, in sight (#1266 ★17); a
    // provider a preset uses stays open.
    const api = [page.props.children.props.children].flat().find(node => node.props?.group === "api");
    assert.ok(api);
    // The part starts with what an LLM engine is sent, once: the sentence, and its details as the hint.
    const [lead, ...sections] = [api.props.children].flat().filter(node => node.props?.group !== "api");
    assert.deepEqual([lead.type, lead.props.text, lead.props.details],
        ["lead", "config_page.translation.llm_privacy_lead", "config_page.translation.llm_privacy_desc"]);
    for (const section of sections) {
        const drawn = section.type(section.props);
        if (!drawn) continue;
        for (const provider of all(drawn, node => typeof node.props?.id === "string" && typeof node.type === "function")) {
            const fold = draw(provider);
            assert.ok(fold);
            assert.equal(fold.type, SetupSection);
            folds.push([provider.props.id, fold.props.title, fold.props.status, fold.props.attention]);
        }
    }
    assert.deepEqual(folds.map(fold => fold[0]), ["DeepL_API", "Google_Cloud_API", "Papago_API", "Plamo_API", "Gemini_API", "OpenAI_API",
        "Groq_API", "OpenRouter_API", "LMStudio", "Ollama", "OpenAI_Compatible"]);
    const by = Object.fromEntries(folds.map(([id, ...rest]) => [id, rest]));
    assert.deepEqual(by.DeepL_API, ["DeepL API", "config_page.translation.provider_ready", false]);
    assert.deepEqual(by.Gemini_API, ["Gemini API", "config_page.translation.provider_not_set", false]);
    // A server of one's own is marked as the user's (#1266 T-8).
    const [ollamaTitle, ...ollama] = by.Ollama;
    assert.deepEqual(ollama, ["config_page.translation.provider_in_use", true]);
    const titleParts: unknown[] = [treeNode(ollamaTitle)?.props.children].flat();
    assert.deepEqual(titleParts.map(part => { const node = treeNode(part); return node?.type === "badge" ? `badge ${node.props.children}` : part; }),
        ["Ollama", " ", "badge translation_catalog.kind.local_server"]);
    assert.deepEqual(by.Plamo_API, ["Plamo_API", "config_page.translation.provider_not_set", false], "an engine the list does not know keeps its id");
});
