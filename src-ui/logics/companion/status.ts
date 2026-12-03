import { isEdge, type Edge } from "./hexagram.ts";
import type { ThemeSetting } from "../theme/themes.ts";
import type { ProxyState } from "../talk_ai/talkAi.ts";
import type { StopPhase } from "../voice/stopVoice.ts";
import { isSavedPhraseId, type SavedPhraseId } from "../savedPhrases/savedPhrases.ts";
import { FEATURE_SWITCHES, featureLabelKey, featureOfCompanion, type CompanionFeatureId, type FeatureSwitchId, type ToggledSwitchId } from "../catalog/index.ts";

// The tray companion (Issue #355), with its hexagram's setting TRAY_COMPANION_HEXAGRAM. The main window
// reports only the six switches and the words the tray menu needs (companionReport, `Report` in
// src-tauri/src/companion.rs); never what was said or typed in a conversation. The shell adds the
// settings the panel and the hexagram show, the saved phrases' buttons (#445) among them, from
// the core (#1352): what they read back is `Status` there, CompanionStatus here.

const LANGUAGES = ["en", "ja", "ko", "zh-Hans", "zh-Hant"] as const;
export type Language = (typeof LANGUAGES)[number];

// blocked: its main switch is greyed out with a reason (logics/main/switchBlocks.ts), so turning it
// on is refused; pressing it still asks, and the main window says why (#562).
// muted: Mic input is on while Mute is on, and says that it still recognizes (#1529); only the
// microphone's switch has it, and a shell that does not say it means not.
export type Switch = { on: boolean; pending: boolean; blocked: boolean; muted?: boolean };

export type MenuLabels = {
    // settings: the item that opens the settings window (#1236).
    start: string; stop: string; panel: string; main: string; settings: string; quit: string;
    // The item that ends an open Talk AI conversation, there only while one is open (#1501).
    talk_ai_stop: string;
    // The top bar's Stop speech and Mute, at the top of the menu too (#1521).
    stop_speech: string; mute: string;
    // The monitor submenu: its title, the primary monitor, the word before a monitor's number,
    // and a chosen monitor that is not connected now.
    monitor: string; primary: string; display: string; missing: string;
};

// The six main switches, in the order the handle's hexagram shows them clockwise from the top.
export const FEATURES = ["mic", "translation", "tts", "rvc", "listening", "ocr"] as const satisfies readonly CompanionFeatureId[];
export type Feature = (typeof FEATURES)[number];
// The main switch a feature of the companion's is.
const switchOf = (feature: Feature): FeatureSwitchId => {
    const found = FEATURE_SWITCHES.find(item => item.companion === feature);
    if (!found) throw new TypeError(`${feature} is not a main switch`);
    return found.id;
};
// The same switches in the order the main screen lists them (the catalog, logics/catalog/features.ts):
// the control panel shows them so, under the main screen's names (#1235).
export const MAIN_SCREEN_ORDER: readonly Feature[] = FEATURE_SWITCHES.map(feature => feature.companion);

// Talk AI's open conversation (#1501): what the control panel, the tray menu and the sending pill
// show while one is open. Fixed flags and the service's name only, never what was said or heard
// (docs/spec/cross-cutting.md). active: connecting or connected; ready: connected.
export type TalkAiState = {
    active: boolean; ready: boolean; sending_audio: boolean; sending_screen: boolean; share_output: boolean;
    // The user ends each turn: "Done speaking" is offered.
    manual_turns: boolean;
    provider_name: string;
    // The session is the proxy conversation (#1565), and what it does by the core's fixed codes:
    // never what was heard or answered.
    proxy: boolean;
    proxy_state: ProxyState | null;
};
export const NO_TALK_AI: TalkAiState = Object.freeze({
    active: false, ready: false, sending_audio: false, sending_screen: false, share_output: false, manual_turns: false, provider_name: "",
    proxy: false, proxy_state: null,
});
// What the panel, the tray menu and the pill may ask of an open conversation. None starts one.
// talk_ai_resume asks a proxy session that holds back to listen again (#1565).
export const TALK_AI_ACTIONS = ["talk_ai_stop", "talk_ai_interrupt", "talk_ai_end_turn", "talk_ai_resume"] as const;
export type TalkAiAction = (typeof TALK_AI_ACTIONS)[number];
const isTalkAiAction = (value: unknown): value is TalkAiAction => TALK_AI_ACTIONS.some(action => action === value);

