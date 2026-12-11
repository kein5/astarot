import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { localeAt, readLocale } from "../test/locales.ts";
import * as shapes from "./voiceAudition.ts";
import type { AuditionProfile, AuditionState, AuditionView } from "./voiceAudition.ts";
import { replyOf, trackedRequests } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import { QUIET_REFUSAL, SAYS_REFUSAL } from "../errors/featureRefusal.ts";
import type { RequestOptions } from "../common/ipcClient.ts";

const playing = (run: number, profile: AuditionProfile = "japanese"): AuditionState =>
    ({ state: "playing", run, kind: "tts", profile, entry: null, stage: "playing", last_run: null, outcome: null, error_code: null });
const converting = (run: number, entry: string, stage: AuditionState["stage"] = "recording"): AuditionState =>
    ({ state: "playing", run, kind: "rvc", profile: null, entry, stage, last_run: null, outcome: null, error_code: null });
// The input an RVC audition records from, as the RVC page names it.
const MIC = { cookie: "1", serial: "42", name: "Mic (Realtek)", media_class: "Audio/Source" };
const ended = (run: number, last: number | null, outcome: AuditionState["outcome"], error_code: string | null = null): AuditionState =>
    ({ state: "idle", run, kind: null, profile: null, entry: null, stage: null, last_run: last, outcome, error_code });

test("only a well-formed state is used, and only a failure carries a code", () => {
    assert.deepEqual(shapes.normalizeAuditionState(playing(2)), playing(2));
    assert.deepEqual(shapes.normalizeAuditionState(converting(2, "rvc-saisho")), converting(2, "rvc-saisho"));
    // A TTS press that waits for the server it started (#1398 ★2).
    assert.deepEqual(shapes.normalizeAuditionState({ ...playing(2), stage: "starting" }), { ...playing(2), stage: "starting" });
    assert.deepEqual(shapes.normalizeAuditionState(ended(3, 3, "failed", "monitor_output_missing")), ended(3, 3, "failed", "monitor_output_missing"));
    assert.equal(shapes.normalizeAuditionState(ended(3, 3, "completed", "x"))?.error_code, null);
    // A code that is not a plain identifier is not shown as one, nor an entry that is not an id.
    assert.equal(shapes.normalizeAuditionState(ended(3, 3, "failed", "Device <b>"))?.error_code, "voice_audition_failed");
    assert.equal(shapes.normalizeAuditionState(converting(2, "C:\\voices\\model.pth"))?.entry, null);
    // A core from before the RVC audition names no kind or stage: a playing profile is TTS.
    const older = { state: "playing", run: 4, profile: "multilingual", last_run: null, outcome: null, error_code: null };
    assert.deepEqual(shapes.normalizeAuditionState(older), { ...playing(4, "multilingual"), stage: null });
    for (const bad of [null, "playing", {}, { state: "playing" }, { state: "busy", run: 1 }, { state: "idle", run: -1 }, { state: "idle", run: 1.5 }])
        assert.equal(shapes.normalizeAuditionState(bad), null, JSON.stringify(bad));
});

test("an RVC card plays any model on this PC with valid form values, no conversion running and an input to record from", () => {
    const values = { pitch: 3, index_rate: 0.5 };
    const ok = { status: "downloaded", values, converting: false, input: MIC, monitor: "on", muted: false };
    assert.equal(shapes.rvcAuditionBlock(ok), null);
    assert.equal(shapes.rvcAuditionBlock({ ...ok, status: "in_use" }), null);
    assert.equal(shapes.rvcAuditionBlock({ ...ok, status: "ready" }), null);
    for (const status of ["not_downloaded", "working", "missing"]) assert.equal(shapes.rvcAuditionBlock({ ...ok, status }), "not_downloaded");
    assert.equal(shapes.rvcAuditionBlock({ ...ok, values: null }), "values_invalid");
    assert.equal(shapes.rvcAuditionBlock({ ...ok, converting: true }), "conversion_running");
    for (const input of [null, undefined, ""]) assert.equal(shapes.rvcAuditionBlock({ ...ok, input }), "input_missing");
    assert.equal(shapes.rvcAuditionBlock({ ...ok, monitor: "off" }), "monitor_off");
    assert.equal(shapes.rvcAuditionBlock({ ...ok, muted: true }), "muted");
    // The first thing to fix is named first.
    assert.equal(shapes.rvcAuditionBlock({ ...ok, values: null, converting: true, input: null, monitor: "off", muted: true }), "values_invalid");
    // The form's values, as the core takes them.
    assert.deepEqual(shapes.rvcAuditionValues(-24, 1), { pitch: -24, index_rate: 1 });
    for (const [pitch, rate] of [[25, 0], [1.5, 0], [Number.NaN, 0], [0, 1.2], [0, -0.1], [0, Number.NaN], ["3", 0], [0, "0.5"]])
        assert.equal(shapes.rvcAuditionValues(pitch, rate), null, `${pitch} ${rate}`);
});

