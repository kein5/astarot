import { createDomainStore } from "../state/createDomainStore.ts";
import { IDLE_CUE, readCue } from "./cues.ts";
import type { AvatarCue } from "./cues.ts";

// The cues of the AI's avatar (#977): the core sends one on /run/talk_ai_avatar whenever what the
// avatar shows changes, while the avatar is on (native/core/src/controller/talk_ai/avatar_cues.rs).
// The main window keeps the last one, numbered, and AvatarOverlayController hands each to the
// avatar's window. A cue of another shape is dropped.
export interface TalkAiAvatarState {
    cue: AvatarCue;
    // Counts the cues taken, so the same cue twice is handed over twice.
    count: number;
}

export const talkAiAvatar = createDomainStore<TalkAiAvatarState>("talkAiAvatar", { cue: IDLE_CUE, count: 0 });

const updateCue = (value: unknown) => {
    const cue = readCue(value);
    if (!cue) return;
    talkAiAvatar.set("cue", cue);
    talkAiAvatar.set("count", count => count + 1);
};
// The engine stopped, and the conversation with it.
const backendStopped = () => talkAiAvatar.set("cue", IDLE_CUE);

talkAiAvatar.receive({ "/run/talk_ai_avatar": updateCue });
talkAiAvatar.lifecycle({ backendStopped });

export const useTalkAiAvatar = () => ({ cue: talkAiAvatar.useValue("cue"), count: talkAiAvatar.useValue("count"), updateCue, backendStopped });
