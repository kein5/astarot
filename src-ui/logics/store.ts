import {
    atom,
    getDefaultStore,
    useAtomValue,
    useSetAtom
} from "jotai";
import type { Atom, PrimitiveAtom } from "jotai";
import type { ReactNode } from "react";


import {
    translator_status,
} from "@ui_configs";
import { keepNewestVrLayout } from "./common/vrPanelTooltip";

import { pendingRequestRecovery, restorePendingValue, restoreDownloadPending, staticPendingControls } from "./common/pendingRequestRecovery.ts";
import { updateMeterValue } from "./common/meterValue.ts";
import { initialLanguages } from "./common/initializationFields.ts";
import type { PendingControlSpec, PendingDownloadItem, PendingDownloadRequest, PendingRestore } from "./common/pendingRequestRecovery.ts";
import type { BackendStartupState, StartupFailure } from "./common/startupPhase.ts";
import type { SharedWindowState } from "./configs/ocrSharedWindow.ts";
import type { GpuMemory } from "./flow/gpuMemory.ts";
import type { IoFlow, Trace } from "./flow/ioFlow.ts";
import type { LanguageMutationState } from "./main/languageMutationCoordinator.ts";
import type { SwitchBlocks } from "./main/switchBlocks.ts";
import type { VrVoiceControls } from "./voice/useVoiceControls.ts";
import type { MessageLogRow } from "./transcription/realtimeCaptionState.ts";
import type { SpeakerNames } from "./common/speakerNames.ts";

// What the windows share outside the atoms (#1331): the core's run as this window knows it, which
// window this is, and the elements one part of a window lends another. Each is its own module in
// state/; they are given here too, where every window's modules and their tests already reach.
export { sessionRegistry } from "./state/sessionRegistry.ts";
export type { SessionRegistry } from "./state/sessionRegistry.ts";
export { windowContext } from "./state/windowContext.ts";
export type { WindowContext } from "./state/windowContext.ts";
export { uiRefs } from "./state/uiRefs.ts";
export type { UiRefs } from "./state/uiRefs.ts";

// The state of an atom's value: "pending" while a request it waits for is unanswered.
export type AtomStatus = "ok" | "pending" | "error";

export interface AtomState<T> {
    state: AtomStatus;
    data: T;
}

// The new value, or a function of the atom's current state that gives it.
export type AtomUpdater<T> = (current: AtomState<T>) => T;
export type AtomPayload<T> = T | AtomUpdater<T>;

// set_state: the state the update leaves, "ok" when not given.
export interface UpdateOptions {
    set_state?: AtomStatus;
}

export interface AtomOptions {
    // The atom starts "ok" instead of "pending".
    is_state_ok?: boolean;
    // Which requests release the atom when they fail (pendingRequestRecovery).
    pending_control?: Partial<PendingControlSpec>;
}

// The fields a store hook returns, named after the atom: currentX, updateX, pendingX, errorX.
export type StoreHookFields<T, N extends string> =
    Record<`current${N}`, AtomState<T>> &
    Record<`update${N}`, (payload: AtomPayload<T>, options?: UpdateOptions) => void> &
    Record<`pending${N}`, () => void> &
    Record<`error${N}`, () => void>;

export type StoreHook<T, N extends string> = () => StoreHookFields<T, N>;

export interface AtomWithHook<T, N extends string> {
    atomInstance: PrimitiveAtom<AtomState<T>>;
    useHook: StoreHook<T, N>;
    // The hook's update, on the window's store, for a function outside React (a receive handler,
    // #1326): it leaves the atom as the hook's update does.
    update: (payload: AtomPayload<T>, options?: UpdateOptions) => void;
}

// A hook as the registry keeps it, for the settings whose names are known only at run time.
export type RegisteredStoreHook = () => Readonly<Record<string, unknown>>;

