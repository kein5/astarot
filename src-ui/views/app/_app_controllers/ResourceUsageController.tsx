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
// they change, and again until the shell takes them.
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
    // it has never been on (a browser has no shell to send to). A figure the shell did not take is
    // sent again every 2 s until it does or the figure changes: the shell keeps the last one it took,
    // and the hexagram shows that one, however long the readings stay as they are.
    const glance = hexagram ? companionResources(currentResourceUsage.data, t) : null;
    const key = JSON.stringify(glance);
    // The figure the shell holds, as its key: none until this page sends one.
    const held = useRef(JSON.stringify(null));
    // biome-ignore lint/correctness/useExhaustiveDependencies: key says the figure or the level changed; glance is a new object on every render.
    useEffect(() => {
        if (key === held.current) return undefined;
        let current = true, logged = false, timer: ReturnType<typeof setTimeout> | undefined;
        const send = () => {
            invoke("companion_publish_resources", { resources: glance }).then(() => { held.current = key; }, error => {
                // Once for each figure, not on every try.
                if (!logged) console.error("What the app uses could not be sent to the hexagram", error);
                logged = true;
                if (current) timer = setTimeout(send, RESOURCE_POLL_MS);
            });
        };
        send();
        return () => { current = false; clearTimeout(timer); };
    }, [key]);

    return null;
};
