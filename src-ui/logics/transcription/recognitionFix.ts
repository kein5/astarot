// The refusals of the speech recognition switches that the main screen fixes where they appear
// (#1225, decided A on 2026-11-26): instead of a notice that names a settings page, a dialog with
// the actions that fix them. Mic transcription and Listening share the same causes, so both get it.
//
// - "models": the bundled ASR server has no recognition or VAD model. The fix is the first-run
//   setup, which shows the models it downloads and their size, downloads them after consent and
//   applies them; the bundled server then serves that model to the switches.
// - "language": the model does not take the language chosen for the source ("auto" for a model
//   that cannot tell the language). The fix is to choose one of the model's languages, which the
//   refusal lists, or, on the bundled server, to get a model that tells the language by itself.
//   For Listening that model is Listening's own (#1242): Mic input keeps its model.
// - "share": Listening's own model does not fit beside Mic input's (#1242, decided on 2026-11-27).
//   The fix is one model for both: Listening uses Mic input's again.
// - "server": the bundled speech recognition server did not start, or stopped (#1308 N-14). Its words
//   say why. A server that was busy, slow or gone is tried again; one whose model, device or driver
//   failed is fixed in its settings, which the dialog opens. A switch always starts its server
//   (#1396), so no refusal asks for a start.
// - "bundle": the bundled speech.cpp is missing or fails its check (#1314, M-3), as when it was not
//   installed whole or something took it away. Nothing in the settings fixes it: the dialog says so
//   and opens the user guide's steps to install the app again.
// A server whose model file it could not use (#517: speech.cpp could not read it, or it is gone or
// does not begin as GGUF) is a "server" fix too. When that file is one the catalog downloaded, the
// core marks it (the download state's `unreadable`), and the dialog offers it to download again,
// through its review, in the same place; then the switch is turned on again (damagedModels).
//
// A download the dialog starts, for a model that tells the language or for a damaged file, is
// followed by the job the core accepted for it (#517, decision 5 of PR #1781, decided (a)): the
// answer to its start names that job (acceptedJob), and the wait follows it and no other
// (followedJob). Another download of the same model, started elsewhere, is never taken for it.
//
// Nothing here downloads: a download starts only from a review that shows its size, after consent.

import type { CaptionSource } from "./realtimeCaptionState";
import type { TranscriptionEndpoint } from "./useTranscriptionConsent";
import { detectingRecognizer } from "../setup/firstRunSetup.ts";
import type { DetectingEntry, SetupCatalog } from "../setup/firstRunSetup.ts";
import type { ModelCatalogRow } from "../voice/useModelDownloads";
import type { IpcReply } from "../common/ipcClient.ts";

export type RecognitionFixKind = "models" | "language" | "share" | "server" | "bundle";

export interface RecognitionFix {
    endpoint: TranscriptionEndpoint;
    // The switch's source: "mic" for Mic transcription, "speaker" for Listening.
    source: CaptionSource;
    kind: RecognitionFixKind;
    // The refusal's reason (details.reason), as the core sent it.
    reason: string;
    // The languages the model takes (details.languages), for "language".
    languages: readonly string[];
    // "auto" was chosen and the model cannot tell the language by itself.
    auto: boolean;
}

const MODEL_REASONS: readonly string[] = ["realtime_asr_model_missing", "realtime_vad_model_missing"];
const LANGUAGE_REASONS: readonly string[] = ["realtime_language_auto_unsupported", "realtime_language_unsupported"];
// The bundled server's failures the dialog offers a fix for (#1308 N-14), and those of them that
// another try may get past.
const SERVER_REASONS: readonly string[] = ["speech_server_start_failed", "speech_server_exited", "speech_server_device_failed",
    "speech_server_vulkan_missing", "speech_server_out_of_memory", "speech_server_start_timeout", "speech_server_model_invalid",
    "speech_server_model_unreadable", "speech_server_not_ready", "speech_server_busy"];
// The server's failures that a model file it could not use caused (#517).
export const FILE_REASONS: readonly string[] = ["speech_server_model_unreadable", "speech_server_model_invalid"];
// The bundled speech.cpp is missing or fails its check (#1314, M-3).
const BUNDLE_REASON = "speech_bundle_missing_or_invalid";
const RETRY_REASONS: readonly string[] = ["speech_server_busy", "speech_server_start_timeout", "speech_server_exited", "speech_server_not_ready"];

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null;

