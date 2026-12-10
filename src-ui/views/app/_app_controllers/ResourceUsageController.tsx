import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useI18n } from "@useI18n";
import { sessionRegistry } from "@store";
import { useIsBackendReady } from "@logics_common";
import { useTrayCompanion, useVr } from "@logics_configs";
import { sendCommand } from "../../../logics/common/ipcClient.ts";
import { useResourceUsage } from "../../../logics/resources/useResourceUsage.ts";
import { companionResources, RESOURCE_POLL_HEXAGRAM_MS, RESOURCE_POLL_MS } from "../../../logics/resources/resourceUsage.ts";

// Whether this window's page is in sight: not minimized nor put away in the tray, as the webview
// says it. Outside a browser (the tests) it is.
const inSight = () => typeof document === "undefined" || document.visibilityState !== "hidden";

// What the app uses of the PC now (#1924) is read only while something shows it: every 2 s while
// the main window is in sight (the readout at the foot of its rail) or the VR panel is on (its
// window), every 5 s while only the hexagram is (the hexagram shows one figure, and its window is
// out only while the pointer is near). The core reads at most once every 1.5 s, whoever asks, and
// nothing while nobody does. While the hexagram is on, it is sent its figure and level each time
// they change.
export const ResourceUsageController = () => {
    const { t } = useI18n();
    const { currentIsBackendReady } = useIsBackendReady();
    const { currentIsEnabledOverlayVrPanel } = useVr();
    const { currentTrayCompanionHexagram } = useTrayCompanion();
    const { currentResourceUsage } = useResourceUsage();
    const [shown, setShown] = useState(inSight);
    useEffect(() => {
        if (typeof document === "undefined") return undefined;
        const page = document;
        const follow = () => setShown(inSight());
        page.addEventListener("visibilitychange", follow);
        return () => page.removeEventListener("visibilitychange", follow);
    }, []);
    const ready = currentIsBackendReady.data === true;
    const hexagram = currentTrayCompanionHexagram?.data === true;
    const every = shown || currentIsEnabledOverlayVrPanel.data === true ? RESOURCE_POLL_MS
        : hexagram ? RESOURCE_POLL_HEXAGRAM_MS : null;

    useEffect(() => {
        if (!ready || every === null) return undefined;
        const read = () => { if (!sessionRegistry.backend_stopped) void sendCommand("/get/data/resource_usage"); };
        read();
        const timer = setInterval(read, every);
        return () => clearInterval(timer);
    }, [ready, every]);

    // The hexagram's figure and level while it is on, and none once it is off: nothing is sent while
    // it has never been on (a browser has no shell to send to).
    const glance = hexagram ? companionResources(currentResourceUsage.data, t) : null;
    const key = JSON.stringify(glance);
    const sent = useRef(false);
    // biome-ignore lint/correctness/useExhaustiveDependencies: key says the figure or the level changed; glance is a new object on every render.
    useEffect(() => {
        if (glance === null && !sent.current) return;
        sent.current = glance !== null;
        invoke("companion_publish_resources", { resources: glance })
            .catch(error => console.error("What the app uses could not be sent to the hexagram", error));
    }, [key]);

    return null;
};
