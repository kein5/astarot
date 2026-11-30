import { TOGGLED_SWITCHES } from "../catalog/index.ts";
import type { HookRuntime } from "./hookHarness.ts";

// The main switches the core turns (useMainFunction's switches, #1580), as a test gives them: one
// per switch of the catalog, each with its state (off unless given) and presses that the test notes.
export type SwitchPress = "toggle" | "set" | "update" | "pending";
export interface SwitchStatusStandIn {
    data: unknown;
    state: string;
}

export const mainSwitchesStandIn = (statuses: Readonly<Record<string, SwitchStatusStandIn>> = {},
    pressed: (id: string, press: SwitchPress, ...args: unknown[]) => void = () => {}) =>
    Object.fromEntries(TOGGLED_SWITCHES.map(feature => [feature.id, {
        current: statuses[feature.id] ?? { state: "ok", data: false },
        toggle: () => { pressed(feature.id, "toggle"); },
        set: (...args: unknown[]) => { pressed(feature.id, "set", ...args); },
        update: (...args: unknown[]) => { pressed(feature.id, "update", ...args); },
        pending: () => { pressed(feature.id, "pending"); },
    }]));

// The store's table of them (store.ts SWITCH_STATES and Atom_SwitchStates) on a test's own states,
// by the catalog's id, for a test that runs the real useMainFunction: `store` goes into "@store" and
// `jotai` replaces the runtime's jotai. An update writes the state as the store's does.
export const switchStoreStandIn = (states: Record<string, SwitchStatusStandIn>, jotai: HookRuntime["jotai"]) => {
    const table = { stands_for: "Atom_SwitchStates" };
    const store = {
        Atom_SwitchStates: table,
        SWITCH_STATES: Object.fromEntries(TOGGLED_SWITCHES.map(feature => [feature.id, {
            update: (value: unknown, options?: { set_state?: string }) => {
                const data = typeof value === "function" ? value(states[feature.id]) : value;
                states[feature.id] = { data, state: options?.set_state ?? "ok" };
            },
        }])),
    };
    const read = jotai.useAtomValue;
    return { store, jotai: { ...jotai, useAtomValue: (target: Parameters<typeof read>[0]) => Object.is(target, table) ? { ...states } : read(target) } };
};

// The switches with each press noted under the name the main window's hook gave it before the
// catalog (#1580): update<atom> (updateOcrCaptureStatus), set and toggle with the atom's name
// without "Status" (setOcrCapture), so a test that reads the calls says which switch was turned.
export const recordedSwitches = (record: (name: string, value: unknown) => void) =>
    Object.fromEntries(TOGGLED_SWITCHES.map(feature => {
        const name = feature.toggle.state, short = name.replace(/Status$/, "");
        return [feature.id, {
            current: { state: "ok", data: false },
            update: (value: unknown) => { record(`update${name}`, value); },
            set: (value: unknown) => { record(`set${short}`, value); },
            toggle: () => { record(`toggle${short}`, undefined); },
            pending: () => { record(`pending${name}`, undefined); },
        }];
    }));
