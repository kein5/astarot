import assert from "node:assert/strict";
import { test } from "vitest";
import { readFileSync } from "node:fs";
import { componentName, hooks, kitStandIns, loadModule, nodesIn } from "../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../logics/test/hookHarness.ts";
import { ui_configs } from "../../../logics/ui_configs.ts";
import * as languageNames from "../../../logics/common/languageNames.ts";
import * as logFontSize from "../../../logics/main/logFontSize.ts";
import { EVERYTHING_SCOPE, presetScope } from "../../../logics/configs/presetSurfaces.ts";
import type { PresetScope, ScopeSwitches } from "../../../logics/configs/presetSurfaces.ts";

// #1571 (3.2 and 3.4 of docs/design/information-architecture/usage-presets-review-2026-11-30.md):
// what the pages fold, keep or bring into sight for the purposes and the environment picked. A part
// out of scope is folded (the harness draws the fold as <details data-out-of-scope>), never removed.

const box = (path: string) => new URL(`./setting_section/setting_box/${path}`, import.meta.url);
const t = (key: string, variables?: object) => variables ? `${key} ${JSON.stringify(variables)}` : key;
const ok = (data: unknown) => ({ state: "ok", data });
const scopeOf = (picked: string[] | null, environment = "both", on: ScopeSwitches = {}) => presetScope(picked, environment, on);
const scoped = (scope: PresetScope) => ({ "../../../../../../logics/configs/usePresetScope.ts": { usePresetScope: () => scope } });
// A hook of settings: the values given, every other current value empty, every action a no-op.
const settings = (values: Record<string, unknown> = {}) => new Proxy({}, { get: (_, key) => {
    const name = String(key);
    if (name in values) return values[name];
    if (name.startsWith("current")) return ok(null);
    return () => undefined;
} });
// The parts of a drawn page, by the names of their components, and what the folds out of scope name.
const parts = (tree: unknown) => nodesIn(tree).map(node => componentName(node) ?? node.type).filter(name => typeof name === "string");
// A fold out of scope is drawn as its element (the harness draws the page's own component only).
const isFold = (node: TreeNode) => componentName(node) === "OutOfScope" || componentName(node) === "OutOfScopeSection";
const foldName = (node: TreeNode): string => node.props.name ?? node.props.title;
const folded = (tree: unknown) => nodesIn(tree).filter(isFold);

test("the scope narrows only for specific purposes, keeps what is on, and reads the environment", () => {
    assert.equal(scopeOf(null), EVERYTHING_SCOPE);
    assert.equal(scopeOf(["all"], "desktop"), EVERYTHING_SCOPE, "Everything shows the pages whole, wherever the app is used");
    const silent = scopeOf(["nonverbal"]);
    assert.deepEqual([silent.specific, silent.micRecognition, silent.listening, silent.microphone, silent.quickChat], [true, false, true, false, true]);
    // Mic input turned on elsewhere keeps its settings and the microphone in scope.
    assert.deepEqual([scopeOf(["nonverbal"], "both", { transcriptionSend: true }).micRecognition, scopeOf(["nonverbal"], "both", { transcriptionSend: true }).microphone], [true, true]);
    const voice = scopeOf(["voice_changer"]);
    assert.deepEqual([voice.micRecognition, voice.listening, voice.microphone], [false, false, true], "the voice changer needs the microphone, not recognition");
    assert.deepEqual([scopeOf(["voice_changer"], "both", { transcriptionReceive: true }).listening], [true]);
    const captions = scopeOf(["accessibility"], "desktop");
    assert.deepEqual([captions.accessibility, captions.vr, captions.desktop, captions.quickChat, captions.windowKey], [true, false, true, true, true]);
    assert.deepEqual([scopeOf(["translation"], "vr").desktop, scopeOf(["translation"], "vr").hexagram, scopeOf(["translation"], "vr").quickChat], [false, false, false]);
    assert.equal(scopeOf(["translation"], "desktop", { smallLog: true }).vr, true, "a VR caption that is on keeps VR's sections on the desktop");
});

