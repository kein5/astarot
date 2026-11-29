// Experimental features the user turns on one by one in the settings (Issue #361).
//
// A feature tried on the experimental branch comes to develop once it has passed the hands-on
// checks, and waits here until it graduates into a normal setting. Each one is off until the
// user turns it on in the "Experimental features" page, and its code runs only while it is on.
//
// The core lists the same ids in native/core/src/config/schema.rs (EXPERIMENTAL_FEATURE_IDS); a
// feature that graduates leaves both lists, and gets a setting of its own that the core carries a
// saved value over to. Each entry here is { id }, and its name and description are the locale keys
// config_page.experimental_features.items.<id>.label and .desc (in en.yml and ja.yml).
//
// No hooks here: the settings page and the code a feature gates read the same helpers.

export type ExperimentalFeature = { readonly id: string };

// What the backend answers for /get/data/experimental_features: { feature_id: bool }.
export type ExperimentalFeatureValues = Readonly<Record<string, boolean>>;

export const EXPERIMENTAL_FEATURES: readonly ExperimentalFeature[] = Object.freeze([
    // The tray companion (tray_companion, #355) graduated: the tray is always on, and the hexagram
    // is the setting TRAY_COMPANION_HEXAGRAM on the appearance page.
    // Talk AI (#388, ADR-018): a spoken conversation with an external service that can be shown
    // the screen. On, settings gain its page (settingsMenu.ts, FEATURE_TABS); nothing is sent until
    // the user starts a conversation there and consents to it.
    { id: "talk_ai" },
]);

const KNOWN_IDS = new Set(EXPERIMENTAL_FEATURES.map(feature => feature.id));

export const isExperimentalFeatureId = (id: string): boolean => KNOWN_IDS.has(id);

// Only a listed feature the backend confirmed as true counts as on. Anything else, including
// a value that has not arrived yet, is off.
export const isExperimentalFeatureEnabled = (values: unknown, id: string): boolean =>
    isExperimentalFeatureId(id) && values !== null && typeof values === "object"
    && (values as Record<string, unknown>)[id] === true;

export const experimentalFeatureLabelKey = (id: string): string => `config_page.experimental_features.items.${id}.label`;
export const experimentalFeatureDescKey = (id: string): string => `config_page.experimental_features.items.${id}.desc`;
// What turning a feature on changes beyond the feature, in a sentence that stays on screen
// (#614): Talk AI adds a settings page.
const FEATURES_WITH_LEAD: readonly string[] = ["talk_ai"];
export const experimentalFeatureLeadKey = (id: string): string | null =>
    FEATURES_WITH_LEAD.includes(id) ? `config_page.experimental_features.items.${id}.lead` : null;

// The request that turns one feature on or off; the backend keeps the others as they are.
export const experimentalFeatureRequest = (id: string, enabled: unknown): ExperimentalFeatureValues =>
    ({ [id]: enabled === true });
