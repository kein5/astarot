import { sameValue } from "../common/polledState.ts";
import { speakerLabels } from "../common/speakerLabels.ts";
import { ui_configs } from "../ui_configs.ts";

export type CaptionSource = "mic" | "speaker";
export type RealtimeCaptionStage = "partial" | "final" | "translated" | "discarded" | "outcome";

// One source's realtime session as the backend reports it (`requested`, `state`, ...).
// `generation` and `namespace` identify the rows it owns.
export type RealtimeSession = {
    generation: number;
    namespace?: string | null;
    connection_revision?: number;
    requested?: boolean;
    state?: string;
    // The microphone's open has run 3 s and not returned (#1300).
    capture_waiting?: boolean;
    // While the source's switch waits for the bundled server it started, how far its start has come
    // (serverWait.ts, #1393); null otherwise.
    server_stage?: unknown;
    // How loud the input is while the session runs: the RMS of the loudest block sent in the last
    // 500 ms, on the scale of the threshold meter; null otherwise (#1516).
    level?: number | null;
    [key: string]: unknown;
};
export type RealtimeSessions = Partial<Record<CaptionSource, RealtimeSession>>;

// The readings of one word of a text: the word, its hiragana and its romaji, as the core sends
// them (docs/spec/data-and-persistence.md, 「メッセージ」). Either reading can be missing.
export type TransliterationToken = { orig?: string; hira?: string; hepburn?: string };

// The original text or a translation with its readings, as the message log shows it.
export type CaptionMessage = { message: string; transliteration: TransliterationToken[] };

// The `result` of /run/realtime_caption (docs/spec/data-and-persistence.md). Checked
// field by field before use.
type CaptionPayloadBase = {
    source: CaptionSource;
    namespace: string;
    item_id: string;
    revision: number;
    generation: number;
};
export type RealtimeCaptionPayload = (CaptionPayloadBase & {
    state: "outcome";
    outcome: string;
    reason?: unknown;
}) | (CaptionPayloadBase & {
    state: Exclude<RealtimeCaptionStage, "outcome">;
    text?: unknown;
    original?: CaptionMessage;
    translations?: CaptionMessage[];
    speakers?: unknown;
});

// What a realtime row remembers of its caption.
export type RealtimeRowState = {
    source: CaptionSource;
    namespace: string;
    generation: number;
    item_id: string;
    revision: number;
    state: RealtimeCaptionStage;
    outcome?: string;
    reason?: unknown;
};

// A text of a log row. A system row's text is a notice: the UI's words, or the backend's
// English message, which can be missing.
export type MessageLogText = { message?: string; transliteration: TransliterationToken[] };

// What a message log row shows: the original text and its translations.
export type MessageLogContent = { original: MessageLogText; translations: MessageLogText[]; [key: string]: unknown };

// A row of the message log. Its texts come from the backend as they are (useMessage) or from a
// realtime caption. Only realtime rows carry `realtime`, and `speakers` only where the game
// audio's voices were told apart.
export type MessageLogRow = {
    id: string;
    created_at?: string;
    speakers?: string[];
    realtime?: RealtimeRowState;
    messages: MessageLogContent;
    [key: string]: unknown;
};

export type RealtimeCaptionRow = {
    id: string;
    created_at: string;
    category: "sent" | "received";
    status: string;
    source: string;
    realtime: RealtimeRowState;
    messages: { original: CaptionMessage; translations: CaptionMessage[] };
    speakers?: string[];
    [key: string]: unknown;
};

// The message log rows and the realtime row IDs that may not come back.
export type RealtimeCaptionLog = { rows: MessageLogRow[]; retired: string[] };

// Pure caption state. Receipt time is enforced by Python, identity/order here.
const sources: readonly CaptionSource[] = ["mic", "speaker"];
const states: readonly string[] = ["partial", "final", "translated", "discarded", "outcome"];
const outcomes: Record<string, string> = { delivered: "ok", not_delivered: "not_sent", failed: "failed" };
type CaptionIdentity = { source: CaptionSource; generation: number; namespace?: string | null; item_id: string };
const idFor = (p: CaptionIdentity): string => `realtime:${p.source}:${p.generation}:${p.namespace}:${p.item_id}`;
const retire = (retired: string[], id: string): string[] => [...retired.filter(value => value !== id), id].slice(-256);
const live = (p: CaptionIdentity, active: RealtimeSessions): boolean | undefined => {
    const owner = active[p.source];
    return owner?.requested && owner.generation === p.generation && owner.namespace === p.namespace;
};

