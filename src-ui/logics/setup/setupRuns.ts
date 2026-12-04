import { stepState } from "./firstRunSetup.ts";
import type { RunView, SetupStep } from "./firstRunSetup.ts";
import type { TranslationOffer } from "./translationSetup.ts";

// The runs of the first-run setup (#557, #936, #955), apart from its dialog (#1335). The features
// are prepared one after another, as the downloads go one at a time: the next run waits ("queued")
// until the one before it is done. A failure or a stop holds the rest, and "Try again" continues
// from the run that failed. What each run asks for next comes from the saved settings and the
// download state (firstRunSetup.ts, translationSetup.ts); the hooks that send it are in
// useSetupRuns.ts.

// A download job's phases while it is under way.
export const ACTIVE: readonly unknown[] = ["queued", "downloading", "verifying", "cancelling"];

// How far a run has come. queued: started with the others under the one consent, waiting for the
// run before it to be done; the runners leave it alone.
export type RunPhase = "queued" | "running" | "done" | "failed";
// The recognition's run goes first, so it never waits.
export type RecognitionPhase = Exclude<RunPhase, "queued">;
export const UNDER_WAY: readonly unknown[] = ["queued", "running"];

// The version of the model catalog the consent was given with (SetupCatalog's catalog_version).
// undefined when the dialog had no catalog yet: a translation that only switches to a model already
// on the PC can start without one, and asks for no download. A run that downloads has a version,
// since its models come from the catalog.
export type CatalogVersion = string | undefined;

// How far a run has come, with why it failed: every way a run fails records why, and a run that
// has not failed has no failure (#1648).
type Outcome<Phase extends RunPhase, Failure> = { phase: Exclude<Phase, "failed">; failure: null } | { phase: "failed"; failure: Failure };

// One run of the recognition's preparation: the plan fixed at the consent with the catalog version
// it was shown for, what it has asked for so far, and how it ended. A new id each time it starts
// running, "Try again" included.
export type SetupRun = {
    id: number;
    plan: SetupStep[];
    version: CatalogVersion;
    started: Readonly<Record<string, string | null>>;
    applied: readonly string[];
    sentServer: boolean;
} & Outcome<RecognitionPhase, { step: number; code: string }>;

// One run of a one-model section's preparation (the translation's and the text to speech's,
// translationSetup.ts): what the consent was given for (the model, whether the choice changes)
// with the catalog version and the restrictions acknowledged, and how far it has come.
// switched: it has asked to select the model.
export type ModelRun = {
    id: number;
    offer: TranslationOffer;
    version: CatalogVersion;
    acknowledged: readonly string[];
    started: string | null | undefined;
    applied: readonly string[];
    switched: boolean;
} & Outcome<RunPhase, string>;

// What the one "Start preparation" starts: each feature with something chosen and not started,
// with what the consent was given for.
export interface SetupWork {
    version: CatalogVersion;
    recognition: SetupStep[] | null;
    translation: { offer: TranslationOffer; acknowledged: readonly string[] } | null;
    speech: { offer: TranslationOffer; acknowledged: readonly string[] } | null;
}

// The three runs, in the order they go: the recognition's, the translation's, the text to speech's.
export interface SetupRuns {
    recognition: SetupRun | null;
    translation: ModelRun | null;
    speech: ModelRun | null;
}

let runCount = 0;
export const newRunId = () => ++runCount;

// The runs the one consent starts: the first one runs, the others wait for it.
export const startedRuns = ({ version, recognition, translation, speech }: SetupWork): SetupRuns => {
    let first = !recognition;
    const phase = (): "running" | "queued" => { const value = first ? "running" : "queued"; first = false; return value; };
    const modelRun = (offer: TranslationOffer, acknowledged: readonly string[]): ModelRun => ({ id: newRunId(), phase: phase(), offer, version,
        acknowledged, started: undefined, applied: [], switched: false, failure: null });
    return {
        recognition: recognition ? { id: newRunId(), phase: "running", plan: recognition, version, started: {}, applied: [], sentServer: false, failure: null } : null,
        translation: translation ? modelRun(translation.offer, translation.acknowledged) : null,
        speech: speech ? modelRun(speech.offer, speech.acknowledged) : null,
    };
};

// Which run starts now: the first one queued, once none is running, unless one failed or was
// stopped, which holds the rest until "Try again". The recognition's run is never queued.
export const runToStart = (runs: SetupRuns): "translation" | "speech" | null => {
    const order: (keyof SetupRuns)[] = ["recognition", "translation", "speech"];
    if (order.some(name => runs[name]?.phase === "running" || runs[name]?.phase === "failed")) return null;
    return (["translation", "speech"] as const).find(name => runs[name]?.phase === "queued") ?? null;
};

// A queued run that starts, and a failed run that starts again, each with a new id.
export const promoted = <T extends { id: number; phase: RunPhase }>(previous: T | null): T | null =>
    previous && previous.phase === "queued" ? { ...previous, id: newRunId(), phase: "running" } : previous;
export const retriedRecognition = (previous: SetupRun | null): SetupRun | null => previous && { ...previous, id: newRunId(), phase: "running",
    started: {}, applied: [], sentServer: false, failure: null };
export const retried = (previous: ModelRun | null): ModelRun | null => previous && { ...previous, id: newRunId(), phase: "running",
    started: undefined, applied: [], switched: false, failure: null };
// Stop between one run's end and the next one's start (#1676): the next run, still queued or started
// by the same update and not drawn yet, so it has asked for nothing, is held as stopped. "Try again"
// continues with it, as after any stop.
export const stoppedBeforeStart = (previous: ModelRun | null): ModelRun | null =>
    previous && UNDER_WAY.includes(previous.phase) ? { ...previous, phase: "failed", failure: "stopped" } : previous;

// The recognition's run, failed where a request stopped it: at its first step not done.
export const failedAt = (previous: SetupRun | null, view: RunView, code: string): SetupRun | null => previous && {
    ...previous, phase: "failed",
    failure: { step: previous.plan.findIndex((_, i) => stepState(previous.plan, i, view, null) !== "done"), code } };
