import { createInFlightRequests, lineOf } from "../common/inFlightRequests.ts";
import type { Answer, IpcFailure, IpcReply, LateNotice, TrackedPolicy } from "../common/inFlightRequests.ts";
import type { BackendResponse } from "../common/pendingRequestRecovery.ts";

// A stand-in for the core's answers in the tests of forms that wait for the answer to their save.
// Each write waits under a request_id of its own (inFlightRequests.ts), as requestCommand makes
// it, and an answer the test gives for an endpoint goes to the oldest write still waiting there,
// the way the core answers the writes of one setting in turn. A write sent with a form's save wait
// (`late`, saveMachine.ts) hears from the tracker when it ran out, as requestCommand's would.
export interface WaitingWrite {
    endpoint: string;
    requestId: string;
    // How the request ended, as requestCommand gives it.
    reply: Promise<IpcReply>;
    // As the forms read it (lineOf): the answer, or false without one.
    response: Promise<Answer>;
    end(reason: IpcFailure): void;
}

export function createWriteAnswers() {
    const requests = createInFlightRequests(), waiting = new Map<string, string[]>();
    let count = 0;
    const forget = (endpoint: string, requestId: string) => {
        const queue = waiting.get(endpoint) ?? [];
        const index = queue.indexOf(requestId);
        if (index >= 0) queue.splice(index, 1);
    };
    return {
        begin(endpoint: string, options: { readonly errorPolicy?: TrackedPolicy; readonly late?: LateNotice } = {}): WaitingWrite {
            const requestId = `write-${++count}`;
            const request = requests.begin(requestId, endpoint, undefined, options.errorPolicy, { late: options.late });
            waiting.set(endpoint, [...(waiting.get(endpoint) ?? []), requestId]);
            return { endpoint, requestId, reply: request.reply, response: request.reply.then(lineOf),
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
