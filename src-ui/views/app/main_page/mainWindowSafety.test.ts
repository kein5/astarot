import assert from "node:assert/strict";
import * as usagePresetsModule from "../../../logics/configs/usagePresets.ts";
import { readFileSync } from "node:fs";
import { Children } from "react";
import { test, vi } from "vitest";
import type { TFunction } from "i18next";
import { styleOf } from "../../../logics/test/styleSource.ts";
import { hooks, loadModule, find, findIn, unchecked, draw, treeNode, kitStandIns } from "../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../logics/test/hookHarness.ts";
import { loadBridgeStore } from "../../../logics/test/bridgeHarness.ts";
import { chunkArray } from "../../../logics/utils.ts";
import * as captionState from "../../../logics/transcription/realtimeCaptionState.ts";
import { loadVoiceControls, seedVoice } from "../../../logics/test/voiceControlsHarness.ts";
import * as featureLabel from "../../../logics/common/featureLabel.ts";
import * as switchBlocksModule from "../../../logics/main/switchBlocks.ts";
import { serverWaitAllWords } from "../../../logics/main/serverWait.ts";
import * as sameLanguage from "../../../logics/main/sameLanguage.ts";
import * as translatorLabel from "../../../logics/main/translatorLabel.ts";
import * as translatorPlacement from "./sidebar_section/language_settings/translator_selector_open_button/translator_selector/translatorPlacement.ts";
import * as rootRem from "../../../logics/common/rootRem.ts";

type BridgeStore = Awaited<ReturnType<typeof loadBridgeStore>>;
type SwitchModule = typeof import("./sidebar_section/main_function_switch/MainFunctionSwitch.tsx");
type SwitchProps = Parameters<SwitchModule["SwitchContainer"]>[0];
interface SwitchSetup {
    blocks: Record<string, { reason: string; action: string | null }>;
    compact: boolean;
    prepared?: string[];
    presets?: string[] | null;
    // The switches the first-run setup leads to (#955), and those it was told are on.
    leads?: string[];
    settled?: string[];
}
// A part of the page drawn as React would call it.
type Part = (props?: unknown) => TreeNode;

// The main switches the core turns (the catalog's toggle, #1580).
const MAIN_FUNCTIONS = ["translation", "transcription_send", "transcription_receive", "ocr"] as const;

const icon = () => null;
const keydown = (control: TreeNode, key: string, repeat = false) => {
    let prevented = false;
    control.props.onKeyDown({ key, repeat, preventDefault() { prevented = true; } });
    assert.equal(prevented, true);
};
// Test data: a switch drawn with only the props its keys and clicks read.
const switchProps = (props: object) => unchecked<SwitchProps>(props);
// A control is drawn inside its tooltip, an element named "tooltip" that keeps the bubble's words
// in `title` (hookHarness). This is the control: the tooltip adds no role and takes no key.
const inTooltip = (tree: TreeNode): TreeNode => {
    assert.equal(tree.type, "tooltip");
    const control = treeNode(tree.props.children);
    assert.ok(control);
    return control;
};
// A main switch's row is the label of the kit's switch (D-19): the switch, as the kit's stand-in
// draws it (a <button role="switch">), named by the row and pressed through it.
const switchOf = (tree: TreeNode): TreeNode => {
    const row = inTooltip(tree);
    assert.equal(row.type, "label");
    const node = find(row, part => part.type === kitStandIns.Switch);
    assert.ok(node);
    assert.equal(row.props.htmlFor, node.props.id);
    const drawn = treeNode(kitStandIns.Switch(node.props));
    assert.ok(drawn);
    return drawn;
};
// The words a switch's state line shows now: its own words, or the one StableWords shows of every
// state the line keeps room for (#1364). null when the row draws no line: every row keeps one in
// the page for screen readers (#1366), out of sight while it has no words and no room to keep.
const stateLine = (row: TreeNode): { shown: unknown; kept?: unknown } | null => {
    const line = findIn(row, node => node.props.role === "status", "state line");
    if (line.props.className === "visually_hidden") return null;
    const words = findIn(line, node => /^main_switch_\w+_status$/.test(node.props.id ?? ""), "state's words").props.children;
    return words?.props?.words ? { shown: words.props.current, kept: words.props.words } : { shown: words };
};
// What a screen reader is given of a rendered tree (#1366): a part that is aria-hidden or hidden
// is left out with all it holds.
const hiddenFromReaders = (node: TreeNode) => [true, "true"].includes(node.props["aria-hidden"]) || node.props.hidden === true;
// The parts from the tree down to the one the predicate picks, or null.
const pathTo = (tree: unknown, predicate: (node: TreeNode) => boolean): TreeNode[] | null => {
    const node = treeNode(tree);
    if (!node) return null;
    if (predicate(node)) return [node];
    for (const child of Children.toArray(node.props.children)) {
        const rest = pathTo(child, predicate);
        if (rest) return [node, ...rest];
    }
    return null;
};
// The words a screen reader reads of a tree. StableWords reads only the word it shows (StableWords.test.ts).
const spoken = (tree: unknown): string => {
    if (typeof tree === "string" || typeof tree === "number") return String(tree);
    const node = treeNode(tree);
    if (!node || hiddenFromReaders(node)) return "";
    if (node.type === "stable-words") return String(node.props.current);
    return Children.toArray(node.props.children).map(spoken).join("");
};
// Test data: the engine's child process, only there: the switches check that one runs, nothing more.
const runningChild = () => unchecked<NonNullable<BridgeStore["stores"]["sessionRegistry"]["backend_subprocess"]>>({});
// Test data: a t of the test's own, which answers the key or records what it is asked.
const translate = (t: (key: string, options?: { page?: string }) => string) => unchecked<TFunction>(t);

// The caption sessions the switches read their status from (#1314): none by default.
const realtimeState: Record<string, unknown> = {};
// How loud the recorder hears each source while it recognises in place of the captions (#1622).
const recorderLevel: Record<string, unknown> = {};
// What a switch says while it waits for its server (#1393), with a t that answers the key: the
// first stage and the usual time, and every line the wait may show.
const firstWait = "main_page.server_wait.launching\nmain_page.server_wait.usual";
// The caption sources whose start a press of their switch stopped (useRealtimeASR's cancelStart).
const cancelledStarts: string[] = [];
const waitWords = serverWaitAllWords(translate(key => key));
// voice: the voice domain's fields as the core reported them (seedVoice), and `send`, which gets
// what the text to speech and voice changer switches send (voiceControlsHarness.ts).
const loadSwitches = async (b: BridgeStore, voice: { send?: (endpoint: string, data?: unknown) => unknown } & Record<string, unknown> = {},
    setup: SwitchSetup = { blocks: {}, compact: false }, starting = false) => {
    const requests: string[] = [];
    // The switches' presses and state are the logic's (#1329), on the voice domain of the test's store.
    const voiceControls = await loadVoiceControls(b.runtime, { sessionRegistry: b.stores.sessionRegistry, send: voice.send });
    seedVoice(voiceControls.voice, voice);
    const main = await loadModule<typeof import("../../../logics/main/useMainFunction.ts")>(new URL("../../../logics/main/useMainFunction.ts", import.meta.url), b.runtime, {
        "@store": b.stores,
        "../common/ipcClient.ts": { sendCommand: (endpoint: string) => requests.push(endpoint) },
    });
    const switches = await loadModule<SwitchModule>(new URL("./sidebar_section/main_function_switch/MainFunctionSwitch.tsx", import.meta.url), b.runtime, {
        "@store": b.stores,
        "@logics_common": { useIsBackendReady: b.stores.useStore_IsBackendReady },
        "../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({ state: realtimeState, recorderLevel,
            cancelStart: (source: string) => cancelledStarts.push(source) }) },
        "../../../../../logics/transcription/realtimeCaptionState": captionState,
        "../../../../../logics/voice/useVoiceControls.ts": voiceControls.controls,
        "../../../../../logics/common/featureLabel.ts": featureLabel,
        "../../../../../logics/main/switchBlocks": switchBlocksModule,
        // A tag name stands in for the words that keep the room of the longest (#1364).
        "../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
        "./BlockedSwitchDialog": { BlockedSwitchDialog: "blocked-switch-dialog" },
        // No forecast of what turning a switch on would add (#1925): MainFunctionSwitch.test.ts shows it.
        "../../../../../logics/resources/useResourceForecast.ts": { useResourceForecast: () => ({ currentResourceForecast: { data: null } }) },
        "../../../../../logics/resources/resourceForecast.ts": { forecastView: () => null },
        "../../../resource_usage/ForecastBars": { forecastTooltip: () => null },
        "../../../../../logics/main/useSwitchBlocks": { useSwitchBlocks: () => ({ blocks: setup.blocks, prepare: (action: string) => setup.prepared?.push(action) }) },
        "../../../../../logics/setup/useSetupLeads": { useSetupLeads: () => ({ leads: setup.leads ?? [], settle: (id: string) => setup.settled?.push(id) }) },
        "../../startupContext": { useIsStartingUp: () => starting },
        "@logics_main": { ...main, useIsMainPageCompactMode: () => ({ currentIsMainPageCompactMode: { data: setup.compact } }) },
        "@logics_configs": { useUsagePresets: () => ({ currentUsagePresets: { data: "presets" in setup ? setup.presets : ["all"] } }) },
        "../../../../../logics/configs/usagePresets.ts": usagePresetsModule,
    });
    return { ...switches, ...main, requests, voiceControls };
};