// One field named at run time. TypeScript types a computed key as string, so { [key]: value }
// is not seen to have the key K; the overload says so. It holds for one name, which is how the
// store calls it: K is a template of the atom's single name, never a union of names.
function field<K extends string, V>(key: K, value: V): Record<K, V>;
function field<V>(key: string, value: V): Record<string, V> {
    return { [key]: value };
}

const isUpdater = <T>(payload: AtomPayload<T>): payload is AtomUpdater<T> => typeof payload === "function";

// The value an atom starts with, typed as everything the atom may hold later.
const initial = <T>(value: T): T => value;

const staticPendingControl = (base_name: string): Partial<PendingControlSpec> | undefined => {
    const controls: Readonly<Record<string, PendingControlSpec>> = staticPendingControls;
    return controls[base_name];
};

// A list of weight downloads (selectable_*_type_dict), as restoreDownloadPending reads it.
const isDownloadList = (value: unknown): value is PendingDownloadItem[] => Array.isArray(value)
    && value.every((item: unknown) => typeof item === "object" && item !== null && "id" in item && typeof item.id === "string");

const isDownloadRequest = (request: unknown): request is PendingDownloadRequest => request === null || request === undefined
    || typeof request === "string"
    || (typeof request === "object" && (!("weight_type" in request) || request.weight_type === undefined || typeof request.weight_type === "string"));

// Releases the pending items of a download list. Any other request names no item.
const restoreDownloadState = <T>(previous: AtomState<T>, request: unknown, all: boolean): AtomState<T> => {
    const data = previous.data;
    if (!isDownloadList(data)) return restorePendingValue(previous);
    return restoreDownloadPending({ ...previous, data }, isDownloadRequest(request) ? request : undefined, all);
};

export const dynamicStoreRegistry: Record<string, RegisteredStoreHook | Atom<unknown>> = {};

export const createAtomWithHook = <T, N extends string>(initialValue: T, base_name: N, options?: AtomOptions): AtomWithHook<T, N> => {
    const atomInstance = atom<AtomState<T>>({
        state: (options?.is_state_ok) ? "ok" : "pending",
        data: initialValue,
    });

    const restore: PendingRestore = (request, all = false, publish = false) => {
        const atoms = getDefaultStore();
        const previous = atoms.get(atomInstance);
        const next = options?.pending_control?.download ? restoreDownloadState(previous, request, all) : restorePendingValue(previous);
        if (next === previous && !publish) return false;
        // VR can be pending while the main atom is already confirmed. Publish
        // that value again so the existing mirror releases the VR control too.
        atoms.set(atomInstance, next === previous ? { ...next } : next);
        return true;
    };
    pendingRequestRecovery.register({ ...staticPendingControl(base_name), ...options?.pending_control, restore, stop: () => restore(undefined, true, true) });

    // What an update leaves: the new value, "ok" unless the options say otherwise.
    const updated = (currentValue: AtomState<T>, payload: AtomPayload<T>, options: UpdateOptions): AtomState<T> => {
        const new_state: AtomStatus = options.set_state ?? "ok";
        const updated_data = isUpdater(payload)
            ? payload(currentValue)
            : payload;

        if (base_name === "VrPanelLayout" &&
            keepNewestVrLayout(currentValue.data, updated_data) === currentValue.data) return currentValue;

        if (base_name === "MicVolume" || base_name === "SpeakerVolume") {
            return updateMeterValue(currentValue, updated_data, new_state);
        }

        return {
            state: new_state,
            data: updated_data,
        };
    };
    const update = (payload: AtomPayload<T>, options: UpdateOptions = {}): void => {
        getDefaultStore().set(atomInstance, currentValue => updated(currentValue, payload, options));
    };

    const useHook = (): StoreHookFields<T, N> => {
        const currentAtom = useAtomValue(atomInstance);
        const setAtom = useSetAtom(atomInstance);

        const pendingAtom = () => {
            setAtom((old_value) => ({
                state: "pending",
                data: old_value.data,
            }));
        };

        const updateAtom = (payload: AtomPayload<T>, options: UpdateOptions = {}): void => {
            setAtom((currentValue) => updated(currentValue, payload, options));
        };

        const errorAtom = () => {
            setAtom((old_value) => ({
                state: "error",
                data: old_value.data,
            }));
        };

        return {
            ...field(`error${base_name}`, errorAtom),
            ...field(`pending${base_name}`, pendingAtom),
            ...field(`current${base_name}`, currentAtom),
            ...field(`update${base_name}`, updateAtom),
        };
    };

    try {
        const hookName = `useStore_${base_name}`;
        const atomName = `Atom_${base_name}`;
        dynamicStoreRegistry[hookName] = useHook;
        dynamicStoreRegistry[atomName] = atomInstance;
    } catch (e) {
        console.warn("dynamic registration failed for", base_name, e);
    }

    return { atomInstance, useHook, update };
};


