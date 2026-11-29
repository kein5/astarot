import { TranscriptionConsentController } from "./_app_controllers/TranscriptionConsentController";
import { RecognitionFixController } from "./_app_controllers/RecognitionFixController";
import { OcrSetupController } from "./_app_controllers/OcrSetupController";
import { TranslationSetupController } from "./_app_controllers/TranslationSetupController";
import { TelemetryNoticeController } from "./_app_controllers/TelemetryNoticeController";
import { VirtualMicGuideController } from "./_app_controllers/VirtualMicGuideController";
import { FirstRunSetupController } from "./_app_controllers/FirstRunSetupController";
import { MainRuntimeControllers } from "./_app_controllers/MainRuntimeControllers";
import { settingsHaveAWindow } from "../../logics/common/settingsWindow.ts";
import { TalkAiIndicator } from "./others/talk_ai_indicator/TalkAiIndicator";
import { useRef } from "react";

import * as styles from "./App.css.ts";
import { WindowShell } from "./window_shell/WindowShell";

import { MainPage } from "./main_page/MainPage";
import { ConfigPage } from "./config_page/ConfigPage";

import {
    WindowTitleBar,
    UpdatingComponent,
    ModalController,
} from "./others";

import { useIsSoftwareUpdating, WindowGeometryController } from "@logics_common";
import { useBackendStartup } from "../../logics/common/useBackendStartup";
import { isStartupLocked } from "../../logics/common/startupPhase";
import { StartupFailedDialog } from "./others/startup/StartupFailedDialog";
import { StartupAnnouncer } from "./others/startup/StartupAnnouncer";

// The main window: the shell every window shares (WindowShell), what runs the app
// (MainRuntimeControllers) and what it shows (Contents). Its error screen ends the app: a broken
// main window is not put away in the tray.
export const App = () => {
    const { phase } = useBackendStartup();
    const locked = isStartupLocked(phase);

    return (
        <WindowShell closes="app">
            <MainRuntimeControllers locked={locked} />

            {/* The main page is drawn from the first frame. Until the engine is
                ready it is locked, with placeholders where its settings go. A new UI
                language draws the same pages in it: what is open, typed or focused stays (#904). */}
            <Contents locked={locked} />
            {phase === "starting" && <StartupAnnouncer />}
            {phase === "failed" && <StartupFailedDialog />}
        </WindowShell>
    );
};

// While locked, only the main page and the title bar are drawn: the settings
// page, dialogs and notices that act on the engine's settings wait for them,
// and the window geometry is not saved over the one the engine will restore.
const Contents = ({ locked }: { locked: boolean }) => {
    const { currentIsSoftwareUpdating } = useIsSoftwareUpdating();
    const mainPage = useRef<HTMLDivElement>(null);
    return (
        <>
            <WindowGeometryController saveGeometry={!locked} />

            <WindowTitleBar />
            {/* While Talk AI sends, a band over both pages says so and ends it (ADR-018). */}
            {!locked && currentIsSoftwareUpdating.data === false && <TalkAiIndicator />}
            {currentIsSoftwareUpdating.data === false
            ?
            <div className={styles.pages_wrapper}>
                {/* In the app the settings have a window of their own (#1236); in a browser they are a
                    page in this one, as before. */}
                {!locked && !settingsHaveAWindow() && <ConfigPage />}
                <MainPage focusFallback={mainPage} locked={locked} />
                {!locked && <>
                    <ModalController fallback={mainPage} />
                    <TranscriptionConsentController />
                    <RecognitionFixController />
                    <TranslationSetupController />
                    <OcrSetupController />
                    <TelemetryNoticeController />
                    <FirstRunSetupController />
                    <VirtualMicGuideController />
                </>}
            </div>
            :
            <UpdatingComponent />
            }
        </>
    );
};
