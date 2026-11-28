import type { ReactNode } from "react";

import {
    KeyEventController,
    UiLanguageController,
    UiSizeController,
    FontFamilyController,
    ThemeController,
    TransparencyController,
    CornerRadiusController,
} from "../_app_controllers";
import { SnackbarController, AppErrorBoundary } from "../others";
import type { ErrorScreenCloses } from "../others/error_boundary/AppErrorBoundary";
import * as styles from "./WindowShell.css.ts";

// What every desktop window of the app shares around its own contents (#1335): the main window
// (App) and the settings window (SettingsWindowApp). It draws nothing of its own but the
// notices: the keys a page must not take, the UI language, size, font, theme, transparency and
// corners, all of them read from the settings, and the error screen, whose close button closes
// what the window says (closes). What runs the app stays with the window that runs it.
// Both windows take the saved UI language from the engine (waitForEngine).
export const WindowShell = ({ closes, children }: { closes: ErrorScreenCloses; children?: ReactNode }) => (
    <div className={styles.container}>
        <AppErrorBoundary closes={closes}>
            <KeyEventController />
            <UiLanguageController waitForEngine />
            <UiSizeController />
            <FontFamilyController />
            <ThemeController />
            <TransparencyController />
            <CornerRadiusController />
            {children}
            <SnackbarController />
        </AppErrorBoundary>
    </div>
);