export const getStoreHook = (baseName: string): RegisteredStoreHook | undefined => {
    const hookName = `useStore_${baseName}`;
    const hook = dynamicStoreRegistry[hookName];
    return typeof hook === "function" ? hook : undefined;
};

// A setting whose atom is made at run time.
export interface StoreSetting {
    Base_Name: string;
    default_value?: unknown;
    options?: AtomOptions;
}

export const registerMany = (settingsArray: readonly StoreSetting[] = []) => {
    for (const s of settingsArray) {
        try {
            const hookName = `useStore_${s.Base_Name}`;
            if (dynamicStoreRegistry[hookName]) {
                continue;
            }

            createAtomWithHook(s.default_value, s.Base_Name, s.options || {});
        } catch (e) {
            console.warn("registerMany failed for", s.Base_Name, e);
        }
    }
};


// The notice the snackbar shows (SnackbarController). message is text or an element.
export interface NotificationOptions {
    category_id?: string;
    hide_duration?: number | null;
    to_hide_progress_bar?: boolean;
}

export interface NotificationStatus {
    status: string;
    is_open: boolean;
    message: ReactNode;
    key?: number;
    category_id?: string | null;
    options?: NotificationOptions;
}

// One language of /get/data/selectable_language_list (docs/spec/data-and-persistence.md).
export interface SelectableLanguage {
    language: string;
    country: string;
}

// Each hotkey's keys, null when none is set (/get/data/hotkeys).
export type Hotkeys = Record<string, string[] | null>;

// The main switches that were on when the settings opened (ConfigPageCloseTriggerController).
// translation is there only once the settings have been opened.
export interface MainFunctionsStateMemory {
    translation?: boolean;
    transcription_send: boolean;
    transcription_receive: boolean;
}

// Common
export const { atomInstance: Atom_IsBackendReady, useHook: useStore_IsBackendReady } = createAtomWithHook(false, "IsBackendReady");
export const { atomInstance: Atom_BackendStartupState, useHook: useStore_BackendStartupState } = createAtomWithHook(initial<BackendStartupState>("starting"), "BackendStartupState");
// Why the last start failed ({ kind: "spawn" | "exit", ... }, see startupPhase.ts); read only while BackendStartupState is "failed".
export const { atomInstance: Atom_BackendStartupFailure, useHook: useStore_BackendStartupFailure } = createAtomWithHook(initial<StartupFailure | null>(null), "BackendStartupFailure");
export const { atomInstance: Atom_IsVrctAvailable, useHook: useStore_IsVrctAvailable, update: updateStore_IsVrctAvailable } = createAtomWithHook(true, "IsVrctAvailable");
export const { atomInstance: Atom_IsOscAvailable, useHook: useStore_IsOscAvailable, update: updateStore_IsOscAvailable } = createAtomWithHook(false, "IsOscAvailable");
// Why it is unavailable: "remote_destination" (VRChat is on another machine) or "setup_failed". null while available or unknown.
export const { atomInstance: Atom_OscUnavailableReason, useHook: useStore_OscUnavailableReason, update: updateStore_OscUnavailableReason } = createAtomWithHook(initial<string | null>(null), "OscUnavailableReason");
export const { atomInstance: Atom_ComputeMode, useHook: useStore_ComputeMode, update: updateStore_ComputeMode } = createAtomWithHook("cpu", "ComputeMode");
export const { atomInstance: Atom_IsOpenedConfigPage, useHook: useStore_IsOpenedConfigPage } = createAtomWithHook(false, "IsOpenedConfigPage");
// The main window's view of the settings window (#1236). Nothing pauses while it is open (decided on
// 2026-11-26): the VR panel's settings follow it, and the hotkeys wait only while it shows the
// Hotkeys page, where the keys pressed are being recorded.
export const { atomInstance: Atom_IsOpenedSettingsWindow, useHook: useStore_IsOpenedSettingsWindow } = createAtomWithHook(false, "IsOpenedSettingsWindow");
export const { atomInstance: Atom_IsHotkeysPageOpen, useHook: useStore_IsHotkeysPageOpen } = createAtomWithHook(false, "IsHotkeysPageOpen");
export const { useHook: useStore_VrCustomTranslationModelNames } = createAtomWithHook(
    initial<Partial<Record<string, string>>>({}), "VrCustomTranslationModelNames", { is_state_ok: true });
