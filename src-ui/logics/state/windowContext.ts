import type { Window as AppWindow } from "@tauri-apps/api/window";

// Which window this is, and what only that window does (#1331). Each window's entry point sets
// them (views/app/index.tsx, views/vr/index.tsx, views/settings_window/index.tsx).
export interface WindowContext {
    appWindow?: AppWindow;
    // The VR panel's window, which hands its requests to the main window (vrPanelSend.ts).
    is_vr_panel?: boolean;
    // Set by CompanionController: closing the main window puts it away in the tray.
    companion_hide?: () => Promise<void>;
}

export const windowContext: WindowContext = {};
