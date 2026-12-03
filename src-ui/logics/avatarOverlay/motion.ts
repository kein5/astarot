// How the AI's avatar moves (#977), from the cues of the conversation: pure, with the time given in
// milliseconds, so the avatar's window only applies what it returns to the model (scene.ts).
//
// - The emotion of the answer (an emoji in its words) sets one of the face's five expressions, as
//   strongly as its emoji says; the tone of the voice makes it stronger while the voice is loud and
//   high, and weaker while it is quiet and low. After the answer it fades.
// - The tone moves the mouth: how loud opens it, and how bright the sound is chooses the vowel's
//   shape (bright "i" and "e", open "a", round "o" and "u").
// - The state changes the idle movement: listening leans in, thinking looks up and aside, speaking
//   nods with the voice.

import type { AvatarCue, AvatarState, Emotion } from "./cues.ts";
import { EMOTIONS, IDLE_CUE } from "./cues.ts";

export const VOWELS = ["aa", "ih", "ou", "ee", "oh"] as const;
export type Vowel = (typeof VOWELS)[number];
// The expressions the avatar sets: the VRM 1.0 presets (three-vrm reads a VRM 0.x model's in these names).
export type ExpressionName = Emotion | Vowel | "blink" | "lookUp";

export interface Face {
    expressions: Record<ExpressionName, number>;
    // Radians, added to the head's and the chest's rest pose.
    head: { pitch: number; yaw: number; roll: number };
    chest: { pitch: number };
}

interface Frame {
    at: number;
    ms: number;
    level: number;
    pitch: number;
    brightness: number;
}

// How long the mouth takes to follow the voice, opening and closing, and the face its emotion.
const MOUTH_ATTACK_MS = 45;
const MOUTH_RELEASE_MS = 90;
const EMOTION_EASE_MS = 260;
const POSE_EASE_MS = 450;
// After an answer its emotion stays a little, then fades.
const LINGER_MS = 1500;
const FADE_MS = 4000;
const LINGER_SHARE = 0.7;
// The voiced frames the voice's usual pitch is taken from.
const PITCH_HISTORY = 60;
// A blink: closing, then opening.
const BLINK_CLOSE_MS = 60;
const BLINK_OPEN_MS = 100;

const clamp = (value: number, low = 0, high = 1) => Math.min(high, Math.max(low, value));
// The share a value moves toward its target over `elapsed` ms, for a time constant of `ease` ms.
const follow = (current: number, target: number, elapsed: number, ease: number) =>
    current + (target - current) * (1 - Math.exp(-Math.max(0, elapsed) / ease));
// A small, repeatable random sequence (for the blinks), so a test sees the same avatar every time.
const random = (seed: number) => {
    let state = seed >>> 0 || 1;
    return () => {
        state ^= state << 13; state >>>= 0;
        state ^= state >>> 17;
        state ^= state << 5; state >>>= 0;
        return state / 0x1_0000_0000;
    };
};
const median = (values: readonly number[]) => {
    const sorted = [...values].sort((a, b) => a - b);
    const middle = Math.floor(sorted.length / 2);
    return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
};
// A triangle around `center` that reaches 0 at `width` away.
const triangle = (value: number, center: number, width: number) => clamp(1 - Math.abs(value - center) / width);

// The share of each vowel's shape for a sound this bright: round for dark sounds, open in the
// middle, spread for bright ones. The shares add up to 1.
export const vowelShape = (brightness: number): Record<Vowel, number> => {
    const b = clamp(brightness);
    const raw = { ou: triangle(b, 0.1, 0.22), oh: triangle(b, 0.27, 0.2), aa: triangle(b, 0.42, 0.22), ee: triangle(b, 0.6, 0.2), ih: triangle(b, 0.8, 0.25) };
    const sum = Object.values(raw).reduce((total, value) => total + value, 0) || 1;
    return { aa: raw.aa / sum, ih: raw.ih / sum, ou: raw.ou / sum, ee: raw.ee / sum, oh: raw.oh / sum };
};