// Why each main switch cannot be turned on yet (main/switchBlocks.ts): {switch_id: {reason, action}}.
// The core answers it (/get/data/feature_readiness, main/useSwitchBlocks.ts, #1333) and the VR panel
// reads the same value.
export const { atomInstance: Atom_SwitchBlocks, useHook: useStore_SwitchBlocks, update: updateStore_SwitchBlocks } =
    createAtomWithHook(initial<SwitchBlocks>({}), "SwitchBlocks", { is_state_ok: true });
// Whether Mic input's microphone has taken long to open, as when Windows asks on the desktop whether
// ASTAROT may use it (#1300, decided on 2026-11-28). The main window works it out
// (MicCaptureWaitController) and the VR panel's launcher says it, as the question cannot be seen
// from inside a headset.
export const { atomInstance: Atom_MicCaptureWaiting, useHook: useStore_MicCaptureWaiting } = createAtomWithHook(false, "MicCaptureWaiting", { is_state_ok: true });
// The text to speech switch and the stop as the main window shows them (#1314, V-4), for the VR
// panel's launcher. The main window's logic works them out (useVoiceControls.ts) and
// VrVoiceControlsController puts them here; the launcher's presses come back as vr-panel-voice and
// run the main window's own switch and stop.
export const { atomInstance: Atom_VrVoiceControls, useHook: useStore_VrVoiceControls } = createAtomWithHook(
    initial<VrVoiceControls>({ tts: { on: false, pending: false }, stop: { offered: false, phase: "idle" } }), "VrVoiceControls", { is_state_ok: true });
export const { atomInstance: Atom_MainFunctionsStateMemory, useHook: useStore_MainFunctionsStateMemory } = createAtomWithHook(initial<MainFunctionsStateMemory>({
    transcription_send: false,
    transcription_receive: false,
}), "MainFunctionsStateMemory");
export const { atomInstance: Atom_OpenedQuickSetting, useHook: useStore_OpenedQuickSetting } = createAtomWithHook("", "OpenedQuickSetting");
export const { atomInstance: Atom_LatestSoftwareVersionInfo, useHook: useStore_LatestSoftwareVersionInfo, update: updateStore_LatestSoftwareVersionInfo } = createAtomWithHook({
    is_update_available: false,
    new_version: "0.0.0",
}, "LatestSoftwareVersionInfo");
export const { atomInstance: Atom_InitProgress, useHook: useStore_InitProgress, update: updateStore_InitProgress } = createAtomWithHook(0, "InitProgress");
export const { atomInstance: Atom_IsBreakPoint, useHook: useStore_IsBreakPoint } = createAtomWithHook(false, "IsBreakPoint");
export const { atomInstance: Atom_IsSoftwareUpdating, useHook: useStore_IsSoftwareUpdating } = createAtomWithHook(false, "IsSoftwareUpdating");
export const { atomInstance: Atom_NotificationStatus, useHook: useStore_NotificationStatus, update: updateStore_NotificationStatus } = createAtomWithHook(initial<NotificationStatus>({
    status: "",
    is_open: false,
    key: 0,
    message: "",
}), "NotificationStatus");
export const { atomInstance: Atom_IsLMStudioConnected, useHook: useStore_IsLMStudioConnected, update: updateStore_IsLMStudioConnected } = createAtomWithHook(false, "IsLMStudioConnected");
export const { atomInstance: Atom_IsOllamaConnected, useHook: useStore_IsOllamaConnected, update: updateStore_IsOllamaConnected } = createAtomWithHook(false, "IsOllamaConnected");

