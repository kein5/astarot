import assert from "node:assert/strict";
import { test } from "vitest";
import { IDLE_CUE, MAX_FRAMES, readCue } from "./cues.ts";

// #977: a cue as the core writes it (native/core/src/controller/talk_ai/avatar_cues.rs).
const core = { session_id: 3, state: "speaking", emotion: "happy", emotion_weight: 0.8,
    tone: { frame_ms: 40, level: [0.5, 0.2], pitch: [180, 0], brightness: [0.3, 0.6] } };

test("a cue of the core's reads as the avatar's cue, without its session", () => {
    assert.deepEqual(readCue(core), { state: "speaking", emotion: "happy", emotion_weight: 0.8,
        tone: { frame_ms: 40, level: [0.5, 0.2], pitch: [180, 0], brightness: [0.3, 0.6] } });
    // No emotion and no tone: a plain face that does not speak; a weight without an emotion is dropped.
    assert.deepEqual(readCue({ state: "thinking", emotion: null, emotion_weight: 0.5, tone: null }),
        { state: "thinking", emotion: null, emotion_weight: 0, tone: null });
    assert.deepEqual(readCue({ state: "idle" }), IDLE_CUE);
});

test("a cue of another shape is not read", () => {
    const tone = (change: Record<string, unknown>) => ({ ...core, tone: { ...core.tone, ...change } });
    for (const value of [null, "speaking", [], { ...core, state: "dancing" }, { ...core, emotion: "joy" }, { ...core, emotion_weight: 2 },
        { ...core, emotion_weight: Number.NaN }, { ...core, tone: "loud" },
        tone({ frame_ms: 5 }), tone({ frame_ms: 40.5 }), tone({ level: [] , pitch: [], brightness: [] }), tone({ pitch: [180] }),
        tone({ level: [0.5, 1.2] }), tone({ brightness: [0.3, -0.1] }), tone({ pitch: [180, 5000] }), tone({ pitch: [180, Number.POSITIVE_INFINITY] }),
        tone({ level: Array(MAX_FRAMES + 1).fill(0.1), pitch: Array(MAX_FRAMES + 1).fill(0), brightness: Array(MAX_FRAMES + 1).fill(0.1) })]) {
        assert.equal(readCue(value), null, JSON.stringify(value));
    }
});
