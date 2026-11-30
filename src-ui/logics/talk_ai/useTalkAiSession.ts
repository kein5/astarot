import { sendCommand } from "../common/ipcClient.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { audioRequest, isActive, readCatalog, readKey, readSources, screenRequest, sessionRequest, startRequest, IDLE_STATUS } from "./talkAi.ts";
import type { AnswerOutput, AudioChoice, ScreenSource, TalkProvider } from "./talkAi.ts";
import { AUDIO, CHECK, GEMINI_KEY, INITIAL_VIEW, KEY, SCREEN, SCREEN_STOP, START, STATUS, STOP, answered, checked, refused, withStatus } from "./talkView.ts";
import type { KeySlot, TalkView } from "./talkView.ts";
import { talkAiActions } from "./talkAiActions.ts";

export type { TalkView } from "./talkView.ts";

export const talkAiSession = createDomainStore<{ view: TalkView }>("talkAiSession", { view: INITIAL_VIEW });

const set = (next: (view: TalkView) => TalkView) => talkAiSession.set("view", next);
const current = () => talkAiSession.get("view");
const send = async (endpoint: string, data?: unknown) => {
    const sent = await sendCommand(endpoint, data);
    if (sent === false) set(view => refused(view, "backend_unavailable", endpoint));
    return sent;
};

const updateCatalog = (value: unknown) => set(view => ({ ...view, catalog: readCatalog(value) }));
const updateKey = (value: unknown) => set(view => ({ ...view, key: readKey(value) ?? view.key }));
const answerKey = (value: unknown) => set(view => ({ ...view, pending: null, error: null, key: readKey(value) ?? view.key }));
const updateGeminiKey = (value: unknown) => set(view => ({ ...view, geminiKey: readKey(value) ?? view.geminiKey }));
const answerGeminiKey = (value: unknown) => set(view => ({ ...view, pending: null, error: null, geminiKey: readKey(value) ?? view.geminiKey }));
const updateSources = (value: unknown) => set(view => ({ ...view, sources: readSources(value) }));
const updateStatus = (value: unknown) => set(view => withStatus(view, value));
const answer = (value: unknown) => set(view => answered(view, value));
const answerCheck = (value: unknown) => set(view => checked(view, value));

// A refused request. A voice that could not start leaves a session nobody talks in: it ends.
export const fail = (code: string, endpoint: string) => {
    set(view => refused(view, code, endpoint));
    if (endpoint === AUDIO) void sendCommand(STOP);
};

// Starts a conversation the user consented to, with the voice to start once it is ready.
const start = async (provider: TalkProvider, choice: AudioChoice) => {
    const now = current();
    if (now.pending || isActive(now.status)) return false;
    set(view => ({ ...view, pending: "start", error: null, partner: { id: provider.id, name: provider.name }, audio: choice, screen: null }));
    return send(START, startRequest(provider));
};

// Called by the indicator once it is drawn: the voice it shows starts now.
const sendAudio = () => {
    const now = current();
    const { status, audio } = now;
    if (!audio || status.phase !== "ready" || status.session_id === null || now.pending === "audio") return;
    set(view => ({ ...view, pending: "audio", audio: null }));
    void send(AUDIO, audioRequest(status.session_id, audio));
};

// Shares the screen the user consented to, once the indicator shows it.
const share = (source: ScreenSource, destination: string) => {
    const now = current();
    if (now.pending || now.status.phase !== "ready" || now.status.screen_source) return;
    set(view => ({ ...view, error: null, screen: { source, destination, sent: false } }));
};

const sendScreen = () => {
    const { status, screen, pending } = current();
    if (!screen || screen.sent || pending || status.phase !== "ready" || status.session_id === null) return;
    set(view => ({ ...view, pending: "screen", screen: view.screen && { ...view.screen, sent: true } }));
    void send(SCREEN, screenRequest(status.session_id, screen.destination, screen.source));
};

const stop = () => {
    set(view => ({ ...view, pending: "stop", audio: null, screen: null }));
    return send(STOP);
};