test("the Device page folds the microphone or the speaker the purposes picked do not use, and keeps the other", async () => {
    const load = async (scope: PresetScope) => {
        const runtime = hooks();
        const module = await loadModule<typeof import("./setting_section/setting_box/device/Device.tsx")>(box("device/Device.tsx"), runtime, {
            ...scoped(scope),
            "@useI18n": { useI18n: () => ({ t }) },
            "./VoiceRouteSettings": { VoiceRouteSettings: "voice-route" },
            "@store": { useStore_IsBreakPoint: () => ({ currentIsBreakPoint: ok(false) }) },
            "@ui_configs": { ui_configs: {} },
            "@logics_configs": { useDevice: () => settings(), useTranscription: () => ({ currentSelectedTranscriptionEngine: { data: "SpeechCpp" } }) },
            // What the realtime captions listen to (#1510): nothing yet.
            "../../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({ settings: null, endpoints: {}, send: () => {} }) },
            "../../../../../../logics/transcription/realtimeSourceInUse": { realtimeSourceInUse: () => null },
            "../../../../../../logics/configs/cloudTranscription": { CLOUD_TRANSCRIPTION_ENGINES: [] },
            "../_templates/Templates": { MultiDropdownMenuContainer: "dropdowns" },
            "../_components": { SectionLabelComponent: "section-label", LabelComponent: "label", DropdownMenu: "dropdown", ThresholdComponent: "threshold", RadioButton: "radio", SettingSwitch: "switch" },
            "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
            "../_components/page_pointer/PagePointer": { PagePointer: "page-pointer" },
            "../_components/hint/Hint": { HintDescriptions: "hints" },
        });
        return runtime.render(module.Device);
    };
    const whole = await load(EVERYTHING_SCOPE);
    assert.deepEqual(folded(whole), []);
    // Silent: Listening's speaker in sight, the microphone folded, in its place and in 「詳細設定」.
    const silent = await load(scopeOf(["nonverbal"]));
    assert.deepEqual(folded(silent).map(node => [foldName(node), componentName(node.props.children)]),
        [["config_page.device.section_label_mic", "MicContainer"], ["config_page.device.section_label_mic", "MicContainer"]]);
    // The voice changer alone: the microphone in sight, the speaker folded.
    const voice = await load(scopeOf(["voice_changer"]));
    assert.deepEqual(folded(voice).map(foldName), ["config_page.device.section_label_speaker", "config_page.device.section_label_speaker"]);
    // Both: nothing folded.
    assert.deepEqual(folded(await load(scopeOf(["voice_changer", "accessibility"]))), []);
});

test("the Appearance page brings the log's legibility out for captions and reading support, and folds the hexagram in VR unless it is on", async () => {
    const load = async (scope: PresetScope) => {
        const runtime = hooks();
        const module = await loadModule<typeof import("./setting_section/setting_box/appearance/Appearance.tsx")>(box("appearance/Appearance.tsx"), runtime, {
            ...scoped(scope),
            "@useI18n": { useI18n: () => ({ t, i18n: { language: "en" } }) },
            "../../../../../../logics/common/languageNames.ts": languageNames,
            "../../../../../../logics/main/logFontSize.ts": logFontSize,
            "@ui_configs": { ui_configs },
            "@store": { useStore_SelectableFontFamilyList: () => ({ currentSelectableFontFamilyList: ok({}) }) },
            "@logics_common": { useWindow: () => ({ asyncUpdateBreakPoint: () => undefined }) },
            "@logics_configs": { useAppearance: () => settings() },
            "./ThemePicker": { ThemeContainer: "theme" },
            "./TrayCompanion": { SystemTray: "system-tray", TrayCompanion: "tray-companion" },
            "../_templates/Templates": { SliderContainer: "slider", DropdownMenuContainer: "dropdown", RadioButtonContainer: "radio", SwitchContainer: "switch" },
            "../_components": { SectionLabelComponent: "section-label" },
            "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
            "../_components/hint/Hint": { HintDescriptions: "hints" },
            "../shared_items/SharedItems": { AutoClearMessageInputBoxContainer: "auto-clear", ConvertMessageToHiraganaContainer: "hiragana", ConvertMessageToRomajiContainer: "romaji" },
        });
        const page = runtime.render(module.Appearance);
        const fold = nodesIn(page).find(node => node.type === "advanced");
        assert.ok(fold);
        const inFold = [fold.props.children].flat().filter(Boolean).flatMap((group: TreeNode) => parts(group));
        const outside = [page.props.children.props.children].flat().filter(Boolean).filter((node: TreeNode) => node !== fold).flatMap((group: TreeNode) => parts(group));
        return { inFold, outside };
    };
    const whole = await load(EVERYTHING_SCOPE);
    assert.ok(whole.inFold.includes("MessageLogUiScalingContainer") && whole.inFold.includes("hiragana"));
    assert.ok(whole.outside.includes("tray-companion") && !whole.inFold.includes("tray-companion"));
    const captions = await load(scopeOf(["accessibility"], "vr"));
    for (const name of ["MessageLogUiScalingContainer", "FontFamilyContainer", "hiragana", "romaji"]) {
        assert.ok(captions.outside.includes(name) && !captions.inFold.includes(name), name);
    }
    assert.ok(captions.inFold.includes("TransparencyContainer"), "the window's transparency stays in 「詳細設定」");
    assert.ok(captions.inFold.includes("tray-companion"), "in VR the hexagram is in 「詳細設定」");
    assert.ok(captions.outside.includes("system-tray"), "the system tray stays in sight in every environment (#1453)");
    const hexagramOn = await load(scopeOf(["accessibility"], "vr", { hexagram: true }));
    assert.ok(!hexagramOn.inFold.includes("tray-companion"), "a hexagram that is on stays in sight");
});

