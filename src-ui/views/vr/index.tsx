// VRオーバーレイに映すための画面 (Tauriの "vr_panel" ウィンドウ)。
// sidecarは起動しない。状態はメインウィンドウから同期され (VrPanelSyncController)、
// バックエンドへの送信はメインウィンドウ経由で行う (src-ui/logics/common/ipcClient.ts)。
import { StrictMode } from "react";
import ReactDOM from "react-dom/client";
import "@root/locales/config.ts";
import "../app/_index_css/root.css";

import { windowContext } from "@store";

windowContext.is_vr_panel = true;

import { VrApp } from "./VrApp";
import { startWithSavedTheme } from "../../logics/theme/startWithSavedTheme.ts";

// The saved theme from the first paint (#1259): in place before the first render.
startWithSavedTheme();

const root = document.getElementById("root");
if (root) {
    ReactDOM.createRoot(root).render(
        <StrictMode>
            <VrApp />
        </StrictMode>,
    );
}
