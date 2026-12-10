import { atom, getDefaultStore, useAtomValue } from "jotai";
import type { Atom, Getter } from "jotai";
import { selectAtom } from "jotai/utils";
import i18next from "i18next";
import { sessionRegistry, Atom_SwitchBlocks } from "@store";
import { notices } from "../common/useNotificationStatus.ts";
import { voice, send, sourceKey } from "./useVoice.ts";
import { voiceAudition } from "./useVoiceAudition.ts";
import { virtualMic } from "./useVirtualMic.ts";
import { stopVoice, press } from "./useStopVoice.ts";
import { somethingToStop } from "./stopVoice.ts";
import type { StopPhase } from "./stopVoice.ts";
import { directRouteReady, resumeAllowed, usesOutputDevice } from "./routeState.ts";
import { rvcStartOptions } from "./rvcStartOptions.ts";
import { voiceErrorText } from "../errors/errorText.ts";
import { serverStageOf } from "../main/serverWait.ts";
import type { ServerStage } from "../main/serverWait.ts";

// The text to speech and voice changer switches, the stop and the mute (#1329): their state and
// what a press of each does, worked out here from the voice domains and nowhere else. The main
// page's switches and stop bar draw them, and the hotkeys, the tray companion and the VR panel's
// launcher press them, all through the same functions, so each works whether the sidebar is drawn
// or not (while the app updates itself, for one). Each press reads the state of the moment it
// happens, never the state of an earlier render.

// A switch as every view of it shows it: on, and whether a change is on its way.
export type VoiceSwitchState = { readonly on: boolean; readonly pending: boolean };
// The main page's switch adds: whether its state is known yet (the core sent its generation or an
// observation), and for text to speech, how far a bundled server it starts for an ON has come, null
// while it waits for none (#1393).
export type VoiceSwitch = VoiceSwitchState & { readonly known: boolean; readonly serverStage: ServerStage | null };
// The top bar's stop: whether there is something to stop, and how a press is being answered (stopVoice.ts).
export type VoiceStopState = { readonly offered: boolean; readonly phase: StopPhase };
// The route's mute: whether the core reported its state (only then is the button a toggle), whether
// it is muted, and whether resuming must wait for the route to be ready.
export type VoiceMuteState = { readonly known: boolean; readonly muted: boolean; readonly resumeBlocked: boolean };

// What the VR panel's launcher shows of the text to speech switch and the stop (#1314, V-4).
export type VrVoiceControls = { readonly tts: VoiceSwitchState; readonly stop: VoiceStopState };

// Two values of one reader, each field the same: one reader always gives the same fields.
const sameFields = <T extends object>(a: T, b: T): boolean => Object.entries(a).every(([key, value]) => Object.is(value, Reflect.get(b, key)));
// A value worked out from the domains' atoms that stays the same object while it reads the same: the
// voice status is polled every second, and a poll that changes nothing here draws and reports nothing.
const steady = <T extends object>(read: (get: Getter) => T, same: (a: T, b: T) => boolean = sameFields): Atom<T> =>
    selectAtom(atom(read), value => value, same);

// Direct voice is the voice changer's while its input is converted by RVC.
const rvcOwnsInput = (get: Getter) => get(voice.atoms.directOwner) === "rvc";

export const ttsSwitchAtom = steady<VoiceSwitch>(get => {
    const status = get(voice.atoms.status), pending = get(voice.atoms.ttsPending);
    return { on: status.tts_enabled === true, pending: !!pending || !!status.tts_stopping,
        known: Number.isSafeInteger(status.tts_generation),
        // A core that names no stage has not come far.
        serverStage: pending?.intent && status.tts_server_starting === true ? serverStageOf(status.tts_server_stage) ?? "launching" : null };
});

export const rvcSwitchAtom = steady<VoiceSwitch>(get => {
    const state = get(voice.atoms.directState), owns = rvcOwnsInput(get);
    return { on: owns && !!state.requested, pending: owns && !!(get(voice.atoms.directPending) || state.pending || state.stopping),
        known: !!state.observation_id, serverStage: null };
});

// Offered while something it stops runs (stopVoice.ts), and while its press is answered.
export const voiceStopAtom = steady<VoiceStopState>(get => {
    const phase = get(stopVoice.atoms.stop).phase;
    const running = somethingToStop({ status: get(voice.atoms.status), audition: get(voiceAudition.atoms.audition), check: get(virtualMic.atoms.check) });
    return { offered: running || phase !== "idle", phase };
});

export const voiceMuteAtom = steady<VoiceMuteState>(get => {
    const route = get(voice.atoms.route), requested = route.requested_muted;
    const known = typeof requested === "boolean", muted = known && requested;
    return { known, muted, resumeBlocked: muted && !resumeAllowed(route) };
});

// What the launcher shows: the text to speech switch and the stop, as the main window has them.
export const vrVoiceControlsAtom = steady<VrVoiceControls>(get => {
    const { on, pending } = get(ttsSwitchAtom);
    return { tts: { on, pending }, stop: get(voiceStopAtom) };
}, (a, b) => sameFields(a.tts, b.tts) && a.stop === b.stop);

// The window's store, read at each call: a test may give the window another one.
const store = () => getDefaultStore();
const t = (key: string, params?: Record<string, unknown>) => i18next.t(key, params);
const ttsName = () => t("main_page.tts");
const rvcName = () => t("main_page.rvc");