test("each profile reads the language it speaks in use, by id only", () => {
    assert.equal(shapes.auditionSentence("japanese"), "ja");
    assert.equal(shapes.auditionSentence("multilingual"), "en");
    assert.equal(shapes.isAuditionProfile("asr"), false);
});

// #1398 ★2 (decided on 2026-11-28): a stopped server does not block the card; the press starts it.
test("a card can play only the model in use, with the monitor on and not muted", () => {
    const ok = { status: "in_use", monitor: "on", muted: false };
    assert.equal(shapes.auditionBlock(ok), null);
    assert.equal(shapes.auditionBlock({ ...ok, status: "not_downloaded" }), "not_downloaded");
    assert.equal(shapes.auditionBlock({ ...ok, status: "working" }), "not_downloaded");
    assert.equal(shapes.auditionBlock({ ...ok, status: "downloaded" }), "not_in_use");
    assert.equal(shapes.auditionBlock({ ...ok, status: "ready" }), "not_in_use");
    assert.equal(shapes.auditionBlock({ ...ok, monitor: "off" }), "monitor_off");
    assert.equal(shapes.auditionBlock({ ...ok, monitor: undefined }), "monitor_off");
    assert.equal(shapes.auditionBlock({ ...ok, muted: true }), "muted");
    // The first thing to fix is named first.
    assert.equal(shapes.auditionBlock({ status: "downloaded", monitor: "off", muted: true }), "not_in_use");
});

test("a press waits for its own answer, plays, and ends with the outcome of its run", () => {
    const pending: AuditionView = { ...shapes.IDLE_AUDITION, phase: "pending", kind: "tts", profile: "japanese" };
    // A poll from before the press does not end it.
    assert.equal(shapes.auditionAfterState(pending, ended(0, null, null)), pending);
    const view = shapes.auditionAfterState(pending, playing(1));
    const shown = { phase: "playing", kind: "tts", profile: "japanese", entry: null, stage: "playing", run: 1, error: null };
    assert.deepEqual(view, shown);
    // An older run's end is not this one's.
    const second = { ...view, run: 2 };
    assert.equal(shapes.auditionAfterState(second, ended(2, 1, "stopped")), second);
    assert.deepEqual(shapes.auditionAfterState(view, ended(1, 1, "completed")), { ...shown, phase: "idle", stage: null });
    assert.deepEqual(shapes.auditionAfterState(view, ended(1, 1, "failed", "monitor_output_missing")),
        { ...shown, phase: "idle", stage: null, error: "monitor_output_missing" });
    // A later press elsewhere replaced it and has ended too: no error is pinned on this one.
    assert.deepEqual(shapes.auditionAfterState(view, ended(2, 2, "failed", "x")), { ...shown, phase: "idle", stage: null });
    // An RVC card's audition prepares, plays, and keeps its model's id for its outcome.
    const rvc = shapes.auditionAfterState({ ...shapes.IDLE_AUDITION, phase: "pending", kind: "rvc", entry: "user-0123456789ab" }, converting(7, "user-0123456789ab"));
    assert.deepEqual([rvc.kind, rvc.entry, rvc.stage], ["rvc", "user-0123456789ab", "recording"]);
    assert.equal(shapes.auditionAfterState(rvc, converting(7, "user-0123456789ab", "playing")).stage, "playing");
    assert.deepEqual(shapes.auditionAfterState(rvc, ended(7, 7, "failed", "vc_runtime_missing")),
        { ...rvc, phase: "idle", stage: null, error: "vc_runtime_missing" });
    // A stale "playing" answer never moves the page back to a replaced run.
    const replaced = { ...view, run: 3 };
    assert.equal(shapes.auditionAfterState(replaced, playing(2)), replaced);
    assert.deepEqual(shapes.auditionAfterFailure(pending, "voice_audition_muted"), { ...pending, phase: "idle", error: "voice_audition_muted" });
    assert.equal(shapes.auditionAfterFailure(view, "x"), view);
    // An answer of another shape changes nothing.
    assert.equal(shapes.auditionAfterState(view, { state: "busy", run: 2 }), view);
    // A core from before the RVC audition names no stage: what plays is playing.
    const older = { state: "playing", run: 1, profile: "japanese", last_run: null, outcome: null, error_code: null };
    assert.equal(shapes.auditionAfterState(pending, older).stage, "playing");
    // An idle state that names no run as ended does not end the one shown.
    assert.equal(shapes.auditionAfterState(view, ended(1, null, null)), view);
});

