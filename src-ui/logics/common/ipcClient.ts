import { windowContext, sessionRegistry, Atom_NotificationStatus } from "@store";
import { getDefaultStore } from "jotai";
import i18next from "i18next";
import { encode } from "js-base64";
import { noticesQuiet } from "./noticeScope.ts";
import { pendingRequestRecovery, sendWithRecovery, type HeldLine, type SentRead } from "./pendingRequestRecovery.ts";
import { expectBackendExit, undoExpectedExit, type ExpectedExitToken } from "./sidecarExitExpectation.ts";
import { createInFlightRequests, newRequestId, type ErrorPolicy, type InFlightRequest, type InFlightRequests, type IpcReply,
    type LateNotice, type ReplyLine } from "./inFlightRequests.ts";
import { sendToMain } from "./vrPanelSend.ts";
import { isLanguageMutation, beginLanguageMutation, createLanguageRequestId, getLanguageSnapshot,
    failLanguageMutationBeforeSend, failLanguageRead, languageMutationWriteUnconfirmed, languageMutationUnanswered } from "../main/languageMutations";
import type { LanguageMutationRequest, LanguageMutationWrite } from "../main/languageMutationCoordinator.ts";

export type { ErrorPolicy, IpcReply, LateNotice } from "./inFlightRequests.ts";

// The two ways the UI talks to the core (docs/spec/ipc-protocol.md, #1327).
//
// sendCommand sends a command or a read and says only whether the line was sent. What the core
// answers goes to the receive routes (useReceiveRoutes.ts), as every line does.
//
// requestCommand sends a request whose answer the caller reads. The line names the request with a
// request_id, which the core repeats in its answer, and the call settles with that answer
// (inFlightRequests.ts). The receive routes still handle the answer as any other line.
//
// Whichever way it is sent, a line something in the UI waits on is a request in flight, tracked
// under its request_id until it ends (inFlightRequests.ts): the caller's request, a language write
// (languageMutationCoordinator.ts), and a line that holds a control pending
// (pendingRequestRecovery.ts), which knows the line by its request_id too. Its end is the one rule
// for what it holds: an answer goes to the receive routes, a failed send puts the control back here,
// a wait that runs out is handled here (unanswered below), and the session's stop ends them all
// (stopRequests). A page that says sooner that its answer is late gives that time with the request
// (RequestOptions.late), and hears it from the same tracker.

// One line to the core: data is the value as base64 JSON.
interface IpcLine {
    endpoint: string;
    data?: string;
    origin?: string;
    request_id?: string;
}

export interface SendOptions {
    // "vr_panel" when the main window relays a request of the VR panel. The core then checks the
    // endpoint against the panel's list (native/core/src/dispatch.rs).
    origin?: string;
    // A language write (languageMutationCoordinator.ts): what the main window or the VR panel
    // knows of it. Its requestId is the line's request_id.
    language?: Partial<LanguageMutationRequest>;
}

export interface RequestOptions extends SendOptions {
    // How long the call waits for the answer (REQUEST_REPLY_WAIT_MS when not given).
    timeoutMs?: number;
    // Who says a refusal of the request: "notify" (the notice, when not given), "inline" (the
    // caller, under its field or on its feature's page) or "silent" (inFlightRequests.ts, #1328).
    errorPolicy?: ErrorPolicy;
    // The page's shorter wait, after which it says the answer is late while the request still
    // waits (inFlightRequests.ts, #1327). A request the VR panel relays is not waited on there, and
    // never hears it.
    late?: LateNotice;
}

export interface IpcClient {
    sendCommand(endpoint: string, payload?: unknown, options?: SendOptions): Promise<boolean>;
    requestCommand(endpoint: string, payload?: unknown, options?: RequestOptions): Promise<IpcReply>;
    // A read of a control held pending that its recovery sends again (pendingRequestRecovery.ts): a
    // command whose request_id goes back with it, by which the recovery knows its answer.
    sendRead(endpoint: string): SentRead;
    // Every line from the core goes here first: the error policy of the waiting request it
    // answered, or null when it answered none, or a request no caller reads.
    receiveReply(line: ReplyLine): ErrorPolicy | null;
    // The session stopped (useReceiveRoutes.ts backendStopped): every request in flight ends as
    // "stopped".
    stopRequests(): void;
}

