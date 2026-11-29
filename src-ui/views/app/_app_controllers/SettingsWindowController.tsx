import { useEffect, useRef } from "react";
import { useVolume } from "@logics_common";
import { useHotkeys, useOcrSharedWindow } from "@logics_configs";
import { useStore_IsHotkeysPageOpen, useStore_IsOpenedSettingsWindow } from "@store";
import {
    isSettingsWindowOpen,
    SETTINGS_HAND_OVER,
    SETTINGS_WINDOW_CHANGED,
    settingsHaveAWindow,
} from "../../../logics/common/settingsWindow.ts";
import { useTauriListener } from "../../../logics/common/useTauriListener.ts";
import { useLatestAsync } from "../../../logics/common/useLatestAsync.ts";

// The main window's side of the settings window (#1236). Nothing pauses while it is open (decided
// on 2026-11-26): the main window works as usual beside it, and a setting that needs a feature
// stopped stops it itself.
// - It hears the window open and close (settings-window-changed), and asks once when it starts
//   (a main window loaded again while the settings are open). The VR panel's settings follow it
//   (IsOpenedSettingsWindow).
// - The Hotkeys page asks for the hotkeys to wait while it is shown, as the keys pressed there are
//   being recorded (IsHotkeysPageOpen), and its Quick Chat button hands the opening here.
// - What the settings started ends with them: the volume checks stop, and a window the settings
//   shared with chat reading is read again (the main window ends the sharing with chat reading).
// In a browser the settings are a page in this one, and nothing here runs.
export const SettingsWindowController = () => {
    const { updateIsOpenedSettingsWindow } = useStore_IsOpenedSettingsWindow();
    const { updateIsHotkeysPageOpen } = useStore_IsHotkeysPageOpen();
    const { openQuickChat } = useHotkeys();
    const { refresh } = useOcrSharedWindow();
    const { currentMicThresholdCheckStatus, volumeCheckStop_Mic, currentSpeakerThresholdCheckStatus, volumeCheckStop_Speaker } = useVolume();
    const micCheck = currentMicThresholdCheckStatus.data === true, speakerCheck = currentSpeakerThresholdCheckStatus.data === true;
    const opened = (open: boolean) => {
        updateIsOpenedSettingsWindow(open);
        if (open) return;
        updateIsHotkeysPageOpen(false);
        if (micCheck) volumeCheckStop_Mic();
        if (speakerCheck) volumeCheckStop_Speaker();
        void refresh();
    };
    // The answer to the question asked at the start is taken with the state when it comes.
    const latest = useRef(opened);
    latest.current = opened;

    const windowed = settingsHaveAWindow();
    useTauriListener<unknown>(SETTINGS_WINDOW_CHANGED, ({ payload }) => opened(payload === true),
        { enabled: windowed, onError: error => console.error("The settings window cannot be followed", error) });
    useTauriListener<unknown>(SETTINGS_HAND_OVER, ({ payload }) => {
        if (payload === "open_quick_chat") void openQuickChat();
        else if (payload === "pause_hotkeys" || payload === "resume_hotkeys") updateIsHotkeysPageOpen(payload === "pause_hotkeys");
    }, { enabled: windowed, onError: error => console.error("The settings window cannot hand over", error) });
    const asking = useLatestAsync();
    useEffect(() => {
        if (!settingsHaveAWindow()) return;
        void asking.run(isSettingsWindowOpen, open => { if (open) latest.current(true); },
            error => console.error("Could not ask whether the settings window is open", error));
    }, [asking]);
    return null;
};
