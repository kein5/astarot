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

import { INSTRUCTIONS_MAX_CHARS, PROXY_STATES, instructionsRule } from "./talkAi.ts";
import type { ProxyState, TalkStatus } from "./talkAi.ts";

// The first-run notice the page shows; the core asks for this version (proxy.rs NOTICE_VERSION).
export const NOTICE_VERSION = 1;
export const MAX_NAMES = 5;
// The note's limit is the instructions' (prompt.rs NOTE_MAX_CHARS).
export const NOTE_MAX_CHARS = INSTRUCTIONS_MAX_CHARS;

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
// blanks and repeats. The field's check (namesProblem) lets through at most MAX_NAMES.
export const namesFromText = (value: string): string[] => {
    const all = value.split(/[,、，\n]/u).map(name => name.trim()).filter(name => name !== "");
    return all.filter((name, index) => all.indexOf(name) === index);
};

export const namesText = (value: unknown): string =>
    Array.isArray(value) ? value.filter((name): name is string => typeof name === "string").join(", ") : "";

// The checks of the section's text fields, before a value is sent (DESIGN.md: a value a field
// refuses is never sent, and what is wrong and what would do is said under it). Each is the core's
// rule for its setting (proxy.rs valid_names, valid_note, valid_model and valid_local_url), so the
// core takes what passes; each gives the key of its words, or null. The words are under the
// core's code (talk_settings_invalid) in the field's own list, so a refusal by the core is said
// in them too (PROXY_REFUSALS); a refusal the fields cannot foresee, such as an address outside the
// PC and the LAN, is said there.
export const MAX_NAME_CHARS = 32;
export const MODEL_MAX_CHARS = 128;
// Control characters (Unicode's Cc), which Rust's char::is_control matches.
const CONTROL = /\p{Cc}/u;
// What Rust's char::is_alphanumeric takes: a name needs one, so that it can be heard.
const LETTER_OR_DIGIT = /[\p{Alphabetic}\p{N}]/u;
const REFUSED = "talk_settings_invalid";

// The lists the section's fields say the core's refusal codes in, before backend_errors (whose
// words for talk_settings_invalid are about the conversation's server).
export const PROXY_REFUSALS = {
    names: ["talk_ai.proxy.names.errors"],
    instructions: ["talk_ai.proxy.instructions.errors"],
    model: ["talk_ai.proxy.model.errors"],
    local_url: ["talk_ai.proxy.local_url.errors"],
} as const;

export const namesProblem = (value: string): string | null => {
    const names = namesFromText(value);
    if (names.length > MAX_NAMES) return "talk_ai.proxy.names.errors.over_limit";
    return names.every(name => [...name].length <= MAX_NAME_CHARS && !CONTROL.test(name) && LETTER_OR_DIGIT.test(name))
        ? null : `talk_ai.proxy.names.errors.${REFUSED}`;
};

// The note is the talk AI's instructions' rule (instructionsRule): it may run over lines, and
// nothing else of Cc is taken. Too long a note is said with its length ({{count}}).
export const noteProblem = (value: string): string | null => {
    const problem = instructionsRule(value);
    return problem && `talk_ai.proxy.instructions.errors.${problem}`;
};

// A model as the service names it, or empty until the user names one.
export const modelProblem = (value: string): string | null =>
    value.length <= MODEL_MAX_CHARS && /^[A-Za-z0-9._:/-]*$/.test(value) ? null : `talk_ai.proxy.model.errors.${REFUSED}`;

// An http or https address with a host and no spaces, query, fragment or user part, that the
// URL parser takes, with no port 0 (net_policy.rs validate_api_url); whether the host is on the PC
// or in the LAN is the core's to say.
export const localUrlProblem = (value: string): string | null => {
    const refused = `talk_ai.proxy.local_url.errors.${REFUSED}`;
    if (!/^https?:\/\/[^\s/?#@\\]+(?:\/[^\s?#@\\]*)?$/i.test(value)) return refused;
    try {
        const url = new URL(value);
        return url.hostname !== "" && url.port !== "0" ? null : refused;
    } catch {
        return refused;
    }
};

// TALK_AI_PROXY_OPTIONS, with the core's defaults for anything missing.
export interface ProxyOptions {
    resume_seconds: number;
    per_minute: number;
    per_ten_minutes: number;
    auto_stop_minutes: number;
    quiet_greeting: boolean;
    chatbox: boolean;
}

export const DEFAULT_OPTIONS: ProxyOptions = Object.freeze({
    resume_seconds: 20, per_minute: 6, per_ten_minutes: 30, auto_stop_minutes: 60, quiet_greeting: false, chatbox: false,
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

// The transcript is a conversation of bubbles (decided on 2026-12-03): what was heard on one side,
// the proxy's answers, spoken in the user's voice, on the user's side. It ends with a bubble of
// three dots for what is under way and has no line yet: someone around speaking while a session is
// open, and the proxy deciding its answer. Neither bubble says what is said.
export type TypingBubble = ProxyEntry["role"];

export const typingBubbles = (state: ProxyReadout, someoneSpeaking: boolean): TypingBubble[] => {
    const open = PROXY_STATES.some(each => each === state);
    return [...(open && someoneSpeaking ? ["heard" as const] : []), ...(state === "thinking" ? ["proxy" as const] : [])];
};

// Whether someone around is speaking now: a caption of the listening recognition (the speaker
// source) is still being written. The log's rows are read only for that, never for their words.
export const someoneSpeaking = (rows: readonly { realtime?: { source?: string; state?: string } }[]): boolean =>
    rows.some(row => row.realtime?.source === "speaker" && row.realtime.state === "partial");

// A clock time of the user's own, for the transcript: "14:05".
export const clockTime = (atMs: number, locale?: string): string =>
    new Date(atMs).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });

// The transcript as text to copy, one line a turn: the time, who said it and what.
export const transcriptText = (transcript: ProxyTranscript, label: (entry: ProxyEntry) => string, locale?: string): string =>
    transcript.entries.map(entry => `${clockTime(entry.atMs, locale)} ${label(entry)}: ${entry.text}`).join("\n");