// How far the mouth opens for a frame this loud.
export const mouthOpening = (level: number) => clamp((clamp(level) - 0.08) / 0.7) ** 0.8;

// How lively the voice is now, -1 (quiet and low) to 1 (loud and high): how much louder than half
// and how much higher than the voice's usual pitch, in octaves.
export const arousal = (level: number, pitch: number, usualPitch: number | null) => {
    const loud = (clamp(level) - 0.5) * 1.2;
    const high = pitch > 0 && usualPitch ? clamp(Math.log2(pitch / usualPitch) * 2.5, -1, 1) : 0;
    return clamp(loud * 0.5 + high * 0.5, -1, 1);
};

const emptyExpressions = (): Record<ExpressionName, number> => ({
    happy: 0, angry: 0, sad: 0, relaxed: 0, surprised: 0, aa: 0, ih: 0, ou: 0, ee: 0, oh: 0, blink: 0, lookUp: 0,
});

// The rest pose the state leans toward, before the sway.
const POSES: Record<AvatarState, { pitch: number; yaw: number; roll: number; lookUp: number }> = {
    idle: { pitch: 0, yaw: 0, roll: 0, lookUp: 0 },
    listening: { pitch: 0.05, yaw: 0, roll: 0.07, lookUp: 0 },
    thinking: { pitch: -0.12, yaw: 0.16, roll: 0.06, lookUp: 0.35 },
    speaking: { pitch: 0, yaw: 0, roll: 0, lookUp: 0 },
};

export class AvatarMotion {
    private cue: AvatarCue = IDLE_CUE;
    private stateSince = 0;
    private spokeUntil = -Infinity;
    private frames: Frame[] = [];
    private pitches: number[] = [];
    private last: number | null = null;
    private readonly face: Face = { expressions: emptyExpressions(), head: { pitch: 0, yaw: 0, roll: 0 }, chest: { pitch: 0 } };
    private pose = { ...POSES.idle };
    private nod = 0;
    private readonly next: () => number;
    private blinkAt: number;

    constructor(seed = 1, now = 0) {
        this.next = random(seed);
        this.blinkAt = now + this.blinkGap();
    }

    private blinkGap() {
        return 2500 + this.next() * 3500;
    }

    // A cue of the core's, heard at `now`. A tone plays from now, or after the tone still to play.
    hear(cue: AvatarCue, now: number) {
        if (cue.state !== this.cue.state) {
            if (this.cue.state === "speaking") this.spokeUntil = now;
            this.stateSince = now;
        }
        // An answer that stopped stops moving the mouth, also where its audio was still to play.
        if (cue.state !== "speaking") this.frames = this.frames.filter(frame => frame.at <= now);
        if (cue.tone) {
            const end = this.frames.reduce((latest, frame) => Math.max(latest, frame.at + frame.ms), now);
            let at = Math.max(now, end);
            for (let index = 0; index < cue.tone.level.length; index++) {
                const frame = { at, ms: cue.tone.frame_ms, level: cue.tone.level[index], pitch: cue.tone.pitch[index], brightness: cue.tone.brightness[index] };
                this.frames.push(frame);
                at += frame.ms;
                if (frame.pitch > 0) this.pitches.push(frame.pitch);
            }
            if (this.pitches.length > PITCH_HISTORY) this.pitches.splice(0, this.pitches.length - PITCH_HISTORY);
        }
        this.cue = cue;
    }

    get state(): AvatarState {
        return this.cue.state;
    }

    // The frame of tone that plays at `now`, dropping the ones that played.
    private playing(now: number): Frame | null {
        while (this.frames.length > 0 && this.frames[0].at + this.frames[0].ms <= now) this.frames.shift();
        const frame = this.frames[0];
        return frame && frame.at <= now ? frame : null;
    }

