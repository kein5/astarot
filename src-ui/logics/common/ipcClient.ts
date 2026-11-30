import { windowContext, sessionRegistry, Atom_NotificationStatus } from "@store";
import { getDefaultStore } from "jotai";
import i18next from "i18next";
import { encode } from "js-base64";
import { noticesQuiet } from "./noticeScope.ts";
import { pendingRequestRecovery, sendWithRecovery } from "./pendingRequestRecovery.ts";
import { expectBackendExit, undoExpectedExit, type ExpectedExitToken } from "./sidecarExitExpectation.ts";
import { createInFlightRequests, type ErrorPolicy, type InFlightRequests, type IpcReply, type ReplyLine } from "./inFlightRequests.ts";
import { sendToMain } from "./vrPanelSend.ts";
import { isLanguageMutation, beginLanguageMutation, createLanguageRequestId, getLanguageSnapshot,
    failLanguageMutationBeforeSend, failLanguageRead, languageMutationWriteUnconfirmed } from "../main/languageMutations";
import type { LanguageMutationRequest, LanguageMutationWrite } from "../main/languageMutationCoordinator.ts";
import type { BackendResponse } from "./pendingRequestRecovery.ts";

export type { ErrorPolicy, IpcReply } from "./inFlightRequests.ts";

// The two ways the UI talks to the core (docs/spec/ipc-protocol.md, #1327).
//
// sendCommand sends a command or a read and says only whether the line was sent. What the core
// answers goes to the receive routes (useReceiveRoutes.ts), as every line does.
//
// requestCommand sends a request whose answer the caller reads. The line names the request with a
// request_id, which the core repeats in its answer, and the call settles with that answer
// (inFlightRequests.ts). The receive routes still handle the answer as any other line.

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
    // caller, under its field) or "silent" (inFlightRequests.ts, #1328).
    errorPolicy?: ErrorPolicy;
}

export interface IpcClient {
    sendCommand(endpoint: string, payload?: unknown, options?: SendOptions): Promise<boolean>;
    requestCommand(endpoint: string, payload?: unknown, options?: RequestOptions): Promise<IpcReply>;
    // Every line from the core goes here first: the error policy of the waiting request it
    // answered, or null when it answered none.
    receiveReply(line: ReplyLine): ErrorPolicy | null;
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

const languageRequestOf = (endpoint: string, known: Partial<LanguageMutationRequest> | undefined): LanguageMutationWrite | undefined =>
    isLanguageMutation(endpoint) ? { ...known, endpoint,
        requestId: known?.requestId ?? createLanguageRequestId(),
        source: known?.source ?? (windowContext.is_vr_panel ? "vr" : "pc"),
        expectedSnapshot: known?.expectedSnapshot ?? getLanguageSnapshot() } : undefined;

export function createIpcClient({ requests, createRequestId, sayNotSent }: IpcClientDependencies): IpcClient {
    const transmit = async (endpoint: string, value: unknown, origin: string | undefined,
        language: LanguageMutationWrite | undefined, requestId: string | undefined): Promise<Transmitted> => {
        const pendingVersion = pendingRequestRecovery.beginSend(endpoint);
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
            const restored = pendingRequestRecovery.failSend(endpoint, value, pendingVersion);
            if (restored && !sessionRegistry.backend_stopped) sayNotSent();
        });
        if (sent !== false) return relayed ? "relayed" : "sent";
        return writeAttempted ? "unconfirmed" : "not_sent";
    };

    const sendCommand = async (endpoint: string, payload?: unknown, { origin, language }: SendOptions = {}) => {
        const request = languageRequestOf(endpoint, language);
        const transmitted = await transmit(endpoint, payload, origin, request, request?.requestId);
        return transmitted === "sent" || transmitted === "relayed";
    };

    const requestCommand = async (endpoint: string, payload?: unknown, { origin, language, timeoutMs, errorPolicy }: RequestOptions = {}) => {
        const request = languageRequestOf(endpoint, language);
        // The wait starts before the line goes, so an answer that comes before the write returns
        // still finds it.
        const waiting = requests.begin(request?.requestId ?? createRequestId(), endpoint, timeoutMs, errorPolicy);
        const transmitted = await transmit(endpoint, payload, origin, request, waiting.requestId);
        if (transmitted !== "sent") waiting.end(transmitted);
        return waiting.reply;
    };

    return { sendCommand, requestCommand, receiveReply: line => requests.receive(line) };
}

const sayNotSent = () => {
    // A line that answers the other window's request: that window says it (#1236).
    if (noticesQuiet()) return;
    const category_id = "request_send_failed";
    getDefaultStore().set(Atom_NotificationStatus, { state: "ok", data: {
        status: "error", is_open: true, category_id, message: i18next.t("common_error.request_send_failed"), options: { category_id },
    } });
};

const inFlightRequests = createInFlightRequests();
// A stopped session ends every request still waiting (useReceiveRoutes.ts backendStopped).
pendingRequestRecovery.register({ stop: inFlightRequests.stop });

export const ipcClient = createIpcClient({ requests: inFlightRequests, createRequestId: () => crypto.randomUUID(), sayNotSent });
export const { sendCommand, requestCommand, receiveReply } = ipcClient;

// What a request whose caller reads its answer says of itself: AWAIT_ANSWER, or its error policy
// (#1328).
export type WriteOptions = Pick<RequestOptions, "errorPolicy">;

// What a command or a request gives its caller: false when it could not be sent, true when it was,
// and for a request whose caller reads its answer, the core's line (false without one).
export type SentLine = boolean | BackendResponse;

// The answer as those callers read it: the core's line, or false without one.
export const lineOf = (reply: IpcReply): BackendResponse | false =>
    reply.ok || reply.reason === "refused" ? { endpoint: reply.endpoint, status: reply.status, result: reply.result } : false;

// A command, or, with `write`, a request whose caller reads its answer. The VR panel hands every
// request to the main window, which reads the answer, so there a request is only sent. The domains
// that read some of their answers send this way (#1326); useStdoutToPython.ts does too.
export const sendOrRequest = async (endpoint: string, payload?: unknown, write?: WriteOptions, options: SendOptions = {}): Promise<SentLine> =>
    write !== undefined && !windowContext.is_vr_panel ? lineOf(await requestCommand(endpoint, payload, { ...options, ...write }))
        : sendCommand(endpoint, payload, options);
