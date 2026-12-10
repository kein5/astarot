import { useEffect, useRef } from "react";
import { getDefaultStore } from "jotai";
import { windowContext, uiRefs, sessionRegistry, useStore_Hotkeys, updateStore_Hotkeys, Atom_IsOpenedConfigPage, Atom_IsHotkeysPageOpen, Atom_IsBackendReady, Atom_IsSoftwareUpdating, Atom_Hotkeys, Atom_SwitchBlocks, Atom_SwitchStates } from "@store";
import { AWAIT_ANSWER, lineOf, requestCommand, sendCommand } from "../../../common/ipcClient.ts";
import { useNotificationStatus } from "@logics_common";
import { useMainFunction } from "@logics_main";
import { register, unregister, unregisterAll } from "@tauri-apps/plugin-global-shortcut";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { UnlistenFn } from "@tauri-apps/api/event";
import type { Window as AppWindow } from "@tauri-apps/api/window";
import type { TFunction } from "i18next";
import { useI18n } from "@useI18n";
import { rvcSwitchAtom, ttsSwitchAtom, voiceControls } from "../../../voice/useVoiceControls.ts";
import { talkAiActions } from "../../../talk_ai/talkAiActions.ts";
import { isSavedPhraseId, savedPhraseActions, savedPhraseNumber } from "../../../savedPhrases/savedPhrases.ts";
import { useExperimentalFeature } from "../../useExperimentalFeature.ts";
import type { Hotkeys } from "@store";
import { registerReceivers } from "../../../state/domainReceivers.ts";
import { featureHotkeyLabel, featureOfHotkey } from "../../../catalog/index.ts";
import { switchBlockText } from "../../../main/switchBlocks.ts";
import type { SwitchBlockId } from "../../../main/switchBlocks.ts";

// The keys the core keeps (/get/data/hotkeys) and the ones it saved (/set/data/hotkeys), registered
// for the hotkeys (domainReceivers.ts, #1326).
const hotkeyAnswers = {
    updateHotkeys: (hotkeys: Hotkeys) => { updateStore_Hotkeys(hotkeys); },
    setSuccessHotkeys: (hotkeys: Hotkeys) => { updateStore_Hotkeys(hotkeys); },
};
registerReceivers(getDefaultStore(), "hotkeys", {
    "/get/data/hotkeys": hotkeyAnswers.updateHotkeys,
    "/set/data/hotkeys": hotkeyAnswers.setSuccessHotkeys,
});

// What quick_chat_shortcut_platform answers (quick_chat.rs).
type ShortcutPlatform = "wayland" | "xwayland" | "native";
// A key press that the GlobalShortcuts portal forwards ("portal-shortcut", portal_shortcuts.rs).
interface PortalActivation {
    id: string;
    activation_token: string | null;
}
// The key the desktop uses for one action (Assigned in portal_shortcuts.rs). applied is false
// when the desktop kept another key, null when the desktop cannot say.
interface PortalAssigned {
    shown: string;
    applied: boolean | null;
}
type ActionRunner = (actionKey: string, activationToken?: string | null) => Promise<void>;
// The hook instance that registered the keys last; it stops counting once it unmounts.
interface HookOwner {
    mounted: boolean;
}
interface PortalListener {
    unlisten: (() => void) | null;
    ready: Promise<void> | null;
}
// A key change on its way to the backend. sent: the write has gone out.
interface PendingEdit {
    keys: string[] | null;
    sent?: boolean;
}

