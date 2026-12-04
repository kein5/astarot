// The pages of the settings, declared once (#1333): the menu (logics/configs/settingsMenu.ts), the
// usage presets (logics/configs/usagePresets.ts), the settings search and the pages' own views take
// their lists from here. The order is the menu's: four groups, in the order a conversation uses them
// (#554, docs/design/information-architecture/README.md, decisions Q-02 and Q-03).
//
// A page's name is config_page.side_menu_labels.<id>, and its group's heading
// config_page.side_menu_groups.<group> (in en.yml and ja.yml).
//
// No imports and no hooks here, so every part of the UI, its tests and the test harness read the
// same table.

export const SETTINGS_PAGE_GROUPS = Object.freeze(["conversation", "voice_and_reading", "comfort", "app"] as const);
export type SettingsPageGroup = (typeof SETTINGS_PAGE_GROUPS)[number];

export interface SettingsPage {
    readonly id: string;
    readonly group: SettingsPageGroup;
    // Shown whatever the usage presets (usagePresets.ts).
    readonly always: boolean;
    // In the menu with every preset, but behind 「ほかのページ」 at the menu's foot while specific
    // purposes are picked (#1570, decision ★4 (a) of
    // docs/design/information-architecture/usage-presets-review-2026-11-30.md): a page seldom
    // needed. It is in sight while it is open or holds a setting the user turned on or changed.
    readonly tucked?: boolean;
    // The experimental feature (experimentalFeatures.ts) the page exists with: off, the page is in
    // neither the menu nor the settings (#969, decision 2).
    readonly feature?: string;
}

export const SETTINGS_PAGES = Object.freeze([
    // What a first conversation needs: translation, speech recognition, VRChat and the captions.
    { id: "translation", group: "conversation", always: false },
    { id: "transcription", group: "conversation", always: false },
    { id: "vrchat", group: "conversation", always: false },
    { id: "vr", group: "conversation", always: false },
    // Talk AI, a conversation of its own by voice with an AI, which can be shown the screen (#388).
    // It was shown whatever the presets while it was an experimental feature the user turned on; it
    // graduated with no switch, and stays shown so that nobody who used it loses its page. It ends
    // the conversation's group: in "Voice and reading" it was alone there whenever the presets hid
    // the pages that speak, change the voice and read the chatbox (#1539, U-26).
    { id: "talk_ai", group: "conversation", always: true },
    // The phrases saved to send with one key (#445), a page the user added by turning its
    // experimental feature on: shown whatever the presets. They follow Talk AI at the end of the
    // conversation's group, as they are sent into it: in "Voice and reading" they were alone there
    // whenever the presets hid the pages that speak, change the voice and read the chatbox (#1539,
    // decided on 2026-11-30, ★2 (b)).
    { id: "saved_phrases", group: "conversation", always: true, feature: "saved_phrases" },
    // The features that speak, change the voice or read the chatbox.
    { id: "tts", group: "voice_and_reading", always: false },
    { id: "rvc", group: "voice_and_reading", always: false },
    { id: "ocr", group: "voice_and_reading", always: false },
    // Set once and seldom changed. The devices are chosen at the first start (#557); the design and
    // the hotkeys are shown whatever the presets.
    { id: "device", group: "comfort", always: false },
    { id: "appearance", group: "comfort", always: true },
    { id: "hotkeys", group: "comfort", always: true },
    // The app itself: always in the menu, whatever the usage presets show. Advanced and
    // Experimental are behind 「ほかのページ」 while specific purposes are picked (★4).
    { id: "updater", group: "app", always: true },
    { id: "advanced_settings", group: "app", always: true, tucked: true },
    { id: "experimental_features", group: "app", always: true, tucked: true },
    { id: "about_vrct", group: "app", always: true },
] as const satisfies readonly SettingsPage[]);

export type SettingsPageId = (typeof SETTINGS_PAGES)[number]["id"];

// Every page, in the menu's order.
export const SETTINGS_PAGE_IDS: readonly SettingsPageId[] = Object.freeze(SETTINGS_PAGES.map(page => page.id));

export const isSettingsPageId = (id: unknown): id is SettingsPageId => SETTINGS_PAGE_IDS.some(known => known === id);

// A page's name in the menu, the search and the buttons that lead to it.
export const settingsPageLabelKey = (id: SettingsPageId): `config_page.side_menu_labels.${SettingsPageId}` => `config_page.side_menu_labels.${id}`;