// answer: how the core answers a request (taken, unless a test says it could not be sent or was
// refused); each request waits for its answer (errors/featureRefusal.ts). options: what each said of
// itself, but for the time after which its page says the answer is late, which `late` keeps.
async function hook(context: TestContext, sent: [string, unknown][] = [], answer: FeatureAnswer = true, options: unknown[] = [],
    late: (number | null)[] = []) {
    const runtime = hooks();
    const { useVoiceAudition } = await loadModule<typeof import("./useVoiceAudition.ts")>(new URL("./useVoiceAudition.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: async (endpoint: string, data: unknown, given: RequestOptions = {}) => {
            const { late: notice, ...rest } = given;
            sent.push([endpoint, data]);
            options.push(rest);
            late.push(notice?.afterMs ?? null);
            return replyOf(endpoint, answer);
        } },
        "./voiceAudition.ts": shapes,
    });
    context.onTestFinished(() => runtime.unmount());
    return () => runtime.render(useVoiceAudition);
}

test("a press sends the sentence's id, never its text, and repeat presses wait for the answer", async context => {
    const sent: [string, unknown][] = [];
    const use = await hook(context, sent);
    await use().start("multilingual");
    assert.deepEqual(sent, [["/run/start_voice_audition", { kind: "tts", profile: "multilingual", sentence: "en" }]]);
    assert.equal(use().audition.phase, "pending");
    await use().start("multilingual");
    await use().start("japanese");
    assert.equal(sent.length, 1, "a press while one waits was sent");
    use().updateState(playing(4, "multilingual"));
    assert.deepEqual([use().audition.phase, use().audition.run], ["playing", 4]);
    // A new press while one plays replaces it in the engine.
    await use().start("japanese");
    assert.equal(sent.length, 2);
    use().updateState(playing(5));
    await use().stop();
    assert.deepEqual(sent[2], ["/run/stop_voice_audition", undefined]);
    use().updateState(ended(5, 5, "stopped"));
    assert.deepEqual([use().audition.phase, use().audition.error], ["idle", null]);
    // The engine stopped while one played.
    await use().start("japanese");
    use().updateState(playing(6));
    use().backendStopped();
    assert.deepEqual([use().audition.phase, use().audition.error], ["idle", "backend_unavailable"]);
});

test("an RVC press names its model by id, the input to record from and the form's values, never a path", async context => {
    const sent: [string, unknown][] = [];
    const use = await hook(context, sent);
    await use().startRvc("rvc-saisho", { pitch: -5, index_rate: 0.75 }, MIC);
    assert.deepEqual(sent, [["/run/start_voice_audition", { kind: "rvc", entry: "rvc-saisho", source: "recording", input: MIC, seconds: shapes.RVC_AUDITION_SECONDS, pitch: -5, index_rate: 0.75 }]]);
    assert.deepEqual([use().audition.phase, use().audition.kind, use().audition.entry, use().audition.profile], ["pending", "rvc", "rvc-saisho", null]);
    // One waits for its answer, whichever card is pressed next.
    await use().start("japanese");
    assert.equal(sent.length, 1);
    use().updateState(converting(3, "rvc-saisho"));
    assert.deepEqual([use().audition.phase, use().audition.stage], ["playing", "recording"]);
});

// The press's request waits in the tracker, whose clock says when its answer is late (#1327).
async function trackedHook(context: TestContext) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), core = trackedRequests();
    const { useVoiceAudition } = await loadModule<typeof import("./useVoiceAudition.ts")>(new URL("./useVoiceAudition.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: core.requestCommand },
        "./voiceAudition.ts": shapes,
    });
    context.onTestFinished(() => runtime.unmount());
    return { use: () => runtime.render(useVoiceAudition), core };
}

