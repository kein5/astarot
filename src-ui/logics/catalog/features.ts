// The main window's feature switches, declared once (#1333). The main switches, the usage presets,
// the tray companion, the hotkeys, the VR panel and the settings search take their lists from here,
// in this order: the order of the main window. How each switch is turned (its state, the core's
// switch it sends, what the settings do with it, its button in the VR panel) is here too (#1580).
//
// What each switch needs before it can be turned on is not here: the core answers it
// (/get/data/feature_readiness, native/core/src/controller/readiness.rs), and logics/main/switchBlocks.ts
// reads that answer. The ids are the core's (readiness::Feature); catalog.test.ts keeps the two lists
// equal.
//
// No imports and no hooks here, so every part of the UI, its tests and the test harness read the
// same table.

// A switch's hotkey (logics/configs/config_page_setter/hotkeys/useHotkeys.ts): its id in the saved
// HOTKEYS, and its label, which names the switch through the variable `name` takes
// (config_page.hotkeys.<label>.label in en.yml and ja.yml).
export interface FeatureHotkey {
    readonly id: string;
    readonly label: string;
    readonly name: string;
}

// How the main window turns a switch through the core's own switch (logics/main/useMainFunction.ts).
export interface FeatureToggle {
    // /set/enable/<endpoint> and /set/disable/<endpoint>: the core answers each with the switch's
    // state.
    readonly endpoint: string;
    // The store's atom that holds the state (logics/store.ts), by its name, which the VR panel's
    // copy, the release of a request left without its answer and the IPC reference use too.
    readonly state: string;
    // While the settings are open in the main window it is turned off, and on again on leaving
    // (ConfigPageCloseTriggerController): "say_why" tells the core that the settings pause and
    // resume it (SwitchIntent), "quiet" sends nothing more; null leaves it as it is.
    readonly settingsPause: "say_why" | "quiet" | null;
}

export interface FeatureSwitch {
    // switch_id: the core's id of the switch, and its name's key (main_page.<id>).
    readonly id: string;
    // The same switch in the tray companion's report and actions (logics/companion/status.ts), which
    // the shell reads too (src-tauri/src/companion.rs).
    readonly companion: string;
    // Where the switch's icon leads when nothing is missing: the translator list for translation,
    // the feature's settings page for the others.
    readonly settings: string;
    // Its hotkey, if it has one; chat reading has none.
    readonly hotkey: FeatureHotkey | null;
    // How the main window turns it; null for the voice switches, which the voice controls turn
    // (logics/voice/useVoiceControls.ts).
    readonly toggle: FeatureToggle | null;
    // Its button on the VR panel's launcher, by its tooltip (vr_panel.tooltip.<launcher>); null when
    // the launcher has none (the voice changer).
    readonly launcher: string | null;
}

export const FEATURE_SWITCHES = Object.freeze([
    { id: "translation", companion: "translation", settings: "translator",
        hotkey: { id: "toggle_translation", label: "toggle_translation", name: "translation" },
        toggle: { endpoint: "translation", state: "TranslationStatus", settingsPause: "quiet" }, launcher: "translate" },
    { id: "transcription_send", companion: "mic", settings: "transcription",
        hotkey: { id: "toggle_transcription_send", label: "toggle_transcription_send", name: "transcription_send" },
        toggle: { endpoint: "transcription_send", state: "TranscriptionSendStatus", settingsPause: "say_why" }, launcher: "microphone" },
    { id: "transcription_receive", companion: "listening", settings: "transcription",
        hotkey: { id: "toggle_transcription_receive", label: "toggle_transcription_receive", name: "transcription_receive" },
        toggle: { endpoint: "transcription_receive", state: "TranscriptionReceiveStatus", settingsPause: "say_why" }, launcher: "listen" },
    { id: "ocr", companion: "ocr", settings: "ocr", hotkey: null,
        toggle: { endpoint: "ocr_capture", state: "OcrCaptureStatus", settingsPause: null }, launcher: "chat_detect" },
    // The two voice switches share one label, which names the switch (#1314).
    { id: "tts", companion: "tts", settings: "tts", hotkey: { id: "toggle_tts", label: "toggle_voice_switch", name: "name" },
        toggle: null, launcher: "tts" },
    { id: "rvc", companion: "rvc", settings: "rvc", hotkey: { id: "toggle_rvc", label: "toggle_voice_switch", name: "name" },
        toggle: null, launcher: null },
] as const satisfies readonly FeatureSwitch[]);

export type FeatureSwitchId = (typeof FEATURE_SWITCHES)[number]["id"];
export type CompanionFeatureId = (typeof FEATURE_SWITCHES)[number]["companion"];

// Every switch's id, in the order of the main window.
export const FEATURE_SWITCH_IDS: readonly FeatureSwitchId[] = Object.freeze(FEATURE_SWITCHES.map(feature => feature.id));

export const isFeatureSwitchId = (id: unknown): id is FeatureSwitchId => FEATURE_SWITCH_IDS.some(known => known === id);

// A switch's name, as the main window shows it.
export const featureLabelKey = (id: FeatureSwitchId): `main_page.${FeatureSwitchId}` => `main_page.${id}`;

export const featureSwitch = (id: FeatureSwitchId): (typeof FEATURE_SWITCHES)[number] => {
    const found = FEATURE_SWITCHES.find(feature => feature.id === id);
    if (!found) throw new TypeError(`${id} is not a feature switch`);
    return found;
};

// The switch a hotkey turns, if it is one of these.
export const featureOfHotkey = (hotkey: string): (typeof FEATURE_SWITCHES)[number] | undefined =>
    FEATURE_SWITCHES.find(feature => feature.hotkey?.id === hotkey);

// The switches the main window turns through the core's own switch, in the main window's order.
export type ToggledFeature = Extract<(typeof FEATURE_SWITCHES)[number], { readonly toggle: FeatureToggle }>;
export type ToggledSwitchId = ToggledFeature["id"];
const isToggled = (feature: (typeof FEATURE_SWITCHES)[number]): feature is ToggledFeature => feature.toggle !== null;
export const TOGGLED_SWITCHES: readonly ToggledFeature[] = Object.freeze(FEATURE_SWITCHES.filter(isToggled));
export const isToggledSwitchId = (id: unknown): id is ToggledSwitchId => TOGGLED_SWITCHES.some(feature => feature.id === id);

// The core's enable and disable of a switch.
export const toggleEndpoints = ({ endpoint }: FeatureToggle): readonly [string, string] => [`/set/enable/${endpoint}`, `/set/disable/${endpoint}`];

// The switch an enable or a disable turns, and whether it turns it on.
export const switchOfToggleEndpoint = (endpoint: string): { feature: ToggledFeature; on: boolean } | undefined => {
    for (const feature of TOGGLED_SWITCHES) {
        const [enable, disable] = toggleEndpoints(feature.toggle);
        if (endpoint === enable || endpoint === disable) return { feature, on: endpoint === enable };
    }
    return undefined;
};

// The switch of a tray companion's id, if it is one of these.
export const featureOfCompanion = (companion: string): (typeof FEATURE_SWITCHES)[number] | undefined =>
    FEATURE_SWITCHES.find(feature => feature.companion === companion);

// The hotkey's label key and the values it is filled with, the switch's own name among them.
export const featureHotkeyLabel = (hotkey: FeatureHotkey, id: FeatureSwitchId): { key: string; name: string; nameKey: string } =>
    ({ key: `config_page.hotkeys.${hotkey.label}.label`, name: hotkey.name, nameKey: featureLabelKey(id) });
