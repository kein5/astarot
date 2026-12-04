// The VR panel's route switches (#1077): where each input goes, one switch per route, and a small
// switch for the translation on the way. No hooks and no imports of the store here, so the main
// window, the VR panel and their tests read the same table.
//
// A route is drawn from settings that already exist. Each route says which of them it reads, and a
// press says which of them it changes (routeChanges). Nothing here sends anything: the main window
// runs the changes (useRouteControls.ts) with the presses of its own switches.
//
// - The inputs keep their main switches: mic input, listening, chat reading, text to speech and the
//   voice changer. A route that is turned on turns its input on; a route turned off leaves the input
//   on, as other routes or the main window's log may use it. A preset and "stop all" turn the inputs
//   to what they need.
// - Translation as a whole keeps its main switch. A route's small switch chooses whether that route
//   takes the translation; turning it on turns translation on.
// - The chatbox and the subtitles of the other party had no switch of their own: the core keeps
//   theirs in ROUTE_SWITCHES (native/core/src/config/objects.rs).
// - Text to speech reads the user's own voice and typed chat (VOICE_SETTINGS mic_mode and mode, off,
//   original or translated). The voice changer's translated speech goes through the conversion
//   (ADR-007, conversion on).
// - The other party's voice and chatbox read aloud have no output yet: the core never speaks them
//   (native/tts/src/events.rs). Their routes are shown and cannot be turned on ("unavailable").

export type RouteSide = "send" | "receive";
export type RouteInput = "voice" | "chat" | "others_voice" | "others_chat";
export type RouteOutput = "rvc" | "chatbox" | "tts" | "caption";

export interface RouteDefinition {
    readonly id: string;
    readonly side: RouteSide;
    readonly input: RouteInput;
    // The voice is recognized, and the chatbox read, before the text goes on.
    readonly recognized: boolean;
    readonly output: RouteOutput;
}

// The routes, in the order of Issue #1077: what the user sends, then what the user receives.
export const ROUTES = Object.freeze([
    { id: "voice_rvc", side: "send", input: "voice", recognized: false, output: "rvc" },
    { id: "voice_chatbox", side: "send", input: "voice", recognized: true, output: "chatbox" },
    { id: "voice_tts", side: "send", input: "voice", recognized: true, output: "tts" },
    { id: "chat_tts", side: "send", input: "chat", recognized: false, output: "tts" },
    { id: "chat_chatbox", side: "send", input: "chat", recognized: false, output: "chatbox" },
    { id: "others_voice_caption", side: "receive", input: "others_voice", recognized: true, output: "caption" },
    { id: "others_voice_tts", side: "receive", input: "others_voice", recognized: true, output: "tts" },
    { id: "others_chat_caption", side: "receive", input: "others_chat", recognized: true, output: "caption" },
    { id: "others_chat_tts", side: "receive", input: "others_chat", recognized: true, output: "tts" },
] as const satisfies readonly RouteDefinition[]);

export type RouteId = (typeof ROUTES)[number]["id"];
export const ROUTE_IDS: readonly RouteId[] = Object.freeze(ROUTES.map(route => route.id));
export const isRouteId = (id: unknown): id is RouteId => ROUTE_IDS.some(known => known === id);

// The core's switches of the routes that had none (ROUTE_SWITCHES), by the route that uses each.
export const CORE_ROUTE_OF = Object.freeze({
    voice_chatbox: "mic_chatbox",
    chat_chatbox: "chat_chatbox",
    others_voice_caption: "speaker_caption",
    others_chat_caption: "ocr_caption",
} as const satisfies Partial<Record<RouteId, string>>);
export type CoreRouteId = (typeof CORE_ROUTE_OF)[keyof typeof CORE_ROUTE_OF];
export type CoreRouteSwitches = Readonly<Record<CoreRouteId, { readonly on: boolean; readonly translate: boolean }>>;

// What a route needs that this version cannot give yet (#1077): the core never reads the other
// party aloud.
export const UNAVAILABLE_ROUTES: readonly RouteId[] = Object.freeze(["others_voice_tts", "others_chat_tts"]);

// The main switches a route's input or output is turned by (the catalog's ids).
export type InputSwitchId = "transcription_send" | "transcription_receive" | "ocr" | "tts" | "rvc";

