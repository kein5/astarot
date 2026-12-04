import assert from "node:assert/strict";
import { test } from "vitest";
import type { AvatarCue } from "./cues.ts";
import { AvatarMotion, VOWELS, arousal, mouthOpening, vowelShape } from "./motion.ts";

const cue = (state: AvatarCue["state"], change: Partial<AvatarCue> = {}): AvatarCue => ({ state, emotion: null, emotion_weight: 0, tone: null, ...change });
const tone = (frames: number, level: number, brightness = 0.42, pitch = 0) =>
    ({ frame_ms: 40, level: Array(frames).fill(level), pitch: Array(frames).fill(pitch), brightness: Array(frames).fill(brightness) });
const mouth = (face: ReturnType<AvatarMotion["frame"]>) => VOWELS.reduce((total, vowel) => total + face.expressions[vowel], 0);
// Runs the motion from `from` to `to` ms at 60 frames a second and answers the last face.
const run = (motion: AvatarMotion, from: number, to: number) => {
    let face = motion.frame(from);
    for (let at = from; at <= to; at += 16) face = motion.frame(at);
    return face;
};

test("a brighter sound spreads the mouth and a darker one rounds it, the shares adding up to one", () => {
    for (const brightness of [0, 0.1, 0.3, 0.42, 0.6, 0.8, 1]) {
        const shape = vowelShape(brightness);
        assert.ok(Math.abs(Object.values(shape).reduce((a, b) => a + b, 0) - 1) < 1e-9, String(brightness));
    }
    assert.ok(vowelShape(0.05).ou > 0.5 && vowelShape(0.42).aa > 0.5 && vowelShape(0.85).ih > 0.5);
    // Louder opens the mouth more; silence keeps it shut.
    assert.equal(mouthOpening(0), 0);
    assert.ok(mouthOpening(0.3) < mouthOpening(0.7) && mouthOpening(1) <= 1);
});

test("a loud and high voice is lively, a quiet and low one is not", () => {
    assert.equal(arousal(0.5, 0, null), 0);
    assert.ok(arousal(0.9, 300, 200) > 0.5);
    assert.ok(arousal(0.1, 150, 200) < -0.2);
    // Without the usual pitch yet, only the loudness counts.
    assert.ok(arousal(0.9, 300, null) > 0 && arousal(0.9, 300, null) < arousal(0.9, 300, 200));
});

test("the mouth moves with the tone as it plays and closes when it ends", () => {
    const motion = new AvatarMotion(1, 0);
    motion.hear(cue("listening"), 0);
    assert.ok(mouth(run(motion, 0, 200)) < 0.01, "shut while listening");
    motion.hear(cue("speaking", { tone: tone(10, 0.8) }), 200);
    const open = run(motion, 200, 400);
    assert.ok(mouth(open) > 0.5, String(mouth(open)));
    assert.ok(open.expressions.aa > open.expressions.ih, "a middling sound opens to aa");
    // The 400 ms of tone have played: the mouth closes.
    assert.ok(mouth(run(motion, 400, 900)) < 0.05);
});

test("tone heard while some still plays follows it, and an answer cut short stops the mouth", () => {
    const motion = new AvatarMotion(1, 0);
    motion.hear(cue("speaking", { tone: tone(5, 0.8) }), 0);
    motion.hear(cue("speaking", { tone: tone(5, 0.8) }), 50);
    // 200 ms + 200 ms in a row: still open at 350 ms.
    assert.ok(mouth(run(motion, 0, 350)) > 0.5);
    motion.hear(cue("speaking", { tone: tone(25, 0.8) }), 360);
    motion.hear(cue("listening"), 380);
    assert.ok(mouth(run(motion, 380, 700)) < 0.05, "the rest of the cut answer is not mouthed");
    // A long frame that is playing when the answer stops stops too.
    const long = new AvatarMotion(1, 0);
    long.hear(cue("speaking", { tone: { frame_ms: 200, level: [0.9], pitch: [0], brightness: [0.42] } }), 0);
    long.hear(cue("idle"), 1);
    assert.ok(mouth(run(long, 1, 180)) < 0.05);
});

test("the answer's emotion shows as strongly as its emoji says, livelier with the voice, and fades after", () => {
    const motion = new AvatarMotion(1, 0);
    motion.hear(cue("thinking", { emotion: "happy", emotion_weight: 1 }), 0);
    const thinking = run(motion, 0, 1500);
    assert.ok(thinking.expressions.happy > 0.6 && thinking.expressions.happy < 0.75, String(thinking.expressions.happy));
    assert.equal(thinking.expressions.sad, 0);
    motion.hear(cue("speaking", { emotion: "happy", emotion_weight: 1, tone: tone(50, 0.95, 0.4, 280) }), 1500);
    // The usual pitch is learned from the frames; a high, loud voice makes the face stronger.
    const lively = run(motion, 1500, 2500);
    assert.ok(lively.expressions.happy >= thinking.expressions.happy, `${lively.expressions.happy}`);
    motion.hear(cue("listening", { emotion: "happy", emotion_weight: 1 }), 3500);
    const after = run(motion, 3500, 4500);
    assert.ok(after.expressions.happy > 0.4 && after.expressions.happy < 0.75, String(after.expressions.happy));
    assert.ok(run(motion, 4500, 10_000).expressions.happy < 0.05, "faded");
    // Another emotion takes its place; a plain answer has none.
    motion.hear(cue("speaking", { emotion: "sad", emotion_weight: 0.6, tone: tone(30, 0.5) }), 10_000);
    const sad = run(motion, 10_000, 11_000);
    assert.ok(sad.expressions.sad > 0.3 && sad.expressions.happy < 0.01);
    motion.hear(cue("idle"), 11_000);
    assert.ok(run(motion, 11_000, 13_000).expressions.sad < 0.01);
});

test("listening leans in, thinking looks up and aside, and idle stays near rest", () => {
    const pose = (state: AvatarCue["state"]) => {
        const motion = new AvatarMotion(1, 0);
        motion.hear(cue(state), 0);
        return run(motion, 0, 3000);
    };
    const thinking = pose("thinking"), listening = pose("listening"), idle = pose("idle");
    assert.ok(thinking.expressions.lookUp > 0.3 && thinking.head.yaw > 0.08 && thinking.head.pitch < -0.05);
    assert.ok(listening.head.roll > 0.03 && listening.expressions.lookUp < 0.01);
    assert.ok(Math.abs(idle.head.pitch) < 0.05 && Math.abs(idle.head.yaw) < 0.05);
});

test("the avatar blinks every few seconds, the same way for the same seed, and not over a happy face", () => {
    const blinks = (seed: number) => {
        const motion = new AvatarMotion(seed, 0);
        motion.hear(cue("listening"), 0);
        const closed: number[] = [];
        for (let at = 0; at <= 20_000; at += 16) if (motion.frame(at).expressions.blink > 0.9) closed.push(at);
        return closed.filter((at, index) => index === 0 || at - closed[index - 1] > 500);
    };
    const first = blinks(7);
    assert.deepEqual(blinks(7), first);
    assert.ok(first.length >= 3 && first.length <= 9, String(first.length));
    const happy = new AvatarMotion(7, 0);
    happy.hear(cue("thinking", { emotion: "happy", emotion_weight: 1 }), 0);
    let most = 0;
    for (let at = 2000; at <= 20_000; at += 16) most = Math.max(most, happy.frame(at).expressions.blink);
    assert.ok(most < 0.35, String(most));
});
