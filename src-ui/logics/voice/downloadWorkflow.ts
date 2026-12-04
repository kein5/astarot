import { getDefaultStore } from "jotai";
import { createDomainStore } from "../state/createDomainStore.ts";
import { refusalOf } from "../errors/featureRefusal.ts";
import type { IpcReply } from "../common/ipcClient.ts";
import { isActiveDownload, modelDownloads, send } from "./useModelDownloads.ts";
import type { ModelDownloadState, Sent } from "./useModelDownloads.ts";
import { acceptedJob, bindJob, followedJob } from "./acceptedJob.ts";
import type { JobBinding } from "./acceptedJob.ts";

// What follows a download or a check of a model the user asked for on a catalog's page (#1332): the
// model is applied once it is ready, and a speech recognition model takes the voice activity model
// (VAD) it needs with it (#1266). These steps used to be effects of the page, which a page left
// behind when it closed and which raced each other in one render. Here they follow the downloads'
// state in the logic, one request at a time, whether the page is drawn or not.
//
// Each step follows the job the core accepted for the start or the check that asked for it (#1820,
// acceptedJob.ts): the answer of that request names the job, and no other job of the model answers
// the step, so a job that was ready, failed or stopped before, or one of a download of the same
// model started elsewhere, is never taken for this one. A request that made no job, or whose answer
// never came (its job cannot be told from another's then), ends the step: nothing is applied or
// taken with it by itself, and the model's card offers its Apply once it is ready.
//
// The VAD taken with a recognition model is started once the core is free (#517, seen on a real PC
// on 2026-12-04, where its start came while the recognition model's Apply still verified the files
// and the core refused it as busy, for good and without a word). The core refuses any start while an
// Apply verifies, and the downloads' state may not show that Apply yet: the requests stop waiting for
// an answer after 10 s, and an Apply of a large file takes longer. So the VAD waits for the answer of
// the Apply this workflow sent, not only for the state. A start the core still refuses as busy is
// sent again once a read made after that refusal shows nothing under way, a few times; a start that
// made no job in the end is said on the recognition model's card (missed) until the VAD has a job.

// The saved paths an Apply replaces (the core applies only while they are still saved).
export interface AppliedPaths { readonly model?: string; readonly index?: string }

// The VAD taken with a recognition model: its catalog entry and the catalog version the review
// showed, whether it is on the PC already (then it is checked, not downloaded), and the saved paths
// its Apply replaces (none: it is not applied).
export interface CompanionModel {
    readonly id: string;
    readonly version: string;
    readonly onPc: boolean;
    readonly expected?: AppliedPaths;
}

// job: the job the core accepted for the request that asked for the step; null until its answer
// names it (JobBinding).
export interface DownloadStep extends JobBinding {
    readonly id: string;
    // The catalog's use of the model (asr, vad, rvc, ...): a page that holds that use's Apply
    // (holdApplies) keeps it from being applied by itself.
    readonly target: string;
    // Applied once ready, with these saved paths.
    readonly apply?: AppliedPaths;
    // Taken once this model is ready or applied, with the consent given in its review.
    readonly companion?: CompanionModel;
    // The job whose Apply this step sent: the companion waits for that Apply's answer.
    readonly applying?: string;
    // The companion's start or check waits for its answer (starting), or the core refused it as busy
    // and a read of the downloads made after that waits for its answer (rereading). tries: the busy
    // refusals so far.
    readonly starting?: boolean;
    readonly rereading?: boolean;
    readonly tries?: number;
}

// A VAD that was not started with its recognition model (#517): its id, the code of why, and the
// job of the VAD before that start (null: none), so that the recognition model's card says it until
// the VAD has a job of its own.
export interface MissedCompanion {
    readonly id: string;
    readonly code: string;
    readonly before: string | null;
}

export const downloadWorkflow = createDomainStore<{
    steps: Readonly<Record<string, DownloadStep>>;
    // The pages that hold the Apply of a use now (a field it writes is edited, the page is busy),
    // by the use and then by the page.
    held: Readonly<Record<string, Readonly<Record<string, boolean>>>>;
    // The VAD taken with a recognition model, by the recognition model's id: its card shows the
    // VAD's download too.
    paired: Readonly<Record<string, string>>;
    // The VAD that could not be started with a recognition model, by the recognition model's id.
    missed: Readonly<Record<string, MissedCompanion>>;
}>("downloadWorkflow", { steps: {}, held: {}, paired: {}, missed: {} });

