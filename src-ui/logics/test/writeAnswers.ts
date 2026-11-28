import { createInFlightRequests } from "../common/inFlightRequests.ts";
import type { IpcFailure, IpcReply } from "../common/inFlightRequests.ts";
import type { BackendResponse } from "../common/pendingRequestRecovery.ts";

// A stand-in for the core's answers in the tests of forms that wait for the answer to their save.
// Each write waits under a request_id of its own (inFlightRequests.ts), as requestCommand makes
// it, and an answer the test gives for an endpoint goes to the oldest write still waiting there,
// the way the core answers the writes of one setting in turn.
export interface WaitingWrite {
    endpoint: string;
    requestId: string;
    // As the legacy adapter gives it (useStdoutToPython.ts): the answer, or false without one.
    response: Promise<BackendResponse | false>;
    end(reason: IpcFailure): void;
}

const lineOf = (reply: IpcReply): BackendResponse | false =>
    reply.ok || reply.reason === "refused" ? { endpoint: reply.endpoint, status: reply.status, result: reply.result } : false;

export function createWriteAnswers() {
    const requests = createInFlightRequests(), waiting = new Map<string, string[]>();
    let count = 0;
    const forget = (endpoint: string, requestId: string) => {
        const queue = waiting.get(endpoint) ?? [];
        const index = queue.indexOf(requestId);
        if (index >= 0) queue.splice(index, 1);
    };
    return {
        begin(endpoint: string): WaitingWrite {
            const requestId = `write-${++count}`;
            const request = requests.begin(requestId, endpoint);
            waiting.set(endpoint, [...(waiting.get(endpoint) ?? []), requestId]);
            return { endpoint, requestId, response: request.reply.then(lineOf),
                end: reason => { forget(endpoint, requestId); request.end(reason); } };
        },
        // The core's answer to the oldest write waiting on the endpoint; a read of the setting
        // answers none of them.
        receive({ endpoint, status, result }: BackendResponse) {
            const requestId = waiting.get(endpoint)?.shift();
            if (requestId) requests.receive({ endpoint, status, result, request_id: requestId });
        },
        stop: () => { requests.stop(); waiting.clear(); },
    };
}