// Native Wayland grants no global key grab: the desktop binds the keys
// through the GlobalShortcuts portal and Rust forwards each press here.
let platformRequest: Promise<ShortcutPlatform> | null = null;
const shortcutPlatform = () => {
    platformRequest ??= invoke<ShortcutPlatform>("quick_chat_shortcut_platform").catch((error: unknown) => {
        platformRequest = null;
        throw error;
    });
    return platformRequest;
};
let portalHandler: ActionRunner | null = null;
// Rust says "portal-shortcuts-lost" when the desktop ended the session or its portal went away
// (a crash or an update): the keys stop working without a word otherwise (#397).
let portalLostHandler: (() => void) | null = null;
// Rust says "portal-shortcuts-not-restored" when a bind failed and the keys in force before it
// could not be bound again either: no hotkey works until the next bind (#561).
let portalNotRestoredHandler: (() => void) | null = null;
// One automatic bind per this long; a portal that keeps going away is left to the user.
const PORTAL_RECONNECT_DELAY_MS = 3000;
const PORTAL_RECONNECT_GAP_MS = 60000;
let lastPortalReconnect = -Infinity;
let portalReconnectTimer: ReturnType<typeof setTimeout> | undefined = undefined;
let portalPaused = true; // Like the plugin's unregisterAll while settings are open.
// A Wayland client is never told that it is minimized, so isMinimized() stays false there.
// Remember that the hotkey minimized the window; getting the focus back means it is up again.
let minimizedByHotkey = false;
// biome-ignore lint/correctness/noUnusedVariables: read by `??=` below, so the focus listener is added once.
let focusWatch: Promise<UnlistenFn> | null = null;
let registrationGeneration = 0;
let registrationOwner: HookOwner | null = null;
let disposed = false;
// Keep native mutations ordered too: a register already in flight may finish
// after an acknowledgement starts the next reconciliation.
let nativeRegistration: Promise<unknown> = Promise.resolve();
const pendingEdits = new Map<string, PendingEdit>();
const reconcileNative = <T>(operation: () => T | PromiseLike<T>): Promise<T> => {
    const result = nativeRegistration.then(operation);
    nativeRegistration = result.catch(() => {});
    return result;
};
// The plugin's unregisterAll can fail (unregister_all returns an error). Where nothing more can be
// done about it, it is logged and the caller goes on.
const releaseNativeShortcuts = () => reconcileNative(() => unregisterAll()).catch((error: unknown) => {
    console.warn("Global shortcuts could not be unregistered", error);
});
// Remember that a bind may have reached Rust, even if its UI owner was disposed.
let portalBound: boolean = import.meta.hot?.data.portalBound ?? false;
let portalListener: PortalListener | null = null;
const shortcutsEnabled = () => {
    const atoms = getDefaultStore();
    return atoms.get(Atom_IsBackendReady).data === true &&
        atoms.get(Atom_IsOpenedConfigPage).data === false &&
        atoms.get(Atom_IsHotkeysPageOpen).data !== true &&
        atoms.get(Atom_IsSoftwareUpdating).data === false;
};
const pauseShortcuts = () => {
    registrationGeneration++;
    portalPaused = true;
    portalHandler = null;
    // A loss while paused needs nothing: the next bind (closing settings) opens a new session.
    portalLostHandler = null;
    portalNotRestoredHandler = null;
    clearTimeout(portalReconnectTimer);
    portalReconnectTimer = undefined;
};
const disposePortalListener = () => {
    pauseShortcuts();
    registrationOwner = null;
    const listener = portalListener;
    portalListener = null;
    listener?.unlisten?.();
};
const ensurePortalListener = () => {
    if (!portalListener) {
        const listener: PortalListener = { unlisten: null, ready: null };
        portalListener = listener;
        listener.ready = Promise.allSettled([
            listen<PortalActivation>("portal-shortcut", ({ payload }) => {
                if (portalListener === listener && !portalPaused && shortcutsEnabled() && portalHandler) {
                    void portalHandler(payload.id, payload.activation_token ?? null);
                }
            }),
            listen("portal-shortcuts-lost", () => {
                if (portalListener === listener && !portalPaused && portalLostHandler) portalLostHandler();
            }),
            // It follows a failed bind whose keys in force before could not be bound again either.
            listen("portal-shortcuts-not-restored", () => {
                if (portalListener === listener && portalNotRestoredHandler) portalNotRestoredHandler();
            }),
        ]).then(results => {
            const stops = results.filter(result => result.status === "fulfilled").map(result => result.value);
            const unlisten = () => stops.forEach(stop => { stop(); });
            const failed = results.find(result => result.status === "rejected");
            if (failed) {
                unlisten();
                if (portalListener === listener) portalListener = null;
                throw failed.reason;
            }
            if (portalListener !== listener) unlisten();
            else listener.unlisten = unlisten;
        });
    }
    return portalListener.ready;
};
if (import.meta.hot) import.meta.hot.dispose(data => {
    data.portalBound = portalBound;
    disposed = true;
    disposePortalListener();
});