// Main Page
// Common
export const { atomInstance: Atom_IsMainPageCompactMode, useHook: useStore_IsMainPageCompactMode, update: updateStore_IsMainPageCompactMode } = createAtomWithHook(false, "IsMainPageCompactMode");

// Sidebar Section
export const { atomInstance: Atom_TranslationStatus, useHook: useStore_TranslationStatus, update: updateStore_TranslationStatus } = createAtomWithHook(false, "TranslationStatus", {is_state_ok: true});
export const { atomInstance: Atom_TranscriptionSendStatus, useHook: useStore_TranscriptionSendStatus, update: updateStore_TranscriptionSendStatus } = createAtomWithHook(false, "TranscriptionSendStatus", {is_state_ok: true});
export const { atomInstance: Atom_TranscriptionReceiveStatus, useHook: useStore_TranscriptionReceiveStatus, update: updateStore_TranscriptionReceiveStatus } = createAtomWithHook(false, "TranscriptionReceiveStatus", {is_state_ok: true});
export const { atomInstance: Atom_OcrCaptureStatus, useHook: useStore_OcrCaptureStatus, update: updateStore_OcrCaptureStatus } = createAtomWithHook(false, "OcrCaptureStatus", {is_state_ok: true});
export const { atomInstance: Atom_ForegroundStatus, useHook: useStore_ForegroundStatus, update: updateStore_ForegroundStatus } = createAtomWithHook(false, "ForegroundStatus", {is_state_ok: true});
// Linux (Wayland): the window the user shares with chat reading. See logics/configs/ocrSharedWindow.ts.
export const { atomInstance: Atom_OcrSharedWindow, useHook: useStore_OcrSharedWindow } = createAtomWithHook(
    initial<SharedWindowState>({ supported: null, active: false, busy: false, error: null, restoring: false }), "OcrSharedWindow", {is_state_ok: true});

export const { atomInstance: Atom_SelectedPresetTabNumber, useHook: useStore_SelectedPresetTabNumber, update: updateStore_SelectedPresetTabNumber } = createAtomWithHook("1", "SelectedPresetTabNumber");
// The language write in flight and the VR panel's last result (main/languageMutations.ts).
export const { atomInstance: Atom_LanguageMutation, useHook: useStore_LanguageMutation } = createAtomWithHook(
    initial<LanguageMutationState & { isResyncing: boolean }>({ inFlight: null, lastVrResult: null, isResyncing: false }), "LanguageMutation", { is_state_ok: true }
);
export const { atomInstance: Atom_SelectedYourLanguages, useHook: useStore_SelectedYourLanguages, update: updateStore_SelectedYourLanguages } = createAtomWithHook(initialLanguages(), "SelectedYourLanguages");
export const { atomInstance: Atom_SelectedTargetLanguages, useHook: useStore_SelectedTargetLanguages, update: updateStore_SelectedTargetLanguages } = createAtomWithHook(initialLanguages(true), "SelectedTargetLanguages");

