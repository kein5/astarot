import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useI18n } from "@useI18n";
import { windowContext, useStore_NotificationStatus, useStore_SwitchBlocks } from "@store";
import { useIsBackendReady, useNotificationStatus, useWindow } from "@logics_common";
import { useTrayCompanion } from "@logics_configs";
import { useMainFunction } from "@logics_main";
import { useBackendStartup } from "../../../logics/common/useBackendStartup";
import { useTranscriptionConsent } from "../../../logics/transcription/useTranscriptionConsent";
import { useTranslationSetup } from "../../../logics/translation/useTranslationSetup";
import { activeSwitchBlock } from "../../../logics/main/switchBlocks.ts";
import { companionReport, FEATURES, runAction, SWITCH_IDS, type Feature } from "../../../logics/companion/status.ts";
import { watchOpenDialogs } from "../../../logics/companion/dialogs.ts";
import { useVoiceControls, voiceControls } from "../../../logics/voice/useVoiceControls.ts";
import { micMuted } from "../../../logics/voice/micMuted.ts";
import { savedPhraseActions } from "../../../logics/savedPhrases/savedPhrases.ts";
import { useTauriListener } from "../../../logics/common/useTauriListener.ts";
import { useTalkAiSession } from "../../../logics/talk_ai/useTalkAiSession.ts";
import { companionTalkAi } from "../../../logics/talk_ai/talkAi.ts";
import { talkAiActions } from "../../../logics/talk_ai/talkAiActions.ts";
import { isToggledSwitchId } from "../../../logics/catalog/index.ts";

// How long after a switch pressed in the tray, the hexagram or its panel an error notice is
// taken as that switch's answer. The engine may wait about 20 s for a busy lock before it
// refuses, and starting the microphone takes a few seconds more.
export const REFUSAL_WINDOW_MS = 30000;
const showMain = () => invoke("companion_show_main").catch(error => console.error("Main window could not be shown", error));