for (const key of ["Enter", " "]) test(`holding ${JSON.stringify(key)} cannot restart a main function after its stop acknowledgement`, async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    const s = await loadSwitches(b);
    for (const [id, endpoint] of [["translation", "translation"], ["transcription_send", "transcription_send"],
        ["transcription_receive", "transcription_receive"], ["ocr", "ocr_capture"]] as const) {
        const atom = b.stores.SWITCH_STATES[id].atomInstance;
        b.runtime.store.set(atom, { data: true, state: "ok" });
        const render = () => {
            const main = s.useMainFunction().switches[id];
            return switchOf(b.runtime.render(s.SwitchContainer, switchProps({ SvgComponent: icon, currentState: main.current,
                toggleFunction: main.toggle })));
        };
        const before = s.requests.length, control = render();
        keydown(control, key);
        // Even a second fresh event before React renders must use the synchronous pending guard.
        keydown(control, key);
        assert.deepEqual(s.requests.slice(before), [`/set/disable/${endpoint}`]);
        b.runtime.store.set(atom, { data: false, state: "ok" });
        keydown(render(), key, true);
        assert.deepEqual(s.requests.slice(before), [`/set/disable/${endpoint}`]);
        keydown(render(), key);
        assert.deepEqual(s.requests.slice(before), [`/set/disable/${endpoint}`, `/set/enable/${endpoint}`]);
    }
});

test("TTS and RVC ignore held keys but allow a fresh press to cancel their pending starts", async () => {
    const b = await loadBridgeStore(), sent: string[] = [];
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const voice = { status: { tts_generation: 1 }, ttsPending: { intent: true }, directOwner: "rvc",
        directPending: { intent: true }, directState: { observation_id: "one", pending: true },
        send: (endpoint: string) => sent.push(endpoint) };
    const s = await loadSwitches(b, voice);
    for (const id of ["tts", "rvc"]) {
        const item = find(b.runtime.render(s.MainFunctionSwitch), node => node.props.switch_id === id);
        assert.ok(item);
        const control = switchOf(s.SwitchContainer(item.props)), before = sent.length;
        keydown(control, "Enter", true);
        keydown(control, " ", true);
        assert.equal(sent.length, before);
        keydown(control, "Enter");
        assert.equal(sent.at(-1), id === "tts" ? "/run/disable_tts" : "/run/stop_direct_voice");
    }
});

// #1329: the rows press the logic's own functions, the same a hotkey and the tray press, so each
// acts on the state of the moment whether the sidebar is drawn or not (useVoiceControls.test.ts).
test("the TTS and RVC rows press the same functions as the hotkeys and the tray", async () => {
    const b = await loadBridgeStore(), sent: unknown[][] = [];
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const s = await loadSwitches(b, { status: { tts_generation: 4 }, directState: {}, send: (...args: unknown[]) => sent.push(args) });
    const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
    const row = (id: string) => rows.find(node => node.props.switch_id === id)?.props;
    assert.equal(row("tts")?.toggleFunction, s.voiceControls.controls.voiceControls.toggleTts);
    assert.equal(row("rvc")?.toggleFunction, s.voiceControls.controls.voiceControls.toggleRvc);
    assert.deepEqual([row("tts")?.switchLabel, row("rvc")?.switchLabel], ["main_page.tts", "main_page.rvc"]);
    row("tts")?.toggleFunction();
    assert.deepEqual(sent.at(-1), ["/run/enable_tts", { generation: 4 }]);
    // The switch the logic reports is the one the row draws, without the row drawing it first.
    s.voiceControls.voice.set("ttsPending", null);
    s.voiceControls.voice.set("status", { tts_generation: 5, tts_enabled: true });
    s.voiceControls.controls.voiceControls.toggleTts();
    assert.deepEqual(sent.at(-1), ["/run/disable_tts"]);
    const drawn: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
    assert.deepEqual(drawn.find(node => node.props.switch_id === "tts")?.props.currentState, { data: true, state: "pending" });
    // The voice changer's start on its way: the row waits with it.
    s.voiceControls.voice.set("directOwner", "rvc");
    s.voiceControls.voice.set("directPending", { intent: true, generation: 0 });
    const starting: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
    assert.deepEqual(starting.find(node => node.props.switch_id === "rvc")?.props.currentState, { data: false, state: "pending" });
});

test("disconnected main switches hide retained activity and reject clicks, keys and stale handlers", async () => {
    const b = await loadBridgeStore(), sent: string[] = [];
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const voice = { status: { tts_enabled: true, tts_generation: 1 }, directOwner: "rvc",
        directState: { observation_id: "one", requested: true }, send: (endpoint: string) => sent.push(endpoint) };
    const s = await loadSwitches(b, voice);
    for (const id of MAIN_FUNCTIONS)
        b.runtime.store.set(b.stores.SWITCH_STATES[id].atomInstance, { data: true, state: "ok" });
    const live = b.runtime.render(s.MainFunctionSwitch);
    const main = s.useMainFunction();
    b.stores.sessionRegistry.backend_subprocess = null;
    b.stores.sessionRegistry.backend_stopped = true;
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: false, state: "ok" });
    for (const item of live.props.children) item.props.toggleFunction();
    for (const id of MAIN_FUNCTIONS) {
        main.switches[id].set(true);
        assert.deepEqual(b.runtime.store.get(b.stores.SWITCH_STATES[id].atomInstance), { data: true, state: "ok" });
    }
    const disconnected = b.runtime.render(s.MainFunctionSwitch);
    for (const item of disconnected.props.children) {
        const drawn = s.SwitchContainer(item.props);
        const control = switchOf(drawn), row = inTooltip(drawn);
        assert.equal(control.props["aria-disabled"], true);
        assert.equal(control.props["aria-checked"], false);
        assert.equal(control.props["aria-busy"], false);
        assert.match(control.props["aria-label"], /main_page.backend_disconnected/);
        // Greyed out as the kit draws a switch that cannot be used, still in the tab order.
        assert.deepEqual([control.props["data-disabled"], control.props.disabled], ["", undefined]);
        assert.doesNotMatch(row.props.className, /is_active/);
        // The rail says it once at its head (EngineReadout): no words under the switch, so no row
        // grows; a caption switch's line for its state stays empty (#1364). The switch keeps the
        // reason in its name (above) and in its tooltip.
        assert.equal(item.props.statusText, null);
        assert.equal(find(row, node => node.props.children === "main_page.backend_disconnected"), null);
        assert.ok([null, ""].includes(stateLine(row)?.shown as string ?? null), item.props.switch_id);
        assert.equal(drawn.props.title, "main_page.backend_disconnected");
        control.props.onClick();
        keydown(control, "Enter");
        keydown(control, " ");
    }
    assert.deepEqual(s.requests, []);
    assert.deepEqual(sent, []);
});

