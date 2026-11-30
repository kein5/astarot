// The talk AI's proxy conversation (#980, #1563, #1564): while the user is away or busy, it listens
// to the people around them in VRChat and answers them on the user's behalf, through the user's own
// speech into the virtual microphone. It is the experimental feature `talk_ai_proxy`. The core holds
// the session and checks every consent (docs/spec/ipc-protocol.md); this module reads its answers
// and builds its requests. No hooks here: the page, its dialog and their tests read the same
// helpers.
//
// The order the core asks for, which the UI keeps:
//   1. The first start only: the user reads the first-run notice and ticks its three checks
//      (/set/data/talk_ai_proxy_notice_ack with NOTICE_VERSION).
//   2. Every start: the user consents to the destination and to the answers going into the virtual
//      microphone, and the sending band shows (/set/enable/talk_ai_proxy, proxyStartRequest).

import type { ProxyState, TalkStatus } from "./talkAi.ts";

// The first-run notice the page shows; the core asks for this version (proxy.rs NOTICE_VERSION).
export const NOTICE_VERSION = 1;
export const MAX_NAMES = 5;
export const NOTE_MAX_CHARS = 1000;

const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> => typeof value === "object" && value !== null;
const text = (value: unknown): string => typeof value === "string" ? value : "";

export type ProxyBackend = "openai" | "local";

// /get/data/talk_ai_proxy_readiness: where the answers are decided, and what a start still needs,
// by the core's fixed codes, in the order the page shows them.
export interface ProxyReadiness {
    backend: ProxyBackend;
    providerName: string;
    destination: string;
    cloud: boolean;
    missing: string[];
    noticeAcknowledged: boolean;
}

export const readReadiness = (value: unknown): ProxyReadiness | null => {
    if (!isRecord(value) || (value.backend !== "openai" && value.backend !== "local") || typeof value.destination !== "string") return null;
    return {
        backend: value.backend,
        providerName: text(value.provider_name),
        destination: value.destination,
        cloud: value.cloud === true,
        missing: Array.isArray(value.missing) ? value.missing.filter((code): code is string => typeof code === "string") : [],
        noticeAcknowledged: value.notice_acknowledged === true,
    };
};

// The page a missing piece is set on, for the link beside its reason.
export const MISSING_PAGES: Readonly<Record<string, "tts" | "transcription">> = {
    talk_proxy_speech_required: "tts",
    talk_proxy_virtual_mic_required: "tts",
    talk_proxy_listening_required: "transcription",
};

export const proxyStartRequest = (readiness: Pick<ProxyReadiness, "backend" | "destination">) => ({
    backend: readiness.backend,
    destination: readiness.destination,
    consent: { proxy: true },
    virtual_mic_ack: true,
    indicator_visible: true,
});

export type ProxyOutcome = "spoken" | "interrupted" | "yielded" | "muted" | "blocked";
const OUTCOMES: readonly ProxyOutcome[] = ["spoken", "interrupted", "yielded", "muted", "blocked"];

// A line of the session's transcript (★7 (a)): what was heard and what the proxy answered, kept in
// the core's memory only.
export interface ProxyEntry {
    id: number;
    atMs: number;
    role: "heard" | "proxy";
    speaker: string | null;
    text: string;
    outcome: ProxyOutcome | null;
}

export interface ProxyTranscript {
    sessionId: number | null;
    // Turns the proxy stayed silent on; their words are not kept.
    silent: number;
    entries: ProxyEntry[];
}

export const EMPTY_TRANSCRIPT: ProxyTranscript = Object.freeze({ sessionId: null, silent: 0, entries: [] });

// The proxy as the settings page sees it (useTalkAiProxy.ts): what a start still needs, the
// transcript, the request waiting for its answer and the last refusal.
export type ProxyRequest = "start" | "stop" | "control" | "clear";

export interface ProxyView {
    readiness: ProxyReadiness | null;
    transcript: ProxyTranscript;
    pending: ProxyRequest | null;
    error: { code: string; endpoint: string } | null;
}

export const INITIAL_PROXY_VIEW: ProxyView = Object.freeze({ readiness: null, transcript: EMPTY_TRANSCRIPT, pending: null, error: null });

const whole = (value: unknown): number | null => typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? value : null;

export const readTranscript = (value: unknown): ProxyTranscript => {
    if (!isRecord(value)) return EMPTY_TRANSCRIPT;
    const entries = Array.isArray(value.entries) ? value.entries.filter(isRecord).flatMap((entry): ProxyEntry[] => {
        const id = whole(entry.id), atMs = whole(entry.at_ms);
        if (id === null || atMs === null || (entry.role !== "heard" && entry.role !== "proxy") || typeof entry.text !== "string") return [];
        return [{
            id, atMs, role: entry.role, text: entry.text,
            speaker: typeof entry.speaker === "string" && entry.speaker !== "" ? entry.speaker : null,
            outcome: OUTCOMES.find(outcome => outcome === entry.outcome) ?? null,
        }];
    }) : [];
    return { sessionId: whole(value.session_id), silent: whole(value.silent) ?? 0, entries };
};