// Stopping the screen ends the conversation as well (#1099, decision 2).
const stopScreen = () => {
    const { status } = current();
    if (status.session_id === null) return Promise.resolve(false);
    set(view => ({ ...view, pending: "stop", audio: null, screen: null }));
    return send(SCREEN_STOP, sessionRequest(status.session_id));
};

const control = (endpoint: string) => {
    const { status } = current();
    if (status.session_id === null || status.phase !== "ready") return Promise.resolve(false);
    return send(endpoint, sessionRequest(status.session_id));
};
const interrupt = () => control("/set/data/talk_ai_interrupt");
const endTurn = () => control("/set/data/talk_ai_end_turn");

// A key to keep, or null to forget the kept one: OpenAI's, or Gemini Live's (#1504).
const setKey = (key: string | null, slot: KeySlot = "openai") => {
    if (current().pending) return Promise.resolve(false);
    set(view => ({ ...view, pending: "key", error: null }));
    return send(slot === "gemini" ? GEMINI_KEY : KEY, key);
};

// Asks whether the user's own server answers at `destination`, the address its card shows (#1524).
// Only this button connects before a start; a check does not run beside an open conversation.
const checkLocal = (destination: string) => {
    const now = current();
    if (now.check?.phase === "checking" || isActive(now.status) || now.pending === "start") return Promise.resolve(false);
    set(view => ({ ...view, error: view.error?.endpoint === CHECK ? null : view.error, check: { destination, phase: "checking", error: null } }));
    return send(CHECK);
};

const setOutput = (output: AnswerOutput) => set(view => ({ ...view, output }));
const setSource = (source: ScreenSource) => set(view => ({ ...view, source }));
const clearError = () => set(view => ({ ...view, error: null }));
const poll = () => sendCommand(STATUS);
const reset = () => talkAiSession.reset();
// The engine stopped, and the conversation with it.
const backendStopped = () => set(view => ({ ...view, status: IDLE_STATUS, pending: null, partner: null, audio: null, screen: null, check: null }));

// Talk AI (#388): the catalog, whether the key is kept, the screen sources and the conversation.
// Its settings (the provider, the local address, the screen's interval, size and detail) are
// routed from SETTINGS_ARRAY.
talkAiSession.receive({
    "/get/data/talk_ai_catalog": updateCatalog,
    "/get/data/talk_ai_auth_key": updateKey,
    "/set/data/talk_ai_auth_key": answerKey,
    "/get/data/talk_ai_gemini_auth_key": updateGeminiKey,
    "/set/data/talk_ai_gemini_auth_key": answerGeminiKey,
    "/get/data/talk_ai_screen_sources": updateSources,
    "/get/data/talk_ai_status": updateStatus,
    "/run/talk_ai_status": updateStatus,
    "/set/enable/talk_ai": answer,
    "/set/disable/talk_ai": answer,
    "/set/enable/talk_ai_audio": answer,
    "/set/enable/talk_ai_screen": answer,
    "/set/disable/talk_ai_screen": answer,
    [CHECK]: answerCheck,
});
talkAiSession.lifecycle({ backendStopped, backendReady: reset });

// For the hotkeys, the tray menu, the control panel and the sending pill (#1501): only what an open
// conversation can take. Ending one already ending, or ending a turn the service ends itself,
// asks nothing.
talkAiActions.stop = () => {
    const now = current();
    if (isActive(now.status) && now.pending !== "stop") void stop();
};
// A proxy session's answer is stopped by its own request (#1565).
talkAiActions.interrupt = () => {
    if (current().status.mode === "proxy") talkAiActions.stopAnswer?.();
    else void interrupt();
};
talkAiActions.endTurn = () => { if (current().status.manual_turns) void endTurn(); };

export const useTalkAiSession = () => ({
    view: talkAiSession.useValue("view"), start, sendAudio, share, sendScreen, stop, stopScreen, interrupt, endTurn, setKey, checkLocal, setOutput, setSource,
    clearError, poll, updateCatalog, updateKey, answerKey, updateSources, updateStatus, answer, fail, reset, backendStopped,
});
