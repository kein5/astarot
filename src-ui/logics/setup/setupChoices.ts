// The models the first-run setup offers for each feature (#955): speech recognition, translation
// and text to speech. Each is chosen on its own, or not installed at all, so a user who wants only
// one feature prepares only that one. A step offers one file per model (the one speech.cpp fetches
// for its name, or the one with a recommendation), the recommended model first.
import { catalogFamilies, firstVariant, kindsOf, speechKinds } from "../voice/modelCatalog";
import type { SetupCatalog, SetupEntry, SetupSources } from "./firstRunSetup.ts";
import type { SwitchBlockId } from "../main/switchBlocks";

// The choice that installs nothing for a feature.
export const SKIP = "skip";

export type SetupFeature = "recognition" | "translation" | "speech";

// The text-to-speech models the setup offers, by the speech server's profile they go to: the voices
// among the kinds the core sent with the catalog (#1579), none before it came.
export const speechTargets = (catalog: SetupCatalog): string[] => speechKinds(kindsOf(catalog));

// The UI language's primary subtag ("ja-JP" → "ja").
const primary = (language: unknown): string => typeof language === "string" ? language.split(/[-_]/)[0].toLowerCase() : "";

// One file per model of the targets, in catalog order, the recommended model first.
export const modelChoices = (catalog: SetupCatalog, targets: readonly string[], recommended: string | null | undefined): SetupEntry[] => {
    const rows = (catalog?.models ?? []).filter(entry => targets.includes(entry.target));
    const picks = catalogFamilies([...rows]).map(family => firstVariant(family.rows, recommended, () => false));
    return [...picks.filter(entry => entry.id === recommended), ...picks.filter(entry => entry.id !== recommended)];
};

// The text-to-speech model recommended for the UI language: the Japanese one for Japanese, the
// other languages' one otherwise, each the file its catalog row recommends for that language.
export const recommendedSpeech = (catalog: SetupCatalog, language: unknown): SetupEntry | null => {
    const code = primary(language);
    const target = code === "ja" ? "japanese" : "multilingual";
    const rows = (catalog?.models ?? []).filter(entry => entry.target === target);
    return rows.find(entry => entry.profile?.recommended_for?.includes(code))
        ?? rows.find(entry => (entry.profile?.recommended_for?.length ?? 0) > 0)
        ?? rows[0] ?? null;
};

// The model a choice names, or null for "do not install" and for a choice the list no longer has.
export const chosenEntry = (choices: readonly SetupEntry[], choice: string | null | undefined): SetupEntry | null =>
    choice === SKIP ? null : choices.find(entry => entry.id === choice) ?? null;

// Whether a feature is settled for the setup's end: ready (prepared before, or by this setup, or
// set up another way), or not to be installed now; and nothing of it under way.
export interface FeatureView {
    ready: boolean;
    skipped: boolean;
    running: boolean;
}
export const settled = ({ ready, skipped, running }: FeatureView): boolean => !running && (ready || skipped);

// What the setup's end says about a feature: it can be used once its switch on the main screen is
// turned on, or it is not used now and its switch can stay off. Nothing is turned on by the setup.
export type FeatureOutcome = "use" | "unused";
export const featureOutcome = ({ ready }: FeatureView): FeatureOutcome => ready ? "use" : "unused";

// The main screen's switches of each feature (#955): the recognition has the microphone's and the
// listening's, the others one each.
export const FEATURE_SWITCHES: Readonly<Record<SetupFeature, readonly SwitchBlockId[]>> = {
    recognition: ["transcription_send", "transcription_receive"],
    translation: ["translation"],
    speech: ["tts"],
};

// The recognition's switches for the inputs the chosen uses show (#1308 ★2, #1526): Mic input's,
// Listening's, or both.
export type RecognitionSwitches = "both" | "mic" | "speaker";
// Not known: both inputs, as the setup's sources say then.
const BOTH: SetupSources = Object.freeze({ mic: true, speaker: true });
export const recognitionSwitches = (sources: SetupSources = BOTH): RecognitionSwitches =>
    sources.mic === sources.speaker ? "both" : sources.mic ? "mic" : "speaker";
const RECOGNITION_SWITCH_IDS: Readonly<Record<RecognitionSwitches, readonly SwitchBlockId[]>> = {
    both: FEATURE_SWITCHES.recognition, mic: ["transcription_send"], speaker: ["transcription_receive"],
};

// The switches to lead to after "Done": those of the features the setup's end says can be used,
// the recognition's for the inputs in use only.
export const switchesToLead = (features: Readonly<Record<SetupFeature, FeatureView>>, sources?: SetupSources): SwitchBlockId[] =>
    (Object.keys(FEATURE_SWITCHES) as SetupFeature[]).flatMap(feature => featureOutcome(features[feature]) !== "use" ? []
        : feature === "recognition" ? RECOGNITION_SWITCH_IDS[recognitionSwitches(sources)] : FEATURE_SWITCHES[feature]);
