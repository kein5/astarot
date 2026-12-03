import { getDefaultStore } from "jotai";
import { Atom_MessageLogs, Atom_SwitchStates } from "@store";
import { lineOf, requestCommand, sendCommand } from "../common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import type { Answer, WriteOptions } from "../common/ipcClient.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { mergeRealtimeState, pruneRealtimeCaptions, recorderLevelsOf } from "./realtimeCaptionState";
import type { CaptionSource, RecorderLevels, RealtimeSession, RealtimeSessions } from "./realtimeCaptionState";

// A capture endpoint as the core names it: the four fields together say which one.
export interface RealtimeAsrEndpointId {
    readonly cookie?: unknown;
    readonly serial?: unknown;
    readonly name?: unknown;
    readonly media_class?: unknown;
    readonly [key: string]: unknown;
}

// One source's settings. It listens to the Device page's microphone or speaker, as the API engines
// record them (#1510), unless follow_devices is off: then the input chosen here overrides it, a
// device (endpoint), or the system's default while there is none and follow_default is on. Without
// follow_devices, a source with no device pinned follows the Device page (the core writes it only
// where it says otherwise, so that the versions before read the file).
export interface RealtimeAsrSourceSettings {
    readonly language: string;
    readonly endpoint: RealtimeAsrEndpointId | null;
    readonly follow_default?: boolean;
    readonly follow_devices?: boolean;
}

// The built-in keywords on or off, and the user's own, "written=reading,reading". removed: the
// built-in terms the user took out, by written form (#792); left out while there are none.
export interface RealtimeAsrVocabulary {
    readonly builtin?: boolean;
    readonly terms: readonly string[];
    readonly removed?: readonly string[];
}

// /get/data/realtime_asr_settings (native/core/src/controller/realtime_asr.rs), in the shape the
// core saves it (voice_settings.rs normalize_realtime). The hook compares server, base_url, model,
// mic and speaker; the settings page edits the rest. Checked in this shape where it comes in, as are
// the models and the inputs below (logics/ipc/codecs, #1334). silence_duration_ms and
// vad_threshold are left out until one is chosen.
export interface RealtimeAsrSettings {
    readonly version?: number;
    readonly server?: string;
    readonly base_url?: string;
    readonly model?: string;
    readonly mic: RealtimeAsrSourceSettings;
    readonly speaker: RealtimeAsrSourceSettings;
    readonly vocabulary?: RealtimeAsrVocabulary;
    readonly silence_duration_ms?: number;
    // How sure the speech detection must be that it hears speech, 0.05 to 0.95 (#392).
    readonly vad_threshold?: number;
}

// One input the server can record from, with the name it is shown with.
export interface RealtimeAsrEndpointRow {
    readonly endpoint: RealtimeAsrEndpointId;
    readonly label?: string;
}

// /get/data/realtime_asr_endpoints, asked once for each source.
export interface RealtimeAsrEndpoint {
    readonly source?: unknown;
    readonly endpoints?: readonly RealtimeAsrEndpointRow[];
    readonly error_code?: string | null;
    readonly [key: string]: unknown;
}

// A model the server offers (speechcpp::Model): "auto" is a language only where it detects one.
export interface RealtimeAsrModel {
    readonly id: string;
    readonly languages?: readonly string[];
    readonly detects_language?: boolean;
    readonly [key: string]: unknown;
}

export type RealtimeAsrEndpoints = Partial<Record<CaptionSource, RealtimeAsrEndpoint>>;

// /get/data/realtime_asr_models: the models the server offers, with the server and the URL they
// were read from (base_url is the bundled server's address when it runs one).
export interface RealtimeAsrModels {
    readonly models: readonly RealtimeAsrModel[];
    readonly server?: string;
    readonly configured_url?: string;
    readonly base_url?: string | null;
    readonly server_generation?: number | null;
    readonly error_code?: string | null;
    readonly [key: string]: unknown;
}

// What /get/data/realtime_asr_state reports for each source; null ends a source's session.
export type RealtimeStateUpdate = Partial<Record<CaptionSource, RealtimeSession | null>>;

const SOURCES: readonly CaptionSource[] = ["mic", "speaker"];

const isSource = (value: unknown): value is CaptionSource => value === "mic" || value === "speaker";

export const realtimeASR = createDomainStore<{
    state: RealtimeSessions; retired: string[]; settings: RealtimeAsrSettings | null; endpoints: RealtimeAsrEndpoints;
    models: RealtimeAsrModels; error: string | null; builtinVocabulary: readonly string[] | null;
    recorderLevel: RecorderLevels;
}>("realtimeASR", {
    state: {}, retired: [], settings: null, endpoints: {}, models: { models: [] }, error: null,
    // /get/data/builtin_vocabulary: the built-in VRChat terms as the app ships them (#792). null until
    // the core answers.
    builtinVocabulary: null,
    // /get/data/recorder_level: how loud the recorder hears each source while it recognises in place
    // of these captions (#1622), for Mic input's meter.
    recorderLevel: {},
});
export const realtimeStateAtom = realtimeASR.atoms.state;
export const realtimeRetiredAtom = realtimeASR.atoms.retired;