// How many times in all the VAD's start is sent while the core refuses it as busy, before its card
// says so.
export const COMPANION_BUSY_TRIES = 3;
const STATE = "/get/data/model_download_state";

const without = <T>(record: Readonly<Record<string, T>>, key: string): Readonly<Record<string, T>> =>
    Object.fromEntries(Object.entries(record).filter(([name]) => name !== key));
const isHeld = (target: string) => Object.values(downloadWorkflow.get("held")[target] ?? {}).some(Boolean);

// A step of the model's download or check: asked once, by the page that started it, with the answer
// of that request. The step waits for its job until the answer names it; one whose answer names
// none goes. An answer that comes once the step has gone (the core stopped) or another step of the
// model took its place is that step's no more.
export const follow = (step: DownloadStep, started: Promise<Sent>) => {
    if (!step.apply && !step.companion) return;
    downloadWorkflow.set("steps", steps => ({ ...steps, [step.id]: step }));
    const companion = step.companion;
    if (companion) {
        downloadWorkflow.set("paired", paired => ({ ...paired, [step.id]: companion.id }));
        downloadWorkflow.set("missed", missed => without(missed, step.id));
    }
    void started.then(reply => {
        if (downloadWorkflow.get("steps")[step.id] !== step) return;
        const job = acceptedJob(reply, step.id);
        downloadWorkflow.set("steps", steps => typeof job === "object" ? { ...steps, [step.id]: bindJob(step, job) } : without(steps, step.id));
    });
};

// A page holds the Apply of its uses while `reason` is true, and lets it go when it is false or the
// page closes (`owner` names the page).
export const holdApplies = (owner: string, targets: readonly string[], held: boolean) => {
    downloadWorkflow.set("held", previous => {
        const next = { ...previous };
        for (const target of targets) next[target] = { ...next[target], [owner]: held };
        return next;
    });
};

// The step's job, once the answer named it and it is no longer under way; "gone" once a later
// download or check of the model took its place.
const settled = (step: DownloadStep, state: ModelDownloadState) => {
    const job = followedJob(step.id, step, state);
    return job === "gone" || (job && !isActiveDownload(job)) ? job : null;
};

// A step with nothing left to do goes.
const replace = (step: DownloadStep) => {
    if (step.apply || step.companion) downloadWorkflow.set("steps", steps => ({ ...steps, [step.id]: step }));
    else downloadWorkflow.set("steps", steps => without(steps, step.id));
};
const only = (step: DownloadStep): DownloadStep => ({ id: step.id, job: step.job, observed: step.observed, target: step.target });
// The step of the model as it is now changed, when it is still there.
const change = (id: string, update: (step: DownloadStep) => DownloadStep) =>
    downloadWorkflow.set("steps", steps => steps[id] ? { ...steps, [id]: update(steps[id]) } : steps);

// Why a request made no job, as the cards say it (model_downloads.errors).
const failureOf = (reply: IpcReply): string => refusalOf(reply)?.code
    || (reply.ok || reply.reason === "refused" ? "download_failed"
        : reply.reason === "unconfirmed" || reply.reason === "relayed" ? "request_unconfirmed" : "backend_unavailable");

// The core's run the steps belong to: a stop or a new start of the core takes them away (reset), and
// an answer of a request sent before it is not theirs.
let run: object = {};

// The VAD that was not started: the recognition model's step goes on without it, and its card says why.
const missedBy = (current: DownloadStep, companion: CompanionModel, before: string | null, code: string) => {
    replace(only(current));
    downloadWorkflow.set("missed", missed => ({ ...missed, [current.id]: { id: companion.id, code, before } }));
};