export interface IpcClientDependencies {
    requests: InFlightRequests;
    createRequestId: () => string;
    // A request could not be sent: says so, unless the core has stopped (which says that itself).
    sayNotSent: () => void;
}

// How the line went: sent, relayed by the VR panel to the main window, not sent, or sent with a
// failure that leaves it unknown whether it reached the core.
type Transmitted = "sent" | "relayed" | "not_sent" | "unconfirmed";

// What sendCommand says of a line: whether it left this window.
const isSent = (how: Transmitted) => how === "sent" || how === "relayed";

const languageRequestOf = (endpoint: string, known: Partial<LanguageMutationRequest> | undefined): LanguageMutationWrite | undefined =>
    isLanguageMutation(endpoint) ? { ...known, endpoint,
        requestId: known?.requestId ?? createLanguageRequestId(),
        source: known?.source ?? (windowContext.is_vr_panel ? "vr" : "pc"),
        expectedSnapshot: known?.expectedSnapshot ?? getLanguageSnapshot() } : undefined;

export function createIpcClient({ requests, createRequestId, sayNotSent }: IpcClientDependencies): IpcClient {
    const transmit = async (endpoint: string, value: unknown, origin: string | undefined,
        language: LanguageMutationWrite | undefined, requestId: string | undefined, held: HeldLine | undefined): Promise<Transmitted> => {
        let writeAttempted = false, languageRejected = false, relayed = false;
        const session = sessionRegistry.backend_session;
        const backend_subprocess = sessionRegistry.backend_subprocess;
        let exitToken: ExpectedExitToken | null = null;
        const sent = await sendWithRecovery(async () => {
            // The main window owns the core's run and restores mirrored atoms on failure.
            if (windowContext.is_vr_panel) {
                await sendToMain("vr-panel-stdout", { path: endpoint, value, languageRequest: language });
                relayed = true;
                return true;
            }
            if (language && !beginLanguageMutation(language)) {
                languageRejected = true;
                return false;
            }
            // JSON.stringify leaves out the fields a request does not have.
            const line: IpcLine = { endpoint, data: value === undefined ? undefined : encode(JSON.stringify(value)), origin, request_id: requestId };
            if (!backend_subprocess) return false;
            exitToken = expectBackendExit(session, endpoint);
            writeAttempted = true;
            const written = await backend_subprocess.write(`${JSON.stringify(line)}\n`) !== false;
            return written && sessionRegistry.backend_session === session && sessionRegistry.backend_subprocess === backend_subprocess;
        }, () => {
            // An old write completion owns neither the new session's exit latch
            // nor its pending controls. Uncertain writes are never replayed.
            if (sessionRegistry.backend_session !== session || sessionRegistry.backend_subprocess !== backend_subprocess) return;
            if (languageRejected) return;
            // Without a session there is no exit token to undo (expectBackendExit gave null).
            if (session) undoExpectedExit(session, exitToken);
            if (language) {
                // Preserve language ownership when a write may have reached the core.
                if (writeAttempted) languageMutationWriteUnconfirmed(language.requestId);
                else failLanguageMutationBeforeSend(language.requestId);
            } else failLanguageRead(endpoint);
            const restored = held ? pendingRequestRecovery.failSend(held, value, writeAttempted) : false;
            if (restored && !sessionRegistry.backend_stopped) sayNotSent();
        });
        if (sent !== false) return relayed ? "relayed" : "sent";
        return writeAttempted ? "unconfirmed" : "not_sent";
    };

    // No answer came within the wait (docs/spec/ipc-protocol.md, "Requests in flight"): a language
    // write is said to be unconfirmed and keeps its ownership until its answer; a write that holds
    // a control has the control read again, whose answer releases it. Nothing is resent or put
    // back on a guess.
    const unanswered = (language: LanguageMutationWrite | undefined, held: HeldLine | undefined) => {
        if (language) languageMutationUnanswered(language.requestId);
        if (held) pendingRequestRecovery.unanswered(held, sendRead);
    };

    // `track` begins the wait of a line something waits on (or gives null for a line nothing waits
    // on), given the line's language write and what to do when its wait runs out. The wait begins
    // at once; `transmitted` says how the line went once its write returns.
    const send = <W extends InFlightRequest | null>(endpoint: string, payload: unknown, { origin, language: known }: SendOptions,
        track: (language: LanguageMutationWrite | undefined, unanswered: () => void) => W) => {
        const language = languageRequestOf(endpoint, known);
        // The wait starts before the line goes, so an answer that comes before the write returns
        // still finds it. A wait that runs out reaches the control the line holds (held, below).
        const waiting = track(language, () => { unanswered(language, held); });
        // The control the line holds knows it by its request_id: a line to a held control is always
        // tracked (sendCommand). The VR panel's lines are the main window's to name, which sends them
        // under its own.
        const held = pendingRequestRecovery.beginSend(endpoint, windowContext.is_vr_panel ? undefined : waiting?.requestId);
        const transmitted = transmit(endpoint, payload, origin, language, waiting?.requestId, held).then(how => {
            if (how !== "sent") waiting?.end(how);
            return how;
        });
        return { transmitted, waiting };
    };
    const requestIdOf = (language: LanguageMutationWrite | undefined) => language?.requestId ?? createRequestId();

    // A command is tracked when a language write or a control held pending waits on it; no caller
    // reads its answer (null), so the receive routes handle the answer as one that answers no caller.
    const sendCommand = async (endpoint: string, payload?: unknown, options: SendOptions = {}) => {
        const transmitted = await send(endpoint, payload, options, (language, unanswered) =>
            language || pendingRequestRecovery.holds(endpoint) ? requests.begin(requestIdOf(language), endpoint, undefined, null, { unanswered }) : null).transmitted;
        return isSent(transmitted);
    };

    // The recovery waits on the read it sends again, whose answer it knows by the request_id given
    // back here at once: the answer may come before the write returns. No caller reads the answer.
    const sendRead = (endpoint: string): SentRead => {
        const { waiting, transmitted } = send(endpoint, undefined, {}, (language, unanswered) =>
            requests.begin(requestIdOf(language), endpoint, undefined, null, { unanswered }));
        return { requestId: waiting.requestId, sent: transmitted.then(isSent) };
    };

    // The caller has the request's end as soon as it comes, also an answer that comes before the
    // write returns: the request's clock ended with it, so nothing would say it was late while the
    // write still runs (#1327). A write that fails first ends the request as it says.
    const requestCommand = async (endpoint: string, payload?: unknown, { timeoutMs, errorPolicy, late, ...options }: RequestOptions = {}) => {
        const { waiting, transmitted } = send(endpoint, payload, options, (language, unanswered) =>
            requests.begin(requestIdOf(language), endpoint, timeoutMs, errorPolicy, { unanswered, late }));
        return Promise.race([waiting.reply, transmitted.then(() => waiting.reply)]);
    };

    return { sendCommand, requestCommand, sendRead, receiveReply: line => requests.receive(line), stopRequests: () => { requests.stop(); } };
}