// Everything the routes are drawn from, as the main window holds it.
export interface RouteSources {
    readonly translation: boolean;
    readonly switches: Readonly<Record<InputSwitchId, { readonly on: boolean; readonly pending: boolean }>>;
    readonly sendToVrc: boolean;
    readonly smallLog: boolean;
    readonly largeLog: boolean;
    // VOICE_SETTINGS' fields the routes read; a field not known yet is missing.
    readonly voice: { readonly mode?: string; readonly mic_mode?: string; readonly conversion?: string; readonly direct_policy?: string };
    readonly routes: CoreRouteSwitches;
    // The reason each main switch cannot be turned on now (switchBlocks.ts), by its id.
    readonly blocks: Readonly<Partial<Record<InputSwitchId | "translation", string>>>;
    // The output volumes (TTS_OUTPUT_VOLUME and RVC_OUTPUT_VOLUME, #1837): one of OUTPUT_VOLUMES.
    readonly volumes: Readonly<Record<OutputVolumeId, OutputVolume>>;
}

// --- Output volumes ---

// The volumes the core plays text to speech and the converted voice at (#1837, decision 2 (a) of
// #1835): small, medium (as recorded, the default) and large, in percent. The VR panel offers them
// beside the routes; nothing else changes them yet.
export const OUTPUT_VOLUMES = Object.freeze([50, 100, 200] as const);
export type OutputVolume = (typeof OUTPUT_VOLUMES)[number];
export const OUTPUT_VOLUME_LEVELS: Readonly<Record<OutputVolume, "small" | "medium" | "large">> = Object.freeze({ 50: "small", 100: "medium", 200: "large" });
export const DEFAULT_OUTPUT_VOLUME: OutputVolume = 100;
export type OutputVolumeId = "tts" | "rvc";
export const OUTPUT_VOLUME_IDS: readonly OutputVolumeId[] = Object.freeze(["tts", "rvc"]);
export const isOutputVolume = (value: unknown): value is OutputVolume => OUTPUT_VOLUMES.includes(value as OutputVolume);
// A saved value read as one of the steps: anything else (none yet) is the default, as the core reads it.
export const outputVolumeOf = (value: unknown): OutputVolume => isOutputVolume(value) ? value : DEFAULT_OUTPUT_VOLUME;

// One route as the panel draws it. translate: whether the route takes the translation now;
// pending: a switch it reads is changing; block: why it cannot be turned on (a reason of
// switchBlocks.ts, or "unavailable").
export interface RouteState {
    readonly on: boolean;
    readonly translate: boolean;
    readonly pending: boolean;
    readonly block: string | null;
}
export type RouteStates = Readonly<Record<RouteId, RouteState>>;

const DEFAULT_CORE_ROUTE = { on: true, translate: true };
export const DEFAULT_CORE_ROUTES: CoreRouteSwitches = Object.freeze({
    mic_chatbox: DEFAULT_CORE_ROUTE, chat_chatbox: DEFAULT_CORE_ROUTE, speaker_caption: DEFAULT_CORE_ROUTE, ocr_caption: DEFAULT_CORE_ROUTE,
});

// The main switches each route's input and output need on.
const NEEDS: Readonly<Record<RouteId, readonly InputSwitchId[]>> = {
    voice_rvc: ["rvc"],
    voice_chatbox: ["transcription_send"],
    voice_tts: ["transcription_send", "tts"],
    chat_tts: ["tts"],
    chat_chatbox: [],
    others_voice_caption: ["transcription_receive"],
    others_voice_tts: ["transcription_receive", "tts"],
    others_chat_caption: ["ocr"],
    others_chat_tts: ["ocr", "tts"],
};

const speechMode = (value: string | undefined): "off" | "original" | "translated" =>
    value === "original" || value === "translated" ? value : "off";