export const { atomInstance: Atom_TranslationEngines, useHook: useStore_TranslationEngines, update: updateStore_TranslationEngines } = createAtomWithHook(translator_status, "TranslationEngines");
// The translator chosen for each preset tab ("1" to "3").
export const { atomInstance: Atom_SelectedTranslationEngines, useHook: useStore_SelectedTranslationEngines, update: updateStore_SelectedTranslationEngines } = createAtomWithHook(initial<Record<string, string>>({1:"", 2:"", 3:""}), "SelectedTranslationEngines");
export const { atomInstance: Atom_IsOpenedTranslatorSelector, useHook: useStore_IsOpenedTranslatorSelector } = createAtomWithHook(false, "IsOpenedTranslatorSelector");

// Language Selector
export const { atomInstance: Atom_IsOpenedLanguageSelector, useHook: useStore_IsOpenedLanguageSelector } = createAtomWithHook(
    { your_language: false, target_language: false, target_key: "1" },
    "IsOpenedLanguageSelector"
);
export const { atomInstance: Atom_SelectableLanguageList, useHook: useStore_SelectableLanguageList, update: updateStore_SelectableLanguageList } = createAtomWithHook(initial<SelectableLanguage[]>([]), "SelectableLanguageList");

// Message Container
export const { atomInstance: Atom_MessageLogs, useHook: useStore_MessageLogs, update: updateStore_MessageLogs } = createAtomWithHook(initial<MessageLogRow[]>([]), "MessageLogs");
// The names the user gave the voices of the latest realtime sessions (#447); not saved.
export const { atomInstance: Atom_SpeakerNames, useHook: useStore_SpeakerNames, update: updateStore_SpeakerNames } = createAtomWithHook(initial<SpeakerNames>({}), "SpeakerNames", { is_state_ok: true });
// export const { atomInstance: Atom_MessageLogs, useHook: useStore_MessageLogs } = createAtomWithHook(generateTestConversationData(20), "MessageLogs"); // For testing
// The core's default (MESSAGE_BOX_RATIO, docs/spec/reference/config-keys.md), so a new settings folder draws the
// composer at the height the core then confirms: nothing moves at start (#912).
export const { atomInstance: Atom_MessageInputBoxRatio, useHook: useStore_MessageInputBoxRatio, update: updateStore_MessageInputBoxRatio } = createAtomWithHook(10, "MessageInputBoxRatio");
export const { atomInstance: Atom_MessageInputValue, useHook: useStore_MessageInputValue } = createAtomWithHook("", "MessageInputValue");



// Config Page
// Common
export const { atomInstance: Atom_SoftwareVersion, useHook: useStore_SoftwareVersion, update: updateStore_SoftwareVersion } = createAtomWithHook("-", "SoftwareVersion");
// Settings open on the first page of their menu (logics/configs/settingsMenu.ts, FIRST_SETTINGS_TAB).
export const { atomInstance: Atom_SelectedConfigTabId, useHook: useStore_SelectedConfigTabId } = createAtomWithHook("translation", "SelectedConfigTabId");
export const { atomInstance: Atom_SettingBoxScrollPosition, useHook: useStore_SettingBoxScrollPosition } = createAtomWithHook(0, "SettingBoxScrollPosition");

// Device
// The meters: the backend's level, or "0" when a check stops (useVolume).
export const { atomInstance: Atom_MicVolume, useHook: useStore_MicVolume, update: updateStore_MicVolume } = createAtomWithHook(initial<number | string>(0), "MicVolume");
export const { atomInstance: Atom_SpeakerVolume, useHook: useStore_SpeakerVolume, update: updateStore_SpeakerVolume } = createAtomWithHook(initial<number | string>(0), "SpeakerVolume");

