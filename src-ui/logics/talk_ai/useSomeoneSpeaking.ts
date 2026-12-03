import { atom, useAtomValue } from "jotai";
import { Atom_MessageLogs } from "@store";
import { someoneSpeaking } from "./talkAiProxy.ts";

// Whether someone around is speaking now, for the proxy transcript's bubble of three dots (#1564,
// decided on 2026-12-03): a caption of the listening recognition is still being written. Derived,
// so the transcript is drawn again only when this changes, not at every caption.
const SOMEONE_SPEAKING = atom(get => someoneSpeaking(get(Atom_MessageLogs).data));

export const useSomeoneSpeaking = (): boolean => useAtomValue(SOMEONE_SPEAKING);