test("the Hotkeys page brings Quick Chat's key out for silent users and on the desktop, and the window's key on the desktop", async () => {
    const load = async (scope: PresetScope) => {
        const runtime = hooks();
        const module = await loadModule<typeof import("./setting_section/setting_box/hotkeys/Hotkeys.tsx")>(box("hotkeys/Hotkeys.tsx"), runtime, {
            ...scoped(scope),
            "@logics_configs": { useExperimentalFeature: () => false, useHotkeys: () => ({ currentHotkeys: ok({}), setHotkeys: () => undefined }) },
            "../_templates/Templates": { HotkeysEntryContainer: "hotkey" },
            "@tauri-apps/api/core": { invoke: async () => "native" },
            "@logics_common": { useIsOpenedConfigPage: () => ({ setIsOpenedConfigPage: () => undefined }) },
            "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
            "../_components": { SectionLabelComponent: "section-label" },
            "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
            "../_components/hint/Hint": { HintDescriptions: "hints" },
            "astarot-segal": kitStandIns,
            "../_components/page_pointer/PagePointer": { PagePointer: "page-pointer" },
        });
        const page = runtime.render(module.Hotkeys);
        const fold = nodesIn(page).find(node => node.type === "advanced");
        assert.ok(fold);
        const top = [page.props.children.props.children].flat().filter(Boolean).map((node: TreeNode) => componentName(node) ?? node.type);
        return { top, inFold: [fold.props.children].flat().filter(Boolean).map((node: TreeNode) => [componentName(node) ?? node.type, node.props?.windowKey]) };
    };
    const whole = await load(EVERYTHING_SCOPE);
    assert.deepEqual(whole.top, ["readout", "StopHotkeysContainer", "advanced"]);
    assert.deepEqual(whole.inFold.slice(0, 2), [["QuickChatHotkeyContainer", undefined], ["ToggleHotkeysContainer", undefined]]);
    const silent = await load(scopeOf(["nonverbal"], "vr"));
    assert.deepEqual(silent.top, ["readout", "StopHotkeysContainer", "QuickChatHotkeyContainer", "advanced"]);
    assert.deepEqual(silent.inFold[0], ["ToggleHotkeysContainer", undefined]);
    const desktop = await load(scopeOf(["translation"], "desktop"));
    assert.deepEqual(desktop.top, ["readout", "StopHotkeysContainer", "QuickChatHotkeyContainer", "WindowHotkeyContainer", "advanced"]);
    assert.deepEqual(desktop.inFold[0], ["ToggleHotkeysContainer", false], "the window's key is not listed twice");
});

