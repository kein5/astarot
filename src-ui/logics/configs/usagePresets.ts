// Usage presets (#554; docs/design/information-architecture/README.md "用途別プリセット", the
// decisions Q-09 to Q-15 on the Issue; reviewed in #1569 to #1574 after
// docs/design/information-architecture/usage-presets-review-2026-11-30.md, decisions ★1 to ★7).
// This is the one table of what each purpose shows: the switches on the main page and the pages of
// the settings menu. The spec points here (docs/spec/cross-cutting.md "用途別プリセット").
//
// A preset only chooses what is shown. It never changes a setting: no feature is turned on or
// off, no device, route or model changes, and the microphone is not opened.
//   - Several purposes can be picked; what any of them shows is shown (Q-09).
//   - A switch that is on, or on its way on or off, is shown whatever the presets (it can always
//     be turned off). The main page lists the others under 「ほかの機能」 (Q-10).
//   - The settings search finds every page; a page opened from it, or from a main page button,
//     is shown in the menu while it is open, and shows all its settings.
//   - The saved value is the config key USAGE_PRESETS (native/core/src/config/schema.rs,
//     USAGE_PRESET_IDS lists the same ids). A new install starts with "translation"; an update
//     from a version without presets gets "all", so nothing it showed goes away (Q-15), and one
//     with the presets of #554 gets purposes that show at least as much (★5).
//   - Where the app is used (VR, the desktop or both) is the other axis, USAGE_ENVIRONMENT (★2).
//     It chooses sections inside the pages (#1571), not the switches or the pages of the menu.
//   - Under specific purposes, Advanced and Experimental are behind 「ほかのページ」 at the menu's
//     foot (★4); a page that holds a setting the user turned on or changed stays in the menu
//     (presetSurfaces.ts, ★1).
//   - The texts are config_page.usage_presets.items.<id>.label and .desc, and
//     config_page.usage_presets.environments.<id>.label and .desc, in en.yml and ja.yml.
//
// No hooks here: the settings menu, the main switches and their tests read the same helpers.

import { FEATURE_SWITCH_IDS, SETTINGS_PAGES } from "../catalog/index.ts";
import { SETTINGS_MENU_TABS } from "./settingsMenu.ts";

export type UsagePreset = { readonly id: string; readonly switches: readonly string[]; readonly tabs: readonly string[] };

// The main page's switches, in their order (the catalog, logics/catalog/features.ts).
export const MAIN_SWITCHES: readonly string[] = FEATURE_SWITCH_IDS;

export const USAGE_PRESETS: readonly UsagePreset[] = Object.freeze([
    // Two-way voice translation: one's own voice and the others', to the captions and the chatbox.
    { id: "translation", switches: ["translation", "transcription_send", "transcription_receive"],
        tabs: ["translation", "transcription", "vrchat", "vr", "device"] },
    // Talking without speaking, by typing and text to speech; reading the others' voices and chat.
    // Listening needs the speaker on the device page.
    { id: "nonverbal", switches: ["tts", "transcription_receive", "ocr"],
        tabs: ["tts", "ocr", "transcription", "vrchat", "vr", "device"] },
    // Speaking in a changed voice through RVC; translation is its own purpose, picked beside it.
    { id: "voice_changer", switches: ["rvc"],
        tabs: ["rvc", "device"] },
    // Captions and reading support: the others' voices and chat, in the same language.
    { id: "accessibility", switches: ["transcription_receive", "ocr"],
        tabs: ["transcription", "ocr", "vr", "device"] },
    // Everything, as before the presets.
    { id: "all", switches: MAIN_SWITCHES, tabs: SETTINGS_MENU_TABS },
].map(preset => Object.freeze({ ...preset, switches: Object.freeze([...preset.switches]), tabs: Object.freeze([...preset.tabs]) })));

export const USAGE_PRESET_IDS: readonly string[] = Object.freeze(USAGE_PRESETS.map(preset => preset.id));

// The preset that shows every switch and page; mutually exclusive with specific presets (#1107).
export const ALL_PRESET_ID = "all";

// Where the app is used, the presets' other axis (#1569, ★2): with a VR headset, on a monitor, or
// both. The saved value is USAGE_ENVIRONMENT (native/core/src/config/schema.rs,
// USAGE_ENVIRONMENT_IDS lists the same ids); a new install and an update start with "both".
export const USAGE_ENVIRONMENTS: readonly string[] = Object.freeze(["vr", "desktop", "both"]);
export const BOTH_ENVIRONMENTS = "both";

// The environment as saved, or "both" while it is not known (before the engine's first answer, or
// a value this version cannot read): until then nothing is hidden for either.
export const pickedEnvironment = (value: unknown): string =>
    typeof value === "string" && USAGE_ENVIRONMENTS.includes(value) ? value : BOTH_ENVIRONMENTS;