export const useHotkeys = () => {
    const owner = useRef<HookOwner>({ mounted: true }).current;
    useEffect(() => {
        owner.mounted = true;
        return () => {
            owner.mounted = false;
            if (registrationOwner === owner) disposePortalListener();
        };
    }, [owner]);
    const appWindow = windowContext.appWindow;
    // Each window's entry point sets it before anything draws; reading it without one stops
    // with a TypeError where the window is used, as calling a method of undefined did.
    const mainWindow = (): AppWindow => {
        if (!appWindow) throw new TypeError("windowContext.appWindow is not set");
        return appWindow;
    };
    const { t, i18n } = useI18n();
    // The saved phrases' keys are bound only while their experimental feature is on (#445), and so
    // is the proxy conversation's Resume (#1565).
    const savedPhrasesOn = useExperimentalFeature("saved_phrases");
    const proxyOn = useExperimentalFeature("talk_ai_proxy");
    const bound = (actionKey: string) =>
        (savedPhrasesOn || !isSavedPhraseId(actionKey)) && (proxyOn || actionKey !== "talk_ai_resume");

    const { currentHotkeys, updateHotkeys, pendingHotkeys } = useStore_Hotkeys();
    // The main switches the core turns, pressed by their keys (the catalog's hotkey, #1580).
    const { switches } = useMainFunction();

    const getHotkeys = () => {
        pendingHotkeys();
        void sendCommand("/get/data/hotkeys");
    };
    const { showNotification_Error, showNotification_Warning, closeNotification } = useNotificationStatus();

    // The desktop's portal ended the session that holds the keys. Say so and bind once more after
    // a moment, when a restarted portal is back; a second loss within a minute is left to the
    // user, so a portal that keeps failing does not bring up the desktop's dialog again and again.
    const portalLost = () => {
        portalLostHandler = null;
        const now = Date.now();
        if (now - lastPortalReconnect < PORTAL_RECONNECT_GAP_MS) {
            showNotification_Error(t("quick_chat.portal_lost"), { hide_duration: 10000 });
            return;
        }
        lastPortalReconnect = now;
        showNotification_Warning(t("quick_chat.portal_lost_reconnecting"), { hide_duration: 8000 });
        clearTimeout(portalReconnectTimer);
        portalReconnectTimer = setTimeout(() => {
            portalReconnectTimer = undefined;
            void registerShortcuts();
        }, PORTAL_RECONNECT_DELAY_MS);
    };

    // The bind failed and the keys in force before it could not be bound again either. The bind's
    // own failure was said already; this says what it left (#561).
    const portalNotRestored = () => {
        portalNotRestoredHandler = null;
        showNotification_Error(t("quick_chat.portal_not_restored"), { hide_duration: 10000 });
    };

    const openQuickChat = async (activationToken: string | null = null) => {
        try { await invoke("quick_chat_show", { activationToken }); }
        catch (error) {
            console.warn("Quick chat window could not be focused", error);
            showNotification_Error(t("quick_chat.open_failed"));
        }
    };

    const currentPlatform = async () => {
        try { return await shortcutPlatform(); }
        catch {
            showNotification_Error(t("quick_chat.platform_unknown"));
            return null;
        }
    };

    // Safe mode's hold (#1971): a switch that is off and would pass the memory limit is not turned
    // on by its hotkey either; the press says why, as the greyed switch does. A switch that is on,
    // or on its way, is turned as before. Other blocks are the core's to refuse.
    const heldBySafeMode = (id: SwitchBlockId, label: string): boolean => {
        const block = getDefaultStore().get(Atom_SwitchBlocks).data?.[id];
        if (block?.reason !== "resource_budget") return false;
        showNotification_Error(`${label}: ${switchBlockText(block, t)}`, { category_id: `hotkey_blocked_${id}` });
        return true;
    };

    const runAction: ActionRunner = async (actionKey, activationToken = null) => {
        const feature = featureOfHotkey(actionKey);
        if (feature?.toggle) {
            // The switch as it is now: the hotkeys are not bound again when a switch changes.
            const current = getDefaultStore().get(Atom_SwitchStates)?.[feature.id];
            if (current?.data !== true && current?.state !== "pending" && heldBySafeMode(feature.id, t(`main_page.${feature.id}`))) return;
            switches[feature.id].toggle();
            return;
        }
        switch (actionKey) {
            case "open_quick_chat": {
                await openQuickChat(activationToken);
                break;
            }
            case "toggle_vrct_visibility": {
                const wayland = await currentPlatform() === "wayland";
                if (wayland) focusWatch ??= mainWindow().onFocusChanged?.(({ payload: focused }) => { if (focused) minimizedByHotkey = false; });
                let minimized = minimizedByHotkey;
                // A window whose state cannot be read is taken as shown: the press minimizes it.
                if (!wayland) try { minimized = await mainWindow().isMinimized(); } catch { minimized = false; }
                // Nothing above catches a failure here (the shortcut callbacks, the portal handler),
                // so it is told here (#465).
                if (minimized) {
                    minimizedByHotkey = false;
                    try {
                        // The desktop gives a portal shortcut no right to raise a window; Rust asks KWin.
                        if (wayland) await invoke("main_window_restore");
                        else {
                            await mainWindow().unminimize();
                            await mainWindow().setFocus();
                        }
                    } catch (error) {
                        console.warn("Main window could not be restored", error);
                        // Still minimized: the next press tries to restore it again.
                        minimizedByHotkey = wayland;
                        showNotification_Error(t("config_page.hotkeys.error_window_restore_failed"));
                        break;
                    }
                    uiRefs.text_area_ref?.current?.focus();
                } else {
                    try { await mainWindow().minimize(); }
                    catch (error) {
                        console.warn("Main window could not be minimized", error);
                        showNotification_Error(t("config_page.hotkeys.error_window_minimize_failed"));
                        break;
                    }
                    minimizedByHotkey = wayland;
                }
                break;
            }
            // The same presses as the main page's switches and stop bar, with the state of the moment,
            // whether the page is drawn or not (useVoiceControls.ts, #1329).
            case "stop_voice": {
                voiceControls.pressStop();
                break;
            }
            case "toggle_voice_mute": {
                voiceControls.toggleMute();
                break;
            }
            // The core holds a voice switch only while it is off (resource_budget.rs).
            case "toggle_tts": {
                const tts = getDefaultStore().get(ttsSwitchAtom);
                // A start on its way is still taken back by the press.
                if (tts?.on || tts?.pending || !heldBySafeMode("tts", t("main_page.tts"))) voiceControls.toggleTts();
                break;
            }
            case "toggle_rvc": {
                const rvc = getDefaultStore().get(rvcSwitchAtom);
                if (rvc?.on || rvc?.pending || !heldBySafeMode("rvc", t("main_page.rvc"))) voiceControls.toggleRvc();
                break;
            }
            // Talk AI's (#1501): only an open conversation takes them, and none starts one.
            case "talk_ai_stop": {
                talkAiActions.stop?.();
                break;
            }
            case "talk_ai_interrupt": {
                talkAiActions.interrupt?.();
                break;
            }
            case "talk_ai_end_turn": {
                talkAiActions.endTurn?.();
                break;
            }
            // A proxy session's Resume (#1565): only a proxy session that holds back or that its
            // limit paused takes it.
            case "talk_ai_resume": {
                talkAiActions.resume?.();
                break;
            }
            default: {
                // A saved phrase's slot (#445): sent as typed text by the main window
                // (SavedPhrasesController), which says so when the slot has no phrase.
                if (isSavedPhraseId(actionKey)) {
                    if (savedPhrasesOn) savedPhraseActions.send?.(actionKey);
                    break;
                }
                console.warn(`No handler defined for action: ${actionKey}`);
                break;
            }
        }
    };

    const registerPortalShortcuts = async (isCurrent: () => boolean) => {
        // The desktop binds these keys, not the plugin. A plugin that cannot clear its own does not
        // stop the bind; stopping here left no hotkey working, without a word.
        await releaseNativeShortcuts();
        if (!isCurrent()) return;
        portalHandler = runAction;
        const shortcuts: Record<string, string[]> = {};
        for (const [actionKey, keys] of Object.entries(currentHotkeys.data)) if (keys && bound(actionKey)) shortcuts[actionKey] = keys;
        if (Object.keys(shortcuts).length || portalBound) await bindPortalShortcuts(shortcuts, isCurrent);
        // Whatever the bind came to, the keys the desktop has now work. After a failed bind, they
        // are the ones in force before it, which Rust binds again (Restore::Restored in
        // portal_shortcut_worker.rs, #1051); when it cannot, it says so and no key is left to press.
        if (isCurrent()) portalPaused = false;
    };

    const bindPortalShortcuts = async (shortcuts: Record<string, string[]>, isCurrent: () => boolean) => {
        try {
            await ensurePortalListener();
            if (!isCurrent()) return;
            portalBound = true;
            // Rust answers a failed bind first, then tries the keys in force before it again.
            portalNotRestoredHandler = portalNotRestored;
            // The desktop may show its confirmation dialog the first time.
            const assigned = await invoke<Record<string, PortalAssigned> | null>("portal_shortcuts_bind", { shortcuts });
            if (!isCurrent()) return;
            if (Object.keys(shortcuts).length) portalLostHandler = portalLost;
            // The desktop may keep another key, e.g. when VRCT's is taken.
            for (const [actionKey, row] of Object.entries(assigned ?? {})) {
                if (row?.applied !== false) continue;
                showNotification_Error(t("quick_chat.portal_key_kept", {
                    action_name: getHotkeyActionLabel(actionKey, t),
                    wanted: shortcuts[actionKey].join(" + "),
                    hotkey: row.shown || "-",
                }), { hide_duration: 10000 });
            }
        } catch (code) {
            if (!isCurrent()) return;
            const key = `quick_chat.portal_errors.${code}`;
            showNotification_Error(i18n.exists(key) ? t(key) : t("quick_chat.portal_failed", { code: String(code) }),
                { hide_duration: 8000 });
        }
    };

    const setHotkeys = async (hotkeys: Hotkeys) => {
        const [targetActionKey, targetHotkey] = Object.entries(hotkeys)[0];
        if (pendingEdits.get(targetActionKey)?.sent) return false;
        const acknowledged = () => getDefaultStore().get(Atom_Hotkeys).data;
        const initial = JSON.stringify(acknowledged()[targetActionKey]);
        const session = sessionRegistry.backend_session;
        const edit: PendingEdit = { keys: targetHotkey };
        const isCurrent = () => !disposed && owner.mounted && pendingEdits.get(targetActionKey) === edit &&
            sessionRegistry.backend_session === session && JSON.stringify(acknowledged()[targetActionKey]) === initial;
        // Whether another action has these keys; clearing a hotkey (null) takes none.
        const conflict = (hotkey: string[]) => {
            const latest = [...Object.entries(acknowledged()), ...[...pendingEdits].map(([key, value]): [string, string[] | null] => [key, value.keys])];
            return latest.some(([key, keys]) => key !== targetActionKey && keys && parseHotkey(keys) === parseHotkey(hotkey));
        };
        const reportConflict = (hotkey: string[]) => {
            showNotification_Error(t("config_page.hotkeys.error_in_use", {
                action_name: getHotkeyActionLabel(targetActionKey, t), hotkey: hotkey.join(" + "),
            }));
            return false;
        };
        if (targetHotkey && conflict(targetHotkey)) return reportConflict(targetHotkey);
        // Reserve the proposed content before the first await, across hook instances.
        pendingEdits.set(targetActionKey, edit);
        try {
            if (targetHotkey) {
                const platform = await currentPlatform();
                if (!isCurrent() || (targetActionKey === "open_quick_chat" && !platform)) return false;
                if (conflict(targetHotkey)) return reportConflict(targetHotkey);
                if (platform !== "wayland") {
                    try {
                        await reconcileNative(async () => {
                            if (!isCurrent()) return;
                            const shortcut = parseHotkey(targetHotkey);
                            await register(shortcut, () => {});
                            await unregister(shortcut);
                        });
                    } catch (error) {
                        if (!isCurrent()) return false;
                        console.warn("Hotkey registration test failed:", error);
                        return reportConflict(targetHotkey);
                    }
                }
            }
            if (!isCurrent()) return false;
            if (targetHotkey && conflict(targetHotkey)) return reportConflict(targetHotkey);
            pendingHotkeys();
            closeNotification();
            edit.sent = true;
            const response = lineOf(await requestCommand("/set/data/hotkeys", { [targetActionKey]: targetHotkey }, AWAIT_ANSWER));
            return response !== false && (!response.status || response.status === 200);
        } finally {
            if (pendingEdits.get(targetActionKey) === edit) pendingEdits.delete(targetActionKey);
        }
    };

    const registerShortcuts = async () => {
        pauseShortcuts();
        registrationOwner = owner;
        const generation = registrationGeneration;
        const isCurrent = () => !disposed && owner.mounted && registrationOwner === owner &&
            generation === registrationGeneration && shortcutsEnabled();
        if (!isCurrent()) return;
        const platform = await currentPlatform();
        if (!isCurrent()) return;
        if (platform === "wayland") return registerPortalShortcuts(isCurrent);
        return reconcileNative(async () => {
            if (!isCurrent()) return;
            try {
                await unregisterAll();
                if (!isCurrent()) return;

                const hotkeyEntries = Object.entries(currentHotkeys.data);
                const failedHotkeys: { actionKey: string; hotkey: string }[] = [];

                for (const [actionKey, hotkeyRaw] of hotkeyEntries) {
                    if (!hotkeyRaw || !bound(actionKey)) continue;

                    const shortcut = parseHotkey(hotkeyRaw);
                    try {
                        await register(shortcut, async (event) => {
                            // Moving focus during an X11 key grab can lose its release
                            // event and leave the shortcut stuck in the pressed state.
                            const trigger = actionKey === "open_quick_chat" ? "Released" : "Pressed";
                            if (event.state !== trigger || !isCurrent()) return;
                            await runAction(actionKey);
                        });
                        if (!isCurrent()) return;
                    } catch (error) {
                        if (!isCurrent()) return;
                        console.warn(`Failed to register global shortcut ${shortcut} for ${actionKey}:`, error);
                        failedHotkeys.push({
                            actionKey,
                            hotkey: hotkeyRaw.join(" + "),
                        });
                    }
                }

                if (failedHotkeys.length > 0) {
                    // 起動時 / 有効化時に他アプリで使用されていて登録できなかったホットキーを通知（設定は削除しない）
                    failedHotkeys.forEach(({ actionKey, hotkey }) => {
                        const actionLabel = getHotkeyActionLabel(actionKey, t);
                        showNotification_Error(
                            t("config_page.hotkeys.error_failed_to_register_at_launch", {
                                action_name: actionLabel,
                                hotkey,
                            }),
                            { hide_duration: 8000 }
                        );
                    });
                }
            } catch (error) {
                if (!isCurrent()) return;
                console.error("Failed to register global shortcuts:", error);
                // unregisterAll failed, so none of the hotkeys is bound: say so (#465).
                showNotification_Error(t("config_page.hotkeys.error_failed_to_register_all"), { hide_duration: 10000 });
            }
        });
    };

    const setSuccessHotkeys = (hotkeys: Hotkeys) => {
        updateHotkeys(hotkeys);
    };

    return {
        currentHotkeys,
        getHotkeys,
        updateHotkeys,
        setHotkeys,
        setSuccessHotkeys,
        registerShortcuts,
        // A key the plugin could not clear runs nothing: pauseShortcuts has made its registration stale.
        unregisterAll: async () => {
            pauseShortcuts();
            await releaseNativeShortcuts();
        },
        openQuickChat,
    };
};

