// Which choice of a model, an engine or a server the app recommends, and why (#1514). Wherever one
// is chosen (the setup, the speech recognition and translation pages, the catalogs), the option
// recommended carries the same mark (views/.../_components/recommended/Recommended.tsx) and a
// short reason, and the choice says whether what is set is the recommended one.
//
// Nothing here makes a recommendation of its own: each comes from what the app already recommends.
// - speech recognition: the model the first-run setup recommends for the screen's language and the
//   inputs the chosen uses show (firstRunSetup.ts, #1308 ★2), from speech.cpp's own
//   recommendations per language (the catalog's `recommended_for`); Listening's own model when that
//   one cannot tell the language (#1242). In place of speech.cpp's, the most accurate model the PC
//   runs of those its model cards measured more accurate (the catalog's `stronger`, #517): one that
//   takes no more memory, or one the speech engine's GPU has room for (`pc`);
// - the talk AI's proxy conversation, which hears the people around the user through Listening's
//   recognition: the recognizer the catalog recommends for it in the screen's language (the
//   catalog's `talk_ai`, decided on 2026-12-04 in PR #1800). It is said in the proxy's section
//   only, and changes nothing the setup or the inputs' recommendations choose;
// - text to speech: the model the setup recommends for the screen's language (setupChoices.ts). In
//   place of the one suggested, a voice speech.cpp's own measurements heard with fewer mistakes
//   (the catalog's `stronger`, decided on 2026-12-11 in PR #2135): one that takes no more memory,
//   or one the GPU has room for beside the recognition models recommended for the uses (`pc`);
// - translation: the built-in default model (translationSetup.ts), whose license allows any use;
// - the engine and the server: speech.cpp on the bundled server, which the setup prepares.
// The names stay as they are: only a mark is added. It is advice; how well a model runs depends on
// the PC, which every reason says.
//
// Pure, so every module a test loads uses the real one (logics/test/hookHarness.ts).

import { familyLabel } from "./modelCatalog";
import type { CatalogEntry } from "./modelCatalog";
import { detectingRecognizer, recommendedListening, recommendedRecognizer, setupSources, suggestedRecognizer } from "../setup/firstRunSetup.ts";
import type { RecognizerFit, SetupCatalog } from "../setup/firstRunSetup.ts";
import { requiredMemory } from "./modelHardwareWarning.ts";
import { recommendedSpeech, suggestedSpeech } from "../setup/setupChoices.ts";
import { DEFAULT_TRANSLATION_WEIGHT, translationEntry } from "../setup/translationSetup.ts";

// Why a choice is recommended.
// "language": speech.cpp recommends the model for this language; `screen`: it is the screen's.
// "detects": the model tells which of its `count` languages it hears, for speech whose language is
// not known (one model for one input, or Listening's own).
// "built_in": the translation's built-in default model.
// "setup": what the first-run setup prepares (speech.cpp on the bundled server).
// "accuracy": its model card measured it more accurate than `model`, the one speech.cpp suggests
// there (#517); `gpu`: it takes more memory, and the speech engine's GPU has room for it.
// "voice_accuracy": speech.cpp's own measurements heard its speech with fewer mistakes than that of
// `model`, the voice suggested for the language (decided on 2026-12-11 in PR #2135); `gpu`: it
// takes more memory, and the GPU has room for it beside the recognition models recommended.
// "talk_ai": the recognizer recommended for the talk AI's proxy conversation (the catalog's `talk_ai`).
export type RecommendationReason =
    | { readonly kind: "language"; readonly language: string; readonly screen: boolean }
    | { readonly kind: "detects"; readonly count: number }
    | { readonly kind: "accuracy"; readonly model: string; readonly gpu: boolean }
    | { readonly kind: "voice_accuracy"; readonly model: string; readonly gpu: boolean }
    | { readonly kind: "talk_ai" }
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

// Whether a model recommended in place of `base` takes more memory than it, so that it was the GPU's
// room that let it in (strongestModel).
const takesMore = (entry: CatalogEntry, base: CatalogEntry): boolean => {
    const own = requiredMemory(base), memory = requiredMemory(entry);
    return !(own !== null && memory !== null && memory <= own);
};

// The reason of a model recommended in place of the one speech.cpp suggests (#517): it was measured
// more accurate, and, when it takes more memory, the GPU has room for it.
const stronger = (entry: CatalogEntry, base: CatalogEntry): RecommendationReason =>
    ({ kind: "accuracy", model: base.speech?.label ?? base.name, gpu: takesMore(entry, base) });