test("Captions and VR folds SteamVR's part on the desktop, the desktop captions' switch in VR, and brings the captions' look out for captions and reading support", async () => {
    const load = async (scope: PresetScope, values: Record<string, unknown> = {}) => {
        const runtime = hooks();
        const module = await loadModule<typeof import("./setting_section/setting_box/vr/Vr.tsx")>(box("vr/Vr.tsx"), runtime, {
            ...scoped(scope),
            "@useI18n": { useI18n: () => ({ t }) },
            "@ui_configs": { ui_configs },
            "../_components": { Slider: "slider", SectionLabelComponent: "section-label" },
            "../_components/form_row/FormRow": { FormRow: "form-row" },
            "../_templates/Templates": { RadioButtonContainer: "radio", SwitchContainer: "switch" },
            "../_components/page_pointer/PagePointer": { PagePointer: "page-pointer" },
            "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
            "../_components/hint/Hint": { HintDescriptions: "hints" },
            "@common_components": { ResetButton: "reset" },
            "@logics_configs": { useVr: () => settings({ currentOverlaySmallLogSettings: ok(ui_configs.overlay_small_log_default_settings),
                currentOverlayLargeLogSettings: ok(ui_configs.overlay_large_log_default_settings), ...values }) },
            "@logics_common": { useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: ok(true) }) },
            "@utils": { randomIntMinMax: () => 1 },
            "./DesktopCaptionOverlay": { DesktopCaptionOverlay: "desktop-caption" },
            "./OverlayFontFamily": { OverlayFontFamily: "overlay-font" },
            "./SteamVrAutoLaunch": { SteamVrAutoLaunch: "steamvr-auto-launch" },
            "./VrPanelSettings": { VrPanelSettings: "vr-panel-settings" },
            "../../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
            "astarot-segal": kitStandIns,
        });
        const page = runtime.render(module.Vr);
        const top = [page.props.children.props.children].flat().filter(Boolean) as TreeNode[];
        const fold = top.find(node => node.type === "advanced");
        assert.ok(fold);
        const inFold = [fold.props.children].flat().filter(Boolean) as TreeNode[];
        const name = (node: TreeNode) => isFold(node) ? `fold:${foldName(node)}`
            : node.type === "desktop-caption" ? `desktop-caption:${node.props.part}` : node.props?.["data-setting-id"] ?? componentName(node) ?? node.type;
        return { top: top.map(name), inFold: inFold.map(name), folds: folded(page) };
    };
    const whole = await load(EVERYTHING_SCOPE);
    assert.deepEqual(whole.top, ["div", "desktop-caption:enable", "steamvr-auto-launch", "vr-panel-settings", "advanced"]);
    assert.deepEqual(whole.inFold, ["vr_overlay", "desktop-caption:details", "CommonSettingsContainer", "restore_default_settings"]);
    // The desktop: SteamVR's switches, its launch and the VR UI under one closed bar.
    const desktop = await load(scopeOf(["translation"], "desktop"));
    assert.deepEqual(desktop.top, ["desktop-caption:enable", "fold:config_page.vr.vr_fold.title", "advanced"]);
    assert.deepEqual(desktop.inFold, ["fold:config_page.vr.vr_fold.title", "desktop-caption:details", "CommonSettingsContainer", "fold:config_page.vr.vr_fold.title"]);
    // A VR caption that is on, or SteamVR's launch, keeps VR's part in sight on the desktop.
    assert.deepEqual((await load(scopeOf(["translation"], "desktop", { smallLog: true }))).top, ["div", "desktop-caption:enable", "steamvr-auto-launch", "vr-panel-settings", "advanced"]);
    assert.deepEqual((await load(scopeOf(["translation"], "desktop"), { currentSteamVrAutoLaunch: ok({ available: true, enabled: true }) })).top[0], "div");
    // The VR UI turned on keeps it too (#1077, decision 9 (a)): it was set up for VR.
    assert.deepEqual((await load(scopeOf(["translation"], "desktop"), { currentIsEnabledOverlayVrPanel: ok(true) })).top, ["div", "desktop-caption:enable", "steamvr-auto-launch", "vr-panel-settings", "advanced"]);
    // VR: the desktop captions' switch is in 「詳細設定」, unless they are on.
    const vr = await load(scopeOf(["translation"], "vr"));
    assert.deepEqual(vr.top, ["div", "steamvr-auto-launch", "vr-panel-settings", "advanced"]);
    assert.deepEqual(vr.inFold[0], "desktop-caption:enable");
    assert.deepEqual((await load(scopeOf(["translation"], "vr", { desktop: true }))).top[1], "desktop-caption:enable");
    // Captions and reading support: the captions' look and font above 「詳細設定」 for the environments in use.
    const captions = await load(scopeOf(["accessibility"], "both"));
    assert.deepEqual(captions.top, ["div", "desktop-caption:enable", "steamvr-auto-launch", "vr-panel-settings", "vr_overlay", "desktop-caption:details", "overlay-font", "advanced"]);
    assert.deepEqual(captions.inFold, ["CommonSettingsContainer", "restore_default_settings"]);
    assert.deepEqual(captions.inFold.length, 2);
});

