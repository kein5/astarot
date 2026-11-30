// The settings window (#1236): the settings pages in a window of their own, beside the main
// window. It starts no backend: it shows what the core of the main window's run holds
// (SettingsWindowApp, settingsView.ts).
import React from "react";
import ReactDOM from "react-dom/client";
import "@root/locales/config.ts";
import "../app/_index_css/root.css";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { windowContext } from "@store";

windowContext.appWindow = getCurrentWindow();

import { SettingsWindowApp } from "./SettingsWindowApp";
import { startWithSavedTheme } from "../../logics/theme/startWithSavedTheme.ts";

// The saved theme from the first paint (#1259): in place before the first render.
startWithSavedTheme();

const root = document.getElementById("root");
if (root) {
    ReactDOM.createRoot(root).render(
        <React.StrictMode>
            <SettingsWindowApp />
        </React.StrictMode>,
    );
}
