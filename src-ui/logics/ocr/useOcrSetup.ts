import { createDomainStore } from "../state/createDomainStore.ts";
import { acceptedJob, bindJob, followedJob } from "../voice/acceptedJob.ts";
import type { JobBinding } from "../voice/acceptedJob.ts";
import type { Sent } from "../voice/useModelDownloads";

// DOM queries return Element, which has no focus(); every HTML and SVG element has one.
const isFocusable = (element: Element): element is Element & HTMLOrSVGElement =>
    "focus" in element && typeof element.focus === "function";

// A model the dialog waits for (#1241), and the job the core accepted for the download the dialog
// started for it, which the wait follows and no other (#1820, voice/acceptedJob.ts): null for a
// model the dialog has not started, and until its start's answer names the job. Only that job says
// how its download went: a download of the model that failed or was stopped before, or one started
// elsewhere, neither ends the wait nor counts as here. answering: the dialog started its download
// and waits for the start's answer. unanswered: that answer never came, so the wait ends. refused:
// the start made no job while another start's answer was still to come; the wait can no longer
// arrive, and stays only for that answer, so that a model started again waits for it too.
export interface OcrWait extends JobBinding {
    readonly id: string;
    readonly answering?: boolean;
    readonly unanswered?: boolean;
    readonly refused?: boolean;
}

export interface OcrSetup {
    open: boolean;
    show: () => void;
    setOpen: (open: boolean) => void;
    // The models a download was started for from the dialog (#1241): once all of them are here,
    // chat reading is turned on. null while none was started.
    waiting: readonly OcrWait[] | null;
    setWaiting: (waiting: readonly OcrWait[] | null) => void;
    // The dialog's starts whose answer never came and that are not said yet (#1820): the controller
    // says them with how to go on, whatever became of the wait since, as nothing is turned on by
    // itself, and clears them. Kept here, so that one that came while the controller was not drawn
    // is said once it is.
    unanswered: number;
    clearUnanswered: () => void;
    // A download the dialog started for a model, with the answer of its start; `missing`: the models
    // missing now, all of them waited for.
    follow: (missing: readonly string[], id: string, started: Promise<Sent>) => void;
}

// The downloads' state as far as the wait reads it (useModelDownloads).
type WaitedJob = { readonly job_id: string; readonly phase?: string };
export interface WaitedState {
    readonly observation_id?: string | null;
    readonly jobs: Readonly<Record<string, WaitedJob | undefined>>;
}
// The phases of a download that is under way (useModelDownloads).
const ACTIVE: readonly unknown[] = ["queued", "downloading", "verifying"];
// The model's own download: the job the core accepted for the dialog's start, "gone" once a later
// download or check of the model took its place, or null (none yet, or not started here).
const ownJob = (wait: OcrWait, state: WaitedState) => followedJob(wait.id, wait, state);
const ownPhase = (wait: OcrWait, state: WaitedState): unknown => {
    const job = ownJob(wait, state);
    return job === "gone" ? job : job?.phase;
};
// A model of the wait is here once the readiness says it is on the PC, or once its own download is
// ready (nothing needs applying: chat reading finds the verified files by their id).
const isHere = (wait: OcrWait, state: WaitedState, missing: readonly string[]) => !missing.includes(wait.id) || ownPhase(wait, state) === "ready";
// What the wait has come to: the answer of a start it made never came ("unanswered"; nothing is
// turned on by itself then, even when the models are here), a download it started failed, was
// stopped, or had a later download or check of the model take its place ("abandoned"; its card says
// why, and nothing is turned on, whatever the readiness says: the readiness is the selected
// language's, and a model it no longer lists may not be here), every model is here and every
// start's answer has come ("arrived"), or none of these yet (null).
export const ocrWaitOutcome = (waiting: readonly OcrWait[] | null, state: WaitedState,
    missing: readonly string[]): "arrived" | "unanswered" | "abandoned" | null => {
    if (!waiting) return null;
    if (waiting.some(wait => wait.unanswered)) return "unanswered";
    if (waiting.some(wait => ["failed", "cancelled", "gone"].includes(String(ownPhase(wait, state))))) return "abandoned";
    // A start the core did not take: nothing arrives, and the wait goes once no other start's answer
    // is still to come. Starting that model again replaces it.
    if (waiting.some(wait => wait.refused)) return waiting.some(wait => wait.answering) ? null : "abandoned";
    if (waiting.every(wait => !wait.answering && isHere(wait, state, missing))) return "arrived";
    return null;
};
// Whether every model missing now is on its way from the dialog: the wait has it, and its own
// download, which the start's answer named, is under way or ready (decision 2 of PR #1826, decided
// (a)); a start whose answer is still to come is not yet a download. Closing the dialog keeps the wait only then, so a download
// started elsewhere, later, does not turn chat reading on; nor does a model that came to be missing
// after the wait began (the reading language changed), which the wait does not have.
export const ocrWaitOnItsWay = (waiting: readonly OcrWait[] | null, state: WaitedState, missing: readonly string[]): boolean =>
    !!waiting && missing.every(id => {
        const wait = waiting.find(item => item.id === id);
        return !!wait && (isHere(wait, state, missing) || ACTIVE.includes(ownPhase(wait, state)));
    });