const sourceOf = (endpoint: string): CaptionSource | null =>
    endpoint === "/set/enable/transcription_send" ? "mic" : endpoint === "/set/enable/transcription_receive" ? "speaker" : null;

// The fix for a switch's refusal (TRANSCRIPTION_SEND_NOT_READY / TRANSCRIPTION_RECEIVE_NOT_READY),
// or null when the main screen has nothing to offer but the notice.
export const recognitionFixOf = (endpoint: string, details: unknown): RecognitionFix | null => {
    const source = sourceOf(endpoint);
    const reason = isRecord(details) && typeof details.reason === "string" ? details.reason : "";
    if (!source || !reason) return null;
    const switchEndpoint = endpoint as TranscriptionEndpoint;
    if (MODEL_REASONS.includes(reason)) return { endpoint: switchEndpoint, source, kind: "models", reason, languages: [], auto: false };
    if (reason === "realtime_asr_models_do_not_fit") return { endpoint: switchEndpoint, source, kind: "share", reason, languages: [], auto: false };
    if (reason === BUNDLE_REASON) return { endpoint: switchEndpoint, source, kind: "bundle", reason, languages: [], auto: false };
    if (SERVER_REASONS.includes(reason)) return { endpoint: switchEndpoint, source, kind: "server", reason, languages: [], auto: false };
    if (!LANGUAGE_REASONS.includes(reason)) return null;
    const listed = isRecord(details) && Array.isArray(details.languages) ? details.languages : [];
    const languages = [...new Set(listed.filter((code): code is string => typeof code === "string" && code !== "" && code !== "auto"))];
    return { endpoint: switchEndpoint, source, kind: "language", reason, languages, auto: reason === "realtime_language_auto_unsupported" };
};

// The model offered to tell the language by itself: the catalog says which models do (#1242), and
// the one speech.cpp recommends for the most languages is offered, as the first-run setup does.
export const detectingAsr = (catalog: SetupCatalog): DetectingEntry | null => detectingRecognizer(catalog);

// The language first offered: the UI's when the model takes it, else the first it lists.
export const firstLanguage = (languages: readonly string[], uiLanguage: unknown): string => {
    const ui = typeof uiLanguage === "string" ? uiLanguage.split(/[-_]/)[0].toLowerCase() : "";
    return languages.includes(ui) ? ui : languages[0] ?? "";
};

// The settings with the source's language changed, the rest as saved.
export const withLanguage = <T extends { mic: { language: string }; speaker: { language: string } }>(settings: T, source: CaptionSource, language: string): T =>
    ({ ...settings, [source]: { ...settings[source], language } });

// Where Settings shows the source's language (RealtimeASRSettings.tsx), for "open the setting".
export const languageSettingId = (source: CaptionSource): string => `realtime_${source}_language`;

// Whether the switch is tried again to fix a server's failure (#1308 N-14): it was busy, slow or gone.
export const retriesServer = (fix: RecognitionFix): boolean => fix.kind === "server" && RETRY_REASONS.includes(fix.reason);

// The files of the bundled ASR server's settings that the fix reads (speech_server_settings' asr row).
export interface AsrFiles {
    readonly model?: unknown;
    readonly vad_model?: unknown;
    readonly diarization_model?: unknown;
    readonly listening_model?: unknown;
}

// A catalog model to download again (#517): its row, the field of the asr row its file fills and
// the path saved there, which its apply expects (the same path: the download puts the file back in
// the same place), and "speaker" for Listening's own model.
export type AsrFileField = "model" | "listening_model" | "vad_model" | "diarization_model";
export interface DamagedModel {
    readonly entry: ModelCatalogRow;
    readonly field: AsrFileField;
    readonly expected: string;
    readonly source?: "speaker";
}

// Whether the switch's server still loads `path` from `field`, as it did when the download again
// was asked for: only then does the repair turn the switch on. Listening uses Mic input's model
// while it has none of its own.
export const stillLoads = (source: CaptionSource, field: AsrFileField, path: string, asr: AsrFiles | null | undefined): boolean =>
    text(asr?.[field]) === path && !(field === "model" && source === "speaker" && text(asr?.listening_model) !== "");

// Whether the switch's server loads the file a download put (#517): the model that tells the
// language is the switch's once its apply wrote that file into the field the switch's server loads,
// Listening's own or Mic input's. That the job was applied does not say into which field: an Apply
// that names no input, as the catalog page's, writes Mic input's. The core writes the job's path as
// it is, so it is compared as is.
export const loadsDownload = (source: CaptionSource, asr: AsrFiles | null | undefined,
    job: { readonly paths?: Readonly<Record<string, string>> } | null | undefined): boolean => {
    const file = text(job?.paths?.model);
    return file !== "" && text(source === "speaker" ? asr?.listening_model : asr?.model) === file;
};

