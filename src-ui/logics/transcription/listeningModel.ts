// Listening's own recognition model on the bundled server (#1242, decided on 2026-11-27): Mic input
// keeps the model for one's own voice, and Listening may use another, such as one that tells the
// language the other side speaks. The settings keep it in the asr profile's `listening_model`; empty,
// Listening uses Mic input's model from the same server.
//
// Listening's model is chosen among the recognition models on the PC: a choice is checked as the
// catalog's "Use this model" checks a download (#1263), then applied for Listening alone
// (`"source": "speaker"`). Nothing is downloaded here.

import type { ModelCatalogRow, ModelDownloadCatalog, ModelDownloadJob } from "../voice/useModelDownloads";
import type { SpeechServerProfileSettings } from "../voice/useSpeechServers";
import type { CaptionSource } from "./realtimeCaptionState";
import { acceptedJob, bindJob, followedJob } from "../voice/acceptedJob.ts";
import type { JobBinding } from "../voice/acceptedJob.ts";
import type { Sent } from "../voice/useModelDownloads";

// The choice of Mic input's model for Listening too.
export const SAME = "";

type Downloaded = Readonly<Record<string, Readonly<Record<string, string>>>> | undefined;
type AsrProfile = Pick<SpeechServerProfileSettings, "model" | "listening_model"> | null | undefined;

export interface ListeningChoice {
    // Listening has a model of its own, another file than Mic input's.
    apart: boolean;
    // The file Listening's model is ("" for none of its own).
    path: string;
    // The catalog's entries of Listening's and Mic input's models, when they are downloads.
    current: ModelCatalogRow | null;
    mic: ModelCatalogRow | null;
    // The recognition models on the PC that Listening may use.
    choices: readonly ModelCatalogRow[];
}

// Whether Listening has a model of its own, another file than Mic input's, which a second server
// (`asr_listening`) runs (#1242). As the core's `listening_apart` reads the saved settings.
export const listeningApart = (asr: AsrProfile): boolean => !!asr?.listening_model && asr.listening_model !== asr.model;

export const listeningChoice = (catalog: ModelDownloadCatalog | null | undefined, downloaded: Downloaded, asr: AsrProfile): ListeningChoice => {
    const pathOf = (row: ModelCatalogRow) => downloaded?.[row.id]?.model ?? "";
    const choices = (catalog?.models ?? []).filter(row => row.target === "asr" && pathOf(row) !== "");
    const path = asr?.listening_model ?? "", micPath = asr?.model ?? "";
    const find = (file: string) => file ? choices.find(row => pathOf(row) === file) ?? null : null;
    return { apart: listeningApart(asr), path, current: find(path), mic: find(micPath), choices };
};

// The catalog's entry of the model Listening uses (#1298): its own, or Mic input's when it shares
// Mic input's. Null when that model is not a download of the catalog (a file of one's own).
export const listeningRow = (choice: ListeningChoice): ModelCatalogRow | null => choice.apart ? choice.current : choice.mic;

// The languages a recognition model of the catalog takes, "auto" first when it tells the language:
// the catalog's own, from speech.cpp. Null without an entry to read them from. Both inputs' choices
// on the bundled server come from them (#1242, #1298).
export const catalogLanguages = (row: ModelCatalogRow | null): string[] | null => {
    const speech = row?.speech;
    if (!speech?.languages) return null;
    return [...(speech.detects ? ["auto"] : []), ...speech.languages];
};

// A check this page asked for: the model, and the job the core accepted for that check, which the
// wait follows and no other (#1820, voice/acceptedJob.ts); null until the check's answer names it. A
// check or a download of the same model, asked for elsewhere, is not applied for this one.
export interface ListeningAsk extends JobBinding {
    id: string;
}

// The downloads' state as the checks read it (useModelDownloads).
type Downloads = { readonly observation_id?: string | null; readonly jobs: Readonly<Record<string, ModelDownloadJob | undefined>> };