// The session's state for the page's readout: "idle", "connecting", one of PROXY_STATES, or
// "failed" with the core's code.
export type ProxyReadout = "idle" | "connecting" | ProxyState | "failed";

export const proxyReadout = (status: TalkStatus): ProxyReadout => {
    if (status.mode !== "proxy") return "idle";
    if (status.phase === "failed") return "failed";
    if (status.phase === "connecting") return "connecting";
    if (status.phase === "ready") return status.proxy_state ?? "listening";
    return "idle";
};

// The tone each state is drawn with (DESIGN.md "Environment readout"): the words say the same.
export const READOUT_TONES: Readonly<Record<ProxyReadout, "neutral" | "active" | "warning" | "failed">> = {
    idle: "neutral", connecting: "warning", listening: "active", thinking: "active", answering: "active",
    yielded: "warning", muted: "warning", rate_limited: "warning", failed: "failed",
};

// Whether the proxy can be told to stop its answer, or to listen again.
export const canStopAnswer = (state: ProxyReadout) => state === "thinking" || state === "answering";
export const canResume = (state: ProxyReadout) => state === "yielded" || state === "rate_limited";

// The call names as the user types them: separated by commas (",", "、", "，") or lines, without
// blanks and repeats. Only the first MAX_NAMES are kept; `more` says some were left out.
export const namesFromText = (value: string): { names: string[]; more: boolean } => {
    const all = value.split(/[,、，\n]/u).map(name => name.trim()).filter(name => name !== "");
    const unique = all.filter((name, index) => all.indexOf(name) === index);
    return { names: unique.slice(0, MAX_NAMES), more: unique.length > MAX_NAMES };
};

export const namesText = (value: unknown): string =>
    Array.isArray(value) ? value.filter((name): name is string => typeof name === "string").join(", ") : "";

// TALK_AI_PROXY_OPTIONS, with the core's defaults for anything missing.
export interface ProxyOptions {
    resume_seconds: number;
    per_minute: number;
    per_ten_minutes: number;
    auto_stop_minutes: number;
    quiet_greeting: boolean;
    chatbox: boolean;
    // Set the avatar parameter ASTAROT/Proxy while a session is open (#1566).
    avatar_parameter: boolean;
}

export const DEFAULT_OPTIONS: ProxyOptions = Object.freeze({
    resume_seconds: 20, per_minute: 6, per_ten_minutes: 30, auto_stop_minutes: 60, quiet_greeting: false, chatbox: false, avatar_parameter: true,
});

export const readOptions = (value: unknown): ProxyOptions => {
    const given = isRecord(value) ? value : {};
    const number = (name: keyof ProxyOptions) => {
        const n = given[name];
        return typeof n === "number" && Number.isSafeInteger(n) ? n : DEFAULT_OPTIONS[name] as number;
    };
    return {
        resume_seconds: number("resume_seconds"),
        per_minute: number("per_minute"),
        per_ten_minutes: number("per_ten_minutes"),
        auto_stop_minutes: number("auto_stop_minutes"),
        quiet_greeting: given.quiet_greeting === true,
        chatbox: given.chatbox === true,
        avatar_parameter: given.avatar_parameter !== false,
    };
};

// The choices each number is offered with; a saved value outside them is offered too.
export const OPTION_CHOICES: Readonly<Record<"resume_seconds" | "per_minute" | "per_ten_minutes" | "auto_stop_minutes", readonly number[]>> = {
    resume_seconds: [10, 20, 30, 60, 120],
    per_minute: [2, 4, 6, 10],
    per_ten_minutes: [10, 20, 30, 60],
    auto_stop_minutes: [0, 15, 30, 60, 120, 240],
};

export const choicesOf = (name: keyof typeof OPTION_CHOICES, current: number): number[] => {
    const choices = OPTION_CHOICES[name];
    return choices.includes(current) ? [...choices] : [...choices, current].sort((a, b) => a - b);
};

// A clock time of the user's own, for the transcript: "14:05".
export const clockTime = (atMs: number, locale?: string): string =>
    new Date(atMs).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });

// The transcript as text to copy, one line a turn: the time, who said it and what.
export const transcriptText = (transcript: ProxyTranscript, label: (entry: ProxyEntry) => string, locale?: string): string =>
    transcript.entries.map(entry => `${clockTime(entry.atMs, locale)} ${label(entry)}: ${entry.text}`).join("\n");
