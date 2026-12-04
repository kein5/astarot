// Recording a saved phrase's speech into its audio (#1746): the core's state
// (`/get/data/saved_phrases_recording`), checked before the page uses it, and what the page shows.
// The core reads the phrase aloud as typed text would be, converts it when text to speech goes
// through the voice changer, and keeps it as the slot's audio; nothing of it is played. The status
// names the slot only, never the words.

import { SAVED_PHRASE_AUDIO_ERRORS, isSavedPhraseId, type SavedPhraseId } from "./savedPhrases.ts";

// What a recording is doing: making the speech, converting it, writing it.
export type RecordingStage = "speaking" | "converting" | "saving";
const STAGES: readonly RecordingStage[] = ["speaking", "converting", "saving"];

export type RecordingState = {
    state: "idle" | "recording";
    run: number;
    slot: SavedPhraseId | null;
    stage: RecordingStage | null;
    last_run: number | null;
    last_slot: SavedPhraseId | null;
    outcome: "completed" | "stopped" | "failed" | null;
    error_code: string | null;
};

// What the page shows: nothing yet, a press waiting for its answer, or a recording running. The
// error belongs to the slot last pressed. `completed` counts the recordings that ended with audio
// kept, so the page reads the phrases again after each.
export type RecordingView = {
    phase: "idle" | "pending" | "recording";
    slot: SavedPhraseId | null;
    stage: RecordingStage | null;
    run: number | null;
    error: string | null;
    completed: number;
};

export const IDLE_RECORDING: RecordingView = { phase: "idle", slot: null, stage: null, run: null, error: null, completed: 0 };

const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> => typeof value === "object" && value !== null;
const wholeOrNull = (value: unknown): number | null => typeof value === "number" && Number.isInteger(value) && value >= 0 ? value : null;
const slotOrNull = (value: unknown): SavedPhraseId | null => isSavedPhraseId(value) ? value : null;

// The core's state, or null for a value of another shape.
export const normalizeRecordingState = (value: unknown): RecordingState | null => {
    if (!isRecord(value) || (value.state !== "idle" && value.state !== "recording")) return null;
    const run = wholeOrNull(value.run);
    if (run === null) return null;
    const outcome = value.outcome === "completed" || value.outcome === "stopped" || value.outcome === "failed" ? value.outcome : null;
    return {
        state: value.state, run, slot: slotOrNull(value.slot),
        stage: (STAGES as readonly unknown[]).includes(value.stage) ? value.stage as RecordingStage : null,
        last_run: wholeOrNull(value.last_run), last_slot: slotOrNull(value.last_slot), outcome,
        error_code: typeof value.error_code === "string" && value.error_code ? value.error_code : null,
    };
};

export const recordingAfterState = (view: RecordingView, value: unknown): RecordingView => {
    const state = normalizeRecordingState(value);
    if (!state) return view;
    if (state.state === "recording") {
        // An older answer never moves the page back to a recording that has ended since.
        // A late answer of the run that has ended never shows it running again.
        if (view.run !== null && (view.phase === "recording" ? state.run < view.run : state.run <= view.run)) return view;
        return { ...view, phase: "recording", slot: state.slot, stage: state.stage ?? "speaking", run: state.run, error: null };
    }
    // Idle: the recording shown has ended. A press still waiting is decided by its own answer.
    if (view.phase !== "recording" || view.run === null || (state.last_run ?? 0) < view.run) return view;
    const own = state.last_run === view.run;
    const error = own && state.outcome === "failed" ? state.error_code ?? "failed" : null;
    const completed = own && state.outcome === "completed" ? view.completed + 1 : view.completed;
    return { ...view, phase: "idle", stage: null, error, completed };
};

// A start the core refused, or one whose answer never came.
export const recordingAfterFailure = (view: RecordingView, slot: SavedPhraseId, error: string): RecordingView =>
    view.phase === "pending" ? { ...view, phase: "idle", slot, error } : view;

// The codes of a recording's own refusals and failures (native/core/src/controller/saved_phrases.rs,
// voice/recording.rs and the voice controller), each said in its own words
// (config_page.saved_phrases.audio.recording_errors). The codes of a slot's audio
// (SAVED_PHRASE_AUDIO_ERRORS) keep theirs; any other is "failed", which names it.
export const SAVED_PHRASE_RECORDING_ERRORS = Object.freeze([
    "saved_phrase_recording_speech_off", "saved_phrase_recording_no_text", "saved_phrase_recording_busy",
    "saved_phrase_recording_closed", "saved_phrase_recording_conversion_running", "saved_phrase_recording_model_missing",
    "saved_phrase_recording_timeout", "saved_phrase_recording_failed", "vc_runtime_missing",
    // The voice of the phrase's language is not there yet (its bundled server does not run).
    "speech_server_not_ready",
    // What the page says itself: a press the core did not answer, and an engine that is gone.
    "saved_phrase_recording_unconfirmed", "backend_unavailable",
] as const);

// The text that says why a recording did not keep audio: its key, and the code it names when it
// has no words of its own.
export const savedPhraseRecordingWords = (code: string): { key: string; code: string } => {
    if ((SAVED_PHRASE_RECORDING_ERRORS as readonly string[]).includes(code)) return { key: `config_page.saved_phrases.audio.recording_errors.${code}`, code };
    if ((SAVED_PHRASE_AUDIO_ERRORS as readonly string[]).includes(code)) return { key: `config_page.saved_phrases.audio.errors.${code}`, code };
    return { key: "config_page.saved_phrases.audio.recording_errors.failed", code };
};
