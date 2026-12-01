import { getDefaultStore } from "jotai";
import { windowContext } from "@store";
import { updateStore_MessageInputBoxRatio, useStore_MessageInputBoxRatio } from "@store";
import { sendCommand } from "../common/ipcClient.ts";
import { clampMinMax } from "@utils";
import { registerReceivers } from "../state/domainReceivers.ts";

// The composer's share of the main window, as the core keeps it, registered for the ratio
// (domainReceivers.ts, #1326).
const ratio = {
    updateMessageInputBoxRatio: (value: number) => { updateStore_MessageInputBoxRatio(value); },
};
registerReceivers(getDefaultStore(), "messageInputBoxRatio", {
    "/get/data/message_box_ratio": ratio.updateMessageInputBoxRatio,
    "/set/data/message_box_ratio": ratio.updateMessageInputBoxRatio,
});

export const useMessageInputBoxRatio = () => {
    const appWindow = windowContext.appWindow;

    const { currentMessageInputBoxRatio, updateMessageInputBoxRatio } = useStore_MessageInputBoxRatio();

    const asyncSetMessageInputBoxRatio = async (ratio: number) => {
        // The main window sets windowContext.appWindow at its start, before the box can be resized.
        if (!appWindow) throw new TypeError("This window's handle is not set");
        // A window that cannot say whether it is minimized (it is closing) is logged and not saved,
        // as one that is: the caller does not wait for the save.
        let minimized: boolean;
        try {
            minimized = await appWindow.isMinimized();
        } catch (err) {
            console.error("Error getting whether the window is minimized:", err);
            return;
        }
        if (minimized === true) return; // don't save while the window is minimized.
        const parsed = parseFloat(ratio.toFixed(2));
        const valid_ratio = clampMinMax(parsed, 1, 99);
        void sendCommand("/set/data/message_box_ratio", valid_ratio);
    };

    return {
        currentMessageInputBoxRatio,
        updateMessageInputBoxRatio,
        asyncSetMessageInputBoxRatio,
    };
};
