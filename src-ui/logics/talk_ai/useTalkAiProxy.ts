import { sendCommand } from "../common/ipcClient.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { talkAiSession } from "./useTalkAiSession.ts";
import { withStatus } from "./talkView.ts";
import { talkAiActions } from "./talkAiActions.ts";
import { INITIAL_PROXY_VIEW, proxyStartRequest, readReadiness, readTranscript } from "./talkAiProxy.ts";
import type { ProxyReadiness, ProxyView } from "./talkAiProxy.ts";

export type { ProxyView } from "./talkAiProxy.ts";

// The proxy conversation (#1563, #1564) as the settings page sees it: what a start still needs,
// the session's transcript, the request waiting for its answer and the last refusal. The session's
// status is the talk AI's (useTalkAiSession.ts): one talk AI session is open at a time.

export const READINESS = "/get/data/talk_ai_proxy_readiness";
export const TRANSCRIPT = "/get/data/talk_ai_proxy_transcript";
export const START = "/set/enable/talk_ai_proxy";
export const STOP = "/set/disable/talk_ai_proxy";
export const STOP_ANSWER = "/set/data/talk_ai_proxy_stop_answer";
export const RESUME = "/set/data/talk_ai_proxy_resume";
export const CLEAR = "/set/data/talk_ai_proxy_clear_transcript";

export const talkAiProxy = createDomainStore<{ view: ProxyView }>("talkAiProxy", { view: INITIAL_PROXY_VIEW });

const set = (next: (view: ProxyView) => ProxyView) => talkAiProxy.set("view", next);
const current = () => talkAiProxy.get("view");
const send = async (endpoint: string, data?: unknown) => {
    const sent = await sendCommand(endpoint, data);
    if (sent === false) fail("backend_unavailable", endpoint);
    return sent;
};

// A refused request, said on the page beside what was pressed.
export const fail = (code: string, endpoint: string) => set(view => ({ ...view, pending: null, error: { code, endpoint } }));

const updateReadiness = (value: unknown) => set(view => ({ ...view, readiness: readReadiness(value) }));
const updateTranscript = (value: unknown) => set(view => ({ ...view, transcript: readTranscript(value) }));
// A start's or an end's answer is the session's status: every window draws it.
const answerSession = (value: unknown) => {
    set(view => ({ ...view, pending: null, error: null }));
    talkAiSession.set("view", view => withStatus({ ...view, pending: null }, value));
    void sendCommand(READINESS);
};
const answered = () => set(view => ({ ...view, pending: null, error: null }));

// What the page reads when it opens, and after a setting changed.
const refresh = () => {
    void sendCommand(READINESS);
    void sendCommand(TRANSCRIPT);
};

// Starts a session the user consented to just now.
const start = (readiness: ProxyReadiness) => {
    if (current().pending) return Promise.resolve(false);
    set(view => ({ ...view, pending: "start", error: null }));
    return send(START, proxyStartRequest(readiness));
};

const stop = () => {
    set(view => ({ ...view, pending: "stop", error: null }));
    return send(STOP);
};

const control = (endpoint: string) => {
    const { status } = talkAiSession.get("view");
    if (status.session_id === null || status.mode !== "proxy") return Promise.resolve(false);
    set(view => ({ ...view, pending: "control", error: null }));
    return send(endpoint, { session_id: status.session_id });
};
const stopAnswer = () => control(STOP_ANSWER);
const resume = () => control(RESUME);

const clearTranscript = () => {
    set(view => ({ ...view, pending: "clear", error: null }));
    return send(CLEAR).then(sent => { if (sent) void sendCommand(TRANSCRIPT); return sent; });
};

const reset = () => talkAiProxy.reset();

talkAiProxy.receive({
    [READINESS]: updateReadiness,
    [TRANSCRIPT]: updateTranscript,
    "/run/talk_ai_proxy_transcript": updateTranscript,
    [START]: answerSession,
    [STOP]: answerSession,
    [STOP_ANSWER]: answered,
    [RESUME]: answered,
    [CLEAR]: answered,
});
// For the hotkeys, the tray menu, the control panel and the sending pill (#1565): only what an open
// proxy session can take.
talkAiActions.stopAnswer = () => { void stopAnswer(); };
talkAiActions.resume = () => { void resume(); };
talkAiProxy.lifecycle({ backendStopped: () => set(view => ({ ...view, pending: null })), backendReady: reset });

export const useTalkAiProxy = () => ({
    view: talkAiProxy.useValue("view"), refresh, start, stop, stopAnswer, resume, clearTranscript, fail, reset,
    updateReadiness, updateTranscript, answerSession,
});
