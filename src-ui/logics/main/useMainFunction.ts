import { getDefaultStore, useAtomValue } from "jotai";
import { windowContext, sessionRegistry } from "@store";
import type { AtomPayload, AtomState, UpdateOptions } from "@store";

import {
    Atom_IsOpenedConfigPage,
    Atom_SwitchStates,
    SWITCH_STATES,
    updateStore_ForegroundStatus,
    useStore_ForegroundStatus,
} from "@store";
import { requestCommand, sendCommand } from "../common/ipcClient.ts";
import { registerReceivers } from "../state/domainReceivers.ts";
import { TOGGLED_SWITCHES, toggleEndpoints } from "../catalog/index.ts";
import type { ToggledFeature, ToggledSwitchId } from "../catalog/index.ts";

// Why a switch changes when it is not the user pressing it: settings pause the inputs while
// they are open and bring them back on leaving.
export interface SwitchIntent {
    reason: "settings_pause" | "settings_resume";
}

type UpdateSwitch = (payload: AtomPayload<boolean>, options?: UpdateOptions) => void;

// A main switch the core turns (the catalog's toggle, #1580), as the main window, the VR panel and
// the controllers press it: its state, and the presses that send its enable or disable.
export interface MainSwitch {
    // Whether it is on, and whether a change is on its way.
    readonly current: AtomState<boolean>;
    // Turns it the other way, unless a change is already on its way.
    readonly toggle: () => void;
    // Turns it on or off; intent says why when it is not the user pressing it.
    readonly set: (to_enable: boolean, intent?: SwitchIntent) => void;
    readonly update: UpdateSwitch;
    // Marks a change on its way, before it is sent.
    readonly pending: () => void;
}
export type MainSwitches = Readonly<Record<ToggledSwitchId, MainSwitch>>;

// Each window sets windowContext.appWindow at its start, before anything can press a switch.
const windowOf = (appWindow: typeof windowContext.appWindow) => {
    if (!appWindow) throw new TypeError("This window's handle is not set");
    return appWindow;
};

// The switches turned off while their start was not answered yet (setMainSwitch, #1077). The core
// gives up an off that waits about 20 seconds for the start (423) while a speech server may take
// longer to be ready, so a start that still answers "on" afterwards is turned off then.
const offAfterStart = new Set<ToggledSwitchId>();
// The switches asked on while they stopped (a VR preset after "stop all", #1077): turned on once the
// stop answers "off", unless what asked says it is paused then (the app updating itself: the main
// window knows it, the VR panel, which shares this module, is not told).
const onAfterStop = new Map<ToggledSwitchId, () => boolean>();

// What takes a switch's answers: its atom's update, named after the atom as the IPC reference names
// it (updateTranslationStatus and the others).
const receiverOf = (feature: ToggledFeature) => {
    const name = `update${feature.toggle.state}`;
    const [, disable] = toggleEndpoints(feature.toggle);
    return { [name]: (enabled: boolean, endpoint: string) => {
        SWITCH_STATES[feature.id].update(enabled);
        const store = getDefaultStore();
        const startAnsweredOn = offAfterStart.delete(feature.id) && enabled === true;
        // An on asked while it stopped waits for the stop's own answer, not a start's: the core
        // stamps a recognition's start as it arrives, and a stop still waiting moves that stamp on
        // (realtime_stale_start), so the on is sent only once the stop is done. It is not made while
        // the settings pause the main features (they bring back what they paused when they close),
        // nor while what asked is paused.
        const askerPaused = endpoint === disable ? onAfterStop.get(feature.id) : undefined;
        if (askerPaused) onAfterStop.delete(feature.id);
        const paused = store.get(Atom_IsOpenedConfigPage).data === true || askerPaused?.() === true;
        const wanted = startAnsweredOn ? false : askerPaused && enabled === false && !paused ? true : null;
        if (wanted === null) return;
        const current = store.get(Atom_SwitchStates)[feature.id];
        mainSwitch(feature, current, sendCommand).set(wanted);
    } }[name];
};

// The window kept on top, registered with the main switches (domainReceivers.ts, #1326).
const foreground = {
    updateForegroundStatus: (enabled: boolean) => { updateStore_ForegroundStatus(enabled); },
    // The saved value from /run/initialization_complete: put the window back on top.
    restoreForeground: async (is_foreground_enabled: unknown) => {
        if (is_foreground_enabled !== true) {
            updateStore_ForegroundStatus(false);
            return;
        }
        try {
            await windowOf(windowContext.appWindow).setAlwaysOnTop(true);
            updateStore_ForegroundStatus(true);
        } catch (e) {
            updateStore_ForegroundStatus(false);
            console.error(e);
        }
    },
};
// Whether each main switch is on, as the core answers its enable and disable (the catalog).
registerReceivers(getDefaultStore(), "mainFunction", {
    "/get/data/foreground": foreground.restoreForeground,
    "/set/enable/foreground": foreground.updateForegroundStatus,
    "/set/disable/foreground": foreground.updateForegroundStatus,
    ...Object.fromEntries(TOGGLED_SWITCHES.flatMap(feature => {
        const receive = receiverOf(feature);
        return toggleEndpoints(feature.toggle).map(endpoint => [endpoint, receive]);
    })),
});

