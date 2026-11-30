import { getDefaultStore } from "jotai";
import { updateStore_LatestSoftwareVersionInfo, updateStore_SoftwareVersion, useStore_SoftwareVersion, useStore_LatestSoftwareVersionInfo } from "@store";
import { useStdoutToPython } from "@useStdoutToPython";
import { registerReceivers } from "../state/domainReceivers.ts";

// /run/software_update_info (docs/spec/external-interfaces.md): whether a newer version is out, and which.
export interface SoftwareUpdateInfo {
    is_update_available: boolean;
    new_version?: string | null;
}

// The version running and the newest one out, registered for the software version
// (domainReceivers.ts, #1326).
const versions = {
    updateSoftwareVersion: (version: string) => { updateStore_SoftwareVersion(version); },
    updateSoftwareVersionInfo: (payload: SoftwareUpdateInfo) => {
        updateStore_LatestSoftwareVersionInfo(prev => ({
            is_update_available: payload.is_update_available,
            new_version: payload.new_version || prev.data.new_version,
        }));
    },
};
registerReceivers(getDefaultStore(), "softwareVersion", {
    "/get/data/version": versions.updateSoftwareVersion,
    "/run/software_update_info": versions.updateSoftwareVersionInfo,
});

export const useSoftwareVersion = () => {
    const { asyncStdoutToPython } = useStdoutToPython();
    const { currentLatestSoftwareVersionInfo, updateLatestSoftwareVersionInfo } = useStore_LatestSoftwareVersionInfo();
    const { currentSoftwareVersion, updateSoftwareVersion, pendingSoftwareVersion } = useStore_SoftwareVersion();

    const getSoftwareVersion = () => {
        pendingSoftwareVersion();
        asyncStdoutToPython("/get/data/version");
    };

    const { updateSoftwareVersionInfo } = versions;

    return {
        currentSoftwareVersion,
        getSoftwareVersion,
        updateSoftwareVersion,

        updateSoftwareVersionInfo,
        currentLatestSoftwareVersionInfo,
        updateLatestSoftwareVersionInfo,
    };
};
