import {
    updateStore_MicThresholdCheckStatus,
    updateStore_MicVolume,
    updateStore_SpeakerThresholdCheckStatus,
    updateStore_SpeakerVolume,
    useStore_MicThresholdCheckStatus,
    useStore_SpeakerThresholdCheckStatus,
} from "@store";

import { useStdoutToPython } from "@useStdoutToPython";
import { getDefaultStore } from "jotai";
import { registerReceivers } from "../state/domainReceivers.ts";

// A meter's level: the backend's number, or "0" when a check stops.
type MeterLevel = number | string;

// The meters' levels and whether each check runs, as the core sends them, registered for the
// volume (domainReceivers.ts, #1326). A new level is always confirmed ("ok"), as the meters'
// update (store.ts, updateMeterValue) leaves it.
const volume = {
    updateVolumeVariable_Mic: (payload: MeterLevel) => {
        updateStore_MicVolume(payload);
    },
    updateMicThresholdCheckStatus: (payload: boolean) => {
        updateStore_MicThresholdCheckStatus(payload);
        if (payload === false) updateStore_MicVolume("0");
    },
    updateVolumeVariable_Speaker: (payload: MeterLevel) => {
        updateStore_SpeakerVolume(payload);
    },
    updateSpeakerThresholdCheckStatus: (payload: boolean) => {
        updateStore_SpeakerThresholdCheckStatus(payload);
        if (payload === false) updateStore_SpeakerVolume("0");
    },
};
registerReceivers(getDefaultStore(), "volume", {
    "/run/check_mic_volume": volume.updateVolumeVariable_Mic,
    "/run/check_speaker_volume": volume.updateVolumeVariable_Speaker,
    "/set/enable/check_mic_threshold": volume.updateMicThresholdCheckStatus,
    "/set/disable/check_mic_threshold": volume.updateMicThresholdCheckStatus,
    "/set/enable/check_speaker_threshold": volume.updateSpeakerThresholdCheckStatus,
    "/set/disable/check_speaker_threshold": volume.updateSpeakerThresholdCheckStatus,
});

export const useVolume = () => {
    const { asyncStdoutToPython } = useStdoutToPython();
    const {
        currentMicThresholdCheckStatus,
        pendingMicThresholdCheckStatus,
    } = useStore_MicThresholdCheckStatus();
    const {
        currentSpeakerThresholdCheckStatus,
        pendingSpeakerThresholdCheckStatus,
    } = useStore_SpeakerThresholdCheckStatus();

    return {
        volumeCheckStart_Mic: () => {
            pendingMicThresholdCheckStatus();
            asyncStdoutToPython("/set/enable/check_mic_threshold");
        },
        volumeCheckStop_Mic: () => {
            pendingMicThresholdCheckStatus();
            asyncStdoutToPython("/set/disable/check_mic_threshold");
        },
        updateVolumeVariable_Mic: volume.updateVolumeVariable_Mic,
        currentMicThresholdCheckStatus: currentMicThresholdCheckStatus,
        updateMicThresholdCheckStatus: volume.updateMicThresholdCheckStatus,

        volumeCheckStart_Speaker: () => {
            updateStore_SpeakerVolume("0");
            pendingSpeakerThresholdCheckStatus();
            asyncStdoutToPython("/set/enable/check_speaker_threshold");
        },
        volumeCheckStop_Speaker: () => {
            pendingSpeakerThresholdCheckStatus();
            asyncStdoutToPython("/set/disable/check_speaker_threshold");
        },
        updateVolumeVariable_Speaker: volume.updateVolumeVariable_Speaker,
        currentSpeakerThresholdCheckStatus: currentSpeakerThresholdCheckStatus,
        updateSpeakerThresholdCheckStatus: volume.updateSpeakerThresholdCheckStatus,
    };
};