test("a press not answered in time says so, and only while it still waits", async context => {
    const { use, core } = await trackedHook(context);
    const first = use().start("japanese");
    vi.advanceTimersByTime(4999);
    assert.equal(use().audition.phase, "pending");
    vi.advanceTimersByTime(1);
    assert.deepEqual([use().audition.phase, use().audition.error], ["idle", "voice_audition_unconfirmed"]);
    assert.deepEqual(core.waiting(), ["/run/start_voice_audition"], "the request still waits for its answer");
    // An answered press is not said to be unanswered later: the answer ends the request, and its clock.
    core.answer("/run/start_voice_audition");
    assert.equal(await first, true);
    const second = use().start("japanese");
    core.answer("/run/start_voice_audition");
    use().updateState(playing(1));
    assert.equal(await second, true);
    vi.advanceTimersByTime(5000);
    assert.deepEqual([use().audition.phase, use().audition.error], ["playing", null]);
    assert.deepEqual(core.late, [5000, 5000]);
    assert.equal(vi.getTimerCount(), 0, "no clock is left once the requests ended");
});

// The state can move on before the press's own answer comes (a poll), and the user presses again:
// the first press's wait running out is not the second's.
test("a press's wait running out leaves a later press alone", async context => {
    const { use, core } = await trackedHook(context);
    void use().start("japanese");
    use().updateState(playing(1));
    use().updateState(ended(1, 1, "completed"));
    vi.advanceTimersByTime(2000);
    void use().start("multilingual");
    assert.deepEqual([use().audition.phase, use().audition.profile], ["pending", "multilingual"]);
    vi.advanceTimersByTime(3000);
    assert.deepEqual([use().audition.phase, use().audition.error], ["pending", null], "the first press's wait ran out");
    vi.advanceTimersByTime(2000);
    assert.deepEqual([use().audition.phase, use().audition.error], ["idle", "voice_audition_unconfirmed"], "the second's own wait ran out");
    assert.deepEqual(core.waiting(), ["/run/start_voice_audition", "/run/start_voice_audition"]);
});

// A press whose wait ran out is idle; the user presses again. The first press's late refusal is not
// the second's.
test("a late refusal ends only its own press, not one made after its wait ran out", async context => {
    const { use, core } = await trackedHook(context);
    const refusal = (code: string) => ({ status: 409, result: { error_code: code } });
    const first = use().start("japanese");
    vi.advanceTimersByTime(5000);
    assert.deepEqual([use().audition.phase, use().audition.error], ["idle", "voice_audition_unconfirmed"]);
    const second = use().start("multilingual");
    core.answer("/run/start_voice_audition", refusal("voice_audition_busy"));
    assert.equal(await first, true);
    assert.deepEqual([use().audition.phase, use().audition.profile, use().audition.error], ["pending", "multilingual", null]);
    core.answer("/run/start_voice_audition", refusal("voice_audition_monitor_off"));
    await second;
    assert.deepEqual([use().audition.phase, use().audition.error], ["idle", "voice_audition_monitor_off"], "its own refusal ends it");
});

test("a refusal without a code of its own gets the general one, and only a press that waits takes it", async context => {
    const use = await hook(context);
    await use().start("japanese");
    use().updateState(playing(1));
    use().fail(null);
    assert.deepEqual([use().audition.phase, use().audition.error], ["playing", null], "the audition that plays is not refused");
    for (const code of [null, "", 500]) {
        await use().start("multilingual");
        use().fail(code);
        assert.deepEqual([use().audition.phase, use().audition.error], ["idle", "voice_audition_failed"], String(code));
    }
});

test("a press that cannot be sent ends at once, and the state is asked for when polled", async context => {
    const sent: [string, unknown][] = [];
    const use = await hook(context, sent, false);
    assert.equal(await use().start("japanese"), false);
    assert.deepEqual([use().audition.phase, use().audition.error], ["idle", "backend_unavailable"]);
    await use().poll();
    assert.deepEqual(sent.map(([endpoint]) => endpoint), ["/run/start_voice_audition", "/get/data/voice_audition_state"]);
});

