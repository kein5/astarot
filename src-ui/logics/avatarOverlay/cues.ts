// The AI's avatar on the screen (#977): the cues the core sends on /run/talk_ai_avatar
// (native/core/src/controller/talk_ai/avatar_cues.rs) and the shell hands to the avatar's window
// (src-tauri/src/avatar_overlay.rs). A cue says the conversation's state, the emotion of the answer
// (from an emoji in its words, as Irodori-TTS reads them) and the tone of the audio just played.

export const AVATAR_STATES = ["idle", "listening", "thinking", "speaking"] as const;
export type AvatarState = (typeof AVATAR_STATES)[number];
export const EMOTIONS = ["happy", "angry", "sad", "relaxed", "surprised"] as const;
export type Emotion = (typeof EMOTIONS)[number];

// Frame by frame, how loud (0 to 1), the pitch in Hz (0 where unvoiced) and how bright (0 to 1).
export interface Tone {
    frame_ms: number;
    level: number[];
    pitch: number[];
    brightness: number[];
}

export interface AvatarCue {
    state: AvatarState;
    emotion: Emotion | null;
    emotion_weight: number;
    tone: Tone | null;
}

export const IDLE_CUE: AvatarCue = { state: "idle", emotion: null, emotion_weight: 0, tone: null };

const isOneOf = <T extends string>(list: readonly T[], value: unknown): value is T => list.some(item => item === value);
const unit = (value: unknown): value is number => typeof value === "number" && Number.isFinite(value) && value >= 0 && value <= 1;
const record = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value);
// The most frames one cue carries, as the shell takes them.
export const MAX_FRAMES = 250;

const readTone = (value: unknown): Tone | null | undefined => {
    if (value === null || value === undefined) return null;
    if (!record(value)) return undefined;
    const { frame_ms: frameMs, level, pitch, brightness } = value;
    if (typeof frameMs !== "number" || !Number.isInteger(frameMs) || frameMs < 10 || frameMs > 200) return undefined;
    if (!Array.isArray(level) || !Array.isArray(pitch) || !Array.isArray(brightness)) return undefined;
    const frames = level.length;
    if (frames === 0 || frames > MAX_FRAMES || pitch.length !== frames || brightness.length !== frames) return undefined;
    if (!level.every(unit) || !brightness.every(unit)) return undefined;
    if (!pitch.every(hz => typeof hz === "number" && Number.isFinite(hz) && hz >= 0 && hz <= 2000)) return undefined;
    return { frame_ms: frameMs, level: [...level], pitch: [...pitch], brightness: [...brightness] };
};

// A cue as the core or the shell sent it, or null when it is not one. Only the fields the avatar
// reads are kept.
export const readCue = (value: unknown): AvatarCue | null => {
    if (!record(value)) return null;
    const { state, emotion, emotion_weight: weight } = value;
    if (!isOneOf(AVATAR_STATES, state)) return null;
    if (emotion !== null && emotion !== undefined && !isOneOf(EMOTIONS, emotion)) return null;
    if (!unit(weight ?? 0)) return null;
    const tone = readTone(value.tone);
    if (tone === undefined) return null;
    return { state, emotion: emotion ?? null, emotion_weight: emotion ? Number(weight ?? 0) : 0, tone };
};
