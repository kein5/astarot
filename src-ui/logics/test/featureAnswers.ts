import type { IpcReply } from "../common/inFlightRequests.ts";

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