const sayNotSent = () => {
    // A line that answers the other window's request: that window says it (#1236).
    if (noticesQuiet()) return;
    const category_id = "request_send_failed";
    getDefaultStore().set(Atom_NotificationStatus, { state: "ok", data: {
        status: "error", is_open: true, category_id, message: i18next.t("common_error.request_send_failed"), options: { category_id },
    } });
};

export const ipcClient = createIpcClient({ requests: createInFlightRequests(), createRequestId: newRequestId, sayNotSent });
export const { sendCommand, requestCommand, sendRead, receiveReply, stopRequests } = ipcClient;

// What a request whose caller reads its answer says of itself: AWAIT_ANSWER, or its error policy
// (#1328), and the form's shorter wait for the answer (`late`, a form's save, saveMachine.ts). A
// setter that both sends and requests (a setting's, or a domain's send) requests when it is given
// one, and only sends without; it passes what it is given on to the request whole.
export type WriteOptions = Pick<RequestOptions, "errorPolicy" | "late">;

// A request whose caller reads its answer, and whose refusal the receive routes say as a notice.
export const AWAIT_ANSWER: WriteOptions = {};

// The answer as the forms and fields that read it take it: lineOf(await requestCommand(...)).
export { lineOf } from "./inFlightRequests.ts";
export type { Answer } from "./inFlightRequests.ts";