    // How strongly the answer's emotion shows at `now`, before easing.
    private emotionTarget(now: number, liveliness: number) {
        const { emotion, emotion_weight: weight } = this.cue;
        if (!emotion || this.cue.state === "idle") return null;
        if (this.cue.state === "speaking" || this.cue.state === "thinking") {
            return { emotion, weight: weight * clamp(0.7 + 0.3 * liveliness, 0.4, 1) };
        }
        const since = now - this.spokeUntil;
        const lingering = since <= LINGER_MS ? LINGER_SHARE : LINGER_SHARE * clamp(1 - (since - LINGER_MS) / FADE_MS);
        return { emotion, weight: weight * lingering };
    }

    private blink(now: number, happy: number) {
        if (now >= this.blinkAt + BLINK_CLOSE_MS + BLINK_OPEN_MS) {
            // Thinking blinks less often.
            this.blinkAt = now + this.blinkGap() * (this.cue.state === "thinking" ? 1.6 : 1);
        }
        const since = now - this.blinkAt;
        const closed = since < 0 ? 0 : since < BLINK_CLOSE_MS ? since / BLINK_CLOSE_MS : 1 - (since - BLINK_CLOSE_MS) / BLINK_OPEN_MS;
        // A happy face already narrows the eyes; a blink on top of it would close them twice.
        return clamp(closed) * (1 - clamp(happy));
    }

    // The face at `now`. Calls should come in time order (each animation frame).
    frame(now: number): Face {
        const elapsed = this.last === null ? 1000 : now - this.last;
        this.last = now;
        const frame = this.playing(now);
        const usual = this.pitches.length >= 5 ? median(this.pitches) : null;
        const liveliness = frame ? arousal(frame.level, frame.pitch, usual) : 0;
        const expressions = this.face.expressions;

        const target = this.emotionTarget(now, liveliness);
        for (const emotion of EMOTIONS) {
            const goal = target?.emotion === emotion ? clamp(target.weight) : 0;
            expressions[emotion] = clamp(follow(expressions[emotion], goal, elapsed, EMOTION_EASE_MS));
        }

        const opening = frame ? mouthOpening(frame.level) : 0;
        const shape = vowelShape(frame?.brightness ?? 0.42);
        for (const vowel of Object.keys(shape) as Vowel[]) {
            const goal = opening * shape[vowel];
            expressions[vowel] = clamp(follow(expressions[vowel], goal, elapsed, goal > expressions[vowel] ? MOUTH_ATTACK_MS : MOUTH_RELEASE_MS));
        }

        const rest = POSES[this.cue.state];
        for (const key of ["pitch", "yaw", "roll", "lookUp"] as const) this.pose[key] = follow(this.pose[key], rest[key], elapsed, POSE_EASE_MS);
        expressions.lookUp = clamp(this.pose.lookUp);
        expressions.blink = this.blink(now, expressions.happy);

        // Speaking nods with the voice: a louder, livelier voice nods more.
        const nodGoal = frame ? (frame.level - 0.35) * 0.09 * (1 + 0.5 * Math.max(0, liveliness)) : 0;
        this.nod = follow(this.nod, nodGoal, elapsed, 120);
        const t = now / 1000;
        const sway = this.cue.state === "idle" ? 0.6 : 1;
        this.face.head = {
            pitch: this.pose.pitch + this.nod + 0.02 * sway * Math.sin(t * 0.7),
            yaw: this.pose.yaw + 0.04 * sway * Math.sin(t * 0.5),
            roll: this.pose.roll + 0.03 * sway * Math.sin(t * 0.37 + 1),
        };
        // A breath every four seconds.
        this.face.chest = { pitch: 0.015 * Math.sin((t * 2 * Math.PI) / 4) };
        return { expressions: { ...expressions }, head: { ...this.face.head }, chest: { ...this.face.chest } };
    }

    // How long the state has lasted at `now`.
    stateAge(now: number) {
        return now - this.stateSince;
    }
}
