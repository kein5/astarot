// The main window's feature switches, declared once (#1333). The main switches, the usage presets,
// the tray companion, the hotkeys, the VR panel and the settings search take their lists from here,
// in this order: the order of the main window.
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
}

export const FEATURE_SWITCHES = Object.freeze([
    { id: "translation", companion: "translation", settings: "translator",
        hotkey: { id: "toggle_translation", label: "toggle_translation", name: "translation" } },
    { id: "transcription_send", companion: "mic", settings: "transcription",
        hotkey: { id: "toggle_transcription_send", label: "toggle_transcription_send", name: "transcription_send" } },
    { id: "transcription_receive", companion: "listening", settings: "transcription",
        hotkey: { id: "toggle_transcription_receive", label: "toggle_transcription_receive", name: "transcription_receive" } },
    { id: "ocr", companion: "ocr", settings: "ocr", hotkey: null },
    // The two voice switches share one label, which names the switch (#1314).
    { id: "tts", companion: "tts", settings: "tts", hotkey: { id: "toggle_tts", label: "toggle_voice_switch", name: "name" } },
    { id: "rvc", companion: "rvc", settings: "rvc", hotkey: { id: "toggle_rvc", label: "toggle_voice_switch", name: "name" } },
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

// The hotkey's label key and the values it is filled with, the switch's own name among them.
export const featureHotkeyLabel = (hotkey: FeatureHotkey, id: FeatureSwitchId): { key: string; name: string; nameKey: string } =>
    ({ key: `config_page.hotkeys.${hotkey.label}.label`, name: hotkey.name, nameKey: featureLabelKey(id) });