// The output's own state, besides its input's switch: on, and whether it takes the translation.
const outputOf = (id: RouteId, s: RouteSources): { on: boolean; translate: boolean } => {
    const core = (route: CoreRouteId) => s.routes[route];
    switch (id) {
        // The translated speech goes through the conversion only while the voice is recognized
        // and read aloud translated (ADR-007): mic input and text to speech on, as the route
        // "voice → text to speech" needs.
        case "voice_rvc": return { on: true, translate: s.voice.conversion === "on" && speechMode(s.voice.mic_mode) === "translated"
            && s.switches.transcription_send.on && s.switches.tts.on };
        case "voice_chatbox": return { on: s.sendToVrc && core("mic_chatbox").on, translate: core("mic_chatbox").translate };
        case "voice_tts": { const mode = speechMode(s.voice.mic_mode); return { on: mode !== "off", translate: mode === "translated" }; }
        case "chat_tts": { const mode = speechMode(s.voice.mode); return { on: mode !== "off", translate: mode === "translated" }; }
        case "chat_chatbox": return { on: s.sendToVrc && core("chat_chatbox").on, translate: core("chat_chatbox").translate };
        case "others_voice_caption": return { on: (s.smallLog || s.largeLog) && core("speaker_caption").on, translate: core("speaker_caption").translate };
        case "others_chat_caption": return { on: s.largeLog && core("ocr_caption").on, translate: core("ocr_caption").translate };
        default: return { on: false, translate: false };
    }
};

export const routeStates = (s: RouteSources): RouteStates => Object.fromEntries(ROUTES.map(({ id }): [RouteId, RouteState] => {
    if (UNAVAILABLE_ROUTES.includes(id)) return [id, { on: false, translate: false, pending: false, block: "unavailable" }];
    const needs = NEEDS[id];
    const output = outputOf(id, s);
    const on = output.on && needs.every(need => s.switches[need].on);
    const pending = needs.some(need => s.switches[need].pending);
    // A route that is off and whose input cannot be turned on says why.
    const blocked = on ? null : needs.map(need => s.switches[need].on ? undefined : s.blocks[need]).find(reason => reason !== undefined) ?? null;
    return [id, { on, translate: s.translation && output.translate, pending, block: blocked }];
})) as Record<RouteId, RouteState>;

// --- What a press changes ---

// One change the main window makes, with its own presses: a main switch, a setting turned on or off
// by its enable and disable, a part of VOICE_SETTINGS, or a part of ROUTE_SWITCHES.
export type RouteChange =
    | { readonly kind: "switch"; readonly id: InputSwitchId | "translation"; readonly on: boolean }
    | { readonly kind: "toggle"; readonly endpoint: "send_message_to_vrc" | "overlay_small_log" | "overlay_large_log"; readonly on: boolean }
    | { readonly kind: "voice_settings"; readonly value: Readonly<Record<string, string>> }
    | { readonly kind: "route_switches"; readonly value: Readonly<Partial<Record<CoreRouteId, { on?: boolean; translate?: boolean }>>> }
    | { readonly kind: "output_volume"; readonly id: OutputVolumeId; readonly value: OutputVolume }
    | { readonly kind: "stop_voice" };

// An input that is on but changing may be stopping ("stop all" pressed just before): it is asked on
// too, and the main window turns it on once the stop answers.
const turnOn = (s: RouteSources, id: InputSwitchId | "translation"): RouteChange[] => {
    const on = id === "translation" ? s.translation : s.switches[id].on && !s.switches[id].pending;
    return on ? [] : [{ kind: "switch", id, on: true }];
};

// A part of a core route switch; `translate` undefined keeps the route's own choice.
const coreRoute = (route: CoreRouteId, on: boolean | undefined, translate: boolean | undefined): RouteChange =>
    ({ kind: "route_switches", value: { [route]: { ...(on === undefined ? {} : { on }), ...(translate === undefined ? {} : { translate }) } } });

