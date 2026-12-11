import { useIsSoftwareUpdating, WindowCloseController } from "@logics_common";

import { StartPythonController } from "./StartPythonController";
import { GlobalHotKeyController } from "./GlobalHotKeyController";
import { QuickChatController } from "./QuickChatController";
import { SavedPhrasesController } from "./SavedPhrasesController";
import { AvatarParametersController } from "./AvatarParametersController";
import { CaptionOverlayController } from "./CaptionOverlayController";
import { AvatarOverlayController } from "./AvatarOverlayController";
import { CompanionController } from "./CompanionController";
import { IoFlowController } from "./IoFlowController";
import { ResourceUsageController } from "./ResourceUsageController";
import { ConfigPageCloseTriggerController } from "./ConfigPageCloseTriggerController";
import { VrPanelSyncController } from "./VrPanelSyncController";
import { OcrSharedWindowController } from "./OcrSharedWindowController";
import { SettingsWindowController } from "./SettingsWindowController";
import { AppUpdateController } from "./AppUpdateController";
import { TalkAiController } from "./TalkAiController";
import { MicCaptureWaitController } from "./MicCaptureWaitController";
import { VrVoiceControlsController } from "./VrVoiceControlsController";
import { VrRoutesController } from "./VrRoutesController";
import { VoiceSwitchNoticesController } from "./VoiceSwitchNoticesController";

// What runs the app, and only in the main window (#1335), apart from the shell every window shares
// (WindowShell) and from what the window shows. None of it draws anything:
// - from the first frame: the engine's process, the window's close, the hotkeys and the saved
//   phrases they send, the other windows
//   (Quick Chat, the captions, the AI's avatar, the tray companion, the VR panel, the settings window), the input
//   and output flow, the pause while the settings page is open, the window shared with chat
//   reading, the update check, the notices of the text to speech and voice changer switches,
//   which a hotkey or the tray may press while the pages are not drawn (#1329), and what the app
//   uses of the PC, which the VR panel and the hexagram show as well (#1924);
// - once the engine has sent its settings (locked false): Talk AI's status;
// - and while the pages are shown, not while the app updates itself: what follows the main
//   switches (the microphone waiting to open, the VR panel's text to speech and stop, and its
//   route switches, #1077), as it did
//   when it was drawn with the pages. Why a switch cannot be turned on is the core's answer
//   (main/useSwitchBlocks.ts, #1333), taken with the core's other answers.
export const MainRuntimeControllers = ({ locked }: { locked: boolean }) => {
    const { currentIsSoftwareUpdating } = useIsSoftwareUpdating();
    const pagesShown = currentIsSoftwareUpdating.data === false;
    return (
        <>
            <StartPythonController />
            <WindowCloseController />
            <GlobalHotKeyController />
            <QuickChatController />
            <SavedPhrasesController />
            <AvatarParametersController />
            <CaptionOverlayController />
            <AvatarOverlayController />
            <CompanionController />
            <IoFlowController />
            <ResourceUsageController />
            <ConfigPageCloseTriggerController />
            <VrPanelSyncController />
            <OcrSharedWindowController />
            <SettingsWindowController />
            <AppUpdateController />
            <VoiceSwitchNoticesController />
            {!locked && <TalkAiController />}
            {!locked && pagesShown && <>
                <MicCaptureWaitController />
                <VrVoiceControlsController />
                <VrRoutesController />
            </>}
        </>
    );
};
