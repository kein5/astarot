import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { localeAt, readLocale } from "../test/locales.ts";
import { replyOf, trackedRequests } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import { QUIET_REFUSAL, SAYS_REFUSAL } from "../errors/featureRefusal.ts";
import type { RequestOptions } from "../common/ipcClient.ts";
import * as shapes from "./savedPhraseRecording.ts";
import type { RecordingState, RecordingView } from "./savedPhraseRecording.ts";
import { SAVED_PHRASE_AUDIO_ERRORS } from "./savedPhrases.ts";

const read = (path: string) => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");
const recording = (run: number, slot = "saved_phrase_1", stage: RecordingState["stage"] = "speaking"): RecordingState =>
    ({ state: "recording", run, slot: slot as RecordingState["slot"], stage, last_run: null, last_slot: null, outcome: null, error_code: null });
const ended = (run: number, last: number | null, outcome: RecordingState["outcome"], error_code: string | null = null): RecordingState =>
    ({ state: "idle", run, slot: null, stage: null, last_run: last, last_slot: "saved_phrase_1", outcome, error_code });

// #1746: the state the core polls back, read before the page uses it.
test("the core's state is taken only in its own shape", () => {
    assert.deepEqual(shapes.normalizeRecordingState(recording(2, "saved_phrase_3", "converting")), recording(2, "saved_phrase_3", "converting"));
    for (const odd of [null, "idle", { state: "busy", run: 1 }, { state: "idle", run: -1 }, { state: "idle", run: 1.5 }, { state: "recording" }]) {
        assert.equal(shapes.normalizeRecordingState(odd), null, JSON.stringify(odd));
    }
    // Unknown parts are left out, not taken.
    const state = shapes.normalizeRecordingState({ state: "recording", run: 1, slot: "saved_phrase_9", stage: "humming", outcome: "maybe", error_code: "" });
    assert.deepEqual([state?.slot, state?.stage, state?.outcome, state?.error_code], [null, null, null, null]);
});

test("a recording shown runs until the core says its own run ended, and only a completed one counts", () => {
    let view: RecordingView = { ...shapes.IDLE_RECORDING, phase: "pending", slot: "saved_phrase_1" };
    view = shapes.recordingAfterState(view, recording(3));
    assert.deepEqual([view.phase, view.run, view.stage], ["recording", 3, "speaking"]);
    view = shapes.recordingAfterState(view, recording(3, "saved_phrase_1", "converting"));
    assert.equal(view.stage, "converting");
    assert.equal(shapes.recordingAfterState(view, recording(2)), view, "an older answer");
    assert.equal(shapes.recordingAfterState(view, ended(3, 2, "completed")), view, "another run ended");
    assert.equal(shapes.recordingAfterState(view, { state: "idle" }), view, "not the core's shape");
    const done = shapes.recordingAfterState(view, ended(3, 3, "completed"));
    assert.deepEqual([done.phase, done.error, done.completed], ["idle", null, 1]);
    const failed = shapes.recordingAfterState(view, ended(3, 3, "failed", "tts_engine_voice_unset"));
    assert.deepEqual([failed.phase, failed.error, failed.completed], ["idle", "tts_engine_voice_unset", 0]);
    assert.equal(shapes.recordingAfterState(view, ended(3, 3, "failed")).error, "failed", "a failure without a code");
    const stopped = shapes.recordingAfterState(view, ended(3, 3, "stopped"));
    assert.deepEqual([stopped.phase, stopped.error, stopped.completed], ["idle", null, 0]);
    // A late answer of the run that ended does not show it running again, nor count it twice.
    assert.equal(shapes.recordingAfterState(done, recording(3, "saved_phrase_1", "saving")), done);
    assert.equal(shapes.recordingAfterState(done, recording(4)).phase, "recording", "the next run is shown");
    // A refusal ends only a press that waits.
    assert.equal(shapes.recordingAfterFailure(view, "saved_phrase_1", "x"), view);
    const pending: RecordingView = { ...shapes.IDLE_RECORDING, phase: "pending", slot: "saved_phrase_2" };
    assert.deepEqual(shapes.recordingAfterFailure(pending, "saved_phrase_2", "saved_phrase_recording_busy"),
        { ...pending, phase: "idle", error: "saved_phrase_recording_busy" });
});