// The output of a route turned on (or off). `translate` says whether it takes the translation; left
// undefined, a route keeps its own choice, and text to speech, which has none while it is off, reads
// the translation while translation is on.
const outputChanges = (id: RouteId, on: boolean, translate: boolean | undefined, s: RouteSources): RouteChange[] => {
    const changes: RouteChange[] = [];
    const mode = on ? ((translate ?? s.translation) ? "translated" : "original") : "off";
    switch (id) {
        case "voice_rvc":
            // Translated speech through the conversion (ADR-007): the voice is read aloud translated,
            // and mixing cannot go with it, so suppressing the voice is the one choice left (as the
            // text to speech page does). Turned on without saying, the conversion stays as it is.
            if (on && translate === true) {
                changes.push({ kind: "voice_settings", value: { conversion: "on", mic_mode: "translated",
                    ...(s.voice.direct_policy === "mix" ? { direct_policy: "suppress" } : {}) } });
            } else if ((!on || translate === false) && s.voice.conversion === "on") {
                changes.push({ kind: "voice_settings", value: { conversion: "off" } });
            }
            break;
        case "voice_chatbox":
        case "chat_chatbox": {
            const own = id === "voice_chatbox" ? "mic_chatbox" : "chat_chatbox";
            const sibling = id === "voice_chatbox" ? "chat_chatbox" : "mic_chatbox";
            const route = coreRoute(own, on, translate);
            if (on && !s.sendToVrc && route.kind === "route_switches") {
                // Sending to VRChat is shared by the two chatbox routes: turned on for this one, it
                // would also start the other, which it held off. That one is turned off by its own
                // switch, so it stays as it was.
                changes.push({ kind: "route_switches", value: { ...route.value, [sibling]: { on: false } } });
                changes.push({ kind: "toggle", endpoint: "send_message_to_vrc", on: true });
            } else {
                changes.push(route);
            }
            break;
        }
        case "voice_tts":
            changes.push({ kind: "voice_settings", value: { mic_mode: mode } });
            break;
        case "chat_tts":
            changes.push({ kind: "voice_settings", value: { mode } });
            break;
        case "others_voice_caption":
            changes.push(coreRoute("speaker_caption", on, translate));
            // The small log shows the other party's voice; a log already on is kept.
            if (on && !s.smallLog && !s.largeLog) changes.push({ kind: "toggle", endpoint: "overlay_small_log", on: true });
            break;
        case "others_chat_caption":
            changes.push(coreRoute("ocr_caption", on, translate));
            // Only the large log shows the chatbox read.
            if (on && !s.largeLog) changes.push({ kind: "toggle", endpoint: "overlay_large_log", on: true });
            break;
        default:
            break;
    }
    return changes;
};

// A press of a route's switch (part "on") or of its translation's small switch (part "translate").
// Nothing for a route that cannot be turned on, or a press that changes nothing.
export const routeChanges = (s: RouteSources, id: RouteId, part: "on" | "translate", value: boolean): RouteChange[] => {
    if (UNAVAILABLE_ROUTES.includes(id)) return [];
    const state = routeStates(s)[id];
    if (part === "on") {
        if (state.on === value) return [];
        if (!value) {
            // Off: the output stops taking the input. The voice changer's route is its switch, and
            // its translated speech goes with it.
            if (id === "voice_rvc") return [{ kind: "switch", id: "rvc", on: false }, ...outputChanges(id, false, undefined, s)];
            return outputChanges(id, false, undefined, s);
        }
        // On, its input on, with the translation as the route had it.
        return [...NEEDS[id].flatMap(need => turnOn(s, need)), ...outputChanges(id, true, undefined, s)];
    }
    if (state.translate === value) return [];
    // The translation of a route that is off waits for the route: its switch keeps it.
    const changes: RouteChange[] = value ? turnOn(s, "translation") : [];
    switch (id) {
        // Translated speech needs the voice recognized and read aloud: their switches go on with it.
        case "voice_rvc": return [...changes, ...(value && state.on ? [...turnOn(s, "transcription_send"), ...turnOn(s, "tts")] : []),
            ...outputChanges(id, state.on, value, s)];
        case "voice_tts": case "chat_tts":
            return state.on ? [...changes, ...outputChanges(id, true, value, s)] : [];
        default:
            return [...changes, coreRoute(CORE_ROUTE_OF[id as keyof typeof CORE_ROUTE_OF], undefined, value)];
    }
};

// --- Presets ---