test("the speech recognition page folds an input's settings the purposes do not use, and offers who speaks for captions and reading support", () => {
    const source = readFileSync(box("transcription/Transcription.tsx"), "utf8");
    const page = source.split("export const Transcription = () => {")[1].split("\n};")[0];
    assert.match(page, /\{scope\.accessibility && <ScopeRevealRow [^>]*target=\{DIARIZATION_SETTING_ID\}/);
    assert.match(source, /const DIARIZATION_SETTING_ID = "asr_diarization_model";/);
    // The row leads to the diarization model's path, whose wrapper carries that id.
    assert.match(readFileSync(box("advanced_settings/SpeechServers.tsx"), "utf8"), /<div data-setting-id="asr_diarization_model">\s*<FormRow label=\{t\("speech_servers\.diarization_model"\)\}/);
    // The cloud APIs: the ones set up in sight, the others in one fold, under specific purposes only.
    const cloud = source.split("const CloudTranscription_Container = () => {")[1].split("\n};")[0];
    assert.match(cloud, /if \(!scope\.specific\) return <>\{providers\(CLOUD_TRANSCRIPTION_ENGINES\)\}\{rest\}<\/>;/);
    assert.match(cloud, /configuredProviders\(keys, \[selected\]\)/);
    assert.match(cloud, /<SetupSection title=\{t\("config_page\.transcription\.cloud_fold\.title"\)\} status=\{status\}>/);
});

test("the translation page keeps the APIs set up in sight and folds the rest under specific purposes", () => {
    const source = readFileSync(box("translation/Translation.tsx"), "utf8");
    const scopedPart = source.split("const ScopedApiProviders = () => {")[1].split("\n};")[0];
    assert.match(scopedPart, /const setUp = configuredProviders\(keys, chosen\);/);
    // A key saved, a server that answers, or an engine a language preset uses counts as set up.
    assert.match(scopedPart, /Object\.values\(currentSelectedTranslationEngines\.data \?\? \{\}\)[\s\S]*engine\.is_available === true/);
    assert.match(scopedPart, /<ExternalTranslationAPI_Container shown=\{id => setUp\.includes\(id\)\} \/>[\s\S]*<SetupSection title=\{t\("config_page\.translation\.apis_fold\.title"\)\} status=\{status\}>\s*<ExternalTranslationAPI_Container shown=\{id => !setUp\.includes\(id\)\} \/>\s*<LocalLLM_Container shown=\{id => !setUp\.includes\(id\)\} \/>/);
});

test("Quick settings leave the VR subtitle overlay out on the desktop unless it is on or being switched", () => {
    const source = readFileSync(new URL("../main_page/main_section/top_bar/right_side_components/RightSideComponents.tsx", import.meta.url), "utf8");
    assert.match(source, /const vrOverlay = scope\.vr \|\| overlay\.on \|\| overlay\.pending;/);
    assert.match(source, /\{vrOverlay && <OpenQuickSettingButton\s+label=\{t\("config_page\.vr\.section_label_overlay"\)\}/);
    assert.match(source, /\{vrOverlay && <button type="button" className=\{styles\.menu_link\} onClick=\{openOverlaySettings\}>/);
});

test("every fold out of scope is a native details element the settings search opens", () => {
    const source = readFileSync(box("_components/preset_scope/PresetScope.tsx"), "utf8");
    assert.match(source, /<Fold size="link" data-out-of-scope summary=\{t\("config_page\.common\.out_of_scope", \{ name \}\)\}>/);
    assert.match(source, /<div data-out-of-scope><SetupSection title=\{title\} status=\{status\}>/);
    assert.match(readFileSync(box("_components/fold/Fold.tsx"), "utf8"), /<details /);
    assert.match(readFileSync(new URL("../../../logics/configs/revealSetting.ts", import.meta.url), "utf8"), /if \(ancestor\.tagName === "DETAILS"\) \(ancestor as HTMLDetailsElement\)\.open = true;/);
});