// The top bar's Stop speech and Mute (#1521), as the main window has them (useVoiceControls.ts):
// whether there is speech to stop and how a press of it is answered, and the route's mute. The panel
// and the tray menu offer both at their top, so that the voice can be silenced from the tray at once.
export type VoiceState = {
    stop_offered: boolean; stop_phase: StopPhase;
    // mute_known: the core reported the route's mute (only then is Mute a toggle); resume_blocked:
    // muted, and unmuting waits for the route to be ready.
    mute_known: boolean; muted: boolean; resume_blocked: boolean;
};
export const NO_VOICE: VoiceState = Object.freeze({ stop_offered: false, stop_phase: "idle", mute_known: false, muted: false, resume_blocked: false });
// What the panel and the tray menu may ask of them: the same presses as the top bar's. Mute and
// Unmute each ask only for their own change, so a press made on a state that changed since does
// not undo it.
export const VOICE_ACTIONS = ["stop_speech", "mute", "unmute"] as const;
export type VoiceAction = (typeof VOICE_ACTIONS)[number];
const isVoiceAction = (value: unknown): value is VoiceAction => VOICE_ACTIONS.some(action => action === value);

// A saved phrase the control panel offers (#445): its slot, and its words on one line (the name of
// its audio's file when it has no words), and whether its audio plays in place of reading it aloud
// (#1746).
export type PhraseButton = { id: SavedPhraseId; label: string; audio?: boolean };

export type CompanionStatus = {
    ready: boolean;
    language: Language;
    menu: MenuLabels;
    // The screen edge the hexagram hides at (TRAY_COMPANION_EDGE).
    edge: Edge;
    // The monitor it shows on, by the system's name for it; empty for the primary one
    // (TRAY_COMPANION_MONITOR).
    monitor: string;
    // Whether the hexagram has told that the wheel turns it (TRAY_COMPANION_WHEEL_HINT_SHOWN);
    // null until the main window has the setting (#536).
    hinted: boolean | null;
    // How far the hexagram was turned, in points of 60° (TRAY_COMPANION_ROTATION, 0 to 5, #1502).
    turns: number;
    // The app's theme (#965, #1105), for the control panel; null means the default theme.
    theme: ThemeSetting | null;
    // The saved phrases with words or audio in them, in their order (#445, #1746).
    phrases: PhraseButton[];
    // Talk AI's open conversation (#1501); missing from a shell that does not say it.
    talk_ai?: TalkAiState;
    // Stop speech and Mute (#1521); missing from a shell that does not say them.
    voice?: VoiceState;
} & Record<Feature, Switch>;

// A store value as the main window's hooks hand it over: { state: "ok" | "pending", data }.
type StoreValue = { state?: string; data?: unknown } | null | undefined;

// What the panel, the hexagram and the tray may ask the main window to do: one toggle per switch,
// and (from the hexagram's common settings) the edge the hexagram hides at.
export type ToggleAction = `toggle_${Feature}`;
export type EdgeAction = `edge_${Edge}`;
// A monitor chosen in the tray menu: `monitor:<name>`, empty for the primary monitor.
export type MonitorAction = `monitor:${string}`;
// How far the hexagram was turned, to keep (TRAY_COMPANION_ROTATION, #1502): 0 to 5 points.
export const TURN_ACTIONS = ["turn_0", "turn_1", "turn_2", "turn_3", "turn_4", "turn_5"] as const;
export type TurnAction = (typeof TURN_ACTIONS)[number];
export const turnAction = (turns: number): TurnAction => TURN_ACTIONS[((Math.round(turns) % 6) + 6) % 6];
// The hexagram has told, the first time it came out, that the wheel turns it (#536).
export const WHEEL_HINT_SEEN = "wheel_hint_seen";
// A saved phrase's slot (#445): the main window sends its phrase as typed text.
export type CompanionAction = ToggleAction | EdgeAction | MonitorAction | TurnAction | typeof WHEEL_HINT_SEEN | SavedPhraseId | TalkAiAction | VoiceAction;
export const actionFor = (feature: Feature): ToggleAction => `toggle_${feature}`;
// Each feature's main switch (the catalog's switch_id).
export const SWITCH_IDS: Readonly<Record<Feature, FeatureSwitchId>> = Object.freeze({
    mic: switchOf("mic"), translation: switchOf("translation"), listening: switchOf("listening"),
    ocr: switchOf("ocr"), tts: switchOf("tts"), rvc: switchOf("rvc"),
});
// A switch's name, as the main screen's switch shows it (main_page.<switch_id>).
export const switchLabelKey = (feature: Feature) => featureLabelKey(SWITCH_IDS[feature]);
export const edgeAction = (edge: Edge): EdgeAction => `edge_${edge}`;