// A refusal or failure of a switch, said in the main screen's words: a known code gets its next
// step, other text is shown with the page to check (voiceErrorText, errors/errorText.ts).
const notify = (code: string, page: string) => {
    // After the engine stops, its own notice already says so.
    if (code === "backend_unavailable" && !sessionRegistry.backend_subprocess) return;
    notices.error(voiceErrorText(code, page, t, key => i18next.exists(key)));
};
// A press needs the engine running: before it starts and after it stopped, a press does nothing.
const engineRuns = () => !!sessionRegistry.backend_subprocess && !sessionRegistry.backend_stopped;

const toggleTts = () => {
    if (!engineRuns()) return;
    const status = voice.get("status"), pending = voice.get("ttsPending");
    // An OFF on its way takes no other press; a press while ON is on its way cancels it.
    if (pending?.intent === false) return;
    if (status.tts_enabled || pending?.intent) { void send("/run/disable_tts"); return; }
    if (!Number.isSafeInteger(status.tts_generation)) { notify(t("voice_ui.state_unknown"), ttsName()); return; }
    void send("/run/enable_tts", { generation: status.tts_generation });
};

const toggleRvc = () => {
    if (!engineRuns()) return;
    const state = voice.get("directState"), pending = voice.get("directPending"), owns = voice.get("directOwner") === "rvc";
    if (owns && pending?.intent === false) return;
    if (owns && (state.requested || state.pending || pending?.intent)) { void send("/run/stop_direct_voice"); return; }
    // The input is busy with another start or stop of direct voice.
    if (pending || state.requested || state.pending || state.stopping) { notify(t("voice_ui.input_conflict"), rvcName()); return; }
    if (voice.get("directDraftBlocked")) { notify(t("voice_ui.save_direct_first"), rvcName()); return; }
    const settings = state.settings, sources = voice.get("directSources"), selected = voice.get("selectedSource");
    const source = sources.sources?.find(item => sourceKey(item.id) === selected);
    if (!directRouteReady(voice.get("settings"), state) || !state.observation_id || sources.error || !source ||
        settings?.mode !== "converted" || settings.engine !== "rvc" || !settings.rvc_runtime || !settings.rvc_model) {
        notify(t(usesOutputDevice(state) ? "voice_ui.rvc_not_ready_device" : "voice_ui.rvc_not_ready"), rvcName());
        return;
    }
    void send("/run/start_direct_voice", { source: source.id, mode: "converted", options: rvcStartOptions(settings) });
};

// Pressed only while something runs and no earlier press waits for its answer.
const pressStop = () => {
    const { offered, phase } = store().get(voiceStopAtom);
    if (offered && phase === "idle") void press();
};

// Resume is refused while the route is not ready, for the button and the hotkey alike; the core
// allows it only then.
const toggleMute = () => {
    const { muted, resumeBlocked } = store().get(voiceMuteAtom);
    if (!resumeBlocked) void send(muted ? "/run/resume_voice" : "/run/mute_voice");
};

// The tray's Mute and Unmute (#1521): the same press as the button's, asked only when the route is
// not muted, or is muted, now. A tray menu or a panel drawn from an earlier state does not undo a
// mute that came since.
const pressMute = () => { if (!store().get(voiceMuteAtom).muted) toggleMute(); };
const pressUnmute = () => { if (store().get(voiceMuteAtom).muted) toggleMute(); };

// The presses, one function each, the same for every view and every window of this app's run.
export const voiceControls = Object.freeze({ toggleTts, toggleRvc, pressStop, toggleMute, pressMute, pressUnmute });

// What the launcher's buttons ask for (vr-panel-voice): the same switch and stop as the main
// window's, with the state of the moment; nothing else.
export type VrVoiceAction = "toggle_tts" | "stop";
export const runVrVoiceAction = (action: unknown): boolean => {
    if (action === "toggle_tts") {
        // Safe mode's hold (#1971) as the main window knows it: a press that would start text to
        // speech is not sent while it holds the switch, also when the panel has not shown it yet.
        // A stop, or taking back a start on its way, goes on as before.
        const status = voice.get("status"), pending = voice.get("ttsPending");
        const starts = !status.tts_enabled && !pending;
        if (starts && store().get(Atom_SwitchBlocks).data?.tts?.reason === "resource_budget") {
            notices.error(`${ttsName()}: ${t("main_page.switch_blocked.resource_budget")}`);
            return true;
        }
        toggleTts();
        return true;
    }
    if (action === "stop") { pressStop(); return true; }
    return false;
};

// The switches' refusals and failures, said as a notice wherever the switch was pressed (the
// sidebar, a hotkey, the tray). Only a change is said: an error already said is not said again.
// The main window watches for as long as it runs (VoiceControlsController); it returns the way to
// stop watching.
const rvcInputErrorAtom = atom(get => {
    const error = get(voice.atoms.directState).error;
    return rvcOwnsInput(get) && error ? String(error) : null;
});
export const watchVoiceSwitchErrors = (): (() => void) => {
    const target = store();
    const watch = (source: Atom<string | null>, page: () => string) => target.sub(source, () => {
        const code = target.get(source);
        if (code) notify(code, page());
    });
    const stops = [watch(voice.atoms.ttsError, ttsName), watch(voice.atoms.directError, rvcName), watch(rvcInputErrorAtom, rvcName)];
    return () => { for (const stop of stops) stop(); };
};

export const useVoiceControls = () => ({
    tts: useAtomValue(ttsSwitchAtom), rvc: useAtomValue(rvcSwitchAtom),
    stop: useAtomValue(voiceStopAtom), mute: useAtomValue(voiceMuteAtom), ...voiceControls,
});
