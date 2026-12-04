import { emit } from "@tauri-apps/api/event";
import { getDefaultStore } from "jotai";
import { useStore_VrPanelLogOutOfView, useStore_VrPanelLauncherIntro, updateStore_VrPanelLogOutOfView, updateStore_VrPanelLauncherIntro } from "@store";
import { registerReceivers } from "../state/domainReceivers.ts";

// /run/vr_panel_pointer (docs/spec/ipc-protocol.md): where the laser points on the VR panel.
export interface VrPanelPointer {
    x: number;
    y: number;
}

// The answers of the VR panel the core sends on its own, registered for each (domainReceivers.ts, #1326).
const vrPanel = {
    // バックエンドから届く VR UI 上のポインタ位置 ({x, y} または null) を VR ウィンドウへ転送する。
    // VR ウィンドウはバックエンドと直接つながっていないため、メインウィンドウが中継する。
    forwardVrPanelPointer: (payload: VrPanelPointer | null | undefined) => {
        emit("vr-panel-pointer", payload ?? null);
    },
    updateVrPanelLogOutOfView: (outOfView: boolean) => { updateStore_VrPanelLogOutOfView(outOfView); },
    updateVrPanelLauncherIntro: (intro: "idle" | "pending" | "playing") => { updateStore_VrPanelLauncherIntro(intro); },
};
registerReceivers(getDefaultStore(), "vrPanelPointer", { "/run/vr_panel_pointer": vrPanel.forwardVrPanelPointer });
registerReceivers(getDefaultStore(), "vrPanelLogOutOfView", { "/run/vr_panel_log_out_of_view": vrPanel.updateVrPanelLogOutOfView });
registerReceivers(getDefaultStore(), "vrPanelLauncherIntro", { "/run/vr_panel_launcher_intro": vrPanel.updateVrPanelLauncherIntro });

export const useVrPanelPointer = () => ({ forwardVrPanelPointer: vrPanel.forwardVrPanelPointer });

// ログウィンドウが視線から外れているか (バックエンドが変わったときだけ送る)。atom なので VR ウィンドウへも同期される
export const useVrPanelLogOutOfView = () => {
    const { currentVrPanelLogOutOfView, updateVrPanelLogOutOfView } = useStore_VrPanelLogOutOfView();
    return { currentVrPanelLogOutOfView, updateVrPanelLogOutOfView };
};

// ランチャーの起動演出の状態 ("idle" / "pending" / "playing")。バックエンドが変わったときだけ送る
export const useVrPanelLauncherIntro = () => {
    const { currentVrPanelLauncherIntro, updateVrPanelLauncherIntro } = useStore_VrPanelLauncherIntro();
    return { currentVrPanelLauncherIntro, updateVrPanelLauncherIntro };
};