// Mic input's recognition model: the one the setup recommends for the inputs the chosen uses show
// (`presets`, USAGE_PRESETS; both inputs when they are not known), the strongest the PC runs (`pc`).
// One that is there for telling the language says so.
export const recognitionRecommendation = (catalog: SetupCatalog, language: unknown, presets?: unknown, pc: RecognizerFit = {}): Recommendation | null => {
    const sources = setupSources(presets);
    const entry = recommendedRecognizer(catalog, language, sources, pc);
    if (!entry) return null;
    const base = suggestedRecognizer(catalog, language, sources);
    if (base && base.id !== entry.id) return { id: entry.id, reason: stronger(entry, base) };
    const detecting = !(sources.mic && sources.speaker) && entry.id === detectingRecognizer(catalog)?.id
        && !(entry.profile?.recommended_for ?? []).includes(primary(language));
    return { id: entry.id, reason: detecting ? { kind: "detects", count: languagesOf(entry).length } : byLanguage(entry, language) };
};

// Listening's own model: one that tells the language, when the model recommended for Mic input
// cannot and both inputs are in use (#1242). null when Mic input's model serves Listening too.
export const listeningRecommendation = (catalog: SetupCatalog, language: unknown, presets?: unknown, pc: RecognizerFit = {}): Recommendation | null => {
    const sources = setupSources(presets);
    if (!(sources.mic && sources.speaker)) return null;
    const entry = recommendedListening(catalog, recommendedRecognizer(catalog, language, sources, pc), pc);
    if (!entry) return null;
    const base = detectingRecognizer(catalog);
    return { id: entry.id, reason: base && base.id !== entry.id ? stronger(entry, base) : { kind: "detects", count: languagesOf(entry).length } };
};

// The recognition model recommended for the talk AI's proxy conversation (decided on 2026-12-04,
// PR #1800): the one the catalog names for the screen's language (`talk_ai`), the file its name
// fetches first. The proxy hears the people around the user through Listening's recognition, so
// it is advice for Listening's model. null for a language without one, and with an older core's
// answer, which has no `talk_ai`.
const TALK_AI_REASON: RecommendationReason = Object.freeze({ kind: "talk_ai" });
export const talkAiRecognitionRecommendation = (catalog: SetupCatalog, language: unknown): Recommendation | null => {
    const code = primary(language);
    const entry = (catalog?.models ?? []).find(entry => entry.target === "asr" && entry.speech?.default !== false
        && (entry.profile?.talk_ai ?? []).includes(code));
    return entry ? { id: entry.id, reason: TALK_AI_REASON } : null;
};

// The text-to-speech model the setup recommends for the screen's language, the uses chosen and the
// PC (`pc`, the voice's speech server's device). One recommended in place of the voice suggested
// says it was heard with fewer mistakes.
export const speechRecommendation = (catalog: SetupCatalog, language: unknown, presets?: unknown, pc: RecognizerFit = {}): Recommendation | null => {
    const entry = recommendedSpeech(catalog, language, presets, pc);
    if (!entry) return null;
    const base = suggestedSpeech(catalog, language);
    if (base && base.id !== entry.id) return { id: entry.id, reason: { kind: "voice_accuracy", model: familyLabel(base), gpu: takesMore(entry, base) } };
    return (entry.profile?.recommended_for?.length ?? 0) > 0 ? { id: entry.id, reason: byLanguage(entry, language) } : null;
};

// The built-in translation model's catalog row, for the catalogs' cards.
export const translationCatalogRecommendation = (catalog: SetupCatalog): Recommendation | null => {
    const entry = translationEntry(catalog, DEFAULT_TRANSLATION_WEIGHT);
    return entry ? { id: entry.id, reason: RECOMMENDED_TRANSLATION.reason } : null;
};

// The catalog rows recommended in a model catalog, by row id: the recognition models (Mic input's
// and Listening's own), the text-to-speech model and the translation model.
export const catalogRecommendations = (catalog: SetupCatalog, language: unknown, presets?: unknown, pc: RecognizerFit = {}): ReadonlyMap<string, Recommendation> => {
    const all = [recognitionRecommendation(catalog, language, presets, pc), listeningRecommendation(catalog, language, presets, pc),
        speechRecommendation(catalog, language, presets, pc), translationCatalogRecommendation(catalog)];
    return new Map(all.filter((item): item is Recommendation => item !== null).map(item => [item.id, item]));
};
