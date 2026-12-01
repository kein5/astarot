import { useCallback, useRef } from "react";
import { getDefaultStore } from "jotai";
import { updateStore_SpeakerNames, useStore_SpeakerNames } from "@store";
import { sendCommand } from "./ipcClient.ts";
import { applySpeakerNames } from "./speakerNames.ts";
import type { SessionSpeakerNames, SpeakerNames } from "./speakerNames.ts";
import { registerReceivers } from "../state/domainReceivers.ts";

// The names of the voices of a realtime session (#447). The names change when the core accepts
// them (its answer to /set/data/speaker_names), so the log, the desktop captions and the VR large
// log show the same names. Registered for the speaker names (domainReceivers.ts, #1326).
export const speakerNameAnswers = {
    updateNames: (answer: unknown) => {
        updateStore_SpeakerNames(current => applySpeakerNames(current.data, answer));
    },
};
registerReceivers(getDefaultStore(), "speakerNames", { "/set/data/speaker_names": speakerNameAnswers.updateNames });

// For the log: the names of every session, and a way to name the voices of one row. The
// function stays the same between renders, so the memoised rows are not drawn again for it.
export const useSpeakerNaming = (): {
    speakerNames: SpeakerNames;
    nameSpeakers: (namespace: string, names: SessionSpeakerNames) => void;
} => {
    const { currentSpeakerNames } = useStore_SpeakerNames();
    const latest = useRef(currentSpeakerNames.data);
    latest.current = currentSpeakerNames.data;
    // The row's voices are merged into the names the session has: the core takes the whole set.
    const nameSpeakers = useCallback((namespace: string, names: SessionSpeakerNames) => {
        const current = latest.current;
        void sendCommand("/set/data/speaker_names", { namespace, names: { ...current[namespace], ...names } });
    }, []);
    return { speakerNames: currentSpeakerNames.data, nameSpeakers };
};
