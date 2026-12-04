import { isActive, readCheck, readStatus, IDLE_STATUS } from "./talkAi.ts";
import type { AnswerOutput, AudioChoice, ScreenSource, TalkKey, TalkProvider, TalkStatus } from "./talkAi.ts";

// The Talk AI conversation as the UI sees it (talkAi.ts says the order the core asks for). The
// session lives in the core; this keeps what the core last said of it, the request waiting for
// its answer, and what is to start once the indicator above the pages shows it.

export const START = "/set/enable/talk_ai";
export const STOP = "/set/disable/talk_ai";
export const AUDIO = "/set/enable/talk_ai_audio";
export const SCREEN = "/set/enable/talk_ai_screen";
export const SCREEN_STOP = "/set/disable/talk_ai_screen";
export const KEY = "/set/data/talk_ai_auth_key";
// Gemini Live's key, kept apart from OpenAI's (#1504).
export const GEMINI_KEY = "/set/data/talk_ai_gemini_auth_key";
export const STATUS = "/get/data/talk_ai_status";
export const CATALOG = "/get/data/talk_ai_catalog";
// Whether the user's own server answers at its address, asked from its card (#1524).
export const CHECK = "/run/check_talk_ai_local_server";

export type TalkRequest = "start" | "stop" | "audio" | "screen" | "key";
// The services whose key the page sets.
export type KeySlot = "openai" | "gemini";

// The last check of the user's own server (#1524): asked from its card, for the address the card
// named then. Only the user asks for one; nothing checks by itself.
export interface LocalCheck {
    destination: string;
    phase: "checking" | "answered" | "no_answer";
    // Why it did not answer: one of the core's fixed codes.
    error: string | null;
}

export interface TalkView {
    catalog: TalkProvider[] | null;
    key: TalkKey | null;
    // Gemini Live's key (#1504): only whether it is kept, as for OpenAI's.
    geminiKey: TalkKey | null;
    sources: ScreenSource[];
    status: TalkStatus;
    // The last refusal or failure, with the request it answered (an endpoint), for the page.
    error: { code: string; endpoint: string } | null;
    // Why the catalog could not be read, until it is read: kept apart from `error`, which a refusal
    // of another read made with it when the page opens would replace while the list stays empty.
    catalogError: string | null;
    pending: TalkRequest | null;
    // Whom the conversation this window starts is with, until the core's status names it
    // (partnerName): the entry chosen when this window started it.
    partner: { id: string; name: string } | null;
    // The voice to start once the session is ready and the indicator says so.
    audio: AudioChoice | null;
    // The screen to share once the indicator says so; `sent` once it was asked for.
    screen: { source: ScreenSource; destination: string; sent: boolean } | null;
    // The page's choices for the next start. Not saved: every start begins on the user's own
    // output (#969, decision 3), and the screen source is confirmed in the sharing consent.
    output: AnswerOutput;
    source: ScreenSource;
    check: LocalCheck | null;
}

export const INITIAL_VIEW: TalkView = Object.freeze({
    catalog: null, key: null, geminiKey: null, sources: [], status: IDLE_STATUS, error: null, catalogError: null, pending: null, partner: null,
    audio: null, screen: null, output: "headphones", source: "window", check: null,
});

// Whom the open conversation is with: the core's status says, in every window (#1498); while this
// window's start waits for its answer, the entry it started with.
export const partnerName = (view: Pick<TalkView, "status" | "partner">): string => view.status.provider_name ?? view.partner?.name ?? "";

// Whether the open (or last) conversation is with a server of the user's own: the catalog says.
export const partnerIsLocal = (view: Pick<TalkView, "status" | "catalog">): boolean =>
    view.catalog?.find(item => item.id === view.status.provider_id)?.cloud === false;

// The view after a status: what waited for a session that ended is dropped with it. A start still
// waiting for its answer keeps its voice: an older poll may say "idle" before the answer comes.
// When a conversation ends, the answer goes back to the user's own output for the next one
// (#969, decision 3: the virtual microphone is chosen for a conversation, not kept).
export const withStatus = (view: TalkView, value: unknown): TalkView => {
    const status = readStatus(value);
    if (isActive(status) || view.pending === "start") return { ...view, status };
    const ended = isActive(view.status);
    return { ...view, status, partner: null, audio: null, screen: null, output: ended ? "headphones" : view.output };
};

// The view after the answer to the request that waited.
export const answered = (view: TalkView, value: unknown): TalkView => ({ ...withStatus({ ...view, pending: null }, value) });

// The view after the check's answer. It is for the address the core checked, which the card
// compares with the one it shows; a check that waited for none is left as it is.
export const checked = (view: TalkView, value: unknown): TalkView => {
    const result = readCheck(value);
    if (!result) return { ...view, check: null };
    return { ...view, check: { destination: result.destination, phase: result.answered ? "answered" : "no_answer", error: result.error } };
};

// The view after a refusal of `endpoint`.
export const refused = (view: TalkView, code: string, endpoint: string): TalkView => ({
    ...view,
    pending: null,
    error: { code, endpoint },
    catalogError: endpoint === CATALOG ? code : view.catalogError,
    audio: endpoint === START || endpoint === AUDIO ? null : view.audio,
    partner: endpoint === START && !isActive(view.status) ? null : view.partner,
    screen: endpoint === SCREEN ? null : view.screen,
    // A refused check said nothing of the server: the card says the refusal instead.
    check: endpoint === CHECK ? null : view.check,
});
