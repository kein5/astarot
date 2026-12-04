import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getDefaultStore } from "jotai";
import type { Atom } from "jotai";

import { dynamicStoreAtoms, useStore_IsOpenedSettingsWindow } from "@store";
import { sendCommand } from "../../../logics/common/ipcClient.ts";
import { useIsOpenedConfigPage, useIsSoftwareUpdating, useNotificationStatus } from "@logics_common";
import { useI18n } from "@useI18n";
import { useVr } from "@logics_configs";
import { SETTINGS_ARRAY } from "../../../logics/configs/config_page_setter/ui_config_setter";
import { encodeLogUpdate, encodeOrdered, isRelayAllowed, vrPanelStateNames } from "../../../logics/common/vrPanelWire";
import type { LogUpdateValue, SentLog } from "../../../logics/common/vrPanelWire";
import { isLanguageMutation, rejectLanguageMutation } from "../../../logics/main/languageMutations";
import { failureRun, windowFailureKey } from "../../../logics/common/windowFailures.ts";
import type { FailureRun } from "../../../logics/common/windowFailures.ts";
import { vrCustomTranslationModelNamesAtom } from "../../../logics/translation/translationCatalogState.ts";
import { vrPanelRequest } from "../../../logics/ipc/codecs/index.ts";
import { useOpenSettings } from "../../../logics/common/useOpenSettings.ts";
import { closeSettingsWindow, settingsHaveAWindow } from "../../../logics/common/settingsWindow.ts";
import { runVrVoiceAction } from "../../../logics/voice/useVoiceControls.ts";
import { runVrRouteAction } from "../../../logics/routes/useRouteControls.ts";
import { useTauriListener } from "../../../logics/common/useTauriListener.ts";

// VRパネル (vr_panel ウィンドウ) にこのウィンドウの状態を写す。
// - VRパネルが読むatomの値だけを一方向に同期する (vrPanelWire.vrPanelStateNames。SEC-03)。
//   VRパネルが開いたチャンネルへ送り、ほかのウィンドウには届かない (src-tauri/src/vr_panel_state.rs)
// - VRパネルからのバックエンド送信を代わりに行う。設定画面を開いている間は
//   メイン機能を一時停止しているため (ConfigPageCloseTriggerController)、拒否する
// - VRのVR設定ウィンドウを開いている間は、デスクトップで設定画面を開いたのと同じ扱いにする
//   (メイン機能を止め、閉じたら戻す)。このときだけ設定画面中でもVRからの送信を通す
//   (VR側は設定ウィンドウ以外を操作できないようにしている)
const jotai = getDefaultStore();

const WINDOW_REQUEST_PATHS = [
    "/run/vr_panel_windows",
    "/run/vr_panel_recall_log",
    "/set/data/overlay_vr_panel_anchor",
    "/set/enable/overlay_vr_panel_locked",
    "/set/disable/overlay_vr_panel_locked",
    "/set/data/overlay_vr_panel_opacity",
    "/set/data/overlay_vr_panel_font_size",
    "/run/vr_panel_layout_rendered",
    "/run/vr_panel_tooltip",
];

// An atom of the registry with its name without "Atom_".
type NamedAtom = readonly [string, Atom<unknown>];

let allowedNames: Set<string> | null = null;
// The registry's atoms, each under its "Atom_" name.
const atomEntries = (): NamedAtom[] => {
    allowedNames ??= vrPanelStateNames(SETTINGS_ARRAY);
    const allowed = allowedNames;
    return Object.entries(dynamicStoreAtoms)
        .map(([key, atom]): NamedAtom => [key.slice("Atom_".length), atom])
        .filter(([name]) => allowed.has(name))
        .map(([name, atom]): NamedAtom => [name, name === "VrCustomTranslationModelNames" ? vrCustomTranslationModelNamesAtom : atom]);
};

// The conversation log's atom holds { state, data: rows }.
const isLogState = (value: unknown): value is LogUpdateValue<unknown> =>
    typeof value === "object" && value !== null && "data" in value && Array.isArray(value.data);

