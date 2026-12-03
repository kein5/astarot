import { createDomainStore } from "../state/createDomainStore.ts";
import { IDLE_CUE, readCue } from "./cues.ts";
import type { AvatarCue } from "./cues.ts";

// The cues of the AI's avatar (#977): the core sends one on /run/talk_ai_avatar whenever what the
// avatar shows changes, while the avatar is on (native/core/src/controller/talk_ai/avatar_cues.rs).
// The main window keeps the recent ones, numbered in the order they came, and
// AvatarOverlayController hands each to the avatar's window: a long piece of audio comes as several
// cues in a row, which may all arrive before the window draws again. A cue of another shape is dropped.
export interface NumberedCue {
    number: number;
    cue: AvatarCue;
    // The conversation it is of (the core's session_id), or null when it did not say.
    session: number | null;
}

export interface TalkAiAvatarState {
    // The recent cues, oldest first; the last is what the avatar shows now.
    recent: NumberedCue[];
    // The number of the last cue taken.
    count: number;
}

// More than this many cues between two draws of the main window: the oldest are let go.
export const RECENT_CUES = 64;

export const talkAiAvatar = createDomainStore<TalkAiAvatarState>("talkAiAvatar", { recent: [], count: 0 });

const sessionOf = (value: unknown): number | null => {
    const session = typeof value === "object" && value !== null && "session_id" in value ? value.session_id : null;
    return typeof session === "number" && Number.isInteger(session) ? session : null;
};

const updateCue = (value: unknown) => {
    const cue = readCue(value);
    if (!cue) return;
    const number = talkAiAvatar.get("count") + 1;
    talkAiAvatar.set("recent", recent => [...recent, { number, cue, session: sessionOf(value) }].slice(-RECENT_CUES));
    talkAiAvatar.set("count", number);
};
// The engine stopped, and the conversation with it.
const backendStopped = () => talkAiAvatar.set("recent", [{ number: talkAiAvatar.get("count"), cue: IDLE_CUE, session: null }]);

talkAiAvatar.receive({ "/run/talk_ai_avatar": updateCue });
talkAiAvatar.lifecycle({ backendStopped });

export const useTalkAiAvatar = () => ({ recent: talkAiAvatar.useValue("recent"), count: talkAiAvatar.useValue("count"), updateCue, backendStopped });