test("while the engine starts, the switches are locked placeholders, not disconnected", async () => {
    const b = await loadBridgeStore(), sent: string[] = [];
    const voice = { status: { tts_generation: 1 }, directState: { observation_id: "one" }, send: (endpoint: string) => sent.push(endpoint) };
    const s = await loadSwitches(b, voice, undefined, true);
    const starting = b.runtime.render(s.MainFunctionSwitch);
    for (const item of starting.props.children) {
        assert.equal(item.props.statusText, null);
        const control = switchOf(s.SwitchContainer(item.props));
        assert.equal(control.props["aria-disabled"], true);
        assert.equal(control.props["aria-checked"], false);
        assert.equal(control.props["aria-label"], item.props.switchLabel);
        assert.equal(find(inTooltip(s.SwitchContainer(item.props)), node => node.props.children === "main_page.backend_disconnected"), null);
        // The switch's state comes from the engine: a placeholder of the same size until then.
        assert.equal(control.props["data-skeleton"], "");
        control.props.onClick();
    }
    assert.deepEqual(s.requests, []);
    assert.deepEqual(sent, []);
});

test("VR main-function actions still use the mirrored transport without owning a child", async () => {
    const b = await loadBridgeStore();
    b.stores.windowContext.is_vr_panel = true;
    const s = await loadSwitches(b);
    const main = s.useMainFunction();
    main.switches.transcription_send.toggle();
    main.switches.transcription_receive.set(false);
    assert.deepEqual(s.requests, ["/set/enable/transcription_send", "/set/disable/transcription_receive"]);
});

test("main language and log div buttons activate only on fresh Enter or Space presses", async () => {
    const runtime = hooks(), actions: string[] = [];
    let opened: unknown = false;
    const language = {
        canChangeLanguageSettings: () => true, isLanguageSettingsBusy: false,
        currentSelectedPresetTabNumber: { data: "1" },
        currentSelectedYourLanguages: { data: { "1": { "1": { language: "Japanese", country: "Japan" } } } },
        // Two targets: both the remove and the add button are available (AddRemoveTargetLanguageButtons).
        currentSelectedTargetLanguages: { data: { "1": { "1": { language: "English", enable: true }, "2": { language: "Korean", enable: true }, "3": {} } } },
        currentTranslationEngines: { data: [{ id: "one", label: "One" }] },
        currentSelectedTranslationEngines: { data: { "1": "one" } },
        setSelectedPresetTabNumber: () => actions.push("preset"),
        setSelectedTranslationEngines: () => actions.push("engine"),
        swapSelectedLanguages: () => actions.push("swap"),
        addTargetLanguage: () => actions.push("add"), removeTargetLanguage: () => actions.push("remove"),
    };
    const imports = { "@logics_main": { useLanguageSettings: () => language }, "@utils": { chunkArray },
        "@store": { useStore_IsOpenedTranslatorSelector: () => ({ currentIsOpenedTranslatorSelector: { data: opened },
            updateIsOpenedTranslatorSelector: (value: unknown) => { opened = value; actions.push("open"); } }) },
        "./translator_selector/TranslatorSelector": {}, "@setting_box": { MessageLogUiScalingContainer: icon },
        "../../../../../../logics/main/sameLanguage.ts": sameLanguage,
        "../../../../../../logics/main/translatorLabel.ts": translatorLabel,
        "../../../../../../../logics/main/translatorLabel.ts": translatorLabel,
        "../../../../../../../logics/common/useOpenSettings.ts": { useOpenSettings: () => () => {} },
        "./translatorPlacement.ts": translatorPlacement,
        "../../../../../../../logics/common/rootRem.ts": rootRem,
        "react-dom": { createPortal: (node: unknown) => node } };
    const cases = [
        ["sidebar_section/language_settings/preset_tab_selector/PresetTabSelector.tsx", "PresetTabSelector", {}],
        ["sidebar_section/language_settings/translator_selector_open_button/TranslatorSelectorOpenButton.tsx", "TranslatorSelectorOpenButton", {}],
        ["sidebar_section/language_settings/translator_selector_open_button/translator_selector/TranslatorSelector.tsx", "TranslatorSelector",
            { translation_engines: [{ id: "two", label: "Two", is_available: true }], selected_id: "one" }],
        ["sidebar_section/language_settings/language_swap_button/LanguageSwapButton.tsx", "LanguageSwapButton", {}],
        ["sidebar_section/language_settings/add_remove_target_language_buttons/AddRemoveTargetLanguageButtons.tsx", "AddRemoveTargetLanguageButtons", {}],
        ["main_section/message_container/message_log_settings_container/MessageLogSettingsContainer.tsx", "MessageLogSettingsContainer", {}],
    ] as const;
    // The drawn controls a key can press: role="button", or a <button> (the kit's Button, Toggle and
    // ToggleGroupItem, drawn by their stand-ins) that acts on the key itself, through the parts each
    // draws of its own.
    const controls = (tree: unknown): TreeNode[] => {
        // A part may draw several elements (the kit's Popover draws its trigger and its content).
        if (Array.isArray(tree)) return tree.flatMap(controls);
        const node = treeNode(tree);
        if (!node) return [];
        // A part the page draws of its own, drawn as React would.
        if (typeof node.type === "function") return controls(draw(node));
        const pressable = node.props.role === "button" || (node.type === "button" && typeof node.props.onKeyDown === "function");
        return [pressable ? node : null,
            ...[node.props.children].flat(Infinity).flatMap(controls)].filter((control): control is TreeNode => Boolean(control));
    };
    for (const [path, name, props] of cases) {
        // Each case's module draws the part named in it with the case's props.
        const module = await loadModule<Record<string, Part>>(new URL(path, import.meta.url), runtime, imports);
        assert.ok(controls(runtime.render(module[name], props)).length > 0, `${name} draws a control a key presses`);
        for (const key of ["Enter", " "]) {
            const render = () => controls(runtime.render(module[name], props));
            for (let index = 0; index < render().length; index++) {
                const before = actions.length;
                keydown(render()[index], key);
                const after = actions.length;
                const expanded = render()[index].props["aria-expanded"];
                keydown(render()[index], key, true);
                assert.equal(actions.length, after, `${name}: ${key}`);
                assert.equal(render()[index].props["aria-expanded"], expanded, `${name}: ${key}`);
                assert.ok(after > before || expanded !== undefined);
            }
        }
    }
});