// A path with its separators made one: on Windows the core's destination may mix "/" (from a folder
// given in the environment) and "\\" (from its joins), and the comparison is of the place, not the spelling.
const samePlace = (path: string): string => path.replaceAll("\\", "/").replace(/\/+$/, "");

// Where a catalog row's download puts its first file: its destination and the file's name.
const filePath = (row: ModelCatalogRow): string => `${samePlace(row.destination)}/${row.artifacts[0]?.filename ?? ""}`;

const text = (value: unknown): string => typeof value === "string" ? value : "";

// The models the fix of a switch whose server could not use a model file offers to download again
// (#517): of the catalog's files the core found its servers cannot use (`unreadable`), those the
// switch's server loads. Mic input's server loads `model`; Listening's its own `listening_model`
// when it has one, else Mic input's. Both load the VAD and the diarization model. A model of one's
// own is never one of them: its file is fixed in the settings.
export const damagedModels = (fix: RecognitionFix, catalog: { readonly models: readonly ModelCatalogRow[] } | null | undefined,
    unreadable: readonly string[] | undefined, asr: AsrFiles | null | undefined): DamagedModel[] => {
    if (fix.kind !== "server" || !FILE_REASONS.includes(fix.reason) || !catalog || !asr) return [];
    const own = fix.source === "speaker" && text(asr.listening_model) !== "";
    const fields: Readonly<Record<string, AsrFileField>> = { asr: own ? "listening_model" : "model", vad: "vad_model", diarization: "diarization_model" };
    return (unreadable ?? []).flatMap(id => {
        const entry = catalog.models.find(row => row.id === id);
        const field = entry ? fields[entry.target] : undefined;
        const saved = field ? text(asr[field]) : "";
        if (!entry || !field || saved === "" || samePlace(saved) !== filePath(entry)) return [];
        return [{ entry, field, expected: saved, ...(entry.target === "asr" && own && { source: "speaker" as const }) }];
    });
};

// The job the core accepted for a download or a check the fix started (#517). The core answers a
// start or a check with the downloads' state, made under the lock that made the job, so the job
// that answer shows for the model is the one it accepted; its observation says which states are as
// new as that answer. "none": nothing started (null: the sender did not send it while another
// request waited; or it did not leave, the core refused it, or the session ended first). "unknown":
// it may have reached the core, but no answer came, and its job cannot be told from another's.
export interface AcceptedJob {
    readonly job_id: string;
    readonly observation_id: string;
}
export const acceptedJob = (reply: IpcReply | null | undefined, model: string): AcceptedJob | "none" | "unknown" => {
    if (!reply) return "none";
    if (!reply.ok) return reply.reason === "unconfirmed" || reply.reason === "relayed" ? "unknown" : "none";
    const state = isRecord(reply.result) ? reply.result : {};
    const job = isRecord(state.jobs) && isRecord(state.jobs[model]) ? state.jobs[model].job_id : undefined;
    return typeof job === "string" && job !== "" && typeof state.observation_id === "string"
        ? { job_id: job, observation_id: state.observation_id } : "unknown";
};

// The downloads' observations count up as decimals that outgrow a number (polledState.ts).
const counter = (value: unknown): bigint | null => typeof value === "string" && /^\d+$/.test(value) ? BigInt(value) : null;

// The job a wait follows, as the downloads' state shows it: the one the core accepted for its start,
// and no other. Null until the start's answer names it, and while a state older than that answer
// shows a job from before. "gone" once a state as new as the answer shows another job of the
// model, or none: a later download or check of it took this one's place, which the core starts only
// once this one is done.
export interface FollowedWait {
    readonly model: string;
    readonly job: string | null;
    readonly observed?: string;
}
export const followedJob = <J extends { readonly job_id: string }>(wait: FollowedWait | null | undefined,
    state: { readonly observation_id?: string | null; readonly jobs: Readonly<Record<string, J | undefined>> }): J | "gone" | null => {
    if (!wait?.job) return null;
    const job = state.jobs[wait.model];
    if (job?.job_id === wait.job) return job;
    const seen = counter(state.observation_id), answered = counter(wait.observed);
    return seen !== null && answered !== null && seen >= answered ? "gone" : null;
};
