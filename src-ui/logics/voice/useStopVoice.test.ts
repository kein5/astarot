import assert from "node:assert/strict";
import { afterEach, beforeEach, test, vi } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import * as shapes from "./stopVoice.ts";
import { trackedRequests, voiceActionNotices } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import { SAYS_REFUSAL } from "../errors/featureRefusal.ts";
import type { RequestOptions } from "../common/ipcClient.ts";

// #937: the top bar's stop answers its press, as the hexagram's switches do (#911).
beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

// answer: how the core answers the press, when the test gives it at once (errors/featureRefusal.ts);
// without one, the press waits until the test answers it. Each press waits in the tracker, whose
// clock says when its answer is late (#1327).
async function setup(answer?: FeatureAnswer) {
    const runtime = hooks(), core = trackedRequests(), errors: unknown[] = [], said: [string, string][] = [];
    const { useStopVoice } = await loadModule<typeof import("./useStopVoice.ts")>(new URL("./useStopVoice.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: (endpoint: string, data: unknown, given: RequestOptions) => {
            const reply = core.requestCommand(endpoint, data, given);
            if (answer !== undefined) core.answer(endpoint, answer);
            return reply;
        } },
        "./stopVoice.ts": shapes,
        "./useVoice.ts": { updateError: (code: unknown) => { errors.push(code); } },
        "./voiceActionNotice.ts": voiceActionNotices(said),
    });
    // The core's answer to the oldest press still waiting.
    const answerPress = (given: FeatureAnswer) => { core.answer("/run/stop_voice", given); };
    return { stop: () => runtime.render(useStopVoice), get sent() { return core.sent.map(([endpoint]) => endpoint); }, core, options: core.options, errors, said, answerPress };
}

test("a press waits for the answer and takes no other press, says stopped a moment, then is idle", async () => {
    const s = await setup();
    assert.equal(s.stop().stop.phase, "idle");
    void s.stop().press();
    assert.deepEqual([s.stop().stop.phase, s.sent, s.options, s.core.late], ["stopping", ["/run/stop_voice"], [SAYS_REFUSAL], [shapes.STOP_ANSWER_MS]]);
    assert.equal(await s.stop().press(), false, "a second press while it waits is ignored");
    assert.equal(s.sent.length, 1);
    s.stop().answered();
    assert.equal(s.stop().stop.phase, "stopped");
    vi.advanceTimersByTime(shapes.STOPPED_MS - 1);
    assert.equal(s.stop().stop.phase, "stopped");
    vi.advanceTimersByTime(1);
    assert.equal(s.stop().stop.phase, "idle");
    // An answer with no press waiting changes nothing.
    s.stop().answered();
    assert.equal(s.stop().stop.phase, "idle");
});

test("a press while it says stopped waits for its own answer; the earlier moment does not end it", async () => {
    const s = await setup();
    void s.stop().press();
    s.stop().answered();
    assert.equal(s.stop().stop.phase, "stopped");
    vi.advanceTimersByTime(1000);
    void s.stop().press();
    assert.deepEqual([s.stop().stop, s.sent], [{ phase: "stopping", press: 2 }, ["/run/stop_voice", "/run/stop_voice"]]);
    vi.advanceTimersByTime(shapes.STOPPED_MS);
    assert.deepEqual(s.stop().stop, { phase: "stopping", press: 2 });
    // The first press's request has not been answered either: its wait running out is not the
    // second press's (#1327).
    vi.advanceTimersByTime(shapes.STOP_ANSWER_MS - 1000 - shapes.STOPPED_MS);
    assert.deepEqual(s.stop().stop, { phase: "stopping", press: 2 });
    s.stop().answered();
    assert.deepEqual(s.stop().stop, { phase: "stopped", press: 2 });
});

test("a press refused, not sent or not answered in time is idle at once", async () => {
    // A refusal goes to the voice's page and is said where the user is (#1328).
    const refused = await setup({ status: 409, result: { error_code: "voice_route_closed" } });
    assert.equal(await refused.stop().press(), true, "it was sent");
    assert.deepEqual([refused.stop().stop.phase, refused.errors, refused.said], ["idle", ["voice_route_closed"], [["/run/stop_voice", "voice_route_closed"]]]);
    // A refusal without a code of its own gets the voice's general one.
    const general = await setup({ status: 500, result: "Internal error" });
    await general.stop().press();
    assert.deepEqual([general.errors, general.said], [["voice_request_failed"], [["/run/stop_voice", "voice_request_failed"]]]);

    const unsent = await setup(false);
    assert.equal(await unsent.stop().press(), false);
    assert.deepEqual([unsent.stop().stop.phase, unsent.errors, unsent.said], ["idle", [], []]);

    const silent = await setup();
    void silent.stop().press();
    vi.advanceTimersByTime(shapes.STOP_ANSWER_MS - 1);
    assert.equal(silent.stop().stop.phase, "stopping");
    vi.advanceTimersByTime(1);
    assert.equal(silent.stop().stop.phase, "idle");
    assert.deepEqual(silent.core.waiting(), ["/run/stop_voice"], "the request still waits for its answer");
    // Its answer, come late, says nothing more.
    silent.answerPress(true);
    await vi.runAllTimersAsync();
    assert.deepEqual([silent.stop().stop.phase, silent.errors, silent.said], ["idle", [], []]);
});

// A press whose wait ran out is idle, and the user presses again: the first press's late refusal or
// lost line is not the second's, and says nothing; the second's own answer still ends it.
test("a late reply of an earlier press leaves the press in flight as it is", async () => {
    for (const late of [{ status: 409, result: { error_code: "voice_route_closed" } }, false] as const) {
        const s = await setup();
        void s.stop().press();
        vi.advanceTimersByTime(shapes.STOP_ANSWER_MS);
        assert.equal(s.stop().stop.phase, "idle");
        const second = s.stop().press();
        assert.deepEqual(s.stop().stop, { phase: "stopping", press: 2 });
        s.answerPress(late);
        await vi.advanceTimersByTimeAsync(0);
        assert.deepEqual([s.stop().stop, s.errors, s.said], [{ phase: "stopping", press: 2 }, [], []], JSON.stringify(late));
        s.answerPress({ status: 409, result: { error_code: "voice_route_not_ready" } });
        await second;
        assert.deepEqual([s.stop().stop, s.errors, s.said],
            [{ phase: "idle", press: 2 }, ["voice_route_not_ready"], [["/run/stop_voice", "voice_route_not_ready"]]], "its own refusal ends it");
    }
    // With no press since, a refusal that comes after the wait ran out is still said.
    const s = await setup();
    const press = s.stop().press();
    vi.advanceTimersByTime(shapes.STOP_ANSWER_MS);
    s.answerPress({ status: 409, result: { error_code: "voice_route_closed" } });
    await press;
    assert.deepEqual([s.stop().stop, s.errors, s.said], [{ phase: "idle", press: 1 }, ["voice_route_closed"], [["/run/stop_voice", "voice_route_closed"]]]);
});

test("the stop is offered only while something it stops runs", () => {
    const idle = { status: {}, audition: { phase: "idle" }, check: { phase: "idle" } };
    assert.equal(shapes.somethingToStop(idle), false);
    assert.equal(shapes.somethingToStop({ ...idle, status: { queued: 0, active: false } }), false);
    for (const running of [{ status: { active: true } }, { status: { queued: 3 } }, { audition: { phase: "pending" } },
        { audition: { phase: "playing" } }, { check: { phase: "running" } }])
        assert.equal(shapes.somethingToStop({ ...idle, ...running }), true, JSON.stringify(running));
});