test("a switch whose setup is missing is greyed, says why, and its icon leads to the setup", async () => {
    const b = await loadBridgeStore(), sent: string[] = [], prepared: string[] = [];
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const voice = { status: { tts_generation: 1 }, directState: {}, send: (endpoint: string) => sent.push(endpoint) };
    const setup: SwitchSetup = { compact: false, prepared, blocks: {
        translation: { reason: "translation_model", action: "translation" },
        ocr: { reason: "ocr_models", action: "ocr_models" },
        tts: { reason: "tts_source", action: "tts" },
        transcription_send: { reason: "translation_downloading", action: null },
    } };
    const s = await loadSwitches(b, voice, setup);
    const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
    const at = (id: string) => rows.findIndex(node => node.props.switch_id === id);
    for (const id of ["translation", "ocr", "tts", "transcription_send"]) {
        const props = rows[at(id)].props;
        assert.equal(props.blockedReason, `main_page.switch_blocked.${setup.blocks[id].reason}`);
        const drawn = s.SwitchContainer(props);
        const control = switchOf(drawn), before = s.requests.length + sent.length;
        // Pressing it opens why with the step that fixes it (#1314, M-1), so it is not announced as
        // disabled; it says it opens a dialog.
        assert.deepEqual([control.props["aria-disabled"], control.props["aria-haspopup"]], [false, "dialog"]);
        // The reason is the tooltip, beside the rail; no title attribute is left on the switch.
        assert.equal(drawn.props.title, props.blockedReason);
        assert.equal(drawn.props.placement, "right");
        assert.equal(control.props.title, undefined);
        assert.equal(inTooltip(drawn).props.title, undefined);
        assert.equal(control.props["aria-describedby"], `main_switch_${id}_reason`);
        // The reason it is described by is in the row, kept out of sight and read only through the switch.
        const reason = find(inTooltip(drawn), node => node.props.id === `main_switch_${id}_reason`);
        assert.ok(reason);
        assert.deepEqual([reason.props.className, reason.props.children], ["visually_hidden", props.blockedReason]);
        // Still in the tab order (not disabled) and greyed; pressing it turns nothing on.
        assert.equal(control.props.disabled, undefined);
        assert.equal(control.props["data-disabled"], "");
        control.props.onClick();
        control.props.onKeyDown({ key: "Enter", preventDefault() {} });
        assert.equal(s.requests.length + sent.length, before);
    }
    // #1314 (M-1): the press opens the reason with the step the switch's icon takes.
    const dialogOf = () => (b.runtime.render(s.MainFunctionSwitch).props.children as TreeNode[]).find(node => node.type === "blocked-switch-dialog") ?? null;
    // The presses above opened it; the last one is still open.
    assert.equal(dialogOf()?.props.reason, "main_page.switch_blocked.translation_downloading");
    dialogOf()?.props.onClose();
    assert.equal(dialogOf(), null);
    for (const [id, step] of [["translation", "main_page.feature_settings.translation_model"], ["ocr", "main_page.feature_settings.open_page"],
        ["tts", "main_page.feature_settings.open_page"], ["transcription_send", null]] as const) {
        const rendered: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
        switchOf(s.SwitchContainer(rendered[at(id)].props)).props.onClick();
        const dialog = dialogOf();
        assert.ok(dialog, id);
        assert.deepEqual([dialog.props.name, dialog.props.reason, dialog.props.fixLabel],
            [rendered[at(id)].props.switchLabel, `main_page.switch_blocked.${setup.blocks[id].reason}`, step], id);
        dialog.props.onFix();
        dialog.props.onClose();
        assert.equal(dialogOf(), null, id);
    }
    assert.deepEqual(prepared.splice(0), ["translation", "ocr_models", "tts", null]);
    // No button is added under a switch: one row per feature, whatever is missing.
    assert.equal(rows.length, 6);
    // The way to the setup is the icon beside the switch; waiting sends it to the usual page.
    const iconButton = (id: string) => {
        const button = find(s.SwitchRow(rows[at(id)].props), node => node.type === kitStandIns.Button);
        assert.ok(button);
        return button;
    };
    for (const id of ["translation", "ocr", "tts", "transcription_send"]) iconButton(id).props.onClick();
    assert.deepEqual(prepared, ["translation", "ocr_models", "tts", "transcription"]);
    assert.equal(iconButton("translation").props["aria-label"], "main_page.feature_settings.translation_model");
    assert.equal(iconButton("tts").props["aria-label"], "main_page.feature_settings.open_page");
    // Switches without a block keep working.
    const free = rows[at("transcription_receive")].props;
    assert.equal(free.blockedReason, null);
    assert.equal(switchOf(s.SwitchContainer(free)).props["aria-disabled"], false);
    assert.equal(switchOf(s.SwitchContainer(free)).props["data-disabled"], undefined);
});

// #1314 (M-2): text to speech names everything it misses at once, in the tooltip and the dialog alike.
test("a switch that misses several things names them all", async () => {
    const b = await loadBridgeStore();
    const s = await loadSwitches(b, { status: { tts_generation: 1 }, directState: {}, send() {} }, { compact: false, blocks: {} });
    const t = (key: string, values?: Record<string, unknown>) => values ? `${key}:${JSON.stringify(values)}` : key;
    assert.equal(s.switchBlockText({ reason: "tts_source", action: "tts", missing: ["tts_source", "tts_output_device", "tts_model"] }, t as never),
        'main_page.switch_blocked.tts_missing:{"items":"main_page.switch_blocked_items.tts_source' +
        'main_page.switch_blocked_items.separatormain_page.switch_blocked_items.tts_output_device' +
        'main_page.switch_blocked_items.separatormain_page.switch_blocked_items.tts_model"}');
    assert.equal(s.switchBlockText({ reason: "tts_output_device", action: "tts" }, t as never), "main_page.switch_blocked.tts_output_device");
    assert.equal(s.settingsLabel("tts_models", t as never), 'main_page.feature_settings.open_page:{"page":"config_page.side_menu_labels.tts"}');
});

// #1314 (M-5): the strip above the log is gone; the caption switches say under their names that
// their captions start, or stopped on an error.
test("the caption switches say when their captions start and when they stopped on an error", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const s = await loadSwitches(b, { status: { tts_generation: 1 }, directState: {}, send() {} });
    const status = () => {
        const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
        return Object.fromEntries(rows.filter(node => /^transcription_/.test(node.props.switch_id)).map(node => [node.props.switch_id, node.props.statusText]));
    };
    assert.deepEqual(status(), { transcription_send: null, transcription_receive: null });
    realtimeState.mic = { generation: 1, state: "starting" };
    realtimeState.speaker = { generation: 1, state: "failed" };
    assert.deepEqual(status(), { transcription_send: "realtime.state_starting", transcription_receive: "realtime.switch_failed" });
    // #1516: Mic input says that its captions listen; Listening is named for it.
    realtimeState.mic = { generation: 1, state: "ready" };
    realtimeState.speaker = { generation: 2, state: "ready" };
    assert.deepEqual(status(), { transcription_send: "realtime.state_hearing", transcription_receive: null });
    realtimeState.speaker = { generation: 2, state: "idle" };
    assert.deepEqual(status(), { transcription_send: "realtime.state_hearing", transcription_receive: null });
    delete realtimeState.mic;
    delete realtimeState.speaker;
});

// #1529: Mute silences the app's voice, not the microphone's recognition. While it is on, Mic input
// that is on says that it still recognizes; a caption's own state comes first, and Mic input that
// is off, Listening and the other switches say nothing of it.
test("Mic input says that it still recognizes while Mute is on", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const s = await loadSwitches(b, { status: { tts_generation: 1 }, directState: {}, send() {},
        route: { requested_muted: true, ready: true, pending: false } });
    const status = () => {
        const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
        return Object.fromEntries(rows.map(node => [node.props.switch_id, node.props.statusText ?? null]));
    };
    const others = { translation: null, transcription_receive: null, ocr: null, tts: null, rvc: null };
    assert.deepEqual(status(), { ...others, transcription_send: null }, "Mic input is off");
    b.runtime.store.set(b.stores.SWITCH_STATES.transcription_send.atomInstance, { data: true, state: "ok" });
    b.runtime.store.set(b.stores.SWITCH_STATES.transcription_receive.atomInstance, { data: true, state: "ok" });
    assert.deepEqual(status(), { ...others, transcription_send: "main_page.mic_input_muted" });
    // Its captions running: the mute's words, which say that it still recognizes (#1516's words say less).
    realtimeState.mic = { generation: 1, state: "ready" };
    assert.deepEqual(status(), { ...others, transcription_send: "main_page.mic_input_muted" });
    realtimeState.mic = { generation: 1, state: "failed" };
    assert.deepEqual(status(), { ...others, transcription_send: "realtime.switch_failed" }, "a caption's own state first");
    delete realtimeState.mic;
    // The recorder hearing the microphone in place of the captions (#1622): the mute's words as
    // well, and its meter stays.
    recorderLevel.mic = 1000;
    const mic = () => (b.runtime.render(s.MainFunctionSwitch).props.children as TreeNode[]).find(node => node.props.switch_id === "transcription_send") as TreeNode;
    assert.deepEqual({ status: mic().props.statusText, level: mic().props.level }, { status: "main_page.mic_input_muted", level: 0.5 });
    delete recorderLevel.mic;
    s.voiceControls.voice.set("route", { requested_muted: false, ready: true, pending: false });
    assert.deepEqual(status(), { ...others, transcription_send: null }, "unmuted");
});