// The built-in terms from the core's answer, or null when it is not a list of terms.
const builtinTermsOf = (value: unknown): string[] | null => {
    const terms: unknown = value && typeof value === "object" ? Reflect.get(value, "terms") : undefined;
    return Array.isArray(terms) && terms.every(term => typeof term === "string") ? terms : null;
};

// The conversation log is the store's (store.ts): the captions of the sessions are rows of it.
const messageLogs = () => getDefaultStore();

export const updateError = (value: string | null) => realtimeASR.set("error", value);
const updateModels = (value: RealtimeAsrModels) => realtimeASR.set("models", value);
const updateState = (value: RealtimeStateUpdate | null | undefined) => {
    const next = mergeRealtimeState(realtimeASR.get("state"), value);
    realtimeASR.set("state", next);
    const logs = messageLogs().get(Atom_MessageLogs);
    const pruned = pruneRealtimeCaptions({ rows: logs.data, retired: realtimeASR.get("retired") }, next);
    if (pruned.rows !== logs.data) messageLogs().set(Atom_MessageLogs, { ...logs, data: pruned.rows });
    realtimeASR.set("retired", pruned.retired);
};
const updateRecorderLevel = (value: unknown) => realtimeASR.set("recorderLevel", recorderLevelsOf(value));
const backendStopped = () => {
    updateError("backend_unavailable");
    realtimeASR.set("recorderLevel", {});
    const failed: RealtimeStateUpdate = {}, state = realtimeASR.get("state");
    for (const source of SOURCES) {
        const row = state[source];
        if (row) failed[source] = { ...row, requested: false, state: "failed", error_code: "backend_unavailable" };
    }
    updateState(failed);
    // A lost sidecar cannot confirm delivery. Keep recognized text, and
    // preserve outcomes already received before the connection closed.
    const logs = messageLogs().get(Atom_MessageLogs);
    const rows = logs.data.map(row => row.realtime && !row.realtime.outcome
        ? { ...row, status: "failed", realtime: { ...row.realtime, outcome: "failed", reason: "backend_unavailable" } }
        : row);
    if (rows.some((row, index) => row !== logs.data[index])) messageLogs().set(Atom_MessageLogs, { ...logs, data: rows });
};
const reset = () => {
    realtimeASR.reset();
    const logs = messageLogs().get(Atom_MessageLogs);
    messageLogs().set(Atom_MessageLogs, { ...logs, data: logs.data.filter(row => row.realtime?.state !== "partial") });
};
const updateSettings = (value: RealtimeAsrSettings) => {
    const previous = realtimeASR.get("settings");
    if (previous) {
        const active = realtimeASR.get("state"), invalidated: RealtimeStateUpdate = {};
        const shared = previous.server !== value.server || previous.base_url !== value.base_url || previous.model !== value.model;
        for (const source of SOURCES) {
            const session = active[source];
            if (session && (shared || JSON.stringify(previous[source]) !== JSON.stringify(value[source]))) {
                invalidated[source] = { ...session, requested: false, state: "stopping" };
            }
        }
        updateState(invalidated);
    }
    // The error stays as it is: a request of the user's cleared it when it was sent, and the read
    // after a save the core failed keeps that save's refusal on the page.
    realtimeASR.set("settings", value);
};
const updateBuiltinVocabulary = (value: unknown) => {
    const terms = builtinTermsOf(value);
    if (terms) realtimeASR.set("builtinVocabulary", terms);
};
const updateEndpoints = (value: RealtimeAsrEndpoint | null | undefined) => {
    const source = value?.source;
    if (value && isSource(source)) {
        realtimeASR.set("endpoints", { ...realtimeASR.get("endpoints"), [source]: value });
    }
};
const STATE = "/get/data/realtime_asr_state", SETTINGS = "/get/data/realtime_asr_settings";
// Realtime recognition's own requests, whose refusal its page says (errors/featureRefusal.ts): the
// state and its settings are read again after a save the core failed (500), which may have been
// made in part. The term dictionary's requests sent from here are not among them.
const own = (endpoint: string) => endpoint.includes("realtime_asr");
// Identity and ordering always read the atom store, including within one
// response batch before React rerenders. Hook closures are not authority.
// `write`: what a write that waits for its answer says of itself (who says its refusal); it then
// gets the answer, and a command without it only whether it was sent.
export function send(endpoint: string, data?: unknown): Promise<boolean>;
export function send(endpoint: string, data: unknown, write: WriteOptions): Promise<Answer>;
export async function send(endpoint: string, data?: unknown, write?: WriteOptions): Promise<boolean | Answer> {
    if (endpoint !== STATE) updateError(null);
    return deliver(endpoint, data, write);
}
// A request sent without clearing the error: what send does after it, and the reads after a save
// the core failed (500), which are not the user's and leave that save's refusal on the page.
async function deliver(endpoint: string, data?: unknown, write?: WriteOptions): Promise<boolean | Answer> {
    if (!own(endpoint)) {
        const response = write ? lineOf(await requestCommand(endpoint, data, write)) : await sendCommand(endpoint, data);
        if (response === false) updateError("backend_unavailable");
        return response;
    }
    const reply = await requestCommand(endpoint, data, { ...write, ...SAYS_REFUSAL });
    const refusal = refusalOf(reply);
    if (refusal) {
        updateError(refusal.code || "realtime_request_failed");
        if (endpoint === "/set/data/realtime_asr_settings" && refusal.status === 500) void deliver(SETTINGS);
    } else if (!wasSent(reply)) updateError("backend_unavailable");
    return write ? lineOf(reply) : wasSent(reply);
}
// Pressing Mic input or Listening while it waits for the bundled server it started stops the start
// (#1393), as text to speech's OFF does. The switch's own OFF would wait in the core's queue behind
// the start it is meant to stop (the two share a lock, native/core/src/dispatch.rs), so the press
// sends the source's stop, which is answered as it arrives and does what the OFF does. The start is
// then answered as a stale start, which turns the switch off and is not reported.
export const cancelCaptionStart = (source: CaptionSource): void => { void send("/run/stop_realtime_asr", { source }); };