test("each code a recording ends with has its words in both languages, and others name the code", () => {
    // Every recording code the core answers with is one the page says in words.
    const sources = ["native/core/src/controller/saved_phrases.rs", "native/core/src/controller/voice/mod.rs", "native/core/src/controller/voice/recording.rs"]
        .map(read).join("\n");
    const core = new Set([...sources.matchAll(/"(saved_phrase_recording_[a-z_]+)"/g)].map(match => match[1]));
    for (const code of core) assert.ok((shapes.SAVED_PHRASE_RECORDING_ERRORS as readonly string[]).includes(code), code);
    assert.deepEqual(shapes.savedPhraseRecordingWords("saved_phrase_recording_busy"),
        { key: "config_page.saved_phrases.audio.recording_errors.saved_phrase_recording_busy", code: "saved_phrase_recording_busy" });
    assert.equal(shapes.savedPhraseRecordingWords("saved_phrase_audio_too_long").key, "config_page.saved_phrases.audio.errors.saved_phrase_audio_too_long");
    assert.equal(shapes.savedPhraseRecordingWords("speech_server_not_ready").key, "config_page.saved_phrases.audio.recording_errors.speech_server_not_ready");
    assert.deepEqual(shapes.savedPhraseRecordingWords("tts_engine_voice_unset"),
        { key: "config_page.saved_phrases.audio.recording_errors.failed", code: "tts_engine_voice_unset" });
    for (const language of ["en", "ja"]) {
        const locale = readLocale(language);
        for (const code of [...shapes.SAVED_PHRASE_RECORDING_ERRORS, "failed"]) {
            assert.equal(typeof localeAt(locale, `config_page.saved_phrases.audio.recording_errors.${code}`), "string", `${language}: ${code}`);
        }
        for (const code of SAVED_PHRASE_AUDIO_ERRORS) assert.equal(typeof localeAt(locale, `config_page.saved_phrases.audio.errors.${code}`), "string");
        for (const key of ["record", "record_for", "stop", "stop_for", "recorded", "recorded_converted", "stale", "stages.pending", "stages.speaking",
            "stages.converting", "stages.saving"]) {
            assert.equal(typeof localeAt(locale, `config_page.saved_phrases.audio.${key}`), "string", `${language}: ${key}`);
        }
    }
});

// answer: how the core answers a request; sent: each request, and each read sent without waiting.
// options: what each request said of itself, but for the time after which its page says the answer
// is late, which `late` keeps.
async function hook(context: TestContext, sent: [string, unknown][] = [], answer: FeatureAnswer = true, options: unknown[] = [],
    late: (number | null)[] = []) {
    const runtime = hooks();
    const { useSavedPhraseRecording } = await loadModule<typeof import("./useSavedPhraseRecording.ts")>(new URL("./useSavedPhraseRecording.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": {
            requestCommand: async (endpoint: string, data: unknown, given: RequestOptions = {}) => {
                const { late: notice, ...rest } = given;
                sent.push([endpoint, data]);
                options.push(rest);
                late.push(notice?.afterMs ?? null);
                return replyOf(endpoint, answer);
            },
            sendCommand: async (endpoint: string, data: unknown) => { sent.push([endpoint, data]); return true; },
        },
        "./savedPhraseRecording.ts": shapes,
    });
    context.onTestFinished(() => runtime.unmount());
    return () => runtime.render(useSavedPhraseRecording);
}