// #1393: a switch that waits for the bundled server it started says how far the start has come and
// how long it usually takes, past that how long a first start may take, and after a long wait that a
// press stops it. A press during the wait stops the start: text to speech's OFF, and a caption
// switch's stop of its source, which does not wait behind the start in the core's queue as the
// switch's own OFF would. A caption switch whose answer waits for no server is not stopped this way.
test("#1393: a switch waiting for its server says how far the start has come, and a press stops it", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    context.onTestFinished(() => { vi.useRealTimers(); delete realtimeState.mic; delete realtimeState.speaker; cancelledStarts.length = 0; });
    const b = await loadBridgeStore(), sent: string[] = [];
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    b.runtime.store.set(b.stores.SWITCH_STATES.transcription_send.atomInstance, { data: false, state: "pending" });
    b.runtime.store.set(b.stores.SWITCH_STATES.transcription_receive.atomInstance, { data: false, state: "pending" });
    realtimeState.mic = { generation: 1, state: "idle", server_stage: "launching" };
    realtimeState.speaker = { generation: 1, state: "idle", server_stage: null };
    const s = await loadSwitches(b, { status: { tts_generation: 1, tts_server_starting: true, tts_server_stage: "loading" },
        ttsPending: { intent: true }, directState: {}, send: (endpoint: string) => sent.push(endpoint) });
    const rows = () => Object.fromEntries((b.runtime.render(s.MainFunctionSwitch).props.children as TreeNode[]).map(node => [node.props.switch_id, node.props]));
    const said = () => { const now = rows(); return [now.tts.statusText, now.transcription_send.statusText, now.transcription_receive.statusText]; };
    assert.deepEqual(said(), ["main_page.server_wait.loading\nmain_page.server_wait.usual", firstWait, null]);
    // Past the usual time, how long a first start may take; much later, that it takes long.
    vi.advanceTimersByTime(15_000);
    realtimeState.mic = { generation: 1, state: "idle", server_stage: "connecting" };
    assert.deepEqual(said(), ["main_page.server_wait.loading\nmain_page.server_wait.first",
        "main_page.server_wait.connecting\nmain_page.server_wait.first", null]);
    vi.advanceTimersByTime(75_000);
    const long = "main_page.server_wait.long\nmain_page.server_wait.long_action";
    assert.deepEqual(said(), [long, long, null]);
    // Its session takes over from the wait: the captions' own state.
    realtimeState.mic = { generation: 2, state: "starting", server_stage: null };
    assert.equal(rows().transcription_send.statusText, "realtime.state_starting");
    realtimeState.mic = { generation: 1, state: "idle", server_stage: "loading" };
    const now = rows();
    assert.deepEqual([now.tts.cancellable, now.transcription_send.cancellable, now.transcription_receive.cancellable], [true, true, false]);
    const before = s.requests.length;
    for (const id of ["transcription_send", "transcription_receive", "tts"]) switchOf(s.SwitchContainer(now[id])).props.onClick();
    assert.deepEqual(cancelledStarts, ["mic"]);
    assert.deepEqual(s.requests.slice(before), [], "the switch's own OFF is not sent, nor anything for Listening");
    assert.equal(sent.at(-1), "/run/disable_tts");
    // Listening's own wait is stopped the same way, for its own source.
    realtimeState.speaker = { generation: 1, state: "idle", server_stage: "launching" };
    const listening = rows().transcription_receive;
    assert.equal(listening.cancellable, true);
    switchOf(s.SwitchContainer(listening)).props.onClick();
    assert.deepEqual(cancelledStarts, ["mic", "speaker"]);
    assert.deepEqual(s.requests.slice(before), []);
});

// #1364: the caption switches keep the room under their name for their state while it is empty,
// right under the name, as the short name in brackets is: the room of the longest of their states,
// also where it takes two lines (StableWords). Neither the row nor the rows under it move when
// "Starting captions" or "Stopped on an error" comes or goes. The other switches draw no empty line.
test("the caption switches keep the room for their state while it is empty", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const s = await loadSwitches(b, { status: { tts_generation: 1 }, directState: {}, send() {} });
    const lines = () => {
        const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
        return Object.fromEntries(rows.map(node => [node.props.switch_id, stateLine(inTooltip(s.SwitchContainer({ ...node.props, inRow: true })))]));
    };
    // Text to speech keeps the room of what it says while it waits for its server (#1393).
    const none = { translation: null, ocr: null, tts: { shown: "", kept: waitWords }, rvc: null };
    // Every state the caption switches may say, in the order captionSwitchStatus names them, then
    // what they say while they wait for their server; Mic input also says that it still recognizes
    // while Mute is on (#1529).
    const kept = ["realtime.state_starting", "realtime.switch_failed", ...waitWords];
    const micKept = ["realtime.state_starting", "realtime.switch_failed", "realtime.state_hearing", ...waitWords, "main_page.mic_input_muted"];
    assert.deepEqual(lines(), { ...none, transcription_send: { shown: "", kept: micKept }, transcription_receive: { shown: "", kept } });
    realtimeState.mic = { generation: 1, state: "starting" };
    realtimeState.speaker = { generation: 1, state: "failed" };
    assert.deepEqual(lines(), { ...none, transcription_send: { shown: "realtime.state_starting", kept: micKept },
        transcription_receive: { shown: "realtime.switch_failed", kept } });
    delete realtimeState.mic;
    delete realtimeState.speaker;
    const css = readFileSync(new URL("./sidebar_section/main_function_switch/MainFunctionSwitch.css.ts", import.meta.url), "utf8");
    assert.match(styleOf(css, "switch_status"), /lineHeight: 1\.3,/);
    assert.match(styleOf(css, "label_wrapper"), /columnGap: "0\.8rem",\n\s+rowGap: 0,/);
});

// #1516: while Mic input's captions listen, a small meter beside its words shows how loud the
// microphone is, on the threshold meter's scale. Its room at the line's end is kept while it is not
// there, so the words wrap the same; it is a picture only, the words say that the captions listen.
test("Mic input shows how loud the microphone is while its captions listen", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const s = await loadSwitches(b, { status: { tts_generation: 1 }, directState: {}, send() {} });
    const words = (id: string) => {
        const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
        const row = rows.find(node => node.props.switch_id === id) as TreeNode;
        return find(inTooltip(s.SwitchContainer({ ...row.props, inRow: true })), node => /\blabel_wrapper\b/.test(String(node.props.className ?? ""))) as TreeNode;
    };
    const meter = (id: string) => find(words(id), node => node.props["data-level"] === true);
    const kept = (id: string) => String(words(id).props.className).includes("has_level");
    assert.equal(meter("transcription_send"), null);
    assert.ok(kept("transcription_send"), "the meter's room is kept while it is not there");
    assert.ok(!kept("transcription_receive"), "Listening has no meter");
    realtimeState.mic = { generation: 1, state: "ready", level: 1000 };
    assert.equal(meter("transcription_send"), null, "not while the switch is off");
    b.runtime.store.set(b.stores.SWITCH_STATES.transcription_send.atomInstance, { data: true, state: "ok" });
    const shown = meter("transcription_send") as TreeNode;
    assert.equal(shown.props["aria-hidden"], "true");
    assert.deepEqual(shown.props.children.props.style, { "--level": 0.5 });
    realtimeState.mic = { generation: 1, state: "ready", level: 5000 };
    assert.deepEqual((meter("transcription_send") as TreeNode).props.children.props.style, { "--level": 1 });
    realtimeState.mic = { generation: 1, state: "starting", level: 1000 };
    assert.equal(meter("transcription_send"), null, "only while the captions listen");
    delete realtimeState.mic;
    const css = readFileSync(new URL("./sidebar_section/main_function_switch/MainFunctionSwitch.css.ts", import.meta.url), "utf8");
    assert.match(styleOf(css, "switch_level_fill"), /"\(prefers-reduced-motion: reduce\)": \{ transition: "none" \}/);
});

// #1622: Mic input on the recorder, in place of realtime captions (Windows with a cloud engine), says
// that it hears the microphone and shows the meter as it does while its captions listen. The words
// and the meter come with the recorder's level, and only while the switch is on.
test("Mic input on the recorder says that it hears the microphone, with its meter", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const s = await loadSwitches(b, { status: { tts_generation: 1 }, directState: {}, send() {} });
    const row = (id: string) => (b.runtime.render(s.MainFunctionSwitch).props.children as TreeNode[]).find(node => node.props.switch_id === id) as TreeNode;
    const shown = (id: string) => ({ status: row(id).props.statusText, level: row(id).props.level });
    recorderLevel.mic = 1000;
    recorderLevel.speaker = 1000;
    assert.deepEqual(shown("transcription_send"), { status: null, level: null }, "not while the switch is off");
    b.runtime.store.set(b.stores.SWITCH_STATES.transcription_send.atomInstance, { data: true, state: "ok" });
    b.runtime.store.set(b.stores.SWITCH_STATES.transcription_receive.atomInstance, { data: true, state: "ok" });
    assert.deepEqual(shown("transcription_send"), { status: "realtime.state_hearing", level: 0.5 });
    assert.deepEqual(shown("transcription_receive"), { status: null, level: undefined }, "Listening says neither");
    recorderLevel.mic = 0;
    assert.deepEqual(shown("transcription_send"), { status: "realtime.state_hearing", level: 0 }, "a quiet microphone is still heard");
    // A recorder that does not recognise the microphone, as while it starts or stops.
    recorderLevel.mic = null;
    assert.deepEqual(shown("transcription_send"), { status: null, level: null });
    // Realtime captions, when they run, say how they listen whatever the recorder last said.
    recorderLevel.mic = 1000;
    realtimeState.mic = { generation: 1, state: "starting" };
    assert.deepEqual(shown("transcription_send"), { status: "realtime.state_starting", level: null });
    realtimeState.mic = { generation: 1, state: "ready", level: 2000 };
    assert.deepEqual(shown("transcription_send"), { status: "realtime.state_hearing", level: 1 });
    delete realtimeState.mic;
    delete recorderLevel.mic;
    delete recorderLevel.speaker;
});