// One switch's presses, with its state as the window read it. They write the switch's atom on the
// window's store, which is every hook's store (the app has no jotai Provider).
const mainSwitch = (feature: ToggledFeature, current: AtomState<boolean>, send: (endpoint: string, intent?: SwitchIntent) => unknown): MainSwitch => {
    const { update } = SWITCH_STATES[feature.id];
    const pending = () => { update(previous => previous.data, { set_state: "pending" }); };
    const [enable, disable] = toggleEndpoints(feature.toggle);
    const stopped = () => !windowContext.is_vr_panel && (!sessionRegistry.backend_subprocess || sessionRegistry.backend_stopped);
    // intent says why, when it is not the user pressing the switch: settings
    // pause the inputs while they are open ({ reason: "settings_pause" }) and
    // bring them back on leaving ({ reason: "settings_resume" }).
    const set = (to_enable: boolean, intent?: SwitchIntent) => {
        if (stopped()) return;
        pending();
        send(to_enable ? enable : disable, intent);
    };
    const toggle = () => {
        if (stopped()) return;
        // updater は data を返す必要がある(returnしないとdataがundefinedになる)。
        // またsetFn(バックエンドへの送信という副作用)はupdater内で呼ばず、
        // dataを変更せずstateのみpendingにしてから同期的に外側で呼び出す。
        const next: { enabled?: boolean } = {};
        update(prev_state => {
            if (prev_state.state === "ok") {
                next.enabled = !prev_state.data;
            }
            return prev_state.data;
        }, { set_state: "pending" });
        if (next.enabled !== undefined) {
            set(next.enabled);
        }
    };
    return { current, toggle, set, update, pending };
};

// Turns a main switch the core turns on or off from outside React (the VR panel's route switches,
// #1077), with its state of the moment: nothing when it already is so. A change on its way waits,
// but for one exception: a switch that is off and on its way on (a start not answered yet) is
// turned off at once, so that "Stop all" leaves it off however the start ends. The core takes the
// requests in order, as it does a second press of the main window's switch while it starts.
// `paused` says, when a stop answers, whether an on asked meanwhile is to wait for what paused it.
export const setMainSwitch = (id: ToggledSwitchId, on: boolean, paused: () => boolean = () => false): void => {
    const feature = TOGGLED_SWITCHES.find(candidate => candidate.id === id);
    if (!feature) return;
    const current = getDefaultStore().get(Atom_SwitchStates)[id];
    const pending = current.state === "pending";
    const startingOn = pending && current.data !== true;
    // Whether an off was already sent while this start waits ("stop all" during a start).
    const offSent = offAfterStart.has(id);
    // The latest wish wins: an off after an on still waiting cancels it, and the other way round.
    if (on) offAfterStart.delete(id);
    else onAfterStop.delete(id);
    // On while it stops, or after that off: the stop goes on, and the switch is turned on once the
    // stop answers. An on sent before would reach the core while the stop waits, and a
    // recognition's start would then be stale (realtime_stale_start).
    if (on && pending && (!startingOn || offSent)) {
        onAfterStop.set(id, paused);
        return;
    }
    if (pending ? !(startingOn && !on) : current.data === on) return;
    // A start that answers "on" after this off is turned off again when it does.
    if (startingOn) offAfterStart.add(id);
    // An off the core refused (it gives up an off that waits for a start, 423) is never answered
    // "off": an on asked after it is let go then, so that it does not turn on a later off. The
    // start, which goes on, answers the switch.
    const sendOff = (endpoint: string, intent?: SwitchIntent) => {
        void requestCommand(endpoint, intent).then(reply => { if (!reply.ok) onAfterStop.delete(id); });
    };
    mainSwitch(feature, current, on ? sendCommand : sendOff).set(on);
};

export const useMainFunction = () => {
    const appWindow = windowContext.appWindow;

    const {
        currentForegroundStatus,
        updateForegroundStatus,
        pendingForegroundStatus,
    } = useStore_ForegroundStatus();

    const windowToChange = () => windowOf(appWindow);

    // Every main switch the core turns, by the catalog's id.
    const states = useAtomValue(Atom_SwitchStates);
    const switches: MainSwitches = Object.freeze(Object.fromEntries(TOGGLED_SWITCHES.map(feature =>
        [feature.id, mainSwitch(feature, states[feature.id], sendCommand)]))) as MainSwitches;

    const toggleForeground = async () => {
        if (currentForegroundStatus.state === "pending") return;
        pendingForegroundStatus();
        const is_foreground_enabled = !currentForegroundStatus.data;
        try {
            await windowToChange().setAlwaysOnTop(is_foreground_enabled);
            updateForegroundStatus(is_foreground_enabled);
            // The window is already changed; the sidecar only remembers it for the next start.
            void sendCommand(is_foreground_enabled ? "/set/enable/foreground" : "/set/disable/foreground");
        } catch (e) {
            updateForegroundStatus(currentForegroundStatus.data);
            console.error(e);
        }
    };

    const { restoreForeground } = foreground;

    return {
        switches,

        currentForegroundStatus,
        toggleForeground,
        restoreForeground,
        updateForegroundStatus,

    };
};