// The core has started: the settings, the sessions, the models and each source's endpoints are
// asked for again.
const ready = () => {
    reset();
    void send(SETTINGS);
    void send(STATE);
    void send("/get/data/realtime_asr_models");
    for (const source of SOURCES) void send("/get/data/realtime_asr_endpoints", { source });
};

realtimeASR.receive({
    "/get/data/realtime_asr_settings": updateSettings,
    "/set/data/realtime_asr_settings": updateSettings,
    "/get/data/realtime_asr_endpoints": updateEndpoints,
    "/get/data/realtime_asr_models": updateModels,
    "/get/data/builtin_vocabulary": updateBuiltinVocabulary,
    "/get/data/realtime_asr_state": updateState,
    "/get/data/recorder_level": updateRecorderLevel,
    "/run/start_realtime_asr": updateState,
    "/run/stop_realtime_asr": updateState,
});
realtimeASR.lifecycle({ backendStopped, backendReady: ready });
// Polled while a source is asked to run, and while one is stopping (#1302): the core reports a
// stopping session as no longer asked to run, and does not send its end. A settings change
// that stops the captions (another server, another model) left "Stopping captions" for good.
// Also while Mic input's or Listening's switch waits for its answer, which may wait for the bundled
// server the switch starts: the source then says how far that start has come (#1393).
const CAPTION_SWITCHES = ["transcription_send", "transcription_receive"] as const;
realtimeASR.poll({ every: 500, fields: ["state"], watch: [Atom_SwitchStates], ask: () => send(STATE),
    busy: () => Object.values(realtimeASR.get("state")).some(value => value !== undefined && (value.requested || value.state === "stopping"))
        || CAPTION_SWITCHES.some(id => getDefaultStore().get(Atom_SwitchStates)[id].state === "pending") });
// Mic input on the recorder, in place of these captions (#1622: Windows with a cloud engine): how
// loud it hears the microphone, read as often as the captions' level, at once when it comes on.
realtimeASR.poll({ every: 500, now: true, fields: ["state"], watch: [Atom_SwitchStates], ask: () => sendCommand("/get/data/recorder_level"),
    busy: () => getDefaultStore().get(Atom_SwitchStates).transcription_send.data === true && !realtimeASR.get("state").mic?.requested });

export const useRealtimeASR = () => ({
    settings: realtimeASR.useValue("settings"), state: realtimeASR.useValue("state"), endpoints: realtimeASR.useValue("endpoints"),
    models: realtimeASR.useValue("models"), error: realtimeASR.useValue("error"), builtinVocabulary: realtimeASR.useValue("builtinVocabulary"),
    recorderLevel: realtimeASR.useValue("recorderLevel"),
    send, updateSettings, updateState, updateEndpoints, updateModels, updateBuiltinVocabulary, updateError, reset, backendStopped,
    cancelStart: cancelCaptionStart,
});
