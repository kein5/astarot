// Experimental features the user turns on one by one in the settings (Issue #361).
//
// A feature tried on the experimental branch comes to develop once it has passed the hands-on
// checks, and waits here until it graduates into a normal setting. Each one is off until the
// user turns it on in the "Experimental features" page, and its code runs only while it is on.
//
// The ids are also listed in native/core/src/config/schema.rs (EXPERIMENTAL_FEATURE_IDS), and
// experimentalFeatures.test.ts keeps the two lists equal. Up to 0.5 the Python backend had a third
// list (src-python/models/experimental_features.py), which went with it in 0.6.0. A feature that
// graduates leaves both lists, and a switch it keeps gets a setting of its own that the core carries
// a saved value over to. Each entry here is { id }, and its name and description are the locale keys
// config_page.experimental_features.items.<id>.label and .desc (in en.yml and ja.yml).
//
// No hooks here: the settings page and the code a feature gates read the same helpers.

export type ExperimentalFeature = { readonly id: string };

// What the backend answers for /get/data/experimental_features: { feature_id: bool }.
export type ExperimentalFeatureValues = Readonly<Record<string, boolean>>;

// Graduated: the tray companion (tray_companion, #355) is always on, and its hexagram is the
// setting TRAY_COMPANION_HEXAGRAM on the appearance page; Talk AI (talk_ai, #388) is a page of the
// settings that needs no switch (its conversations ask for consent each time).
export const EXPERIMENTAL_FEATURES: readonly ExperimentalFeature[] = Object.freeze([
    // Saved phrases (#445): eight phrases, each sent as typed text with its own hotkey or from the
    // tray companion's control panel. On, settings gain its page (FEATURE_TABS), and its hotkeys
    // are bound; off, none of them is, and nothing is sent.
    { id: "saved_phrases" },
    // The talk AI's proxy conversation (#980, #1563): it answers the people around the user on
    // their behalf. On, the Talk AI page gains its section; nothing listens or speaks until the user
    // starts a session there and consents to it.
    { id: "talk_ai_proxy" },
    // The avatar link (#382): avatar parameters between ASTAROT and the user's own avatar in
    // VRChat, over OSC (native/core/src/controller/avatar.rs). On, its parts and the parameters'
    // names are set under its switch; off, nothing is sent and no toggle of the avatar is heard.
    { id: "avatar_parameters" },
]);

const KNOWN_IDS: ReadonlySet<string> = new Set(EXPERIMENTAL_FEATURES.map(feature => feature.id));

export const isExperimentalFeatureId = (id: string): boolean => KNOWN_IDS.has(id);

// Only a listed feature the backend confirmed as true counts as on. Anything else, including
// a value that has not arrived yet, is off. `ids` is the list; tests give made-up ones.
export const isFeatureEnabledAmong = (ids: ReadonlySet<string>, values: unknown, id: string): boolean =>
    ids.has(id) && values !== null && typeof values === "object"
    && (values as Record<string, unknown>)[id] === true;

export const isExperimentalFeatureEnabled = (values: unknown, id: string): boolean =>
    isFeatureEnabledAmong(KNOWN_IDS, values, id);

export const experimentalFeatureLabelKey = (id: string): string => `config_page.experimental_features.items.${id}.label`;
export const experimentalFeatureDescKey = (id: string): string => `config_page.experimental_features.items.${id}.desc`;
// What turning a feature on changes beyond the feature, in a sentence that stays on screen
// (#614): the saved phrases add a settings page, the proxy conversation a section of the Talk AI
// page that does nothing until a session is started there (#1564), and the avatar link needs an
// avatar made for it. The tray companion's (the app starts in the tray) and Talk AI's (a settings
// page) went with them when they graduated.
const FEATURES_WITH_LEAD: readonly string[] = ["saved_phrases", "talk_ai_proxy", "avatar_parameters"];
export const experimentalFeatureLeadKey = (id: string): string | null =>
    FEATURES_WITH_LEAD.includes(id) ? `config_page.experimental_features.items.${id}.lead` : null;

// The request that turns one feature on or off; the backend keeps the others as they are.
export const experimentalFeatureRequest = (id: string, enabled: unknown): ExperimentalFeatureValues =>
    ({ [id]: enabled === true });