// VRパネルへ最後に送った会話ログ。会話ログだけは、これとの差分を送る (vrPanelWire.encodeLogUpdate)
let sentLog: SentLog<unknown> | null = null;

// 変化したatomは値を丸ごと送る。full は会話ログも全件を送る (VRパネルが起動したときなど)
const emitState = (entries: readonly NamedAtom[], full = false) => {
    const payload: Record<string, unknown> = {};
    for (const [name, atom] of entries) {
        const value = jotai.get(atom);
        if (name === "MessageLogs" && isLogState(value)) {
            const update = encodeLogUpdate(sentLog, value, full);
            sentLog = update.sent;
            payload[name] = update.message;
            continue;
        }
        try {
            JSON.stringify(value);
            payload[name] = encodeOrdered(value); // emit でキーが辞書順になるので、並びを保つ形で送る
        } catch {
            // DOM参照など、ウィンドウをまたいで送れない値は同期しない
        }
    }
    invoke("vr_panel_state_push", { payload }).then(delivered => {
        // No panel received it: the next log update goes in full, not as a difference.
        if (delivered === false) sentLog = null;
    }).catch(console.error);
};

export const VrPanelSyncController = () => {
    const { currentIsOpenedConfigPage, setIsOpenedConfigPage } = useIsOpenedConfigPage();
    const { currentIsSoftwareUpdating } = useIsSoftwareUpdating();
    // The settings window (#1236): nothing pauses while it is open, but the VR panel's settings
    // follow it, as they followed the settings page.
    const { currentIsOpenedSettingsWindow } = useStore_IsOpenedSettingsWindow();
    // In the app the desktop's settings are a window (#1236): VR opens it without taking the focus,
    // and closes it again when VR opened it.
    const openSettings = useOpenSettings();
    const { currentIsEnabledOverlayVrPanel } = useVr();
    const { t } = useI18n();
    const { showNotification_Error } = useNotificationStatus();
    const openFailures = useRef<FailureRun | null>(null);
    // Made once; every render reads the same run of failures.
    openFailures.current ??= failureRun();
    const openFailure = openFailures.current;

    // VR画面のウィンドウは VR UI が ON の間だけ作る (OFF の間も動かしておくと、使わない人にも負荷がかかる)。
    // 作られた VR画面は vr-panel-ready を送ってくるので、状態はそのときに送る
    const is_vr_panel_enabled = currentIsEnabledOverlayVrPanel.data === true;
    useEffect(() => {
        invoke("set_vr_panel_window", { open: is_vr_panel_enabled }).then(() => openFailure.succeeded(), error => {
            console.error("VR panel window could not be changed", error);
            // Turning the panel off needs no notice; a panel that cannot be opened does (#397).
            if (is_vr_panel_enabled) openFailure.failed(() => showNotification_Error(
                t(windowFailureKey("vr_panel", "open", error)), { category_id: "vr_panel_open_failed" }));
        });
    }, [is_vr_panel_enabled]);
    // The settings page is open: the main features pause, and the VR panel's requests wait.
    const configPageOpen = currentIsOpenedConfigPage.data === true;
    // The desktop shows the settings, as a page or as a window.
    const settingsShown = configPageOpen || currentIsOpenedSettingsWindow.data === true;
    // VRのVR設定ウィンドウを開いているか (開いている間はVRからの送信を通す)
    const isVrSettingsOpenRef = useRef(false);
    // 設定画面を開いたのがVRか (VR設定ウィンドウを閉じたとき、設定画面も閉じてよいか)
    const isOpenedByVrRef = useRef(false);

    // デスクトップ側で設定画面が閉じられたら、VRの扱いも終わる (VR側は設定ウィンドウを閉じる)
    useEffect(() => {
        if (!settingsShown) {
            isVrSettingsOpenRef.current = false;
            isOpenedByVrRef.current = false;
        }
    }, [settingsShown]);

    // VR UI がOFFの間は、全atomの同期も VR画面からの要求の受付もしない (VR画面のウィンドウが無いのに、
    // 状態が変わるたびに直列化して送ることになるため)。ONになったら全状態を送る
    useEffect(() => {
        if (!is_vr_panel_enabled) return undefined;
        const entries = atomEntries();
        const unsubscribes = entries.map(([name, atom]) =>
            jotai.sub(atom, () => emitState([[name, atom]]))
        );
        // VRパネルが先に起動していた場合に備えて、こちらからも一度送る
        emitState(entries, true);

        return () => {
            isVrSettingsOpenRef.current = false;
            isOpenedByVrRef.current = false;
            unsubscribes.forEach(unsubscribe => { unsubscribe(); });
        };
    }, [is_vr_panel_enabled]);
    // The VR panel's events are heard only while it is on, by the latest render's handlers.
    const listening = { enabled: is_vr_panel_enabled };
    useTauriListener("vr-panel-ready", () => emitState(atomEntries(), true), listening);
    // A backend request that the VR panel asks this window to send (ipcClient.ts in the VR panel's
    // window), taken only in its shape (logics/ipc/codecs/vrPanel.ts); its path is checked against
    // the relay list before anything is sent, and its value is the core's to check.
    useTauriListener<unknown>("vr-panel-stdout", ({ payload }) => {
        const request = vrPanelRequest.decode(payload);
        if (!request.ok) {
            console.warn("[vr-panel] a request of another shape from the VR panel was not sent:", request.error);
            return;
        }
        const { path, value, languageRequest } = request.value;
        if (!isRelayAllowed(path)) {
            console.warn("[vr-panel] blocked request from the VR panel:", path);
            rejectLanguageMutation(languageRequest, "blocked");
            return;
        }
        // ウィンドウの開閉・呼び戻しと、ログの操作バー (固定先・ロック・不透明度) はメイン機能と関係ないので、
        // 設定画面を開いている間も通す
        const is_window_request = WINDOW_REQUEST_PATHS.includes(path);
        const is_allowed = is_window_request || isVrSettingsOpenRef.current === true;
        if (configPageOpen && !is_allowed) {
            rejectLanguageMutation(languageRequest, "config-open");
            // VRパネル側で pending にした表示を元に戻すため、状態を送り直す
            emitState(atomEntries());
            return;
        }
        sendCommand(path, value, { origin: "vr_panel", language: languageRequest }).then(sent => {
            if (sent === false && isLanguageMutation(path)) emitState(atomEntries());
        }).catch(console.error);
    }, listening);
    useTauriListener("vr-panel-config-page", ({ payload: is_opened }) => {
        if (is_opened === true) {
            isVrSettingsOpenRef.current = true;
            // デスクトップが先に開いていたら、VR側を閉じてもデスクトップの設定画面は閉じない
            if (!settingsShown) isOpenedByVrRef.current = true;
            openSettings({}, { focus: false });
            return;
        }
        isVrSettingsOpenRef.current = false;
        // VRが開いたときだけ閉じる (VRの起動時などに届く false でデスクトップの設定画面を閉じない)
        if (isOpenedByVrRef.current === true) {
            isOpenedByVrRef.current = false;
            if (settingsHaveAWindow()) closeSettingsWindow().catch(console.error);
            else setIsOpenedConfigPage(false);
        }
    }, listening);
    // The launcher's text to speech switch and stop (#1314, V-4) press the main window's own, with
    // today's state and the same checks and notices. The switch waits while the settings page
    // pauses the main features, as the launcher's other switches do; the stop always works.
    useTauriListener<unknown>("vr-panel-voice", ({ payload }) => {
        if (payload === "toggle_tts" && configPageOpen) return;
        runVrVoiceAction(payload);
    }, listening);
    // The route window's presses (#1077) turn the main window's own switches and settings, with the
    // same checks and notices. While the settings page pauses the main features, and while the app
    // updates itself (the routes' state is not followed then, MainRuntimeControllers), only "stop
    // all" is taken; the panel is sent its state again, so that nothing stays drawn as pressed.
    const updating = currentIsSoftwareUpdating.data === true;
    useTauriListener<unknown>("vr-panel-route", ({ payload }) => {
        if (!runVrRouteAction(payload, configPageOpen || updating)) emitState(atomEntries());
    }, listening);

    return null;
};
