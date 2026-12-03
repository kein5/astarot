import { createInFlightRequests } from "../common/inFlightRequests.ts";
import type { IpcReply, LateNotice } from "../common/inFlightRequests.ts";
import type { RequestOptions } from "../common/ipcClient.ts";

// The answers the tests of a feature give its requests, which wait for their answer and say their
// own refusal (requestCommand, errors/featureRefusal.ts, #1328): true when the core took it (200),
// false when it could not be sent, or the core's refusal with its status and result.
export type FeatureAnswer = boolean | { readonly status: number; readonly result?: unknown };

export const replyOf = (endpoint: string, answer: FeatureAnswer): IpcReply => {
    if (answer === true) return { ok: true, endpoint, status: 200, result: null };
    if (answer === false) return { ok: false, reason: "not_sent" };
    return answer.status === 200 ? { ok: true, endpoint, status: 200, result: answer.result }
        : { ok: false, reason: "refused", endpoint, status: answer.status, result: answer.result };
};

// A refused stop, mute or resume is said where the user is (voice/voiceActionNotice.ts): the words
// its tests read, by the endpoint and the code.
export const voiceActionNotices = (said: [string, string][] = []) => ({
    sayRefusedVoiceAction: (endpoint: string, code: string) => { said.push([endpoint, code]); },
});

// A stand-in for requestCommand whose requests wait under the tracker (inFlightRequests.ts) as the
// client makes them, with what each says of itself: its wait, and the page's shorter wait after
// which it says the answer is late (RequestOptions.late, #1327). Nothing answers by itself: a test
// answers the oldest request of an endpoint still waiting, or stops the session. `options` keeps
// what each request was sent with, without its late notice, and `late` the time of that notice.
export const trackedRequests = () => {
    const requests = createInFlightRequests(), waiting: { endpoint: string; requestId: string; end: () => void }[] = [];
    const sent: [string, unknown][] = [], options: RequestOptions[] = [], late: (number | null)[] = [];
    let count = 0;
    const requestCommand = (endpoint: string, data?: unknown, given: RequestOptions = {}) => {
        const { late: notice, ...rest } = given;
        sent.push([endpoint, data]);
        options.push(rest);
        late.push(notice?.afterMs ?? null);
        const requestId = `tracked-${++count}`;
        const request = requests.begin(requestId, endpoint, given.timeoutMs, given.errorPolicy, { late: notice });
        const entry = { endpoint, requestId, end: () => { request.end("not_sent"); } };
        waiting.push(entry);
        void request.reply.then(() => {
            const index = waiting.indexOf(entry);
            if (index >= 0) waiting.splice(index, 1);
        });
        return request.reply;
    };
    // The core's answer to the oldest request of the endpoint that still waits (false: it was not
    // sent after all). The caller has it once the test awaits.
    const answer = (endpoint: string, given: FeatureAnswer = true) => {
        const request = waiting.find(entry => entry.endpoint === endpoint);
        if (!request) throw new Error(`No request to ${endpoint} waits for an answer.`);
        if (given === false) {
            request.end();
            return;
        }
        const { status, result } = given === true ? { status: 200, result: null } : given;
        requests.receive({ endpoint, status, result, request_id: request.requestId });
    };
    return { requestCommand, answer, stop: () => { requests.stop(); }, waiting: () => waiting.map(entry => entry.endpoint), sent, options, late };
};

// The clock of a stand-in request whose answer the test gives by hand (inFlightRequests.ts, #1327):
// `late`, the shorter wait in the options it was sent with (a form's save), runs once its time has
// passed, unless the request ended first (`end`, as the test answers it).
export const requestClock = (options: { readonly late?: LateNotice } | undefined) => {
    const late = options?.late;
    const timer = late ? setTimeout(() => { late.run(); }, late.afterMs) : undefined;
    return { end: () => { if (timer !== undefined) clearTimeout(timer); } };
};