// The tray companion (#355): the app's tray icon and control panel, there in every run, and the
// hexagram, which has a switch. In every run this reports the switches and the words of the tray
// menu and the panel, runs what the tray and the panel ask for (a switch, start or stop
// recognition, quit), puts the main window away in the tray when it is closed, and brings it
// forward when it needs the user (a dialog, the recognition consent, the translation model's
// review). While the hexagram is on it also runs what it asks for. The hexagram itself follows its
// setting as the core holds it: the shell turns it on and off (src-tauri/src/companion.rs, #1352).
// While a Talk AI conversation is open it reports that too, so the panel, the tray menu and the
// sending pill can show it and end it (#1501). It reports the top bar's Stop speech and Mute and
// presses them for the panel and the tray menu, as the hotkeys do (#1521).
export const CompanionController = () => {
    const { t, i18n } = useI18n();
    // The hexagram's edge, monitor and hint, which the tray, the panel and the hexagram save here. The
    // panel and the hexagram read them, the theme, the UI language and the saved phrases from the
    // core (src-tauri/src/ui_state.rs, #1352); this window reports only the switches and the words.
    const { setTrayCompanionEdge, setTrayCompanionMonitor, setTrayCompanionWheelHintShown, setTrayCompanionRotation } = useTrayCompanion();
    const { currentIsBackendReady } = useIsBackendReady();
    const main = useMainFunction();
    const { asyncQuitApp } = useWindow();
    const { request: consent } = useTranscriptionConsent();
    const { request: translationSetup } = useTranslationSetup();
    const { startupState } = useBackendStartup();
    const needsUser = !!consent || !!translationSetup;
    const { currentSwitchBlocks } = useStore_SwitchBlocks();
    const { currentNotificationStatus } = useStore_NotificationStatus();
    const { showNotification_Error } = useNotificationStatus();
    const talkAi = companionTalkAi(useTalkAiSession().view.status);
    const talkAiKey = JSON.stringify(talkAi);
    // The TTS and voice changer switches, the stop and the mute, as the logic works them out for the
    // main page too (useVoiceControls.ts, #1329). Each stays the same object while it reads the same.
    const { tts, rvc, stop, mute } = useVoiceControls();
    const voiceStates = { tts, rvc };
    // A switch the core turns, as the main window holds it (the catalog's toggle, #1580).
    const coreSwitch = (feature: Feature) => {
        const id = SWITCH_IDS[feature];
        return isToggledSwitchId(id) ? main.switches[id].current : undefined;
    };

    // The block a feature's main switch shows now (logics/main/switchBlocks.ts), if any.
    const blockOf = (feature: Feature) => {
        if (currentIsBackendReady.data !== true) return undefined;
        const voiceState = feature === "tts" || feature === "rvc" ? voiceStates[feature] : null;
        const status = voiceState ? { data: voiceState.on, state: voiceState.pending ? "pending" : "ok" } : coreSwitch(feature);
        return activeSwitchBlock(currentSwitchBlocks.data, SWITCH_IDS[feature], status);
    };
    // The switches greyed out now: the panel and the hexagram draw them so (#562).
    const blocked = Object.fromEntries(FEATURES.map(feature => [feature, !!blockOf(feature)]));
    const blockedKey = FEATURES.filter(feature => blocked[feature]).join(",");
    // A switch whose main switch is greyed out is not pressed from the tray either: the main
    // window comes forward and says why, as its switch does.
    const refuse = (feature: Feature): boolean => {
        const block = blockOf(feature);
        if (!block) return false;
        showNotification_Error(`${t(`main_page.${SWITCH_IDS[feature]}`)}: ${t(`main_page.switch_blocked.${block.reason}`)}`,
            { category_id: `companion_blocked_${feature}` });
        void showMain();
        return true;
    };
    // A switch as the main page shows it: on, and whether its change is still waiting.
    const switchState = (feature: Feature) => {
        const voiceState = feature === "tts" || feature === "rvc" ? voiceStates[feature] : null;
        if (voiceState) return { on: voiceState.on, pending: !!voiceState.pending };
        const status = coreSwitch(feature);
        return { on: status?.data, pending: status?.state === "pending" };
    };
    // The switch last pressed from the tray, the hexagram or its panel, when, and how it was then;
    // null once answered, by an error notice or by the switch changing.
    const asked = useRef<{ at: number; feature: Feature; was: unknown } | null>(null);
    const latest = useRef({ main, asyncQuitApp, setTrayCompanionEdge, setTrayCompanionMonitor, setTrayCompanionWheelHintShown,
        setTrayCompanionRotation, refuse, switchState });
    latest.current = { main, asyncQuitApp, setTrayCompanionEdge, setTrayCompanionMonitor, setTrayCompanionWheelHintShown,
        setTrayCompanionRotation, refuse, switchState };

    // The engine's refusal (VRChat not running, a language the chat reading cannot read) is an
    // error notice in the main window, which may be away in the tray. It comes forward with it.
    const notice = currentNotificationStatus?.data;
    useEffect(() => {
        if (asked.current === null || !notice?.is_open || notice.status !== "error") return;
        const recent = Date.now() - asked.current.at <= REFUSAL_WINDOW_MS;
        asked.current = null;
        if (recent) void showMain();
    }, [notice]);
    // A switch that changed did what was asked: a later error is not its answer and leaves the
    // main window where it is (#463).
    const askedFeature = asked.current?.feature;
    const askedState = askedFeature ? switchState(askedFeature) : null;
    useEffect(() => {
        if (asked.current && askedState && !askedState.pending && askedState.on !== asked.current.was) asked.current = null;
    }, [askedFeature, askedState?.on, askedState?.pending]);

    // Closing the main window puts it away in the tray, in every run; the tray menu's Quit ends the
    // app. Without a tray icon nothing could bring the window back, so it quits as before.
    useEffect(() => {
        windowContext.companion_hide = async () => {
            try {
                if (await invoke<boolean>("companion_hide_main") === true) return;
            } catch (error) { console.error("Main window could not be hidden", error); }
            latest.current.asyncQuitApp();
        };
        return () => { delete windowContext.companion_hide; };
    }, []);


    // The tray and the panel ask in every run; the hexagram only while it is on. The actions are
    // run with the state when they have been taken, not when they were announced.
    const take = async () => {
        try {
            // The native command returns a Vec<String> (src-tauri/src/companion.rs).
            const actions = await invoke<string[]>("companion_take");
            for (const action of actions) {
                const feature = action.startsWith("toggle_") ? action.slice("toggle_".length) as Feature : null;
                const was = feature && Object.hasOwn(SWITCH_IDS, feature) ? latest.current.switchState(feature).on : undefined;
                const ran = runAction(action, { ...latest.current.main, toggleTts: voiceControls.toggleTts, toggleRvc: voiceControls.toggleRvc,
                    setEdge: latest.current.setTrayCompanionEdge, setMonitor: latest.current.setTrayCompanionMonitor,
                    setHinted: () => latest.current.setTrayCompanionWheelHintShown(true), setTurns: turns => latest.current.setTrayCompanionRotation(turns),
                    refuse: latest.current.refuse,
                    sendSavedPhrase: id => savedPhraseActions.send?.(id) === true,
                    talkAi: { talk_ai_stop: talkAiActions.stop, talk_ai_interrupt: talkAiActions.interrupt, talk_ai_end_turn: talkAiActions.endTurn,
                        talk_ai_resume: talkAiActions.resume },
                    voice: { stop_speech: voiceControls.pressStop, mute: voiceControls.pressMute, unmute: voiceControls.pressUnmute } });
                if (ran && feature) asked.current = { at: Date.now(), feature, was };
            }
        } catch (error) { console.error("Companion request could not be taken", error); }
    };
    // Outside the app (browser preview) there is no tray to listen to, as before.
    useTauriListener("companion-requested", () => { void take(); }, { onReady: () => { void take(); }, onError: () => {} });
    useTauriListener("companion-quit", () => { latest.current.asyncQuitApp(); }, { onError: () => {} });

    const { transcription_send: { current: mic }, translation: { current: translation },
        transcription_receive: { current: listening }, ocr: { current: ocr } } = main.switches;
    // Mic input says that it still recognizes while Mute is on, as on the main page (#1529).
    const micIsMuted = micMuted(mute, mic);
    useEffect(() => {
        invoke("companion_publish", { report: companionReport({
            mic, translation, listening, ocr, tts, rvc, blocked, micMuted: micIsMuted, talkAi, stop, mute, t,
        }) }).catch(error => console.error("Companion state could not be reported", error));
    }, [mic.data, mic.state, translation.data, translation.state, listening?.data, listening?.state,
        ocr?.data, ocr?.state, tts, rvc, stop, mute, blockedKey, micIsMuted, talkAiKey, i18n.language, t]);

    // Any dialog the main window opens (the start-up notices among them) needs the user. The main
    // window may be put away in the tray in any run, so this watches in every run.
    useEffect(() => {
        if (typeof document === "undefined") return undefined;
        return watchOpenDialogs(document, () => {
            invoke("companion_show_main").catch(error => console.error("Main window could not be shown", error));
        });
    }, []);

    useEffect(() => {
        if (needsUser) invoke("companion_show_main").catch(error => console.error("Main window could not be shown", error));
    }, [needsUser]);

    // A failed start never brings the settings, so the feature's state is unknown; the app may
    // have started hidden in the tray from the saved setting. Ask for the main window.
    useEffect(() => {
        if (startupState === "failed") invoke("companion_show_main").catch(() => {});
    }, [startupState]);

    return null;
};