// The VR panel's presets turn the routes as one of the usage presets uses them (#554: the same ids,
// usagePresets.ts). Unlike the usage presets, which only choose what is shown, a press of one turns
// the routes, so they have names of their own (vr_panel.routes.preset_names, #1077, decision 6 (b)): what each lists is turned on, with its translation or not, and every
// other route off. Typed chat to the chatbox stays as it is: it takes nothing until the user types.
export interface RoutePreset {
    readonly id: string;
    readonly routes: Readonly<Partial<Record<RouteId, { readonly translate: boolean }>>>;
}
export const ROUTE_PRESETS: readonly RoutePreset[] = Object.freeze([
    // Two-way translation: one's own voice to the chatbox, the others' voice and chatbox to the subtitles.
    { id: "translation", routes: { voice_chatbox: { translate: true }, others_voice_caption: { translate: true }, others_chat_caption: { translate: true } } },
    // Talking without speaking: typed chat read aloud, the others' voice and chatbox to the subtitles.
    { id: "nonverbal", routes: { chat_tts: { translate: false }, others_voice_caption: { translate: false }, others_chat_caption: { translate: false } } },
    // A changed voice through RVC.
    { id: "voice_changer", routes: { voice_rvc: { translate: false } } },
    // Captions of the others' voice and chatbox, in their own language.
    { id: "accessibility", routes: { others_voice_caption: { translate: false }, others_chat_caption: { translate: false } } },
]);
export const ROUTE_PRESET_IDS: readonly string[] = Object.freeze(ROUTE_PRESETS.map(preset => preset.id));

// The inputs a set of routes uses: each main switch on exactly when a route turned on needs it.
const inputsFor = (on: ReadonlySet<RouteId>): ReadonlySet<InputSwitchId> => new Set([...on].flatMap(id => NEEDS[id]));

// Whether the routes are as a preset turns them: the panel marks that preset.
export const presetMatches = (s: RouteSources, preset: RoutePreset): boolean => {
    const states = routeStates(s);
    return ROUTE_IDS.every(id => {
        if (id === "chat_chatbox" || UNAVAILABLE_ROUTES.includes(id)) return true;
        const wanted = preset.routes[id];
        return wanted ? states[id].on && states[id].translate === (wanted.translate && true) : !states[id].on;
    });
};

export const presetChanges = (s: RouteSources, presetId: string): RouteChange[] => {
    const preset = ROUTE_PRESETS.find(candidate => candidate.id === presetId);
    if (!preset) return [];
    const states = routeStates(s);
    const wanted = new Set(ROUTE_IDS.filter(id => preset.routes[id] !== undefined));
    const inputs = inputsFor(wanted);
    const changes: RouteChange[] = [];
    // Translation is turned on when a route the preset lists takes it; it is left as it is otherwise.
    if (Object.values(preset.routes).some(route => route.translate)) changes.push(...turnOn(s, "translation"));
    for (const id of ROUTE_IDS) {
        if (id === "chat_chatbox" || UNAVAILABLE_ROUTES.includes(id)) continue;
        const route = preset.routes[id];
        if (route) {
            // A route the core keeps a switch of is written whatever it shows now: a change of it
            // sent before (by a press "stop all" ended) may still be on its way, and this one,
            // sent after, is the one the core keeps. The others compare the route's own choice,
            // not what it takes now: with translation off as a whole, a route saved as translated
            // would otherwise keep that and translate later.
            const kept = id in CORE_ROUTE_OF;
            if (kept || !states[id].on || outputOf(id, s).translate !== route.translate) changes.push(...outputChanges(id, true, route.translate, s));
        } else if (states[id].on && id !== "voice_rvc") {
            // Off, keeping the route's own translation choice. The voice changer is turned off
            // with the inputs below.
            changes.push(...outputChanges(id, false, undefined, s));
        } else if (id === "voice_rvc" && s.voice.conversion === "on") {
            changes.push(...outputChanges(id, false, undefined, s));
        }
    }
    for (const input of ["transcription_send", "transcription_receive", "ocr", "tts", "rvc"] as const) {
        const need = inputs.has(input);
        const { on, pending } = s.switches[input];
        // An input the preset does not use is turned off also while it is on its way, as "stop
        // all" does, so that a start not answered yet does not leave it on. One it uses is asked on
        // also while it changes, as "stop all" may be stopping it: it is turned on once stopped.
        if (need ? !on || pending : on || pending) changes.push({ kind: "switch", id: input, on: need });
    }
    return changes;
};