// #1328: the press reads its refusal from its own answer and says it on the card; a stop or a poll
// says nothing of its own.
test("a press's refusal is said on its card, and a stop or a poll says nothing of its own", async context => {
    const sent: [string, unknown][] = [], options: unknown[] = [], late: (number | null)[] = [];
    const use = await hook(context, sent, { status: 409, result: { error_code: "voice_audition_monitor_off" } }, options, late);
    assert.equal(await use().start("japanese"), true, "it was sent");
    assert.deepEqual([use().audition.phase, use().audition.error], ["idle", "voice_audition_monitor_off"]);
    await use().stop();
    await use().poll();
    assert.deepEqual([use().audition.phase, use().audition.error], ["idle", "voice_audition_monitor_off"]);
    assert.deepEqual(options, [SAYS_REFUSAL, QUIET_REFUSAL, QUIET_REFUSAL]);
    assert.deepEqual(late, [5000, null, null], "only the press says its answer is late");
});

test("a refusal reaches the card through its own answer, and a failed poll shows nothing", async () => {
    const { loadBridgeRoutes } = await import("../test/bridgeHarness.ts");
    const subject = await loadBridgeRoutes();
    const state = () => subject.voiceAudition();
    const refused = state().start("japanese");
    subject.answer("/run/start_voice_audition", 409, { error_code: "voice_audition_monitor_off" });
    await refused;
    assert.deepEqual([state().audition.phase, state().audition.error], ["idle", "voice_audition_monitor_off"]);
    // It is the card's message, not a general error notice.
    assert.deepEqual(subject.notices, []);
    const started = state().start("japanese");
    subject.answer("/run/start_voice_audition", 200, playing(2));
    await started;
    assert.equal(state().audition.phase, "playing");
    subject.receiveRoutes({ status: 200, endpoint: "/get/data/voice_audition_state", result: ended(2, 2, "completed") });
    assert.deepEqual([state().audition.phase, state().audition.error], ["idle", null]);
    // A failed poll or stop changes nothing and shows nothing.
    const polled = state().poll();
    subject.answer("/get/data/voice_audition_state", 500, "Internal error");
    assert.equal(await polled, true);
    assert.deepEqual(subject.notices, []);
    assert.deepEqual(subject.auditionSent.map(([endpoint]) => endpoint), ["/run/start_voice_audition", "/run/start_voice_audition", "/get/data/voice_audition_state"]);
});

// What the core answers (native/core/src/controller/voice/audition.rs and the voice controller),
// and what the UI makes itself: each has a text on the card in both languages.
const CODES = ["voice_audition_failed", "voice_audition_unconfirmed", "voice_audition_request_invalid", "voice_audition_closed",
    "voice_audition_muted", "voice_audition_monitor_off", "voice_audition_monitor_blocked", "voice_audition_devices_unavailable",
    "voice_audition_server_not_ready", "voice_audition_timeout", "monitor_output_missing", "monitor_feedback_blocked",
    "monitor_output_error", "backend_unavailable"];

// The RVC audition's own codes and the worker's codes it may end with (the rest are the live
// conversion's, in voice.input_errors). An audition whose cleanup did not finish has its own
// words: unlike the live conversion's, it needs no restart, as the next press starts a worker of
// its own (vc_cleanup_failed, decided on 2026-12-11).
const RVC_CODES = ["voice_audition_failed", "voice_audition_model_missing", "voice_audition_conversion_running", "voice_audition_recording_silent",
    "voice_audition_input_unavailable", "asr_capture_failed", "voice_audition_timeout", "vc_runtime_missing", "vc_worker_stalled", "vc_worker_eof",
    "vc_cleanup_failed"];

for (const language of ["en", "ja"]) test(`${language}: every reason and code of the audition has its text`, () => {
    const locale = readLocale(language);
    for (const key of ["play", "pending", "stop", "starting", "tooltip", "rvc_tooltip", "rvc_recording", "rvc_preparing"]) assert.equal(typeof localeAt(locale, `voice_audition.${key}`), "string", key);
    for (const block of ["not_in_use", "monitor_off", "muted"]) assert.equal(typeof localeAt(locale, `voice_audition.blocked.${block}`), "string", block);
    // Nothing on a card sends the user to a server start: the press starts the server (#1398 ★2).
    assert.equal(localeAt(locale, "voice_audition.blocked.server_stopped"), undefined);
    // An RVC card's own reasons; it shares monitor_off and muted with the TTS cards.
    for (const block of ["values_invalid", "conversion_running", "input_missing"]) assert.equal(typeof localeAt(locale, `voice_audition.rvc_blocked.${block}`), "string", block);
    for (const code of CODES) assert.equal(typeof localeAt(locale, `voice_audition.errors.${code}`), "string", code);
    for (const code of RVC_CODES) assert.equal(typeof localeAt(locale, `voice_audition.rvc_errors.${code}`), "string", code);
});
