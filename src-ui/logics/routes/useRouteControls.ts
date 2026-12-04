import { atom, getDefaultStore } from "jotai";
import type { Getter } from "jotai";
import { selectAtom } from "jotai/utils";
import { Atom_IsOpenedConfigPage, Atom_IsSoftwareUpdating, Atom_MainFunctionsStateMemory, Atom_SwitchBlocks, Atom_SwitchStates } from "@store";
import { requestCommand } from "../common/ipcClient.ts";
import { settingAtomOf } from "../configs/config_page_setter/ui_config_setter.ts";
import { setMainSwitch } from "../main/useMainFunction.ts";
import { send as sendVoice, voice } from "../voice/useVoice.ts";
import { rvcSwitchAtom, ttsSwitchAtom, voiceControls } from "../voice/useVoiceControls.ts";
import { actionChanges, DEFAULT_CORE_ROUTES, outputVolumeOf, parseVrRouteAction, vrRoutesOf } from "./routeSwitches.ts";
import type { CoreRouteSwitches, InputSwitchId, RouteChange, RouteSources, VrRoutes } from "./routeSwitches.ts";

// The VR panel's route switches as the main window holds them (#1077): what the panel shows
// (vrRoutesAtom, mirrored as VrRoutes) and what its presses do (runVrRouteAction). The presses go
// through the main window's own switches, as the launcher's do, so each keeps its checks: a switch
// whose setup is missing does not start, and a refusal is said as a notice on the desktop.

const isCoreRoutes = (value: unknown): value is CoreRouteSwitches =>
    typeof value === "object" && value !== null && Object.keys(DEFAULT_CORE_ROUTES).every(id => id in value);

// Everything the routes are drawn from, read from the main window's atoms.
const sourcesOf = (get: Getter): RouteSources => {
    const states = get(Atom_SwitchStates);
    const toggled = (id: "transcription_send" | "transcription_receive" | "ocr") =>
        ({ on: states[id].data === true, pending: states[id].state === "pending" });
    const tts = get(ttsSwitchAtom), rvc = get(rvcSwitchAtom);
    const blocks = get(Atom_SwitchBlocks).data;
    const reasons: Partial<Record<InputSwitchId | "translation", string>> = {};
    for (const id of ["translation", "transcription_send", "transcription_receive", "ocr", "tts", "rvc"] as const) {
        const block = blocks[id];
        if (block) reasons[id] = block.reason;
    }
    const routes = get(settingAtomOf("RouteSwitches")).data;
    // Not known before the core's first answer: no speech mode then.
    const settings = get(voice.atoms.settings) ?? {};
    return {
        translation: states.translation.data === true,
        switches: {
            transcription_send: toggled("transcription_send"), transcription_receive: toggled("transcription_receive"), ocr: toggled("ocr"),
            tts: { on: tts.on, pending: tts.pending }, rvc: { on: rvc.on, pending: rvc.pending },
        },
        sendToVrc: get(settingAtomOf("EnableSendMessageToVrc")).data === true,
        smallLog: get(settingAtomOf("IsEnabledOverlaySmallLog")).data === true,
        largeLog: get(settingAtomOf("IsEnabledOverlayLargeLog")).data === true,
        voice: { mode: settings.mode, mic_mode: settings.mic_mode, conversion: settings.conversion, direct_policy: settings.direct_policy },
        routes: isCoreRoutes(routes) ? routes : DEFAULT_CORE_ROUTES,
        blocks: reasons,
        volumes: { tts: outputVolumeOf(get(settingAtomOf("TtsOutputVolume")).data), rvc: outputVolumeOf(get(settingAtomOf("RvcOutputVolume")).data) },
    };
};

const sourcesAtom = atom(sourcesOf);

// What the panel draws; the same object while it reads the same (the voice status is polled every
// second).
export const vrRoutesAtom = selectAtom(atom(get => vrRoutesOf(get(sourcesAtom))), value => value,
    (a, b) => JSON.stringify(a) === JSON.stringify(b));

// One change, made with the main window's own press of it, and whether the core took it. A change
// of a setting (a route switch, sending to VRChat, a log) waits for the core's answer, so that the
// next change, and the next press, reads it (below).
const run = async (change: RouteChange): Promise<boolean> => {
    if (change.kind === "route_switches") {
        return (await requestCommand("/set/data/route_switches", change.value)).ok;
    }
    if (change.kind === "toggle") {
        return (await requestCommand(`/set/${change.on ? "enable" : "disable"}/${change.endpoint}`)).ok;
    }
    if (change.kind === "output_volume") {
        return (await requestCommand(`/set/data/${change.id}_output_volume`, change.value)).ok;
    }
    apply(change);
    return true;
};

// A change that only stops something: made also after a change before it was refused, and while the
// settings pause the main features.
const onlyStops = (change: RouteChange): boolean => change.kind === "stop_voice" || (change.kind === "switch" && !change.on);