test("a press names its slot, waits for its answer, and the phrases are read again once audio is kept", async context => {
    const sent: [string, unknown][] = [], options: unknown[] = [], late: (number | null)[] = [];
    const use = await hook(context, sent, true, options, late);
    await use().record("saved_phrase_2");
    assert.deepEqual(sent, [["/run/record_saved_phrases_audio", { slot: "saved_phrase_2" }]]);
    assert.deepEqual([use().recording.phase, use().recording.slot], ["pending", "saved_phrase_2"]);
    await use().record("saved_phrase_3");
    assert.equal(sent.length, 1, "one recording at a time");
    use().updateState(recording(1, "saved_phrase_2"));
    assert.equal(use().recording.phase, "recording");
    await use().stop();
    use().updateState(ended(1, 1, "stopped"));
    assert.equal(sent.at(-1)?.[0], "/run/stop_saved_phrases_recording");
    assert.equal(sent.filter(([endpoint]) => endpoint === "/get/data/saved_phrases").length, 0, "a stopped recording kept nothing");
    await use().record("saved_phrase_2");
    use().updateState(recording(2, "saved_phrase_2", "saving"));
    use().updateState(ended(2, 2, "completed"));
    assert.deepEqual(sent.at(-1), ["/get/data/saved_phrases", undefined], "the kept audio is read");
    assert.deepEqual(options.slice(0, 2), [SAYS_REFUSAL, QUIET_REFUSAL], "a press says its refusal, a stop does not");
    assert.deepEqual(late.slice(0, 2), [5000, null], "only a press says its answer is late");
});

test("a refused press says why on its slot, and one not answered in time says so", async context => {
    const use = await hook(context, [], { status: 409, result: { error_code: "saved_phrase_recording_speech_off" } });
    assert.equal(await use().record("saved_phrase_1"), true);
    assert.deepEqual([use().recording.phase, use().recording.slot, use().recording.error], ["idle", "saved_phrase_1", "saved_phrase_recording_speech_off"]);
    // The press's request waits in the tracker, whose clock says when its answer is late (#1327).
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const runtime = hooks(), core = trackedRequests();
    const { useSavedPhraseRecording } = await loadModule<typeof import("./useSavedPhraseRecording.ts")>(new URL("./useSavedPhraseRecording.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: core.requestCommand, sendCommand: async () => true },
        "./savedPhraseRecording.ts": shapes,
    });
    context.onTestFinished(() => runtime.unmount());
    const waiting = () => runtime.render(useSavedPhraseRecording);
    const press = waiting().record("saved_phrase_4");
    vi.advanceTimersByTime(4999);
    assert.equal(waiting().recording.phase, "pending");
    vi.advanceTimersByTime(1);
    assert.deepEqual([waiting().recording.phase, waiting().recording.error], ["idle", "saved_phrase_recording_unconfirmed"]);
    assert.deepEqual(core.waiting(), ["/run/record_saved_phrases_audio"], "the request still waits for its answer");
    // Its late answer is still read: a refusal after the wait ran out changes nothing on the slot.
    core.answer("/run/record_saved_phrases_audio", { status: 409, result: { error_code: "saved_phrase_recording_busy" } });
    assert.equal(await press, true);
    assert.deepEqual([waiting().recording.phase, waiting().recording.error], ["idle", "saved_phrase_recording_unconfirmed"]);
    // A press answered in time is not said to be unanswered later.
    const answered = waiting().record("saved_phrase_4");
    core.answer("/run/record_saved_phrases_audio");
    assert.equal(await answered, true);
    vi.advanceTimersByTime(5000);
    assert.deepEqual([waiting().recording.phase, waiting().recording.error], ["pending", null]);
    assert.equal(vi.getTimerCount(), 0);
});

test("a press that cannot be sent ends at once", async context => {
    const use = await hook(context, [], false);
    assert.equal(await use().record("saved_phrase_1"), false);
    assert.deepEqual([use().recording.phase, use().recording.error], ["idle", "backend_unavailable"]);
});
