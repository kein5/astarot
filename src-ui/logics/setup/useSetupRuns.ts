import { useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { nextAction } from "./firstRunSetup.ts";
import type { RunView, SetupStep } from "./firstRunSetup.ts";
import { offerNext } from "./translationSetup.ts";
import { ACTIVE, failedAt, promoted, retried, retriedRecognition, runToStart, startedRuns, stoppedBeforeStart, UNDER_WAY } from "./setupRuns.ts";
import type { ModelRun, SetupRun, SetupWork } from "./setupRuns.ts";
import { startRequest } from "../voice/modelRestrictions.ts";
import { weightRequest } from "../configs/ctranslate2License.ts";
import type { WeightRequest } from "../configs/ctranslate2License.ts";
import type { useModelDownloads } from "../voice/useModelDownloads.ts";
import type { useRealtimeASR } from "../transcription/useRealtimeASR.ts";

// The first-run setup's runs as its dialog drives them (#1335): their state, the order they go in,
// and what starts, retries and stops them (setupRuns.ts says how). The runners below send each
// run's next request once and record how it ends.

type Downloads = ReturnType<typeof useModelDownloads>;
type ModelStep = Extract<SetupStep, { kind: "model" }>;

export const useSetupRuns = () => {
    const [run, setRun] = useState<SetupRun | null>(null);
    const [translationRun, setTranslationRun] = useState<ModelRun | null>(null);
    const [speechRun, setSpeechRun] = useState<ModelRun | null>(null);
    // The runs go one after another, as the downloads do (runToStart).
    useEffect(() => {
        const next = runToStart({ recognition: run, translation: translationRun, speech: speechRun });
        if (next === "translation") setTranslationRun(promoted);
        else if (next === "speech") setSpeechRun(promoted);
    }, [run?.phase, translationRun?.phase, speechRun?.phase]);

    const runs = [run, translationRun, speechRun];
    // A run under way or held by a failure starts nothing new until it is over.
    const underWay = runs.some(item => UNDER_WAY.includes(item?.phase));
    const failed = runs.some(item => item?.phase === "failed");
    // A run going: the ways to the settings wait for it. A failure or a stop that holds the rest does not.
    const running = runs.some(item => item?.phase === "running");

    const begin = (work: SetupWork) => {
        const started = startedRuns(work);
        if (started.recognition) setRun(started.recognition);
        if (started.translation) setTranslationRun(started.translation);
        if (started.speech) setSpeechRun(started.speech);
    };
    // Each run has its own id, so the error watch of its runner starts over with it.
    const retry = () => {
        if (run?.phase === "failed") setRun(retriedRecognition);
        else if (translationRun?.phase === "failed") setTranslationRun(retried);
        else if (speechRun?.phase === "failed") setSpeechRun(retried);
    };
    // A download under way is cancelled, and its run ends with it; without one, the run stops at once.
    const stopRecognition = (recognition: SetupRun, downloads: Downloads, view: RunView) => {
        const step = recognition.plan.find((item): item is ModelStep => item.kind === "model" && ACTIVE.includes(downloads.state.jobs[item.entry.id]?.phase));
        const job = step && downloads.state.jobs[step.entry.id];
        if (step && job && job.phase !== "cancelling") void downloads.send("/run/cancel_model_download", { id: step.entry.id, job_id: job.job_id });
        else setRun(previous => failedAt(previous, view, "stopped"));
    };
    const stopModel = (downloads: Downloads, item: ModelRun, set: Dispatch<SetStateAction<ModelRun | null>>) => {
        const entry = item.offer.entry;
        const job = entry ? downloads.state.jobs[entry.id] : undefined;
        if (entry && job && ACTIVE.includes(job.phase) && job.phase !== "cancelling") void downloads.send("/run/cancel_model_download", { id: entry.id, job_id: job.job_id });
        else set(previous => previous && { ...previous, phase: "failed", failure: "stopped" });
    };
    // Stop holds the runs still queued: "Try again" continues with them. Pressed after one run ended
    // and before the effect above starts the next, it finds none running: it holds the one that
    // effect would start, which then starts nothing (#1676).
    const stop = (downloads: Downloads, view: RunView) => {
        if (run?.phase === "running") stopRecognition(run, downloads, view);
        else if (translationRun?.phase === "running") stopModel(downloads, translationRun, setTranslationRun);
        else if (speechRun?.phase === "running") stopModel(downloads, speechRun, setSpeechRun);
        else {
            const next = runToStart({ recognition: run, translation: translationRun, speech: speechRun });
            if (next === "translation") setTranslationRun(stoppedBeforeStart);
            else if (next === "speech") setSpeechRun(stoppedBeforeStart);
        }
    };
    return { run, setRun, translationRun, setTranslationRun, speechRun, setSpeechRun, underWay, failed, running, begin, retry, stop };
};

// An error counts for a run only once it was clear during that run: every request clears the
// error before it is sent, so an error left from before the run is not this run's, while the
// same code coming back after a retry is.
const useRunError = (runId: number | undefined, active: boolean, error: string | null): string | null => {
    const watch = useRef<{ runId: number | null | undefined; clear: boolean }>({ runId: null, clear: false });
    if (watch.current.runId !== runId) watch.current = { runId, clear: false };
    if (active && !error) watch.current.clear = true;
    return active && watch.current.clear && error ? error : null;
};

// Sends the next request of the recognition's run, once each, and records how the run ends.
interface RunnerProps {
    run: SetupRun | null;
    setRun: Dispatch<SetStateAction<SetupRun | null>>;
    view: RunView;
    downloads: Downloads;
    realtime: ReturnType<typeof useRealtimeASR>;
    setSelectedTranscriptionEngine: (engine: string) => unknown;
}
export const useRunner = ({ run, setRun, view, downloads, realtime, setSelectedTranscriptionEngine }: RunnerProps) => {
    const sent = useRef(new Set<string | null>());
    const running = run?.phase === "running";
    const action = running ? nextAction(run.plan, view) : null;
    const key = action && run && JSON.stringify([run.id, action.kind, "entry" in action ? action.entry.id : null, "jobId" in action ? action.jobId : null]);
    // A refused request (consent, catalog changed, busy, a server running) stops the run with its reason.
    const downloadError = useRunError(run?.id, running, downloads.error);
    const realtimeError = useRunError(run?.id, running && run.sentServer, realtime.error);
    // The bundled server's request waits for the realtime settings: their arrival runs the effect
    // again, so a run that reached the server step first sends it then (#1648).
    const hasSettings = realtime.settings !== null;
    useEffect(() => {
        if (!running) { sent.current.clear(); return; }
        const failAt = (code: string) => setRun(previous => failedAt(previous, view, code));
        if (downloadError) return failAt(downloadError);
        if (realtimeError) return failAt(realtimeError);
        if (!action || action.kind === "wait") return;
        if (action.kind === "done") { setRun(previous => previous && { ...previous, phase: "done", failure: null }); return; }
        if (action.kind === "failed") {
            setRun(previous => previous && { ...previous, phase: "failed", failure: { step: action.step, code: action.code } });
            return;
        }
        /* v8 ignore next -- only React's StrictMode, in development, runs this effect a second time
           with the same key; the app runs it once per key. */
        if (sent.current.has(key)) return;
        sent.current.add(key);
        if (action.kind === "start") {
            setRun(previous => previous && { ...previous, started: { ...previous.started, [action.entry.id]: view.jobs[action.entry.id]?.job_id ?? null } });
            // A model on the PC is checked, not downloaded: no consent is asked for it (#1263, #1308 S-6).
            if (action.onPc) void downloads.send("/run/check_model_download", { id: action.entry.id, catalog_version: run.version });
            else void downloads.send("/run/start_model_download", { id: action.entry.id, consent: true, catalog_version: run.version });
        } else if (action.kind === "apply") {
            setRun(previous => previous && { ...previous, applied: [...previous.applied, action.jobId] });
            void downloads.send("/run/apply_model_download", { id: action.entry.id, job_id: action.jobId, expected: action.expected,
                ...(action.source && { source: action.source }) });
        } else if (action.kind === "server") {
            if (!realtime.settings) { sent.current.delete(key); return; }
            setRun(previous => previous && { ...previous, sentServer: true });
            // Only the server: the core keeps the rest as saved (AR-07).
            void realtime.send("/set/data/realtime_asr_settings", { server: "bundled" });
        } else {
            void Promise.resolve(setSelectedTranscriptionEngine("SpeechCpp")).then(result => { if (result === false) failAt("backend_unavailable"); });
        }
    }, [running, key, downloadError, realtimeError, hasSettings]);
};

// Sends a one-model run's next request, once each, and records how it ends (#936, #955).
interface ModelRunnerProps {
    run: ModelRun | null;
    setRun: Dispatch<SetStateAction<ModelRun | null>>;
    // The setup no longer needs the model.
    ready: boolean;
    // The offered model is on the PC.
    modelReady: boolean;
    downloads: Downloads;
    // Selects the translation model (/set/data/selected_ctranslate2_weight_type), with the consent
    // to its restricted license when one was acknowledged. The text to speech selects nothing.
    select?: (request: WeightRequest) => unknown;
    // What the settings hold where the download goes: nothing for a model found by its catalog id
    // (the translation's), the profile's path for a text-to-speech model.
    expected: Record<string, string>;
}
export const useModelRunner = ({ run, setRun, ready, modelReady, downloads, select, expected }: ModelRunnerProps) => {
    const sent = useRef(new Set<string | null>());
    const running = run?.phase === "running";
    const entry = run?.offer.entry ?? null;
    const job = entry ? downloads.state.jobs[entry.id] : undefined;
    const action = running ? offerNext(run.offer, { job, started: run.started, applied: run.applied, ready, modelReady,
        switched: run.switched }) : null;
    const key = action && run && JSON.stringify([run.id, action.kind, "jobId" in action ? action.jobId : null]);
    const downloadError = useRunError(run?.id, running, downloads.error);
    useEffect(() => {
        if (!running || !run) { sent.current.clear(); return; }
        if (downloadError) { setRun(previous => previous && { ...previous, phase: "failed", failure: downloadError }); return; }
        if (!action || action.kind === "wait") return;
        if (action.kind === "done") { setRun(previous => previous && { ...previous, phase: "done", failure: null }); return; }
        if (action.kind === "failed") { setRun(previous => previous && { ...previous, phase: "failed", failure: action.code }); return; }
        /* v8 ignore next -- only React's StrictMode, in development, runs this effect a second time
           with the same key; the app runs it once per key. */
        if (sent.current.has(key)) return;
        sent.current.add(key);
        if (action.kind === "switch") {
            if (!select) return;
            // As the recognition's section selects its engine: the model is on the PC, so the choice can change.
            setRun(previous => previous && { ...previous, switched: true });
            const accepted = run.offer.restrictions.length > 0 && run.offer.restrictions.every(kind => run.acknowledged.includes(kind));
            void Promise.resolve(select(weightRequest(run.offer.weight, accepted))).then(result => {
                if (result === false) setRun(previous => previous && { ...previous, phase: "failed", failure: "backend_unavailable" });
            });
        } else if (action.kind === "start") {
            setRun(previous => previous && { ...previous, started: job?.job_id ?? null });
            void downloads.send("/run/start_model_download", startRequest({ id: action.entry.id, catalog_version: run.version ?? "",
                restrictions: action.entry.restrictions }, run.acknowledged));
        } else {
            setRun(previous => previous && { ...previous, applied: [...previous.applied, action.jobId] });
            void downloads.send("/run/apply_model_download", { id: action.entry.id, job_id: action.jobId, expected });
        }
    }, [running, key, downloadError]);
};
