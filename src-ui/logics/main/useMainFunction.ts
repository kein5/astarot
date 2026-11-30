import { getDefaultStore } from "jotai";
import { windowContext, sessionRegistry } from "@store";
import type { AtomPayload, UpdateOptions } from "@store";

import {
    updateStore_ForegroundStatus,
    updateStore_OcrCaptureStatus,
    updateStore_TranscriptionReceiveStatus,
    updateStore_TranscriptionSendStatus,
    updateStore_TranslationStatus,
    useStore_TranslationStatus,
    useStore_TranscriptionSendStatus,
    useStore_TranscriptionReceiveStatus,
    useStore_OcrCaptureStatus,
    useStore_ForegroundStatus,
} from "@store";
import { useStdoutToPython } from "@useStdoutToPython";
import { registerReceivers } from "../state/domainReceivers.ts";

// Why a switch changes when it is not the user pressing it: settings pause the inputs while
// they are open and bring them back on leaving.
export interface SwitchIntent {
    reason: "settings_pause" | "settings_resume";
}

type UpdateSwitch = (payload: AtomPayload<boolean>, options?: UpdateOptions) => void;

// Each window sets windowContext.appWindow at its start, before anything can press a switch.
const windowOf = (appWindow: typeof windowContext.appWindow) => {
    if (!appWindow) throw new TypeError("This window's handle is not set");
    return appWindow;
};

// Whether each main switch is on, as the core answers its enable and disable, and the window kept
// on top, registered for the main switches (domainReceivers.ts, #1326).
const switches = {
    updateTranslationStatus: (enabled: boolean) => { updateStore_TranslationStatus(enabled); },
    updateTranscriptionSendStatus: (enabled: boolean) => { updateStore_TranscriptionSendStatus(enabled); },
    updateTranscriptionReceiveStatus: (enabled: boolean) => { updateStore_TranscriptionReceiveStatus(enabled); },
    updateOcrCaptureStatus: (enabled: boolean) => { updateStore_OcrCaptureStatus(enabled); },
    updateForegroundStatus: (enabled: boolean) => { updateStore_ForegroundStatus(enabled); },
    // The saved value from /run/initialization_complete: put the window back on top.
    restoreForeground: async (is_foreground_enabled: unknown) => {
        if (is_foreground_enabled !== true) {
            updateStore_ForegroundStatus(false);
            return;
        }
        try {
            await windowOf(windowContext.appWindow).setAlwaysOnTop(true);
            updateStore_ForegroundStatus(true);
        } catch (e) {
            updateStore_ForegroundStatus(false);
            console.error(e);
        }
    },
};
registerReceivers(getDefaultStore(), "mainFunction", {
    "/get/data/foreground": switches.restoreForeground,
    "/set/enable/foreground": switches.updateForegroundStatus,
    "/set/disable/foreground": switches.updateForegroundStatus,
    "/set/enable/translation": switches.updateTranslationStatus,
    "/set/disable/translation": switches.updateTranslationStatus,
    "/set/enable/transcription_send": switches.updateTranscriptionSendStatus,
    "/set/disable/transcription_send": switches.updateTranscriptionSendStatus,
    "/set/enable/transcription_receive": switches.updateTranscriptionReceiveStatus,
    "/set/disable/transcription_receive": switches.updateTranscriptionReceiveStatus,
    "/set/enable/ocr_capture": switches.updateOcrCaptureStatus,
    "/set/disable/ocr_capture": switches.updateOcrCaptureStatus,
});

