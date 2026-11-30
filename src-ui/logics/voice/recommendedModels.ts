// Which choice of a model, an engine or a server the app recommends, and why (#1514). Wherever one
// is chosen (the setup, the speech recognition and translation pages, the catalogs), the option
// recommended carries the same mark (views/.../_components/recommended/Recommended.tsx) and a
// short reason, and the choice says whether what is set is the recommended one.
//
// Nothing here makes a recommendation of its own: each comes from what the app already recommends.
// - speech recognition: the model the first-run setup recommends for the screen's language and the
//   inputs the chosen uses show (firstRunSetup.ts, #1308 ★2), from speech.cpp's own
//   recommendations per language (the catalog's `recommended_for`); Listening's own model when that
//   one cannot tell the language (#1242);
// - text to speech: the model the setup recommends for the screen's language (setupChoices.ts);
// - translation: the built-in default model (translationSetup.ts), whose license allows any use;
// - the engine and the server: speech.cpp on the bundled server, which the setup prepares.
// The names stay as they are: only a mark is added. It is advice; how well a model runs depends on
// the PC, which every reason says.
//
// Pure, so every module a test loads uses the real one (logics/test/hookHarness.ts).

import type { CatalogEntry } from "./modelCatalog";
import { detectingRecognizer, recommendedListening, recommendedRecognizer, setupSources } from "../setup/firstRunSetup.ts";
import type { SetupCatalog } from "../setup/firstRunSetup.ts";
import { recommendedSpeech } from "../setup/setupChoices.ts";
import { DEFAULT_TRANSLATION_WEIGHT, translationEntry } from "../setup/translationSetup.ts";

// Why a choice is recommended.
// "language": speech.cpp recommends the model for this language; `screen`: it is the screen's.
// "detects": the model tells which of its `count` languages it hears, for speech whose language is
// not known (one model for one input, or Listening's own).
// "built_in": the translation's built-in default model.
// "setup": what the first-run setup prepares (speech.cpp on the bundled server).
export type RecommendationReason =
    | { readonly kind: "language"; readonly language: string; readonly screen: boolean }
    | { readonly kind: "detects"; readonly count: number }
    | { readonly kind: "built_in" }
    | { readonly kind: "setup" };

// The option recommended: its id where it is chosen (a catalog row, a translation weight, an
// engine or a server), and why.
export interface Recommendation {
    readonly id: string;
    readonly reason: RecommendationReason;
}

// The speech recognition engine and the server the setup prepares.
export const RECOMMENDED_ENGINE: Recommendation = Object.freeze({ id: "SpeechCpp", reason: Object.freeze({ kind: "setup" }) });
export const RECOMMENDED_SERVER: Recommendation = Object.freeze({ id: "bundled", reason: Object.freeze({ kind: "setup" }) });
// The built-in translation model, by its weight (CTRANSLATE2_WEIGHT_TYPE).
export const RECOMMENDED_TRANSLATION: Recommendation = Object.freeze({ id: DEFAULT_TRANSLATION_WEIGHT, reason: Object.freeze({ kind: "built_in" }) });

// The UI language's primary subtag ("ja-JP" → "ja"), as the setup reads it.
const primary = (language: unknown): string => typeof language === "string" ? language.split(/[-_]/)[0].toLowerCase() : "";

const languagesOf = (entry: CatalogEntry): readonly string[] => entry.profile?.languages ?? entry.speech?.languages ?? [];

// The reason of a model recommended by language: the screen's language when speech.cpp recommends
// the model for it, otherwise the first language it is recommended for (the setup's fallback is
// English).
const byLanguage = (entry: CatalogEntry, language: unknown): RecommendationReason => {
    const code = primary(language), suggested = entry.profile?.recommended_for ?? [];
    if (suggested.includes(code)) return { kind: "language", language: code, screen: true };
    return { kind: "language", language: suggested.includes("en") ? "en" : suggested[0] ?? "en", screen: false };
};

// Mic input's recognition model: the one the setup recommends for the inputs the chosen uses show
// (`presets`, USAGE_PRESETS; both inputs when they are not known). One that is there for telling
// the language says so.
export const recognitionRecommendation = (catalog: SetupCatalog, language: unknown, presets?: unknown): Recommendation | null => {
    const sources = setupSources(presets);
    const entry = recommendedRecognizer(catalog, language, sources);
    if (!entry) return null;
    const detecting = !(sources.mic && sources.speaker) && entry.id === detectingRecognizer(catalog)?.id
        && !(entry.profile?.recommended_for ?? []).includes(primary(language));
    return { id: entry.id, reason: detecting ? { kind: "detects", count: languagesOf(entry).length } : byLanguage(entry, language) };
};

// Listening's own model: one that tells the language, when the model recommended for Mic input
// cannot and both inputs are in use (#1242). null when Mic input's model serves Listening too.
export const listeningRecommendation = (catalog: SetupCatalog, language: unknown, presets?: unknown): Recommendation | null => {
    const sources = setupSources(presets);
    if (!(sources.mic && sources.speaker)) return null;
    const entry = recommendedListening(catalog, recommendedRecognizer(catalog, language, sources));
    return entry ? { id: entry.id, reason: { kind: "detects", count: languagesOf(entry).length } } : null;
};

// The text-to-speech model the setup recommends for the screen's language.
export const speechRecommendation = (catalog: SetupCatalog, language: unknown): Recommendation | null => {
    const entry = recommendedSpeech(catalog, language);
    return entry && (entry.profile?.recommended_for?.length ?? 0) > 0 ? { id: entry.id, reason: byLanguage(entry, language) } : null;
};

// The built-in translation model's catalog row, for the catalogs' cards.
export const translationCatalogRecommendation = (catalog: SetupCatalog): Recommendation | null => {
    const entry = translationEntry(catalog, DEFAULT_TRANSLATION_WEIGHT);
    return entry ? { id: entry.id, reason: RECOMMENDED_TRANSLATION.reason } : null;
};

// The catalog rows recommended in a model catalog, by row id: the recognition models (Mic input's
// and Listening's own), the text-to-speech model and the translation model.
export const catalogRecommendations = (catalog: SetupCatalog, language: unknown, presets?: unknown): ReadonlyMap<string, Recommendation> => {
    const all = [recognitionRecommendation(catalog, language, presets), listeningRecommendation(catalog, language, presets),
        speechRecommendation(catalog, language), translationCatalogRecommendation(catalog)];
    return new Map(all.filter((item): item is Recommendation => item !== null).map(item => [item.id, item]));
};