const apply = (change: Exclude<RouteChange, { kind: "route_switches" | "toggle" | "output_volume" }>): void => {
    switch (change.kind) {
        case "switch": {
            // The voice switches' presses have no direction (useVoiceControls.ts). An off presses
            // one that is on or starting (the press then cancels the start), never one that is
            // stopping, which the press would start again; an on presses one that is off and
            // waits for nothing.
            const store = getDefaultStore();
            if (change.id === "tts" || change.id === "rvc") {
                const id = change.id;
                const target = id === "tts" ? ttsSwitchAtom : rvcSwitchAtom;
                const toggle = id === "tts" ? voiceControls.toggleTts : voiceControls.toggleRvc;
                const voiceSwitch = store.get(target);
                const starting = id === "tts" ? voice.get("ttsPending")?.intent === true
                    : voice.get("directPending")?.intent === true || (voice.get("directOwner") === "rvc" && voice.get("directState").pending === true);
                // The latest wish wins: an on still waiting for a stop is let go.
                onAfterVoiceStop.get(id)?.();
                if (!change.on) {
                    if (voiceSwitch.on || starting) toggle();
                    return;
                }
                if (!voiceSwitch.on && !voiceSwitch.pending) { toggle(); return; }
                // On while it stops (a preset after "stop all"): pressed once the stop is done. A
                // switch may still read on while it stops (its stop not answered yet).
                if (!starting && (!voiceSwitch.on || voiceSwitch.pending)) {
                    const stop = store.sub(target, () => {
                        const now = store.get(target);
                        if (now.pending) return;
                        stop();
                        onAfterVoiceStop.delete(id);
                        // Not while the settings or an update pause the route presses meanwhile.
                        if (!now.on && !routesPaused()) toggle();
                    });
                    onAfterVoiceStop.set(id, () => { stop(); onAfterVoiceStop.delete(id); });
                }
                return;
            }
            setMainSwitch(change.id, change.on, routesPaused);
            return;
        }
        case "voice_settings":
            void sendVoice("/set/data/voice_settings", change.value);
            return;
        case "stop_voice":
            voiceControls.pressStop();
            return;
    }
};

// The presses of the routes and presets waiting or running, one after another, and how many times
// "stop all" was pressed: a press made before a stop all does nothing more after it.
let presses: Promise<void> = Promise.resolve();
let stops = 0;
// The voice switches asked on while they stopped, each with the way to let that wish go.
const onAfterVoiceStop = new Map<"tts" | "rvc", () => void>();
// Whether the settings page (or the app updating itself) pauses the route presses now.
const routesPaused = (): boolean => {
    const store = getDefaultStore();
    return store.get(Atom_IsOpenedConfigPage).data === true || store.get(Atom_IsSoftwareUpdating).data === true;
};

// A press of the panel's routes (vr-panel-route), with the state of the moment. One of another shape
// does nothing. `paused`: the settings pause the main features, so only "stop all" and a volume are
// taken.
export const runVrRouteAction = (payload: unknown, paused = false): boolean => {
    const action = parseVrRouteAction(payload);
    if (!action || (paused && !("stop_all" in action) && !("volume" in action))) return false;
    // A volume starts nothing and waits for no route: it is sent at once, also while the settings
    // pause the routes, and the core's answer is the setting's (the main window's own request, #1837
    // decision 5 (a)). Not while the app updates itself: what shows the panel the volume in use
    // (VrRoutesController) does not run then, so the panel would keep the level it had.
    if ("volume" in action) {
        if (getDefaultStore().get(Atom_IsSoftwareUpdating).data === true) return false;
        void run({ kind: "output_volume", id: action.volume, value: action.value }).catch(console.error);
        return true;
    }
    const store = getDefaultStore();
    const changesNow = () => actionChanges(sourcesOf(target => store.get(target)), action);
    if ("stop_all" in action) {
        // At once, and ahead of every press still waiting: none of them goes on after it, and a
        // press after it does not wait for them. A route switch one of them already sent may still
        // be answered; the core takes the requests of one setting in the order they came.
        stops += 1;
        presses = Promise.resolve();
        for (const letGo of [...onAfterVoiceStop.values()]) letGo();
        for (const change of changesNow()) void run(change).catch(console.error);
    } else {
        // One press after another, each with the state of its own moment, and its changes in order:
        // a route switch is saved before what follows it, so that turning sending to VRChat on for
        // one chatbox route comes after the other route was kept off (routeSwitches.ts). The core
        // takes requests of different settings side by side, so the order is kept here.
        // A change the core refused leaves the rest of the press to what only stops something, and
        // so do the settings opened (or the app updating itself) while the press waited: an input
        // is not started then, and one the press turns off still is.
        const stopsWhenPressed = stops;
        const stopped = () => stops !== stopsWhenPressed;
        presses = presses.then(async () => {
            let refused = false;
            for (const change of changesNow()) {
                if (stopped()) return;
                if ((refused || routesPaused()) && !onlyStops(change)) continue;
                if (!(await run(change))) refused = true;
            }
        }).catch(console.error);
    }
    // The settings page brings back on leaving what it paused (ConfigPageCloseTriggerController).
    // "Stop all" pressed meanwhile stops the inputs for good: they are not brought back.
    if ("stop_all" in action) {
        store.set(Atom_MainFunctionsStateMemory, previous =>
            ({ ...previous, data: { ...previous.data, transcription_send: false, transcription_receive: false } }));
    }
    return true;
};

export type { VrRoutes };
