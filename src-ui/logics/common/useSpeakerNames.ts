import { useCallback, useRef } from "react";
import { getDefaultStore } from "jotai";
import i18next from "i18next";
import { updateStore_SpeakerNames, useStore_SpeakerNames } from "@store";
import { requestCommand } from "./ipcClient.ts";
import { notices } from "./useNotificationStatus.ts";
import { SAYS_REFUSAL, refusalOf } from "../errors/featureRefusal.ts";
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

// Names the voices of a session. A name the core refused leaves the names as they were, and the
// editor is closed: a notice says why (errors/featureRefusal.ts).
const nameSession = async (namespace: string, names: SessionSpeakerNames) => {
    if (refusalOf(await requestCommand("/set/data/speaker_names", { namespace, names }, SAYS_REFUSAL)))
        notices.error(i18next.t("main_page.message_log.speaker_names_failed"), { category_id: "speaker_names" });
};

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
        void nameSession(namespace, { ...current[namespace], ...names });
    }, []);
    return { speakerNames: currentSpeakerNames.data, nameSpeakers };
};
