import type { SetStateAction } from "jotai";
import { createDomainStore } from "../state/createDomainStore.ts";
import { acceptedJob, bindJob } from "../voice/acceptedJob.ts";
import type { JobBinding } from "../voice/acceptedJob.ts";
import type { Sent } from "../voice/useModelDownloads";

export interface TranslationSetupRequest {
    // Try the switch again once the model is there.
    resume: boolean;
    // The model to review when it is not the selected one; null reviews the selected model.
    weightType: string | null;
}

// The model whose arrival turns the switch on, and the catalog download that brings it (#1015):
// its model, and the job the core accepted for the download's start, which the wait follows and no
// other (#1820, voice/acceptedJob.ts); null until the start's answer names it. applied: that job's
// apply went through, as its answer or the job's phase said; only then does the model's arrival
// turn the switch on.
export interface TranslationWait extends JobBinding {
    weightType: string;
    model: string;
    applied?: boolean;
}

export interface TranslationSetup {
    request: TranslationSetupRequest | null;
    open: (resume?: boolean, weightType?: string | null) => void;
    setRequest: (request: SetStateAction<TranslationSetupRequest | null>) => void;
    waiting: TranslationWait | null;
    setWaiting: (wait: SetStateAction<TranslationWait | null>) => void;
    follow: (wait: TranslationWait, started: Promise<Sent>) => void;
    // The review's starts whose answer never came and that are not said yet (#1820): the controller
    // says them with how to go on, whatever became of the wait since (a later start took its
    // place, or the controller was not drawn), and clears them.
    unanswered: number;
    clearUnanswered: () => void;
    // The review's starts whose answer is still to come (#1820). While one is, nothing is applied or
    // turned on by itself: its answer may yet be found missing, and its notice says to do it by hand.
    outstanding: number;
    chooseRequests: number;
    chooseTranslator: () => void;
}

// Main-window only.
const setup = createDomainStore<Pick<TranslationSetup, "request" | "waiting" | "chooseRequests" | "unanswered" | "outstanding">>("translationSetup", {
    // The request to review and fetch the built-in translation model: raised when the user turns
    // Translation on without it, or asks from the empty conversation. `resume` is true when the
    // switch should be tried again once the model is there. `weightType` names the model to review
    // when it is not the selected one (retrying a failed download); null reviews the selected model.
    request: null,
    // The model whose arrival turns the switch on; null when nobody is waiting. Kept outside the
    // controller: the engine starting again draws the controller again (the start-up lock takes it
    // away), and the user who asked for the switch is still waiting for it.
    waiting: null,
    // Counts the requests to open the translator list (the model cannot be downloaded yet, so another
    // engine is the way forward). TranslationSetupController opens the list; the sidebar's state
    // stays out of the hooks the VR panel's views import.
    chooseRequests: 0,
    unanswered: 0,
    outstanding: 0,
});
// The download started from the review: the wait begins at once, and follows the job the core
// accepted once the start's answer names it. A start that made no job ends the wait, so a later
// download of the model, from elsewhere, is not taken for it. So does one whose answer never came,
// as its job cannot be told from another's. That one is said with how to go on (as the recognition
// fix does, decision 1 of PR #1806), whatever became of the wait in the meantime.
const follow = (wait: TranslationWait, started: Promise<Sent>): void => {
    setup.set("waiting", wait);
    setup.set("outstanding", count => count + 1);
    const answered = (reply: Sent) => {
        setup.set("outstanding", count => Math.max(0, count - 1));
        const job = acceptedJob(reply, wait.model);
        if (job === "unknown") setup.set("unanswered", count => count + 1);
        if (setup.get("waiting") !== wait) return;
        setup.set("waiting", typeof job === "object" ? bindJob(wait, job) : null);
    };
    // A start that could not be sent at all made no job.
    void started.then(answered, () => answered(null));
};
const clearUnanswered = (): void => setup.set("unanswered", 0);

export const useTranslationSetup = (): TranslationSetup => {
    const request = setup.useValue("request"), waiting = setup.useValue("waiting"), chooseRequests = setup.useValue("chooseRequests");
    const unanswered = setup.useValue("unanswered"), outstanding = setup.useValue("outstanding");
    const { request: setRequest, waiting: setWaiting, chooseRequests: setChooseRequests } = setup.setters;
    const open = (resume = false, weightType: string | null = null): void =>
        setRequest(previous => previous ?? { resume, weightType });
    const chooseTranslator = (): void => setChooseRequests(count => count + 1);
    return { request, open, setRequest, waiting, setWaiting, follow, unanswered, clearUnanswered, outstanding, chooseRequests, chooseTranslator };
};