// The text of the microphone row an outcome left waiting for the message box (#1622: the user checks
// each line before it is sent), once the outcome is on the row; null for any other caption.
export const heldCaptionText = (current: RealtimeCaptionLog, payload: RealtimeCaptionPayload | null | undefined): string | null => {
    if (payload?.state !== "outcome" || payload.source !== "mic" || payload.reason !== "held") return null;
    const row = current.rows.find(item => item.id === idFor(payload));
    const text = row?.realtime?.reason === "held" ? row.messages?.original?.message : null;
    return typeof text === "string" ? text : null;
};

export const mergeRealtimeState = (current: RealtimeSessions, incoming: Partial<Record<CaptionSource, RealtimeSession | null>> | null | undefined): RealtimeSessions => {
    let result = current;
    for (const source of sources) {
        // A missing row or one without a valid generation is skipped by the check below.
        const next = incoming?.[source] as RealtimeSession, previous = current[source];
        if (!Number.isSafeInteger(next?.generation) || next.generation < 0) continue;
        if (next.generation === previous?.generation) {
            // A poll started before reconnect can arrive after the replacement notification.
            const ended = (["stopping", "closed", "failed"] as readonly unknown[]).includes(previous.state);
            // Placement advances the source generation. An old owner's poll cannot
            // reopen a released session while that generation stays the same.
            if (previous.state === "idle" && previous.requested === false && next.connection_revision != null) continue;
            const released = ended && next.state === "idle" && next.requested === false && next.connection_revision == null;
            if (!released && (next.connection_revision ?? 0) < (previous.connection_revision ?? 0)) continue;
            if (ended && next.requested) continue;
            if (previous.state === "ready" && next.state === "starting") continue;
        }
        if (!previous || next.generation >= previous.generation) {
            // A delayed starting snapshot may omit a namespace learned from a
            // newer caption in the same generation; do not forget its identity.
            const row = { ...next, namespace: next.namespace ??
                (next.state !== "idle" && next.generation === previous?.generation ? previous.namespace : null) };
            if (!sameValue(previous, row)) {
                if (result === current) result = { ...current };
                result[source] = row;
            }
        }
    }
    return result;
};

export const applyRealtimeCaption = (current: RealtimeCaptionLog, payload: RealtimeCaptionPayload | null | undefined, activeNamespaces: RealtimeSessions): RealtimeCaptionLog => {
    const p = payload;
    if (!p || !sources.includes(p.source) || !states.includes(p.state) ||
        typeof p.namespace !== "string" || !p.namespace || p.namespace.length > 128 ||
        typeof p.item_id !== "string" || !p.item_id || p.item_id.length > 256 ||
        !Number.isSafeInteger(p.revision) || p.revision < 1 ||
        !Number.isSafeInteger(p.generation) || p.generation < 0) return current;
    const id = idFor(p), index = current.rows.findIndex(row => row.id === id);
    // Only rows built below get a "realtime:" id, so the row with this id is a realtime row.
    const previous = current.rows[index] as RealtimeCaptionRow | undefined;
    if (current.retired.includes(id)) return current;
    // Outcomes settle only an existing recognized row, including an old
    // generation after stop. They cannot recreate a pruned/unknown item.
    if (p.state === "outcome") {
        if (!Object.hasOwn(outcomes, p.outcome) || !previous || previous.realtime.outcome ||
            !["final", "translated"].includes(previous.realtime.state) ||
            p.revision <= previous.realtime.revision) return current;
        const rows = [...current.rows];
        rows[index] = { ...previous, status: outcomes[p.outcome], realtime: {
            ...previous.realtime, revision: p.revision, outcome: p.outcome, reason: p.reason,
        } };
        return { ...current, rows };
    }
    if (typeof p.text !== "string" || !live(p, activeNamespaces)) return current;
    if (previous?.realtime.outcome) return current;
    if (previous && (p.revision <= previous.realtime.revision ||
        previous.realtime.state === "translated" ||
        (previous.realtime.state === "final" && p.state !== "translated"))) return current;
    if (p.state === "discarded" || !p.text.trim()) {
        return { rows: current.rows.filter(row => row.id !== id), retired: retire(current.retired, id) };
    }
    // Only a completed utterance names its speakers; its translated row keeps them.
    const named: string[] = p.source === "speaker" ? speakerLabels(p.speakers) : [];
    const speakers = named.length ? named : previous?.speakers ?? [];
    const row: RealtimeCaptionRow = {
        id, created_at: previous?.created_at ?? new Date().toLocaleTimeString("ja-JP", { hour12: false, hour: "2-digit", minute: "2-digit" }),
        category: p.source === "mic" ? "sent" : "received", status: "pending",
        source: `realtime_${p.source}`,
        realtime: { source: p.source, namespace: p.namespace, generation: p.generation,
            item_id: p.item_id, revision: p.revision, state: p.state },
        messages: { original: p.original ?? { message: p.text, transliteration: [] }, translations: p.translations ?? [] },
        ...(speakers.length ? { speakers } : {}),
    };
    const rows = [...current.rows];
    if (index < 0) rows.push(row);
    else rows[index] = row;
    return { ...current, rows };
};

