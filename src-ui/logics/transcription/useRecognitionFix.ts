import { createDomainStore } from "../state/createDomainStore.ts";
import { refusalOf } from "../errors/featureRefusal.ts";
import { acceptedJob } from "./recognitionFix";
import type { AsrFileField, RecognitionFix } from "./recognitionFix";
import type { Sent } from "../voice/useModelDownloads";

// A model download started from the fix (#1225): the switch it fixes, the catalog id, and the
// recognition model path saved when it started, which the apply expects.
// job: the job the core accepted for the start, which the wait follows and no other (#517, decision 5
// of PR #1781, decided (a)); null until the start's answer names it. observed: that answer's
// observation, which says which states are as new as it (followedJob in recognitionFix.ts).
// again: a model downloaded again in the same place (#517). source: "speaker" when it is Listening's
// own model, for the apply. field: the asr row's field the file fills, which has to hold it still
// for the switch to turn on.
// applying: the ready job whose apply was sent, so that it is sent once, and file: the file that job
// put, which the input has to hold for the fix to be done; applied: that apply went through, as its
// answer or the job's phase says; refused: the code of that apply's refusal, which the dialog says. unanswered: the start's answer never came, so the wait
// ends, and the dialog says how to go on (decision 1 of PR #1806, decided (c)).
export interface RecognitionFixWait {
    fix: RecognitionFix;
    model: string;
    job: string | null;
    observed?: string;
    expected: string;
    again?: boolean;
    source?: "speaker";
    field?: AsrFileField;
    applying?: string;
    file?: string;
    applied?: boolean;
    refused?: string;
    unanswered?: boolean;
}

// Main-window only. A refused Mic transcription or Listening switch opens the fix; a newer refusal
// replaces the one shown. The wait for a download outlives the dialog.
interface RecognitionFixState {
    request: RecognitionFix | null;
    waiting: RecognitionFixWait | null;
}
const fixes = createDomainStore<RecognitionFixState>("recognitionFix", { request: null, waiting: null });

// What an answer says to the wait that asked: only that wait, while it is still the one waiting.
const answers = (wait: RecognitionFixWait, then: (reply: Sent) => RecognitionFixWait | null) => (reply: Sent) => {
    if (fixes.get("waiting") === wait) fixes.set("waiting", then(reply));
};

// A download or a check started from the fix: the wait begins at once, and follows the job the core
// accepted once the start's answer names it. A start that made no job ends the wait. So does one
// whose answer never came, as its job cannot be told from another's: it is marked so, and the
// dialog says how to go on once it is done, as nothing is applied or turned on by itself.
const follow = (wait: RecognitionFixWait, started: Promise<Sent>) => {
    fixes.set("waiting", wait);
    void started.then(answers(wait, reply => {
        const job = acceptedJob(reply, wait.model);
        if (typeof job === "object") return { ...wait, job: job.job_id, observed: job.observation_id };
        return job === "unknown" ? { ...wait, unanswered: true } : null;
    }));
};

// The apply of the wait's ready job, sent once. It reads the wait as it is now, not as the render
// that asked drew it: React runs an effect twice when it mounts in a development build, and the
// second run would send it again. One the sender did not send, as it sends no request while another
// of the downloads waits for its answer, is sent again once none waits. One that went through marks
// the wait applied; one the core refused, or that did not reach it, gives the wait its code.
// Without an answer, the job's phase says whether it went through (confirm).
const apply = (wait: RecognitionFixWait, job: string, file: string | undefined, send: () => Promise<Sent>) => {
    const now = fixes.get("waiting");
    if (!now || now.model !== wait.model || now.job !== wait.job || now.applying === job) return;
    const sent = { ...now, applying: job, file };
    fixes.set("waiting", sent);
    void send().then(answers(sent, reply => {
        if (!reply) return { ...sent, applying: undefined };
        if (reply.ok) return { ...sent, applied: true };
        if (reply.reason === "unconfirmed" || reply.reason === "relayed") return sent;
        return { ...sent, refused: refusalOf(reply)?.code || (reply.reason === "refused" ? "download_failed" : "backend_unavailable") };
    }));
};

// The job shows the wait's apply went through before its answer came: the wait is marked so, as the
// answer would mark it.
const confirm = (wait: RecognitionFixWait) => {
    if (fixes.get("waiting") === wait) fixes.set("waiting", { ...wait, applied: true });
};

export const useRecognitionFix = () => {
    const request = fixes.useValue("request"), waiting = fixes.useValue("waiting");
    const { request: setRequest, waiting: setWaiting } = fixes.setters;
    const open = (fix: RecognitionFix) => setRequest(fix);
    return { request, open, setRequest, waiting, setWaiting, follow, apply, confirm };
};
