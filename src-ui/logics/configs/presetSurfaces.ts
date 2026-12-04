// What the user set up stays in sight whatever the purposes and the environment picked (#1570;
// decisions ★1 (a) and ★4 (a) of docs/design/information-architecture/usage-presets-review-2026-11-30.md,
// 3.4 item 5). The usage presets (usagePresets.ts) hide pages and sections a purpose does not need;
// a page or a section that holds a setting the user turned on or changed is not hidden, so nobody
// loses sight of a feature they set up, or has to guess which preset hides it.
//
// These helpers only read values: none of them changes a setting. A value that has not arrived yet
// is the UI's default (ui_config_setter.ts), which counts as not set up.
//
// No hooks here: the settings menu, the pages and their tests read the same helpers.

import { TUCKED_TABS, isSpecificPick, isSwitchShown } from "./usagePresets.ts";

// The settings of the pages behind 「ほかのページ」 (TUCKED_TABS) that count as set up when they are
// on or changed from their default. Each is the value of the setting named beside it.
export interface TuckedPageSettings {
    // Advanced (advanced_settings)
    readonly websocket?: unknown; // EnableWebsocket, off by default
    readonly obsBrowserSource?: unknown; // EnableObsBrowserSource, off by default
    readonly autoExportLogs?: unknown; // EnableAutoExportMessageLogs, off by default
    readonly oscIpAddress?: unknown; // OscIpAddress, VRChat's 127.0.0.1 by default
    readonly oscPort?: unknown; // OscPort, VRChat's 9000 by default
    readonly oscQuery?: unknown; // EnableOscQuery, on by default
    readonly rvcBlockMs?: unknown; // RvcBlockMs, 0 (automatic) by default
    // Experimental (experimental_features)
    readonly experimentalFeatures?: unknown; // ExperimentalFeatures, every one off by default
    // Captions and VR (vr), not behind 「ほかのページ」 but left out by the purposes without VR (the
    // voice changer alone): the VR UI, which was on Experimental while it was on trial (#1077,
    // decision 9 (a)), keeps its page in the menu while it is on, as Experimental did.
    readonly vrPanel?: unknown; // IsEnabledOverlayVrPanel, off by default
}

const OSC_DEFAULTS = Object.freeze({ ip: "127.0.0.1", port: 9000 });

const isOn = (value: unknown) => value === true;
const changed = (value: unknown, fallback: unknown) => value !== undefined && value !== null && value !== "" && value !== fallback;

// Whether the user set up something on Advanced: a connection turned on, logs written out, VRChat's
// address or OSCQuery changed, or the RVC block chosen. The usage data is left out: its choice is
// asked at the first start, and the notice is where it is changed.
const advancedSetUp = (settings: TuckedPageSettings) =>
    isOn(settings.websocket) || isOn(settings.obsBrowserSource) || isOn(settings.autoExportLogs)
    || changed(settings.oscIpAddress, OSC_DEFAULTS.ip) || changed(settings.oscPort, OSC_DEFAULTS.port)
    || settings.oscQuery === false || changed(settings.rvcBlockMs, 0);

// Whether the user turned on a feature on trial on Experimental.
const experimentalSetUp = (settings: TuckedPageSettings) => {
    const features = settings.experimentalFeatures;
    return typeof features === "object" && features !== null && Object.values(features).some(isOn);
};

// The pages that hold a setting the user turned on or changed: they stay in the menu whatever the
// purposes (★4). The pages behind 「ほかのページ」, and the VR page while the VR UI is on. In the
// menu's order (the VR page comes before the tucked ones).
export const surfacedPages = (settings: TuckedPageSettings): string[] => [
    ...(isOn(settings.vrPanel) ? ["vr"] : []),
    ...TUCKED_TABS.filter(tab => (tab === "advanced_settings" && advancedSetUp(settings)) || (tab === "experimental_features" && experimentalSetUp(settings))),
];

// Whether a saved API key is there: the UI keeps "" or null for none (ui_config_setter.ts).
export const hasSavedKey = (value: unknown): boolean => typeof value === "string" && value.trim() !== "";