// What the companion's start or check came to. A job: the VAD is followed, and applied when the review
// named its saved paths, even when a later download of the recognition model took the step's place:
// the review's consent covered it. Busy: the core still verified or downloaded something the state did
// not show; the downloads are read again, and the start is sent again once that read shows nothing
// under way, up to COMPANION_BUSY_TRIES. A read that failed does not show that: the card says why, as
// for anything else. The step answers only while it is the one that sent.
const companionAnswered = (id: string, companion: CompanionModel, before: string | null, reply: Sent, sent: object) => {
    if (sent !== run) return;
    const current = downloadWorkflow.get("steps")[id];
    const ours = !!current?.starting && current.companion === companion;
    const job = acceptedJob(reply, companion.id);
    if (typeof job === "object") {
        if (ours) replace(only(current));
        follow({ id: companion.id, job: null, target: "vad", ...(companion.expected && { apply: companion.expected }) }, Promise.resolve(reply));
        return;
    }
    if (!ours) return;
    // Not sent, as another request waited for its answer: the downloads were busy. The step sends only
    // once none waits, so this is not expected.
    const code = reply ? failureOf(reply) : "download_busy", tries = (current.tries ?? 0) + 1;
    if (code !== "download_busy" || tries >= COMPANION_BUSY_TRIES) { missedBy(current, companion, before, code); return; }
    replace({ ...current, starting: false, rereading: true, tries });
    void send(STATE).then(read => {
        const now = downloadWorkflow.get("steps")[id];
        if (!now?.rereading || now.companion !== companion) return;
        if (read?.ok) replace({ ...now, rereading: false });
        else missedBy(now, companion, before, read ? failureOf(read) : "download_busy");
    });
};

// Moves the first step that can move, by one. A step that sends sends first, so the request waits
// (useModelDownloads' pending) before any other step looks.
const step = () => {
    const state = modelDownloads.get("state"), jobs = state.jobs;
    const waiting = !!modelDownloads.get("pending");
    for (const current of Object.values(downloadWorkflow.get("steps"))) {
        const job = settled(current, state);
        if (!job) continue;
        // A later download or check of the model took its place: how it went is not known, so
        // nothing is applied or taken with it.
        if (job === "gone") { replace(only(current)); return; }
        if (current.apply) {
            const { apply, ...rest } = current;
            // Ready: applied, unless the page holds it; it then offers its Apply, with the reason.
            if (job.phase === "ready" && !isHeld(current.target)) {
                if (waiting) continue;
                const applied = send("/run/apply_model_download", { id: current.id, job_id: job.job_id, expected: apply });
                // The VAD waits for this Apply's answer: the core refuses any start while it verifies.
                // A step with no VAD to take goes.
                replace({ ...rest, applying: job.job_id });
                void applied.then(() => change(current.id, next => next.applying === job.job_id ? { ...next, applying: undefined } : next));
                return;
            }
            replace(rest);
            return;
        }
        const companion = current.companion;
        // A download that failed or was stopped takes no VAD with it.
        if (!companion || !["ready", "applied"].includes(job.phase)) { replace(only(current)); return; }
        // The model's Apply, the VAD's own request or the read after a busy refusal has no answer yet.
        if (current.applying || current.starting || current.rereading) continue;
        // One download at a time: the VAD waits for every other, and for any request's answer.
        if (waiting || Object.values(jobs).some(other => !!other && isActiveDownload(other))) continue;
        const before = jobs[companion.id]?.job_id ?? null;
        const started = companion.onPc ? send("/run/check_model_download", { id: companion.id, catalog_version: companion.version })
            : send("/run/start_model_download", { id: companion.id, consent: true, catalog_version: companion.version });
        replace({ ...current, starting: true });
        const sent = run;
        void started.then(reply => companionAnswered(current.id, companion, before, reply, sent));
        return;
    }
};

// Each change of the downloads, the requests waiting, the steps or the holds moves the steps on. A
// step's own send or change is such a change, so the next step moves at once, reading what is now:
// each step returns after its one change.
const advance = () => step();

// The core stopped or started again: what was asked of its downloads is gone with them. A page's
// hold stays: it is the page's, not the core's.
const reset = () => {
    run = {};
    downloadWorkflow.reset(["steps", "paired", "missed"]);
};
downloadWorkflow.lifecycle({ backendStopped: reset, backendReady: reset });

// The window's store, read when this module loads, as the domains' own registrations are.
const store = getDefaultStore();
for (const watched of [modelDownloads.atoms.state, modelDownloads.atoms.pending, downloadWorkflow.atoms.steps, downloadWorkflow.atoms.held])
    store.sub(watched, advance);

export const useDownloadWorkflow = () => ({ paired: downloadWorkflow.useValue("paired"), missed: downloadWorkflow.useValue("missed"), follow, holdApplies });
