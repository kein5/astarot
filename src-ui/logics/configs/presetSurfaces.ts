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

import { TUCKED_TABS } from "./usagePresets.ts";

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

// Whether the user turned on something on Experimental: a feature on trial, or the VR UI.
const experimentalSetUp = (settings: TuckedPageSettings) => {
    const features = settings.experimentalFeatures;
    const anyFeature = typeof features === "object" && features !== null && Object.values(features).some(isOn);
    return anyFeature || isOn(settings.vrPanel);
};

// The pages behind 「ほかのページ」 that hold a setting the user turned on or changed: they stay in
// the menu whatever the purposes (★4). In the menu's order.
export const surfacedPages = (settings: TuckedPageSettings): string[] => TUCKED_TABS.filter(tab =>
    (tab === "advanced_settings" && advancedSetUp(settings)) || (tab === "experimental_features" && experimentalSetUp(settings)));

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