// The wait for the models missing now, as a download is started for `id`: that model's wait begins
// anew, waiting for this start's answer, and follows the job it names, even when the readiness no
// longer lists it as missing; another model already waited for keeps its own. Every model the
// dialog started stays in the wait once its model is no longer missing: the start's answer, its
// refusal, and whether a later job takes the place of its job, still decide whether anything turns
// on by itself. Starting a refused model again gives it a new wait. With nothing missing and
// nothing started before, there is nothing to wait for.
export const ocrWaitFor = (missing: readonly string[], waiting: readonly OcrWait[] | null, id: string): readonly OcrWait[] | null => {
    const started = (waiting ?? []).filter(wait => wait.id !== id && !missing.includes(wait.id)
        && (wait.job !== null || wait.answering || wait.unanswered || wait.refused));
    if (missing.length === 0 && started.length === 0) return null;
    const fresh: OcrWait = { id, job: null, answering: true };
    return [...missing.map(model => model === id ? fresh : waiting?.find(wait => wait.id === model) ?? { id: model, job: null }),
        ...(missing.includes(id) ? [] : [fresh]), ...started];
};

// Main-window only. Raised when the user turns chat reading on and the models for
// its language are missing. The dialog it opens offers them, each with its review
// (source, license, size, consent) before it downloads (#1241). The wait for the
// downloads outlives the dialog.
const setup = createDomainStore<Pick<OcrSetup, "open" | "waiting" | "unanswered">>("ocrSetup", { open: false, waiting: null, unanswered: 0 });
// A download the dialog started: the wait for every model missing now begins at once, and the
// started model's follows the job the core accepted once the start's answer names it. A start that
// made no job ends the wait, so a later download of the model, from elsewhere, is not taken for it;
// while another start's answer is still to come, the wait stays for that answer (refused), so that
// starting the refused model again still waits for it. So does one whose answer never came, as its
// job cannot be told from another's. That one is said
// with how to go on (as the recognition fix does, decision 1 of PR #1806, and decision 1 of PR
// #1826), whatever became of the wait in the meantime: the dialog closed, another download ended
// it, or there was nothing to wait for.
const follow = (missing: readonly string[], id: string, started: Promise<Sent>): void => {
    const waiting = ocrWaitFor(missing, setup.get("waiting"), id);
    setup.set("waiting", waiting);
    const mine = waiting?.find(wait => wait.id === id);
    void started.then(reply => {
        const job = acceptedJob(reply, id);
        if (job === "unknown") setup.set("unanswered", count => count + 1);
        const now = setup.get("waiting");
        if (!mine || !now?.includes(mine)) return;
        if (job === "none") setup.set("waiting", now.some(wait => wait !== mine && wait.answering)
            ? now.map(wait => wait === mine ? { id: wait.id, job: null, refused: true } : wait) : null);
        else setup.set("waiting", now.map(wait => wait !== mine ? wait
            : job === "unknown" ? { id: wait.id, job: null, unanswered: true } : bindJob({ id: wait.id, job: null }, job)));
    });
};
const clearUnanswered = (): void => setup.set("unanswered", 0);
export const useOcrSetup = (): OcrSetup => {
    const { open: setOpen, waiting: setWaiting } = setup.setters;
    return { open: setup.useValue("open"), show: () => setOpen(true), setOpen, waiting: setup.useValue("waiting"), setWaiting, follow,
        unanswered: setup.useValue("unanswered"), clearUnanswered };
};

export interface FocusOcrModelsOptions {
    doc?: Pick<Document, "querySelector"> | null;
    wait?: (callback: () => void, delay: number) => unknown;
    attempts?: number;
    delay?: number;
}

// The models section appears once the OCR settings have asked which models the
// language needs, a moment after the tab opens. Wait for it, open its part (closed
// at first, as every catalog's part), then bring it into view and put focus on a
// model's first action, so the keyboard lands where the download review starts,
// not on the catalog's layout buttons above the cards.
export const OCR_MODELS_SETTING_ID = "ocr_models";
export const focusOcrModels = ({ doc = globalThis.document, wait = setTimeout, attempts = 75, delay = 40 }: FocusOcrModelsOptions = {}): void => {
    const step = (left: number): void => {
        const section = doc?.querySelector?.(`[data-setting-id="${OCR_MODELS_SETTING_ID}"]`);
        if (!section) {
            if (left > 0) wait(() => step(left - 1), delay);
            return;
        }
        for (const fold of section.querySelectorAll<HTMLDetailsElement>("details[data-catalog-fold]")) fold.open = true;
        const action = [...section.querySelectorAll<HTMLButtonElement>("[data-model-download] button")].find(button => !button.disabled);
        const reducedMotion = globalThis.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
        section.scrollIntoView?.({ behavior: reducedMotion ? "instant" : "smooth", block: "center" });
        const target = action ?? section;
        if (isFocusable(target)) target.focus({ preventScroll: true });
    };
    wait(() => step(attempts), delay);
};