// The apply of a checked model for Listening, once its own check is ready; null until then.
export const listeningApply = (asked: ListeningAsk | null, state: Downloads, path: string) => {
    const job = followedJob(asked?.id, asked, state);
    if (!asked || !job || job === "gone" || job.phase !== "ready") return null;
    return { id: asked.id, job_id: job.job_id, expected: { model: path }, source: "speaker" as const };
};

// A check asked for one input's model (#1308 ★1, decided on 2026-11-28): Mic input's and Listening's
// models are chosen side by side, each among the recognition models on the PC.
export interface SourceAsk extends ListeningAsk {
    source: CaptionSource;
}

// The apply of a checked model for the input it was chosen for, once its check is ready; null until
// then. Mic input's is checked against its saved model and changes it alone; Listening's against its
// own (`"source": "speaker"`), as above.
export const sourceApply = (asked: SourceAsk | null, state: Downloads,
    paths: { readonly mic: string; readonly speaker: string }) => {
    const apply = listeningApply(asked, state, asked?.source === "mic" ? paths.mic : paths.speaker);
    if (!apply || asked?.source !== "mic") return apply;
    return { id: apply.id, job_id: apply.job_id, expected: apply.expected };
};

// The phases of a job that has not ended yet (useModelDownloads).
const ACTIVE: readonly string[] = ["queued", "downloading", "verifying", "cancelling"];

// What a check asked for one input has come to: the apply once it is ready (sourceApply), "ended"
// once it ended another way (its files changed, it was stopped, a later check or download of the
// model took its place), null while it runs or before its answer names it. Mic input's and
// Listening's fields and the recognition models' cards end their wait with it, so a failed check
// leaves neither waiting for good.
export const sourceOutcome = (asked: SourceAsk | null, state: Downloads,
    paths: { readonly mic: string; readonly speaker: string }) => {
    if (!asked) return null;
    const job = followedJob(asked.id, asked, state);
    if (job === "gone") return "ended";
    if (!job || ACTIVE.includes(job.phase)) return null;
    return sourceApply(asked, state, paths) ?? "ended";
};

// What a check asked for one input becomes once its answer comes (#1820), as an update of the ask a
// field or a card keeps: while that ask is still the one waiting, it is bound to the job the core
// accepted, or ends (null) when the check made none or its answer never came, as its job cannot be
// told from another's then. Nothing is applied then: the field or the card shows the saved model again.
export const answerAsk = (asked: SourceAsk, reply: Sent) => (current: SourceAsk | null): SourceAsk | null => {
    if (current !== asked) return current;
    const job = acceptedJob(reply, asked.id);
    return typeof job === "object" ? bindJob(asked, job) : null;
};

// The states of a recognition server that keeps its model: one that prepares, runs or stops.
const RUNNING: readonly string[] = ["preparing", "ready", "stopping"];

// Whether a recognition server of the bundled speech.cpp keeps its model now: Mic input's (asr), or
// Listening's own (asr_listening, #1290). The core refuses an apply while one does
// (model_target_busy), so the choices of each input wait for it, in the fields and on the cards.
export const recognitionServerRuns = (servers: Readonly<Record<string, { readonly state?: string } | undefined>>) =>
    ["asr", "asr_listening"].some(name => RUNNING.includes(servers[name]?.state ?? ""));

// Which inputs use a recognition model file, by its path (#1308 ★1): Mic input's model, and
// Listening's own or Mic input's when Listening shares it. The catalog marks a model in use by them.
export const sourcesByPath = (asr: AsrProfile): Readonly<Record<string, readonly CaptionSource[]>> => {
    const used: Record<string, CaptionSource[]> = {};
    const mic = asr?.model?.trim() ?? "", own = asr?.listening_model?.trim() ?? "";
    const add = (path: string, source: CaptionSource) => {
        if (path) used[path] = [...(used[path] ?? []), source];
    };
    add(mic, "mic");
    add(own || mic, "speaker");
    return used;
};
