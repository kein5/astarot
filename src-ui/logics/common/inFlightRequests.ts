// The requests in flight: every line something in the UI waits on (ipcClient.ts, #1327). That is a
// request whose caller reads its answer (requestCommand), a language write, and a line that holds
// a control pending (pendingRequestRecovery.ts). Each one names itself on the wire with a
// request_id, which the core repeats in its answer (docs/spec/ipc-protocol.md), so an answer
// settles exactly the request that asked: a read of the same setting, a later write or the other
// window's write never settles it.
//
// One rule for every request in flight: it ends with its answer, when its send fails, when its wait
// runs out, or when the session stops (the core's run ended or restarts), whichever comes first. It
// ends once; anything later for the same request_id is not for anyone, and the receive routes
// handle the line as any other. This tracker is the only clock of a request's wait: what the UI
// holds for a request hears that its wait ran out from here (`unanswered`), not from a timer of its
// own. A page that says sooner that an answer is late hears that from here too (`late`): its
// shorter time is the request's, and the request still waits for its answer after it.

import type { BackendResponse } from "./pendingRequestRecovery.ts";

// How long a request waits for its answer. The core answers a request that waits for its lock or
// for start-up within about 30 seconds (423), so a request still unanswered then has lost its
// answer.
export const REQUEST_REPLY_WAIT_MS = 30000;

// A line from the core as the tracker reads it.
export interface ReplyLine {
    endpoint: string;
    status: number;
    result?: unknown;
    request_id?: unknown;
}

// How a request ended. ok: the core answered 200. refused: it answered with an error status
// (400, 403, 404, 409, 423, 500), the error body in result. not_sent: the line never left the UI.
// unconfirmed: the line may have reached the core, but no answer came (the write failed after it
// started, or the wait ran out). stopped: the session ended first. relayed: the VR panel handed
// the request to the main window, which reads the answer.
export type IpcReply =
    | { ok: true; endpoint: string; status: 200; result: unknown }
    | { ok: false; reason: "refused"; endpoint: string; status: number; result: unknown }
    | { ok: false; reason: "not_sent" | "unconfirmed" | "stopped" | "relayed" };

export type IpcFailure = Exclude<IpcReply, { ok: true } | { reason: "refused" }>["reason"];

// The answer as the forms and fields that read it take it: the core's line, or false without one.
export type Answer = BackendResponse | false;

export const lineOf = (reply: IpcReply): Answer =>
    reply.ok || reply.reason === "refused" ? { endpoint: reply.endpoint, status: reply.status, result: reply.result } : false;

// Who says a refusal of the request (#1328). notify: the receive routes show its notice, as for
// any refusal. inline: the caller says it itself, under its field or on its feature's page
// (errors/featureRefusal.ts), so no notice of any status is shown as well; everything else the
// routes do with the refusal (putting back the kept value) still runs.
// silent: the notice is not shown, and the caller says nothing either.
export type ErrorPolicy = "notify" | "inline" | "silent";

// The policy a request is tracked with: null for a line no caller reads (sendCommand), whose answer
// the receive routes handle as one that answers no caller.
export type TrackedPolicy = ErrorPolicy | null;

export interface InFlightRequest {
    requestId: string;
    reply: Promise<IpcReply>;
    // Ends the wait without an answer (the line was not sent, or its write failed). Does nothing
    // once the request has ended.
    end(reason: IpcFailure): void;
}

// A page's shorter wait for the answer (#1327): `run` is called once `afterMs` has passed with the
// request still waiting. The request goes on waiting; the page says the answer is late, and what the
// answer or the request's end then brings is still taken. A time not shorter than the request's
// wait is never heard.
export interface LateNotice {
    afterMs: number;
    run: () => void;
}

// What the holder of a request hears of its wait, besides how it ended (the reply).
export interface WaitNotices {
    // The wait ran out without an answer, and only then: not after an answer, a failed send or the
    // session's stop.
    unanswered?: () => void;
    // The answer is late (LateNotice); not heard once the request has ended in any way.
    late?: LateNotice;
}