export const { atomInstance: Atom_MicThresholdCheckStatus, useHook: useStore_MicThresholdCheckStatus, update: updateStore_MicThresholdCheckStatus } = createAtomWithHook(false, "MicThresholdCheckStatus", {is_state_ok: true});
// VR UI のログウィンドウが視線から外れているか (ランチャーのボタンを「呼び戻す」にする)
export const { atomInstance: Atom_VrPanelLogOutOfView, useHook: useStore_VrPanelLogOutOfView, update: updateStore_VrPanelLogOutOfView } = createAtomWithHook(false, "VrPanelLogOutOfView", {is_state_ok: true});
// VR UI のランチャーの起動演出 ("idle" 通常 / "pending" 最初に出すのを待つ / "playing" 演出中)。atom なので VR ウィンドウへも同期される
export const { atomInstance: Atom_VrPanelLauncherIntro, useHook: useStore_VrPanelLauncherIntro, update: updateStore_VrPanelLauncherIntro } = createAtomWithHook(initial<"idle" | "pending" | "playing">("idle"), "VrPanelLauncherIntro", {is_state_ok: true});
export const { atomInstance: Atom_SpeakerThresholdCheckStatus, useHook: useStore_SpeakerThresholdCheckStatus, update: updateStore_SpeakerThresholdCheckStatus } = createAtomWithHook(false, "SpeakerThresholdCheckStatus", {is_state_ok: true});

// The fonts the system has, each under its own name (arrayToObject).
export const { atomInstance: Atom_SelectableFontFamilyList, useHook: useStore_SelectableFontFamilyList } = createAtomWithHook(initial<Record<string, string>>({}), "SelectableFontFamilyList");


export const { atomInstance: Atom_IsOpenedMicWordFilterList, useHook: useStore_IsOpenedMicWordFilterList } = createAtomWithHook(false, "IsOpenedMicWordFilterList");

export const { atomInstance: Atom_MessageFormat_ExampleViewFilter, useHook: useStore_MessageFormat_ExampleViewFilter } = createAtomWithHook({
    send: "Simplified",
    received: "Simplified",
}, "MessageFormat_ExampleViewFilter");


// Hotkeys
export const { atomInstance: Atom_Hotkeys, useHook: useStore_Hotkeys, update: updateStore_Hotkeys } = createAtomWithHook(initial<Hotkeys>({
    open_quick_chat: null,
    toggle_vrct_visibility: null,
    toggle_translation: null,
    toggle_transcription_send: null,
    toggle_transcription_receive: null,
    stop_voice: null,
    toggle_voice_mute: null,
    toggle_tts: null,
    toggle_rvc: null,
    // Talk AI's (#1501, TALK_AI_HOTKEYS in native/core/src/config/schema.rs).
    talk_ai_stop: null,
    talk_ai_interrupt: null,
    talk_ai_end_turn: null,
    // The saved phrases' slots (#445, logics/savedPhrases/savedPhrases.ts).
    saved_phrase_1: null,
    saved_phrase_2: null,
    saved_phrase_3: null,
    saved_phrase_4: null,
    saved_phrase_5: null,
    saved_phrase_6: null,
    saved_phrase_7: null,
    saved_phrase_8: null,
}), "Hotkeys");

// The flow panel (logics/flow): where the user's voice and chat go now, and the stage times (ms)
// of the user's own recent messages. Registered, so the VR window mirrors them.
export const { atomInstance: Atom_IoFlow, useHook: useStore_IoFlow } = createAtomWithHook(initial<IoFlow | null>(null), "IoFlow");
export const { atomInstance: Atom_IoTraces, useHook: useStore_IoTraces } = createAtomWithHook(initial<Trace[]>([]), "IoTraces", { is_state_ok: true });
export const { atomInstance: Atom_IsOpenedIoFlowPanel, useHook: useStore_IsOpenedIoFlowPanel } = createAtomWithHook(false, "IsOpenedIoFlowPanel", { is_state_ok: true });
// The GPUs' memory (VRAM) the panel reads every 2 s while it is open (#448). Not mirrored to VR.
export const { atomInstance: Atom_GpuMemory, useHook: useStore_GpuMemory } = createAtomWithHook(initial<GpuMemory | null>(null), "GpuMemory");