// #1366: the state line was drawn and not read. It sat among the row's words, which are aria-hidden
// so that the name is read once, as the switch's (D-19). Now it is read as it is shown, in both
// rails: a status, told when its words change with the switch's name before them, and the
// description of the switch, which the icon rail's tooltip shows. It is in the page for every
// switch, also with no words, so that the first words it gets are told.
test("#1366: a switch's state line is read as it is shown, with the switch's name, and describes the switch", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const css = readFileSync(new URL("./sidebar_section/main_function_switch/MainFunctionSwitch.css.ts", import.meta.url), "utf8");
    // Out of sight in the icon rail, not taken out of the page (display: none is read by no one).
    assert.match(styleOf(css, "switch_status"), /\[`&\.\$\{is_compact_mode\}`\]: hiddenFromSight,/);
    assert.doesNotMatch(styleOf(css, "switch_status"), /display/);
    assert.match(css, /export const visually_hidden = style\(hiddenFromSight\);/);
    const check = async (voice: Record<string, unknown>, said: Record<string, string>) => {
        for (const compact of [false, true]) {
            const s = await loadSwitches(b, { directState: { observation_id: "one" }, send() {}, ...voice }, { compact, blocks: {} });
            const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
            for (const node of rows) {
                const id: string = node.props.switch_id, words = said[id];
                const what = `${id}${compact ? " in the icon rail" : ""}`;
                const drawn = s.SwitchContainer({ ...node.props, inRow: !compact });
                const row = inTooltip(drawn), control = switchOf(drawn);
                const path = pathTo(row, part => part.props.role === "status");
                assert.ok(path, what);
                const line = path[path.length - 1];
                // Nothing round it hides it from screen readers, and it is told whole when it changes.
                assert.deepEqual(path.filter(hiddenFromReaders), [], what);
                assert.equal(line.props["aria-atomic"], "true", what);
                // What the row gives screen readers is the line: the name is read as the switch's.
                assert.equal(spoken(row), words ? `${node.props.switchLabel}:\u00a0${words}` : "", what);
                // The switch is described by the state's words alone, after its name.
                assert.equal(control.props["aria-describedby"], words ? `main_switch_${id}_status` : undefined, what);
                assert.equal(spoken(findIn(row, part => part.props.id === `main_switch_${id}_status`)), words ?? "", what);
                // In sight under the name in the wide rail where it has words or keeps their room;
                // in the icon rail its words are the tooltip's.
                const room = !!words || id.startsWith("transcription_") || id === "tts";
                assert.equal(/\bswitch_status\b/.test(line.props.className), room, what);
                assert.equal(/\bis_compact_mode\b/.test(line.props.className), room && compact, what);
                if (compact && words) assert.equal(drawn.props.title, words, what);
            }
        }
    };
    realtimeState.mic = { generation: 1, state: "starting" };
    realtimeState.speaker = { generation: 1, state: "failed" };
    await check({ status: { tts_generation: 1, tts_server_starting: true }, ttsPending: { intent: true } },
        { transcription_send: "realtime.state_starting", transcription_receive: "realtime.switch_failed", tts: firstWait });
    // Running: Mic input says that it hears the microphone (#1516). Idle: nothing to read, the line stays.
    realtimeState.mic = { generation: 1, state: "ready" };
    realtimeState.speaker = { generation: 2, state: "idle" };
    await check({ status: { tts_generation: 1 } }, { transcription_send: "realtime.state_hearing" });
    // Held off for its setup after its captions stopped on an error: the reason, then the state.
    realtimeState.speaker = { generation: 1, state: "failed" };
    const s = await loadSwitches(b, { status: { tts_generation: 1 }, directState: {}, send() {} },
        { compact: false, blocks: { transcription_receive: { reason: "translation_downloading", action: null } } });
    const listening = (b.runtime.render(s.MainFunctionSwitch).props.children as TreeNode[]).find(node => node.props.switch_id === "transcription_receive");
    assert.ok(listening);
    assert.equal(switchOf(s.SwitchContainer(listening.props)).props["aria-describedby"],
        "main_switch_transcription_receive_reason main_switch_transcription_receive_status");
    delete realtimeState.mic;
    delete realtimeState.speaker;
});

test("a switch that is on stays usable when its setup goes missing, so it can be turned off", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    b.runtime.store.set(b.stores.SWITCH_STATES.ocr.atomInstance, { data: true, state: "ok" });
    const s = await loadSwitches(b, { status: {}, directState: {} },
        { compact: false, blocks: { ocr: { reason: "ocr_models", action: "ocr" } } });
    const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
    const index = rows.findIndex(node => node.props.switch_id === "ocr");
    assert.equal(rows[index].props.blockedReason, null);
    assert.equal(rows.length, 6);
    const before = s.requests.length;
    switchOf(s.SwitchContainer(rows[index].props)).props.onClick();
    assert.deepEqual(s.requests.slice(before), ["/set/disable/ocr_capture"]);
});

test("a feature's settings button shows the feature's state in its icon: on, or on its way", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const s = await loadSwitches(b, { status: {}, directState: {} }, { compact: false, blocks: {} });
    const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
    const translation = rows.find(node => node.props.switch_id === "translation");
    assert.ok(translation);
    const icon = (currentState: { data: boolean; state: string }) => {
        const [tip] = s.SwitchRow({ ...translation.props, currentState }).props.children;
        return inTooltip(tip).props.children.props.className;
    };
    assert.equal(icon({ data: false, state: "ok" }), "switch_svg");
    assert.equal(icon({ data: true, state: "ok" }), "switch_svg is_active");
    assert.equal(icon({ data: false, state: "pending" }), "switch_svg is_pending");
});

test("in the icon rail a blocked switch names itself in its tooltip and has no button", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const s = await loadSwitches(b, { status: {}, directState: {} },
        { compact: true, blocks: { ocr: { reason: "ocr_models", action: "ocr" } } });
    const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
    const found = rows.find(node => node.props.switch_id === "ocr");
    assert.ok(found);
    const props = found.props;
    // The rail has room for one target per feature: the icon stays part of the switch.
    const row = s.SwitchRow(props);
    assert.equal(row.type, s.SwitchContainer);
    assert.equal(find(s.SwitchContainer(row.props), node => node.type === "button"), null);
    assert.equal(s.SwitchContainer(props).props.title, "main_page.ocr: main_page.switch_blocked.ocr_models");
});