// Shown whatever the presets: the design, the hotkeys and the app's own pages, Talk AI (#388), and a
// page the user added by turning its experimental feature on (settingsMenu.ts, FEATURE_TABS; off, it
// is not shown): the saved phrases (#445). The catalog marks them (`always`, logics/catalog/settingsPages.ts).
export const ALWAYS_SHOWN_TABS: readonly string[] = Object.freeze(SETTINGS_PAGES.filter(page => page.always).map(page => page.id));

// The presets as saved, in the table's order, or null while they are not known (before the
// engine's first answer, or a value this version cannot read). Until then nothing is hidden.
// "all" and specific presets never stay active together (#1107); a previously saved mixed list
// collapses to ["all"] so nothing currently visible disappears unexpectedly.
export const pickedPresets = (value: unknown): string[] | null => {
    if (!Array.isArray(value)) return null;
    const picked = USAGE_PRESET_IDS.filter(id => value.includes(id));
    if (picked.length === 0) return null;
    return picked.includes(ALL_PRESET_ID) ? [ALL_PRESET_ID] : picked;
};

const presetsOf = (picked: readonly string[] | null): readonly UsagePreset[] | null =>
    picked === null ? null : USAGE_PRESETS.filter(preset => picked.includes(preset.id));

// Whether a main switch is in sight. `active`: the switch is on or changing; it is never hidden.
export const isSwitchShown = (picked: readonly string[] | null, id: string, active = false): boolean => {
    const presets = presetsOf(picked);
    return active || presets === null || presets.some(preset => preset.switches.includes(id));
};

// Pages behind 「ほかのページ」 at the menu's foot while specific purposes are picked (#1570, ★4):
// Advanced and Experimental. "all" shows them in the menu, as before (the catalog marks them,
// `tucked`, logics/catalog/settingsPages.ts).
export const TUCKED_TABS: readonly string[] = Object.freeze(SETTINGS_PAGES.filter(page => "tucked" in page && page.tucked).map(page => page.id));

// Whether specific purposes are picked: not "all", and known.
export const isSpecificPick = (picked: readonly string[] | null): picked is readonly string[] =>
    picked !== null && !picked.includes(ALL_PRESET_ID);

// Whether a page is behind 「ほかのページ」 for the presets picked.
export const isTabTucked = (picked: readonly string[] | null, tab: string): boolean =>
    isSpecificPick(picked) && TUCKED_TABS.includes(tab);

// Whether a settings page is in the menu. `keep`: the page stays in the menu whatever the presets:
// the page open now (the user sees where they are, also when the search or a main page button
// opened it), a tucked page that holds a setting the user turned on or changed (presetSurfaces.ts),
// or one 「ほかのページ」 shows.
export const isTabShown = (picked: readonly string[] | null, tab: string, keep = false): boolean => {
    const presets = presetsOf(picked);
    if (keep || presets === null) return true;
    if (isTabTucked(picked, tab)) return false;
    return ALWAYS_SHOWN_TABS.includes(tab) || presets.some(preset => preset.tabs.includes(tab));
};

// Picking or unpicking one preset. "all" and specific presets are mutually exclusive (#1107):
// choosing "all" clears every specific preset, and choosing a specific preset clears "all".
// Specific presets remain multi-select; the last one cannot be unpicked.
export const togglePreset = (picked: readonly string[] | null, id: string): string[] => {
    const current = (picked ? pickedPresets(picked) : null) ?? [ALL_PRESET_ID];
    if (id === ALL_PRESET_ID) return [ALL_PRESET_ID];
    const specific = current.filter(item => item !== ALL_PRESET_ID);
    const next = specific.includes(id) ? specific.filter(item => item !== id) : [...specific, id];
    const ordered = USAGE_PRESET_IDS.filter(item => next.includes(item));
    return ordered.length === 0 ? [...current] : ordered;
};

// A change of the presets, made against the list as the UI read it (AR-07 in
// docs/spec/atomicity.md): the core stores `value` only while `expected` is still saved, and
// otherwise answers VALIDATION_CONFIG_VALUE_CHANGED, after which the list is read again.
export interface PresetsChange {
    value: readonly string[];
    expected: unknown;
}
export const presetsChange = (value: readonly string[], expected: unknown): PresetsChange => ({ value, expected });

export const usagePresetLabelKey = (id: string): string => `config_page.usage_presets.items.${id}.label`;
export const usagePresetDescKey = (id: string): string => `config_page.usage_presets.items.${id}.desc`;
export const usageEnvironmentLabelKey = (id: string): string => `config_page.usage_presets.environments.${id}.label`;
export const usageEnvironmentDescKey = (id: string): string => `config_page.usage_presets.environments.${id}.desc`;
