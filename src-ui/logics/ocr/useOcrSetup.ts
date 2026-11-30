import { createDomainStore } from "../state/createDomainStore.ts";

// DOM queries return Element, which has no focus(); every HTML and SVG element has one.
const isFocusable = (element: Element): element is Element & HTMLOrSVGElement =>
    "focus" in element && typeof element.focus === "function";

// A model the dialog waits for, and the job it had when the wait began (#1332): only a newer job
// says how its download went, so a download that failed or was stopped before does not end the wait.
export interface OcrWait {
    readonly id: string;
    readonly before: string | null;
}

export interface OcrSetup {
    open: boolean;
    show: () => void;
    setOpen: (open: boolean) => void;
    // The models a download was started for from the dialog (#1241): once all of them are here,
    // chat reading is turned on. null while none was started.
    waiting: readonly OcrWait[] | null;
    setWaiting: (waiting: readonly OcrWait[] | null) => void;
}

// A download's job as far as the wait reads it (useModelDownloads).
type WaitedJob = { readonly job_id?: string; readonly phase?: string } | undefined;
const newerJob = (wait: OcrWait, jobs: Readonly<Record<string, WaitedJob>>): WaitedJob => {
    const job = jobs[wait.id];
    return job?.job_id && job.job_id !== wait.before ? job : undefined;
};
// What the wait has come to: every model is here ("arrived": not missing, or its new download is
// ready), one of the downloads it started failed or was stopped ("abandoned"; its card says why),
// or neither yet (null).
export const ocrWaitOutcome = (waiting: readonly OcrWait[] | null, jobs: Readonly<Record<string, WaitedJob>>,
    missing: readonly string[]): "arrived" | "abandoned" | null => {
    if (!waiting) return null;
    if (waiting.every(wait => !missing.includes(wait.id) || newerJob(wait, jobs)?.phase === "ready")) return "arrived";
    if (waiting.some(wait => ["failed", "cancelled"].includes(String(newerJob(wait, jobs)?.phase)))) return "abandoned";
    return null;
};
// The wait for the models missing now, as a download is started: a model already waited for keeps
// the job it had when the wait began.
export const ocrWaitFor = (missing: readonly string[], waiting: readonly OcrWait[] | null,
    jobs: Readonly<Record<string, WaitedJob>>): readonly OcrWait[] | null => missing.length === 0 ? null
    : missing.map(id => waiting?.find(wait => wait.id === id) ?? { id, before: jobs[id]?.job_id ?? null });

// Main-window only. Raised when the user turns chat reading on and the models for
// its language are missing. The dialog it opens offers them, each with its review
// (source, license, size, consent) before it downloads (#1241). The wait for the
// downloads outlives the dialog.
const setup = createDomainStore<Pick<OcrSetup, "open" | "waiting">>("ocrSetup", { open: false, waiting: null });
export const useOcrSetup = (): OcrSetup => {
    const { open: setOpen, waiting: setWaiting } = setup.setters;
    return { open: setup.useValue("open"), show: () => setOpen(true), setOpen, waiting: setup.useValue("waiting"), setWaiting };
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