test("each feature's icon is a named button to its settings, the same while starting and once ready", async () => {
    const b = await loadBridgeStore(), prepared: string[] = [];
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    const voice = { status: { tts_generation: 1 }, directState: { observation_id: "one" }, send() {} };
    const name = (type: unknown) => typeof type === "function" ? type.name : type;
    const shape = (rows: TreeNode[]) => rows.map(node => {
        const row = draw(node);
        return [name(row.type), row.props.children.map((child: TreeNode) => name(child.type))];
    });
    const starting = await loadSwitches(b, voice, { compact: false, prepared, blocks: {} }, true);
    const before = shape(b.runtime.render(starting.MainFunctionSwitch).props.children);
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const s = await loadSwitches(b, voice, { compact: false, prepared,
        blocks: { translation: { reason: "translation_unavailable", action: "translator" }, tts: { reason: "tts_source", action: "tts" } } });
    const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
    // A block found after the start adds nothing to the rail: the rows keep their parts.
    assert.deepEqual(shape(rows), before);
    for (const node of rows) {
        const row = s.SwitchRow(node.props);
        const [tip, control] = row.props.children;
        const button = inTooltip(tip);
        // The kit's plain Button in its smallest square (icon-xs, decided on 2026-11-25), so the row keeps room for the name.
        assert.deepEqual([button.type, button.props.size, button.props.tone, button.props.className], [kitStandIns.Button, "icon-xs", undefined, "settings_button"]);
        // Its name is also its tooltip; the icon inside is not read.
        assert.ok(button.props["aria-label"]);
        assert.equal(tip.props.title, button.props["aria-label"]);
        assert.equal(button.props.title, undefined);
        // Beside the rail, level with the row, so the bubble does not cover the switch's name.
        assert.deepEqual([tip.props.placement, tip.props.beside], ["right", ".switch_row"]);
        assert.equal(button.props.children.props["aria-hidden"], "true");
        // The switch beside it keeps its own role and name.
        assert.equal(control.type, s.SwitchContainer);
        assert.equal(switchOf(s.SwitchContainer(control.props)).props.role, "switch");
        button.props.onClick();
    }
    assert.deepEqual(prepared, ["translator", "transcription", "transcription", "ocr", "tts", "rvc"]);
    assert.equal(s.settingsLabel("translator", translate((key: string) => key)), "main_page.feature_settings.translator");
    // Speech recognition whose models are missing opens the first-run setup (switchBlocks.ts): the
    // icon says it gets the recommended models, not which settings page it opens.
    assert.equal(s.settingsLabel("recognition_setup", translate((key: string) => key)), "main_page.feature_settings.recognition_models");
    const labels: unknown[][] = [];
    s.settingsLabel("ocr_models", translate((key: string, options?: { page?: string }) => { labels.push([key, options?.page]); return key; }));
    assert.deepEqual(labels, [["config_page.side_menu_labels.ocr", undefined], ["main_page.feature_settings.open_page", "config_page.side_menu_labels.ocr"]]);
});

test("while the engine is away no switch is blocked for a missing setup", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: false, state: "ok" });
    const s = await loadSwitches(b, { status: {}, directState: {} },
        { compact: false, blocks: { ocr: { reason: "ocr_models", action: "ocr" } } });
    const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
    assert.equal(rows.some(node => node.type === "button"), false);
    const ocr = rows.find(node => node.props.switch_id === "ocr");
    assert.ok(ocr);
    assert.equal(ocr.props.blockedReason, null);
});

test("#554: the uses picked in settings choose the switches in sight; one that is on stays, and 「ほかの機能」 shows the rest", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const voice = { status: { tts_enabled: false, tts_generation: 1 }, directState: { observation_id: "one" }, send() {} };
    const s = await loadSwitches(b, voice, { compact: false, blocks: {}, presets: ["translation"] });
    const draw = (): TreeNode[] => b.runtime.render(s.MainFunctionSwitch).props.children;
    const ids = (rows: TreeNode[]) => rows.filter(node => node.props.switch_id).map(node => node.props.switch_id);
    let rows = draw();
    assert.deepEqual(ids(rows), ["translation", "transcription_send", "transcription_receive"]);
    let more = rows.at(-1);
    assert.ok(more);
    assert.equal(more.type, s.MoreFeaturesButton);
    assert.equal(more.props.count, 3);
    assert.equal(more.props.expanded, false);
    // Chat reading turned on elsewhere (a hotkey, the VR panel) is in sight, so it can be turned off.
    b.runtime.store.set(b.stores.SWITCH_STATES.ocr.atomInstance, { data: true, state: "ok" });
    rows = draw();
    assert.deepEqual(ids(rows), ["translation", "transcription_send", "transcription_receive", "ocr"]);
    const last = rows.at(-1);
    assert.ok(last);
    assert.equal(last.props.count, 2);
    // 「ほかの機能」 shows every switch in its usual order; it saves nothing.
    last.props.onToggle();
    rows = draw();
    assert.deepEqual(ids(rows), ["translation", "transcription_send", "transcription_receive", "ocr", "tts", "rvc"]);
    more = rows.at(-1);
    assert.ok(more);
    assert.equal(more.props.expanded, true);
    const tip = b.runtime.render(s.MoreFeaturesButton, more.props);
    const button = inTooltip(tip);
    // The kit's compact Button, in the plain tone (the kit's default).
    assert.deepEqual([button.type, button.props.size, button.props.tone, button.props["data-more-features"]], [kitStandIns.Button, "compact", undefined, true]);
    assert.equal(button.props["aria-expanded"], true);
    assert.equal(button.props["aria-label"], "main_page.more_features_hide");
    // What the button does is its tooltip and, kept in the page, its accessible description.
    assert.equal(tip.props.title, "main_page.more_features_hide: main_page.more_features_hint");
    const hint = find(button, node => node.props.id === button.props["aria-describedby"]);
    assert.ok(hint);
    assert.deepEqual([hint.props.hidden, hint.props.children], [true, "main_page.more_features_hint"]);
});

test("#955: a switch the first-run setup leads to stands out and stays in sight until it is turned on", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    const voice = { status: { tts_enabled: false, tts_generation: 1 }, directState: { observation_id: "one" }, send() {} };
    const setup: SwitchSetup = { compact: false, blocks: {}, presets: ["translation"], leads: ["tts", "translation"], settled: [] };
    const s = await loadSwitches(b, voice, setup);
    const draw = (): TreeNode[] => b.runtime.render(s.MainFunctionSwitch).props.children;
    const row = (rows: TreeNode[], id: string) => {
        const node = rows.find(item => item.props.switch_id === id);
        assert.ok(node);
        return node;
    };
    let rows = draw();
    // Text to speech is not among the uses picked, yet it is in sight while led; 「ほかの機能」 keeps the rest.
    assert.deepEqual(rows.filter(node => node.props.switch_id).map(node => node.props.switch_id),
        ["translation", "transcription_send", "transcription_receive", "tts"]);
    assert.equal(rows.at(-1)?.props.count, 2);
    // The led switches stand out, the others do not; nothing is turned on and nothing is settled yet.
    assert.deepEqual(["translation", "transcription_send", "tts"].map(id => row(rows, id).props.lead), [true, false, true]);
    assert.deepEqual([s.requests, setup.settled], [[], []]);
    // The toggle is what stands out, not its row: the slot round the kit's switch carries the ring.
    const slotOf = (label: TreeNode, className: string) => {
        const slot = find(label, part => part.props.className === className);
        assert.ok(slot);
        return slot;
    };
    const led = inTooltip(s.SwitchContainer({ ...row(rows, "tts").props, inRow: true }));
    assert.equal(s.SwitchRow(row(rows, "tts").props).props["data-lead"], undefined);
    assert.deepEqual([led.props["data-lead"], slotOf(led, "switch_slot").props["data-lead"]], [undefined, true]);
    const other = inTooltip(s.SwitchContainer({ ...row(rows, "transcription_send").props, inRow: true }));
    assert.equal(slotOf(other, "switch_slot").props["data-lead"], undefined);
    // The icon rail hides the toggle: the row, drawn as its icon, carries the ring instead.
    setup.compact = true;
    const rail = inTooltip(s.SwitchContainer(row(rows, "tts").props));
    assert.deepEqual([rail.props["data-lead"], slotOf(rail, "visually_hidden").props["data-lead"]], [true, undefined]);
    setup.compact = false;
    // Turned on: it no longer stands out, and the lead is settled.
    b.runtime.store.set(b.stores.SWITCH_STATES.translation.atomInstance, { data: true, state: "ok" });
    rows = draw();
    assert.equal(row(rows, "translation").props.lead, false);
    assert.deepEqual(setup.settled, ["translation"]);
});

test("#554: every switch is in sight while the uses are not known, and with everything picked", async () => {
    const b = await loadBridgeStore();
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    const voice = { status: { tts_generation: 1 }, directState: { observation_id: "one" }, send() {} };
    for (const presets of [null, ["all"], ["translation", "nonverbal", "voice_changer"]]) {
        const s = await loadSwitches(b, voice, { compact: false, blocks: {}, presets });
        const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
        assert.deepEqual(rows.map(node => node.props.switch_id), ["translation", "transcription_send", "transcription_receive", "ocr", "tts", "rvc"], JSON.stringify(presets));
    }
});