// The ids of `keys` (an id to its saved key) that have a key, or are among `chosen`: an API's or a
// server's form the user filled in, or an engine they chose, stays in sight whatever the purposes.
// In the order of `keys`.
export const configuredProviders = (keys: Readonly<Record<string, unknown>>, chosen: readonly unknown[] = []): string[] =>
    Object.keys(keys).filter(id => hasSavedKey(keys[id]) || chosen.includes(id));

// The overlays that live in one environment (★2): VR's captions (OVERLAY_SMALL_LOG and
// OVERLAY_LARGE_LOG), the desktop captions (OVERLAY_DESKTOP) and the hexagram at a screen edge
// (TRAY_COMPANION_HEXAGRAM). Each is the value of its switch.
export interface EnvironmentOverlays {
    readonly smallLog?: unknown;
    readonly largeLog?: unknown;
    readonly desktop?: unknown;
    readonly hexagram?: unknown;
}

// Which environment's sections are in sight: VR's for "vr" and "both", the desktop's for "desktop"
// and "both", and either one whose overlay is on, wherever the app is used. An environment the UI
// does not know counts as both (usagePresets.ts, pickedEnvironment).
export const environmentSections = (environment: string, on: EnvironmentOverlays) => ({
    vr: environment !== "desktop" || isOn(on.smallLog) || isOn(on.largeLog),
    desktop: environment !== "vr" || isOn(on.desktop),
    hexagram: environment !== "vr" || isOn(on.hexagram),
});

// The switches and overlays the scope reads: a feature that is on stays in scope, so it can be
// turned off where it is set. Each is the value of its switch.
export interface ScopeSwitches extends EnvironmentOverlays {
    readonly transcriptionSend?: unknown;
    readonly transcriptionReceive?: unknown;
    readonly rvc?: unknown;
}

// What the pages show for the purposes and the environment picked (#1571; 3.2 and 3.4 of the
// design). Only specific purposes narrow a page: "Everything", and presets not known yet, show it
// whole (EVERYTHING_SCOPE). A section out of scope is folded, never removed, so the settings search
// still opens it (revealSetting.ts opens the folds around a setting).
export interface PresetScope {
    // Specific purposes are picked: the pages fold what they do not use.
    readonly specific: boolean;
    // Each environment's sections (environmentSections).
    readonly vr: boolean;
    readonly desktop: boolean;
    readonly hexagram: boolean;
    // Mic input's recognition: its word filter and timing.
    readonly micRecognition: boolean;
    // Listening: the speaker's loopback and its timing.
    readonly listening: boolean;
    // The microphone itself: Mic input's recognition or the voice changer.
    readonly microphone: boolean;
    // Captions and reading support: the captions' look and the log's legibility come out of
    // 「詳細設定」, and who speaks is offered beside Listening's model.
    readonly accessibility: boolean;
    // Quick Chat's key comes out of 「詳細設定」: silent users type, desktop users have a keyboard.
    readonly quickChat: boolean;
    // The key that shows or hides the window comes out of 「詳細設定」 on the desktop.
    readonly windowKey: boolean;
}

export const EVERYTHING_SCOPE: PresetScope = Object.freeze({
    specific: false, vr: true, desktop: true, hexagram: true, micRecognition: true, listening: true, microphone: true,
    accessibility: false, quickChat: false, windowKey: false,
});

export const presetScope = (picked: readonly string[] | null, environment: string, on: ScopeSwitches): PresetScope => {
    if (!isSpecificPick(picked)) return EVERYTHING_SCOPE;
    const micRecognition = isSwitchShown(picked, "transcription_send", isOn(on.transcriptionSend));
    return Object.freeze({
        specific: true,
        ...environmentSections(environment, on),
        micRecognition,
        listening: isSwitchShown(picked, "transcription_receive", isOn(on.transcriptionReceive)),
        microphone: micRecognition || isSwitchShown(picked, "rvc", isOn(on.rvc)),
        accessibility: picked.includes("accessibility"),
        quickChat: picked.includes("nonverbal") || environment === "desktop",
        windowKey: environment === "desktop",
    });
};