export const useMainFunction = () => {
    const appWindow = windowContext.appWindow;

    const {
        currentTranslationStatus,
        updateTranslationStatus,
        pendingTranslationStatus,
    } = useStore_TranslationStatus();
    const {
        currentTranscriptionSendStatus,
        updateTranscriptionSendStatus,
        pendingTranscriptionSendStatus,
    } = useStore_TranscriptionSendStatus();
    const {
        currentTranscriptionReceiveStatus,
        updateTranscriptionReceiveStatus,
        pendingTranscriptionReceiveStatus,
    } = useStore_TranscriptionReceiveStatus();
    const {
        currentOcrCaptureStatus,
        updateOcrCaptureStatus,
        pendingOcrCaptureStatus,
    } = useStore_OcrCaptureStatus();
    const {
        currentForegroundStatus,
        updateForegroundStatus,
        pendingForegroundStatus,
    } = useStore_ForegroundStatus();

    const { asyncStdoutToPython } = useStdoutToPython();

    const windowToChange = () => windowOf(appWindow);

    const createTogglePair = (pendingFn: () => void, updateFn: UpdateSwitch, endpointName: string) => {
        // intent says why, when it is not the user pressing the switch: settings
        // pause the inputs while they are open ({ reason: "settings_pause" }) and
        // bring them back on leaving ({ reason: "settings_resume" }).
        const setFn = (to_enable: boolean, intent?: SwitchIntent) => {
            if (!windowContext.is_vr_panel && (!sessionRegistry.backend_subprocess || sessionRegistry.backend_stopped)) return;
            pendingFn();
            if (to_enable) {
                asyncStdoutToPython(`/set/enable/${endpointName}`, intent);
            } else {
                asyncStdoutToPython(`/set/disable/${endpointName}`, intent);
            }
        };
        const toggleFn = () => {
            if (!windowContext.is_vr_panel && (!sessionRegistry.backend_subprocess || sessionRegistry.backend_stopped)) return;
            // updater は data を返す必要がある(returnしないとdataがundefinedになる)。
            // またsetFn(バックエンドへの送信という副作用)はupdater内で呼ばず、
            // dataを変更せずstateのみpendingにしてから同期的に外側で呼び出す。
            const next: { enabled?: boolean } = {};
            updateFn(prev_state => {
                if (prev_state.state === "ok") {
                    next.enabled = !prev_state.data;
                }
                return prev_state.data;
            }, { set_state: "pending" });
            if (next.enabled !== undefined) {
                setFn(next.enabled);
            }
        };
        return { setFn, toggleFn };
    };

    const { setFn: setTranslation, toggleFn: toggleTranslation } = createTogglePair(
        pendingTranslationStatus, updateTranslationStatus, "translation"
    );
    const { setFn: setTranscriptionSend, toggleFn: toggleTranscriptionSend } = createTogglePair(
        pendingTranscriptionSendStatus, updateTranscriptionSendStatus, "transcription_send"
    );
    const { setFn: setTranscriptionReceive, toggleFn: toggleTranscriptionReceive } = createTogglePair(
        pendingTranscriptionReceiveStatus, updateTranscriptionReceiveStatus, "transcription_receive"
    );
    const { setFn: setOcrCapture, toggleFn: toggleOcrCapture } = createTogglePair(
        pendingOcrCaptureStatus, updateOcrCaptureStatus, "ocr_capture"
    );


    const toggleForeground = async () => {
        if (currentForegroundStatus.state === "pending") return;
        pendingForegroundStatus();
        const is_foreground_enabled = !currentForegroundStatus.data;
        try {
            await windowToChange().setAlwaysOnTop(is_foreground_enabled);
            updateForegroundStatus(is_foreground_enabled);
            // The window is already changed; the sidecar only remembers it for the next start.
            asyncStdoutToPython(is_foreground_enabled ? "/set/enable/foreground" : "/set/disable/foreground");
        } catch (e) {
            updateForegroundStatus(currentForegroundStatus.data);
            console.error(e);
        }
    };

    const { restoreForeground } = switches;

    return {
        currentTranslationStatus,
        toggleTranslation,
        updateTranslationStatus,
        setTranslation,
        pendingTranslationStatus, // Exception.(It shouldn't be used in other function, normally.)

        currentTranscriptionSendStatus,
        toggleTranscriptionSend,
        updateTranscriptionSendStatus,
        setTranscriptionSend,
        pendingTranscriptionSendStatus, // Exception.(It shouldn't be used in other function, normally.)

        currentTranscriptionReceiveStatus,
        toggleTranscriptionReceive,
        updateTranscriptionReceiveStatus,
        setTranscriptionReceive,
        pendingTranscriptionReceiveStatus, // Exception.(It shouldn't be used in other function, normally.)

        currentOcrCaptureStatus,
        toggleOcrCapture,
        updateOcrCaptureStatus,
        setOcrCapture,
        pendingOcrCaptureStatus, // Exception.(It shouldn't be used in other function, normally.)

        currentForegroundStatus,
        toggleForeground,
        restoreForeground,
        updateForegroundStatus,

    };
};