// "Stop all" (#1077): speech stops at once, and every input is turned off: mic input, listening,
// chat reading, text to speech and the voice changer. Translation and the routes' own switches stay,
// so turning an input on again brings its routes back as they were.
export const stopAllChanges = (s: RouteSources): RouteChange[] => [
    { kind: "stop_voice" },
    ...(["transcription_send", "transcription_receive", "ocr", "tts", "rvc"] as const)
        .filter(id => s.switches[id].on || s.switches[id].pending)
        .map((id): RouteChange => ({ kind: "switch", id, on: false })),
];

// Whether "stop all" has anything to stop: an input that is on or changing.
export const somethingRuns = (s: RouteSources): boolean =>
    (["transcription_send", "transcription_receive", "ocr", "tts", "rvc"] as const).some(id => s.switches[id].on || s.switches[id].pending);

// What the panel asks the main window for (vr-panel-route): a route's switch or its translation, a
// preset, stopping everything, or an output volume (#1837, decision 5 (a): an event to the main
// window, which sends the setting as its own request). The shell checks the same shape
// (src-tauri/src/vr_panel_state.rs).
export type VrRouteAction =
    | { readonly route: RouteId; readonly part: "on" | "translate"; readonly value: boolean }
    | { readonly preset: string }
    | { readonly stop_all: true }
    | { readonly volume: OutputVolumeId; readonly value: OutputVolume };

export const parseVrRouteAction = (payload: unknown): VrRouteAction | null => {
    if (typeof payload !== "object" || payload === null || Array.isArray(payload)) return null;
    const fields = payload as Record<string, unknown>;
    // Exactly these fields, and no other.
    const keys = Object.keys(fields);
    const only = (...names: string[]) => keys.length === names.length && names.every(name => keys.includes(name));
    if (only("route", "part", "value") && isRouteId(fields.route) && (fields.part === "on" || fields.part === "translate") && typeof fields.value === "boolean") {
        return { route: fields.route, part: fields.part, value: fields.value };
    }
    if (only("preset") && typeof fields.preset === "string" && ROUTE_PRESET_IDS.includes(fields.preset)) return { preset: fields.preset };
    if (only("stop_all") && fields.stop_all === true) return { stop_all: true };
    if (only("volume", "value") && OUTPUT_VOLUME_IDS.includes(fields.volume as OutputVolumeId) && isOutputVolume(fields.value)) {
        return { volume: fields.volume as OutputVolumeId, value: fields.value };
    }
    return null;
};

// The changes an action makes.
export const actionChanges = (s: RouteSources, action: VrRouteAction): RouteChange[] => {
    if ("stop_all" in action) return stopAllChanges(s);
    if ("preset" in action) return presetChanges(s, action.preset);
    // A volume already so is written too: a change of it sent before may still be on its way.
    if ("volume" in action) return [{ kind: "output_volume", id: action.volume, value: action.value }];
    return routeChanges(s, action.route, action.part, action.value);
};

// What the VR panel shows (mirrored as VrRoutes): each route, which preset the routes are as,
// whether "stop all" has something to stop, and the output volumes.
export interface VrRoutes {
    readonly routes: RouteStates;
    readonly preset: string | null;
    readonly running: boolean;
    readonly volumes: Readonly<Record<OutputVolumeId, OutputVolume>>;
}

export const vrRoutesOf = (s: RouteSources): VrRoutes => ({
    routes: routeStates(s),
    preset: ROUTE_PRESETS.find(preset => presetMatches(s, preset))?.id ?? null,
    running: somethingRuns(s),
    volumes: s.volumes,
});

const OFF_ROUTE: RouteState = Object.freeze({ on: false, translate: false, pending: false, block: null });
export const INITIAL_VR_ROUTES: VrRoutes = Object.freeze({
    routes: Object.freeze(Object.fromEntries(ROUTE_IDS.map(id => [id, UNAVAILABLE_ROUTES.includes(id) ? { ...OFF_ROUTE, block: "unavailable" } : OFF_ROUTE]))) as RouteStates,
    preset: null,
    running: false,
    volumes: Object.freeze({ tts: DEFAULT_OUTPUT_VOLUME, rvc: DEFAULT_OUTPUT_VOLUME }),
});
