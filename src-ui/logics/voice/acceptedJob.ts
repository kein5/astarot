// The job the core accepted for a download or a check the UI started, and the wait that follows it
// (#517, decision 5 of PR #1781, decided (a); #1820). The core answers a start or a check with the
// downloads' state, made under the lock that made the job, so the job that answer shows for the
// model is the one it accepted. A wait that follows a start reads that answer (acceptedJob) and then
// follows that job and no other (followedJob): another download or check of the same model, started
// elsewhere, is neither applied for it, nor ends it, nor turns a switch on.
//
// The waits that follow a start this way: the recognition fix's (transcription/useRecognitionFix.ts),
// the translation model's (translation/useTranslationSetup.ts), each input's recognition model
// (transcription/listeningModel.ts), the apply and the VAD after a catalog's download
// (voice/downloadWorkflow.ts) and chat reading's models (ocr/useOcrSetup.ts).

import type { IpcReply } from "../common/ipcClient.ts";

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null;

// The job the core accepted, and the answer's observation, which says which states are as new as
// that answer. "none": nothing started (null: the sender did not send it while another request
// waited; or it did not leave, the core refused it, or the session ended first). "unknown": it may
// have reached the core, but no answer came, and its job cannot be told from another's.
export interface AcceptedJob {
    readonly job_id: string;
    readonly observation_id: string;
}
export const acceptedJob = (reply: IpcReply | null | undefined, model: string): AcceptedJob | "none" | "unknown" => {
    if (!reply) return "none";
    if (!reply.ok) return reply.reason === "unconfirmed" || reply.reason === "relayed" ? "unknown" : "none";
    const state = isRecord(reply.result) ? reply.result : {};
    const job = isRecord(state.jobs) && isRecord(state.jobs[model]) ? state.jobs[model].job_id : undefined;
    return typeof job === "string" && job !== "" && typeof state.observation_id === "string"
        ? { job_id: job, observation_id: state.observation_id } : "unknown";
};

// What a wait keeps of its start's answer: the job the core accepted (null until the answer names
// it) and the answer's observation.
export interface JobBinding {
    readonly job: string | null;
    readonly observed?: string;
}
// The wait bound to the job its start's answer named.
export const bindJob = <W extends JobBinding>(wait: W, accepted: AcceptedJob): W =>
    ({ ...wait, job: accepted.job_id, observed: accepted.observation_id });

// The downloads' observations count up as decimals that outgrow a number (polledState.ts).
const counter = (value: unknown): bigint | null => typeof value === "string" && /^\d+$/.test(value) ? BigInt(value) : null;

// The job a wait for the model follows, as the downloads' state shows it: the one the core accepted
// for its start, and no other. Null until the start's answer names it, and while a state older than
// that answer shows a job from before. "gone" once a state as new as the answer shows another job
// of the model, or none: a later download or check of it took this one's place, which the core
// starts only once this one is done.
export const followedJob = <J extends { readonly job_id: string }>(model: string | null | undefined, wait: JobBinding | null | undefined,
    state: { readonly observation_id?: string | null; readonly jobs: Readonly<Record<string, J | undefined>> }): J | "gone" | null => {
    if (!model || !wait?.job) return null;
    const job = state.jobs[model];
    if (job?.job_id === wait.job) return job;
    const seen = counter(state.observation_id), answered = counter(wait.observed);
    return seen !== null && answered !== null && seen >= answered ? "gone" : null;
};
