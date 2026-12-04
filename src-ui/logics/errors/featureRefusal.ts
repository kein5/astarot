import type { ErrorPolicy, IpcReply, RequestOptions } from "../common/ipcClient.ts";
import { errorCodeOf } from "./errorText.ts";

// The requests of a feature whose refusal its own page says (#1328, decided on 2026-12-01 in #1658):
// the model downloads, the translation and speech recognition catalogs, the voice, the speech
// servers, realtime recognition, Talk AI and its proxy conversation, the GPU check, the audition,
// the voice conversion runtimes, the virtual microphone's check and the names of a session's
// voices. Each sends with requestCommand and errorPolicy "inline" and reads the refusal from the
// answer; the receive routes say nothing of it (useReceiveRoutes.ts). A request whose refusal
// nobody says, such as the stop or the poll of a check whose card shows only its start's refusal,
// is "silent".
//
// Such a request waits for its answer as long as any of them takes: a start that loads a model, an
// apply that verifies a large file. A refusal that came after a shorter wait would have no caller
// left to say it. The pages' own waits say sooner that an answer is late.
export const FEATURE_REPLY_WAIT_MS = 10 * 60 * 1000;

const requestOf = (errorPolicy: ErrorPolicy): RequestOptions => ({ errorPolicy, timeoutMs: FEATURE_REPLY_WAIT_MS });
// A request whose refusal its page says.
export const SAYS_REFUSAL: RequestOptions = requestOf("inline");
// A request whose refusal nobody says.
export const QUIET_REFUSAL: RequestOptions = requestOf("silent");

// A refusal as a page reads it: the core's answer with an error status, and its code when it has one.
export interface Refusal {
    endpoint: string;
    status: number;
    code: string | undefined;
    result: unknown;
}

export const refusalOf = (reply: IpcReply): Refusal | null =>
    !reply.ok && reply.reason === "refused"
        ? { endpoint: reply.endpoint, status: reply.status, code: errorCodeOf(reply.result), result: reply.result }
        : null;

// Whether the request left the UI, as sendCommand says it: anything but a line that was not sent or
// a write that failed on its way (or whose answer never came). A request the session's stop ended
// was sent, and the stop says what came of it; one the VR panel handed to the main window was sent
// by that window.
export const wasSent = (reply: IpcReply): boolean => reply.ok || (reply.reason !== "not_sent" && reply.reason !== "unconfirmed");