// What the panel shows as the state of the app as a whole: starting, some of the six switches on
// (active), or all off (#1503). It said idle while the microphone was off, also with listening,
// text to speech, the voice changer or chat reading on.
export type PanelState = "starting" | "active" | "idle";

const toSwitch = (value: StoreValue, blocked = false): Switch => ({ on: value?.data === true, pending: value?.state === "pending", blocked });

// What the main window reports (#1352): each switch as its main page shows it, the menu's words
// in the UI language, Talk AI's open conversation (#1501), and Stop speech and Mute (#1521).
export type CompanionReport = { menu: MenuLabels; talk_ai: TalkAiState; voice: VoiceState } & Record<Feature, Switch>;
export const companionReport = ({ mic, translation, listening, ocr, tts, rvc, blocked = {}, micMuted = false, talkAi = NO_TALK_AI, stop, mute, t }: {
    mic: StoreValue;
    translation: StoreValue;
    listening?: StoreValue;
    ocr?: StoreValue;
    // Already worked out by the logic, for the main page too (logics/voice/useVoiceControls.ts).
    tts?: Partial<Switch>;
    rvc?: Partial<Switch>;
    // The switches whose main switch is greyed out now (activeSwitchBlock).
    blocked?: Partial<Record<Feature, boolean>>;
    // Mic input is on while Mute is on (micMuted, logics/voice/useVoiceControls.ts).
    micMuted?: boolean;
    // companionTalkAi (logics/talk_ai/talkAi.ts).
    talkAi?: TalkAiState;
    // The top bar's Stop speech and Mute, as the logic works them out (useVoiceControls.ts, #1521).
    stop?: { offered: boolean; phase: StopPhase };
    mute?: { known: boolean; muted: boolean; resumeBlocked: boolean };
    t: (key: string) => string;
}): CompanionReport => ({
    mic: { ...toSwitch(mic, blocked.mic === true), muted: micMuted },
    translation: toSwitch(translation, blocked.translation === true),
    listening: toSwitch(listening, blocked.listening === true),
    ocr: toSwitch(ocr, blocked.ocr === true),
    tts: { on: tts?.on === true, pending: tts?.pending === true, blocked: blocked.tts === true },
    rvc: { on: rvc?.on === true, pending: rvc?.pending === true, blocked: blocked.rvc === true },
    menu: {
        start: t("companion.menu_start"),
        stop: t("companion.menu_stop"),
        panel: t("companion.menu_panel"),
        main: t("companion.menu_main"),
        settings: t("companion.menu_settings"),
        quit: t("companion.menu_quit"),
        monitor: t("companion.menu_monitor"),
        primary: t("companion.menu_monitor_primary"),
        display: t("companion.menu_monitor_display"),
        missing: t("companion.menu_monitor_missing"),
        talk_ai_stop: t(talkAi.proxy ? "companion.menu_talk_ai_proxy_stop" : "companion.menu_talk_ai_stop"),
        // The same names as the top bar's buttons: Mute has one name everywhere.
        stop_speech: t("voice_ui.topbar_stop"),
        mute: t("voice_ui.mute_row"),
    },
    talk_ai: talkAi,
    voice: {
        stop_offered: stop?.offered === true, stop_phase: stop?.phase ?? "idle",
        mute_known: mute?.known === true, muted: mute?.muted === true, resume_blocked: mute?.resumeBlocked === true,
    },
});
export const panelState = (status: CompanionStatus | null): PanelState => {
    if (!status?.ready) return "starting";
    return onCount(status) > 0 ? "active" : "idle";
};