test("D-19: each row is the label of the kit's switch, named as the row was; its words are read only as that name", async () => {
    const b = await loadBridgeStore(), sent: string[] = [];
    b.stores.sessionRegistry.backend_subprocess = runningChild();
    b.runtime.store.set(b.stores.Atom_IsBackendReady, { data: true, state: "ok" });
    b.runtime.store.set(b.stores.SWITCH_STATES.translation.atomInstance, { data: true, state: "ok" });
    const voice = { status: { tts_generation: 1, tts_server_starting: true }, ttsPending: { intent: true },
        directState: { observation_id: "one" }, send: (endpoint: string) => sent.push(endpoint) };
    for (const compact of [false, true]) {
        const s = await loadSwitches(b, voice, { compact, blocks: {} });
        const rows: TreeNode[] = b.runtime.render(s.MainFunctionSwitch).props.children;
        for (const node of rows) {
            const id = node.props.switch_id;
            const drawn = s.SwitchContainer({ ...node.props, inRow: !compact });
            const row = inTooltip(drawn), control = switchOf(drawn);
            assert.equal(control.props.id, `main_switch_${id}`);
            assert.equal(control.props["aria-label"], node.props.switchLabel);
            // The row's name and, in the icon rail, its icon are not read twice; its state line is
            // read (#1366).
            const [words, slot] = row.props.children;
            assert.equal(words.props["aria-hidden"], undefined);
            assert.equal(findIn(words, part => part.props.className?.includes("switch_label")).props["aria-hidden"], "true");
            if (compact) assert.equal(findIn(words, part => part.props.className?.includes("switch_svg")).props["aria-hidden"], "true");
            assert.equal(spoken(words), id === "tts" ? `${node.props.switchLabel}:\u00a0${firstWait}` : "");
            // The kit's switch at the row's end; in the icon rail it is out of sight and still focused.
            assert.equal(slot.props.className, compact ? "visually_hidden" : "switch_slot");
            assert.equal(control.props.disabled, undefined);
            // Ready and held off by nothing: no reason to read, no dialog to open, no placeholder,
            // drawn as usable. Only text to speech, whose server starts, is described by its state.
            assert.deepEqual([control.props["aria-describedby"], control.props["aria-haspopup"], control.props["data-skeleton"], control.props["data-disabled"]],
                [id === "tts" ? "main_switch_tts_status" : undefined, undefined, undefined, undefined]);
            // Keys other than Space and Enter are left to the page (Tab moves on).
            let prevented = false;
            control.props.onKeyDown({ key: "Tab", repeat: false, preventDefault() { prevented = true; } });
            assert.equal(prevented, false);
        }
        const translation = switchOf(s.SwitchContainer(rows[0].props));
        assert.deepEqual([translation.props["aria-checked"], translation.props["aria-busy"], translation.props["aria-disabled"]], [true, false, false]);
        const tts = rows.find(node => node.props.switch_id === "tts");
        assert.ok(tts);
        const ttsSwitch = switchOf(s.SwitchContainer(tts.props));
        // Waiting: busy, and its state words and spinner stay in the row (the words in sight only in
        // the wide rail; in the icon rail they are read, and shown in the tooltip).
        assert.deepEqual([ttsSwitch.props["aria-busy"], ttsSwitch.props["aria-disabled"]], [true, false]);
        const ttsRow = inTooltip(s.SwitchContainer(tts.props));
        assert.deepEqual(stateLine(ttsRow), { shown: firstWait, kept: waitWords });
        assert.ok(find(ttsRow, part => part.props.className === "loader"));
        // A press on the row reaches the switch through its label: one press, one request.
        const before = s.requests.length;
        translation.props.onClick();
        assert.deepEqual(s.requests.slice(before), ["/set/disable/translation"]);
        b.runtime.store.set(b.stores.SWITCH_STATES.translation.atomInstance, { data: true, state: "ok" });
    }
});

test("D-19: the row keeps its gap, the switch keeps its size, and the icon rail's row shows the hidden switch's focus", () => {
    const css = readFileSync(new URL("./sidebar_section/main_function_switch/MainFunctionSwitch.css.ts", import.meta.url), "utf8");
    assert.match(styleOf(css, "switch_container"), /gap: "\.8rem",/);
    // Long words or a state line cannot narrow the switch.
    assert.match(styleOf(css, "switch_slot"), /flex: "none",/);
    // A greyed-out switch is drawn half as strong by the kit, its ring too: the slot draws the kit's ring at full strength.
    assert.match(css, /import \{ focusRing \} from "astarot-segal\/styles";/);
    assert.match(styleOf(css, "switch_slot"), /'&:has\(> \[data-slot="switch"\]\[data-disabled\]:focus-visible\)': focusRing,/);
    assert.match(styleOf(css, "switch_container"),
        /\[`&\.\$\{is_compact_mode\}:has\(\[data-slot="switch"\]:focus-visible\)`\]: \{ outline: `\.2rem solid \$\{vars\.primary_200_color\}`, outlineOffset: "-\.3rem" \}/);
    // The screen sets no look of the kit's switch: it greys it out through the kit's own data-disabled,
    // and names the switch only inside :has(), for the row's and the slot's own rules.
    assert.equal(css.match(/\[data-slot="switch"\]/g)?.length, css.match(/:has\((> )?\[data-slot="switch"\]/g)?.length);
    // The one opacity is the blink of the first-run setup's ring (#955), drawn round the switch, not on it.
    assert.doesNotMatch(css.replace('const leadBlink = keyframes({ "50%": { opacity: .3 } });', ""), /opacity/);
});

test("#955: the lead is a gradient ring round the toggle that blinks for under five seconds, and stays still under reduced motion", () => {
    const css = readFileSync(new URL("./sidebar_section/main_function_switch/MainFunctionSwitch.css.ts", import.meta.url), "utf8");
    // The row is not lit any more: the toggle's slot carries the ring, and in the icon rail the row, round its icon.
    assert.doesNotMatch(styleOf(css, "switch_row"), /data-lead/);
    assert.match(styleOf(css, "switch_slot"), /"&\[data-lead\]::before": \{ \.\.\.leadRing, inset: "-\.25rem", padding: "\.35rem", borderRadius: "999rem" \}/);
    assert.match(styleOf(css, "switch_container"),
        /"&\[data-lead\]::before": \{ \.\.\.leadRing, inset: 0, margin: "auto", width: "3\.4rem", height: "3\.4rem", padding: "\.25rem", borderRadius: "50%" \}/);
    // A Lilac gradient, only its frame painted, so the kit's switch inside keeps its look and reads as off.
    assert.match(css, /background: `linear-gradient\(90deg, \$\{vars\.primary_200_color\}, \$\{vars\.primary_600_color\}\)`/);
    assert.match(css, /mask: `\$\{LEAD_FRAME\} exclude, linear-gradient\(#000 0 0\)`/);
    assert.match(css, /pointerEvents: "none"/);
    // Under keyboard focus only the focus ring is drawn round the toggle.
    assert.match(styleOf(css, "switch_slot"), /'&\[data-lead\]:has\(> \[data-slot="switch"\]:focus-visible\)::before': \{ display: "none" \}/);
    // It blinks a few times and stops by itself within five seconds (WCAG 2.2.2), then the ring stays as it is.
    const blink = css.match(/animation: `\$\{leadBlink\} ([\d.]+)s ease-in-out (\d+)`/);
    assert.ok(blink);
    const [period, times] = [Number(blink[1]), Number(blink[2])];
    assert.ok(period >= 1 && times >= 2 && period * times <= 5, `${times} blinks of ${period}s`);
    // Under reduced motion neither ring blinks.
    for (const name of ["switch_slot", "switch_container"])
        assert.match(styleOf(css, name), /"@media": stillUnderReducedMotion\("&\[data-lead\]::before"\)/);
    assert.match(css, /"\(prefers-reduced-motion: reduce\)": \{ selectors: \{ \[selector\]: \{ animation: "none" \} \} \}/);
});