export interface InFlightRequests {
    begin(requestId: string, endpoint: string, timeoutMs?: number, errorPolicy?: TrackedPolicy, notices?: WaitNotices): InFlightRequest;
    // The error policy of the waiting request the line answered, which it then settles; null when
    // it answered none, or a request no caller reads.
    receive(line: ReplyLine): ErrorPolicy | null;
    // The session stopped: every waiting request ends as "stopped".
    stop(): void;
    waiting(): number;
}

interface Timers {
    setTimeout: (run: () => void, ms: number) => unknown;
    clearTimeout: (handle: unknown) => void;
}

const browserTimers: Timers = {
    setTimeout: (run, ms) => setTimeout(run, ms),
    clearTimeout: handle => { clearTimeout(handle as ReturnType<typeof setTimeout>); },
};

// This window names its requests under a mark of its own, so a line that answers one of them is
// known as this window's even after its request has ended (pendingRequestRecovery.ts); the other
// window names its own under another. The id stays well under the 128 bytes the core repeats.
const WINDOW_MARK = crypto.randomUUID();
export const newRequestId = () => `${WINDOW_MARK}/${crypto.randomUUID()}`;
export const isThisWindowsRequest = (requestId: string) => requestId.startsWith(`${WINDOW_MARK}/`);

// A success or an error answers a request; a log line (348) or anything else below 400 does not.
// The recovery of a control held pending ends its lines by the same rule (pendingRequestRecovery.ts).
export const isAnswer = (status: number) => status === 200 || (status >= 400 && status < 600);

export function createInFlightRequests(timers: Timers = browserTimers): InFlightRequests {
    const requests = new Map<string, { endpoint: string; errorPolicy: TrackedPolicy; settle: (reply: IpcReply) => void }>();
    const begin = (requestId: string, endpoint: string, timeoutMs = REQUEST_REPLY_WAIT_MS, errorPolicy: TrackedPolicy = "notify",
        { unanswered, late }: WaitNotices = {}): InFlightRequest => {
        // The executor runs at once, so resolve is set before anything can call it.
        let resolve!: (reply: IpcReply) => void;
        const reply = new Promise<IpcReply>(done => { resolve = done; });
        // A request ends once: the promise keeps its first answer, and a request begun again under
        // the same request_id is not forgotten with this one. Its end stops both of its clocks.
        const settle = (answer: IpcReply) => {
            timers.clearTimeout(timer);
            timers.clearTimeout(lateTimer);
            if (requests.get(requestId)?.settle === settle) requests.delete(requestId);
            resolve(answer);
        };
        const timer = timers.setTimeout(() => {
            settle({ ok: false, reason: "unconfirmed" });
            unanswered?.();
        }, timeoutMs);
        // Set after the wait's own clock: at the same time, the wait's end comes first and the
        // answer is not said to be late as well. A later one is stopped with the wait's end.
        const lateTimer = late ? timers.setTimeout(() => { late.run(); }, late.afterMs) : undefined;
        requests.set(requestId, { endpoint, errorPolicy, settle });
        return { requestId, reply, end: reason => { settle({ ok: false, reason }); } };
    };
    const receive = ({ endpoint, status, result, request_id }: ReplyLine) => {
        if (typeof request_id !== "string" || !isAnswer(status)) return null;
        const request = requests.get(request_id);
        // The core repeats the endpoint with the request_id; a line that names another endpoint
        // answers something else.
        if (!request || request.endpoint !== endpoint) return null;
        request.settle(status === 200
            ? { ok: true, endpoint, status: 200, result }
            : { ok: false, reason: "refused", endpoint, status, result });
        return request.errorPolicy;
    };
    // Each request forgets itself as it ends.
    const stop = () => {
        for (const { settle } of [...requests.values()]) settle({ ok: false, reason: "stopped" });
    };
    return { begin, receive, stop, waiting: () => requests.size };
}