// How many of the six switches are on: the panel says it beside its state (#1503).
export const onCount = (status: CompanionStatus | null): number =>
    status ? FEATURES.filter(feature => status[feature]?.on === true).length : 0;

export type Toggles = {
    // The main switches the core turns, by the catalog's id (useMainFunction's switches, #1580).
    switches?: Partial<Readonly<Record<ToggledSwitchId, { readonly toggle: () => void }>>>;
    // The main page's own handlers, with their checks and notices; null before it has rendered.
    toggleTts?: (() => unknown) | null;
    toggleRvc?: (() => unknown) | null;
    // Save TRAY_COMPANION_EDGE and TRAY_COMPANION_MONITOR, as the appearance page does.
    setEdge?: (edge: Edge) => unknown;
    setMonitor?: (monitor: string) => unknown;
    // Save TRAY_COMPANION_WHEEL_HINT_SHOWN as true: the hexagram has told of the wheel (#536).
    setHinted?: () => unknown;
    // Save TRAY_COMPANION_ROTATION: how far the hexagram was turned (#1502).
    setTurns?: (turns: number) => unknown;
    // True when the feature's switch cannot be turned on now (its main switch is greyed out
    // with a reason); the caller tells the user why, and the toggle is not run.
    refuse?: (feature: Feature) => boolean;
    // Sends a saved phrase as typed text (#445, savedPhraseActions); false when nothing went out.
    sendSavedPhrase?: ((id: SavedPhraseId) => boolean) | null;
    // Talk AI's actions on an open conversation (#1501, talkAiActions).
    talkAi?: Partial<Record<TalkAiAction, (() => unknown) | null>>;
    // The top bar's Stop speech, Mute and Unmute (#1521, voiceControls).
    voice?: Partial<Record<VoiceAction, (() => unknown) | null>>;
};

// Requests the panel, the handle and the tray may queue; anything else is ignored. Each one
// runs the same toggle as the main window's switch, so its consents and checks still apply.
export const runAction = (action: unknown, toggles: Toggles): boolean => {
    if (isSavedPhraseId(action)) return toggles.sendSavedPhrase?.(action) === true;
    if (isTalkAiAction(action) || isVoiceAction(action)) {
        const run = isTalkAiAction(action) ? toggles.talkAi?.[action] : toggles.voice?.[action];
        if (!run) return false;
        run();
        return true;
    }
    if (action === WHEEL_HINT_SEEN) {
        if (!toggles.setHinted) return false;
        toggles.setHinted();
        return true;
    }
    const turns = TURN_ACTIONS.indexOf(action as TurnAction);
    if (turns >= 0) {
        if (!toggles.setTurns) return false;
        toggles.setTurns(turns);
        return true;
    }
    // The app checked the monitor against those connected before queuing it.
    if (typeof action === "string" && action.startsWith("monitor:")) {
        if (!toggles.setMonitor) return false;
        toggles.setMonitor(action.slice("monitor:".length));
        return true;
    }
    if (typeof action === "string" && action.startsWith("edge_")) {
        const edge = action.slice("edge_".length);
        if (!isEdge(edge) || !toggles.setEdge) return false;
        toggles.setEdge(edge);
        return true;
    }
    // A switch's action names it by its tray companion id (the catalog's companion): the core's own
    // switch, or the main page's voice switch.
    const feature = typeof action === "string" && action.startsWith("toggle_") ? featureOfCompanion(action.slice("toggle_".length)) : undefined;
    if (!feature) return false;
    const voice: Readonly<Record<string, (() => unknown) | null | undefined>> = { tts: toggles.toggleTts, rvc: toggles.toggleRvc };
    const toggle = feature.toggle !== null ? toggles.switches?.[feature.id]?.toggle : voice[feature.id];
    if (!toggle) return false;
    if (toggles.refuse?.(feature.companion)) return false;
    toggle();
    return true;
};