export const pruneRealtimeCaptions = (current: RealtimeCaptionLog, activeNamespaces: RealtimeSessions): RealtimeCaptionLog => {
    let retired = current.retired;
    const rows = current.rows.filter(row => {
        if (row.realtime?.state !== "partial" || live(row.realtime, activeNamespaces)) return true;
        retired = retire(retired, row.id);
        return false;
    });
    return rows.length === current.rows.length ? current : { rows, retired };
};

// The words a caption switch shows under its name on the main screen (#1314, M-5): while its captions
// start, and once they stopped on an error. The strip that said the same above the log is gone: it
// repeated the switches under other names, with a stop of its own. The switch keeps the room of the
// longest of them (CAPTION_SWITCH_STATUSES, #1364).
export const CAPTION_SWITCH_STATUSES = ["realtime.state_starting", "realtime.switch_failed"] as const;
// Mic input also says while its captions listen (#1516), so that a microphone that hears nothing is
// told from speech that is not recognised. Listening, named for what it does, needs no such words.
export const MIC_SWITCH_STATUSES = [...CAPTION_SWITCH_STATUSES, "realtime.state_hearing"] as const;
export const captionSwitchStatus = (session: RealtimeSession | undefined, source: CaptionSource = "speaker"): typeof MIC_SWITCH_STATUSES[number] | null => {
    if (session?.state === "starting") return "realtime.state_starting";
    if (session?.state === "failed") return "realtime.switch_failed";
    return session?.state === "ready" && source === "mic" ? "realtime.state_hearing" : null;
};

// How full Mic input's small meter is while its captions listen (#1516): the level on the scale of
// the threshold meter (0 to mic_threshold_max, as the device page draws it), 0 to 1. null while the
// captions do not run or the core reports no level.
export const listeningLevel = (session: RealtimeSession | undefined, max: number = ui_configs.mic_threshold_max): number | null =>
    onMeter(session?.state === "ready" ? session.level : null, max);

const isLevel = (level: unknown): level is number => typeof level === "number" && Number.isFinite(level);
// A level on the threshold meter's scale, 0 to 1; null for what is not a level.
const onMeter = (level: unknown, max: number): number | null => isLevel(level) && max > 0 ? Math.min(1, Math.max(0, level / max)) : null;

// What the recorder hears while it recognises in place of realtime captions (#1622: Windows with a
// cloud engine), as /get/data/recorder_level reports it: each source's loudest audio of the last
// 500 ms on the threshold meter's scale, null while its recorder does not recognise.
export type RecorderLevels = Partial<Record<CaptionSource, number | null>>;
export const recorderLevelsOf = (value: unknown): RecorderLevels => {
    const levels: RecorderLevels = {};
    for (const source of ["mic", "speaker"] as const) {
        const level: unknown = value && typeof value === "object" ? Reflect.get(value, source) : undefined;
        if (isLevel(level) && level >= 0) levels[source] = level;
    }
    return levels;
};

// Mic input's words and meter, from realtime captions while they run and otherwise from the
// recorder while it recognises the microphone (#1622): the same words, and the same meter on the
// same scale, whichever of the two listens.
export const micInputStatus = (session: RealtimeSession | undefined, recorder: number | null | undefined): typeof MIC_SWITCH_STATUSES[number] | null =>
    captionSwitchStatus(session, "mic") ?? (isLevel(recorder) ? "realtime.state_hearing" : null);
export const micInputLevel = (session: RealtimeSession | undefined, recorder: number | null | undefined, max: number = ui_configs.mic_threshold_max): number | null =>
    micInputStatus(session, recorder) === "realtime.state_hearing" ? listeningLevel(session, max) ?? onMeter(recorder, max) : null;