// The character a key gives with Shift on a US layout, and the key itself. Recordings before
// 2026-11-07 (digits) and 2026-11-18 (symbols) stored what Shift typed ("Ctrl+Shift+?"), which the
// registrar does not read (#563); with Shift held, it is read as the key ("/"), as recorded now.
const SHIFTED_KEYS: Readonly<Record<string, string>> = {
    "~": "`", "!": "1", "@": "2", "#": "3", "$": "4", "%": "5", "^": "6", "&": "7", "*": "8", "(": "9", ")": "0",
    "_": "-", "+": "=", "{": "[", "}": "]", "|": "\\", ":": ";", "\"": "'", "<": ",", ">": ".", "?": "/",
};

// 修飾キーのパースを行う関数
const parseHotkey = (hotkeyString: string[]) => {
    const keyMap: Readonly<Record<string, string>> = {
        Ctrl: "Control",
        Alt: "Alt",
        Shift: "Shift",
        Meta: "Super",
        // Older recordings stored Space as " ", which leaves an empty token.
        " ": "Space",
    };
    const shifted = hotkeyString.includes("Shift");

    return hotkeyString
        .map((key) => keyMap[key] || (shifted && Object.hasOwn(SHIFTED_KEYS, key) ? SHIFTED_KEYS[key] : key))
        .join("+");
};

// アクション名（多言語対応）を取得する関数
const getHotkeyActionLabel = (actionKey: string, t: TFunction) => {
    // A main switch's key, named like its switch (the catalog, logics/catalog/features.ts).
    const feature = featureOfHotkey(actionKey);
    if (feature?.hotkey) {
        const label = featureHotkeyLabel(feature.hotkey, feature.id);
        return t(label.key, { [label.name]: t(label.nameKey) });
    }
    switch (actionKey) {
        case "open_quick_chat":
            return t("quick_chat.label");
        case "toggle_vrct_visibility":
            return t("config_page.hotkeys.toggle_vrct_visibility.label");
        case "stop_voice":
            return t("config_page.hotkeys.stop_voice.label");
        case "toggle_voice_mute":
            return t("config_page.hotkeys.toggle_voice_mute.label");
        case "talk_ai_stop":
        case "talk_ai_interrupt":
        case "talk_ai_end_turn":
        case "talk_ai_resume":
            return t(`config_page.hotkeys.${actionKey}.label`);
        default:
            return isSavedPhraseId(actionKey) ? t("config_page.saved_phrases.hotkey_action", { number: savedPhraseNumber(actionKey) }) : actionKey;
    }
};
