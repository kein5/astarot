import assert from "node:assert/strict";
import { afterEach, beforeEach, test, vi } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import * as shapes from "./stopVoice.ts";
import { replyOf, voiceActionNotices } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import { SAYS_REFUSAL } from "../errors/featureRefusal.ts";

// #937: the top bar's stop answers its press, as the hexagram's switches do (#911).
beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

// answer: how the core answers the press, when the test gives it at once (errors/featureRefusal.ts);
// without one, the press waits until the test answers it.
async function setup(answer?: FeatureAnswer) {
    const runtime = hooks(), sent: string[] = [], options: unknown[] = [], errors: unknown[] = [], said: [string, string][] = [];
    const waiting: ((answer: FeatureAnswer) => void)[] = [];
    const { useStopVoice } = await loadModule<typeof import("./useStopVoice.ts")>(new URL("./useStopVoice.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { requestCommand: async (endpoint: string, _data: unknown, given: unknown) => {
            sent.push(endpoint);
            options.push(given);
            return replyOf(endpoint, answer ?? await new Promise<FeatureAnswer>(done => { waiting.push(done); }));
        } },
        "./stopVoice.ts": shapes,
        "./useVoice.ts": { updateError: (code: unknown) => { errors.push(code); } },
        "./voiceActionNotice.ts": voiceActionNotices(said),
    });
    // The core's answer to the oldest press still waiting.
    const answerPress = (given: FeatureAnswer) => waiting.shift()?.(given);
    return { stop: () => runtime.render(useStopVoice), sent, options, errors, said, answerPress };
}

test("a press waits for the answer and takes no other press, says stopped a moment, then is idle", async () => {
    const s = await setup();
    assert.equal(s.stop().stop.phase, "idle");
    void s.stop().press();
    assert.deepEqual([s.stop().stop.phase, s.sent, s.options], ["stopping", ["/run/stop_voice"], [SAYS_REFUSAL]]);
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
    void s.stop().press();
    assert.deepEqual([s.stop().stop, s.sent], [{ phase: "stopping", press: 2 }, ["/run/stop_voice", "/run/stop_voice"]]);
    vi.advanceTimersByTime(shapes.STOPPED_MS);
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
    vi.advanceTimersByTime(shapes.STOP_ANSWER_MS);
    assert.equal(silent.stop().stop.phase, "idle");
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
