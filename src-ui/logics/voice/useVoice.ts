import { AWAIT_ANSWER, lineOf, requestCommand, sendCommand } from "../common/ipcClient.ts";
import type { Answer, WriteOptions } from "../common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import type { Refusal } from "../errors/featureRefusal.ts";
import { sayRefusedVoiceAction } from "./voiceActionNotice.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { pendingAfterVoiceFailure, stoppedVoiceStatus, stoppedDirectState } from "./pendingVoiceRequest.ts";
import type { PendingVoiceRequest } from "./pendingVoiceRequest.ts";
import { newerRoute, newerDirectState } from "./routeState";
import type { RouteSnapshot } from "./routeState";
import type { RvcSettings } from "./rvcStartOptions";

// The voice replies of the core (native/core/src/controller/voice), as far as this hook reads
// them. They are checked in this shape where they come in (logics/ipc/codecs, #1334); the settings
// pages read the other fields.

// /get/data/voice_settings. The core keeps every field as a string (native/tts/src/settings.rs);
// a field saved before it existed is missing.
export interface VoiceSettings {
    readonly [key: string]: string | undefined;
}

// /get/data/voice_status, polled. tts_generation counts the changes of the TTS switch; queued is
// the number of sentences waiting to be read.
export interface VoiceStatus extends RouteSnapshot {
    tts_generation?: number;
    queued?: number;
    tts_enabled?: unknown;
    tts_server_starting?: unknown;
    // How far that server's start has come (serverWait.ts, #1393).
    tts_server_stage?: unknown;
}

// The saved direct voice settings in its state. The RVC fields are what the main switch
// starts RVC with (rvcStartOptions).
export interface DirectVoiceSettings extends RvcSettings {
    readonly mode?: string;
    readonly engine?: string;
    readonly [key: string]: unknown;
}

// /get/data/direct_voice_state, polled. generation counts the changes of direct voice.
// output_route is "device" where voice goes to an output device (Windows).
export interface DirectVoiceState extends RouteSnapshot {
    generation?: number;
    mode?: unknown;
    requested?: unknown;
    pending?: unknown;
    stopping?: unknown;
    error?: unknown;
    output_route?: unknown;
    // The conversion while it runs: where it converts and its delays in ms, null until measured (conversionLatency.ts).
    active?: unknown;
    conversion_device?: unknown;
    conversion_latency_ms?: number | null;
    conversion_block_ms?: number | null;
    round_trip_ms?: number | null;
    settings?: DirectVoiceSettings | null;
}

// One output device: its id and the name it is shown with.
export interface VoiceOutputDevice {
    readonly id: string;
    readonly label: string;
}

// /get/data/voice_output_devices.
export interface VoiceOutputDevices {
    readonly devices: readonly VoiceOutputDevice[];
    readonly error: unknown;
    readonly [key: string]: unknown;
}

// Which input of direct voice: the four fields together name it; refreshing keeps them.
export interface VoiceSource {
    readonly cookie?: unknown;
    readonly serial?: unknown;
    readonly name?: unknown;
    readonly media_class?: unknown;
    readonly [key: string]: unknown;
}

// One input in the list: its identity and the name it is shown with.
export interface VoiceSourceRow {
    readonly id: VoiceSource;
    readonly label?: string;
    readonly [key: string]: unknown;
}

// /get/data/direct_voice_sources: the inputs, and the microphone chosen on the Device page.
export interface DirectVoiceSources {
    readonly sources: readonly VoiceSourceRow[];
    readonly error: unknown;
    readonly preferred?: VoiceSource | null;
    readonly [key: string]: unknown;
}

export type VoiceModelRole = "japanese" | "multilingual";

// One voice of a speech.cpp model, as its server lists it (native/tts/src/model_options.rs, #1266):
// the name `voice` takes, and its language, gender and description, empty when not given.
export interface TtsModelVoice {
    readonly name: string;
    readonly language?: string;
    readonly gender?: string;
    readonly description?: string;
}

// What the model of a speech server takes (native/tts/src/model_options.rs): its name, the range of
// a fixed seed when it takes one, whether it takes instructions, a voice described in words
// (voice_caption) and tags in the text (Irodori-TTS v5, #1998), and its voices (none when the
// server did not say).
export interface TtsModelCapabilities {
    readonly model?: string | null;
    readonly seed?: { readonly minimum: number | string; readonly maximum: number | string } | null;
    readonly instructions?: boolean;
    readonly voice_caption?: boolean;
    readonly tags?: boolean;
    readonly voices?: readonly TtsModelVoice[];
}

// /get/data/tts_model_options for one role, or the request still waiting for it (options null).
// The server and URL it was asked of say whether it still answers for the saved settings.
export interface ModelOptions {
    readonly request_id?: string;
    readonly role?: unknown;
    readonly options?: TtsModelCapabilities | null;
    readonly server?: unknown;
    readonly configured_url?: unknown;
    readonly server_generation?: unknown;
    readonly base_url?: unknown;
    readonly [key: string]: unknown;
}

// One voice of an installed speech engine: a style of one of its speakers.
export interface EngineVoice {
    readonly id: string;
    readonly speaker: string;
    readonly style: string;
}

// /get/data/tts_engine_voices: the check of an installed speech engine (ADR-008).
export interface EngineVoices {
    readonly request_id?: string;
    readonly engine?: string;
    readonly pending?: boolean;
    readonly voices?: readonly EngineVoice[];
    readonly connected?: unknown;
    readonly version?: unknown;
    readonly error_code?: unknown;
    readonly [key: string]: unknown;
}

// One check of the model catalog, kept per engine.
export interface EngineCheck {
    readonly request_id: string;
    readonly pending: boolean;
    readonly connected?: boolean;
    readonly version?: unknown;
    readonly error_code?: unknown;
}

// What the settings pages send with a request, as far as it is read here.
export interface VoiceRequestData {
    readonly role?: string;
    readonly engine?: string;
    readonly url?: unknown;
    readonly catalog?: unknown;
    readonly mode?: unknown;
    // A start's options: RVC's name their engine, Seed-VC's are its runtime and reference voice.
    readonly options?: object | null;
    readonly request_id?: string;
    readonly [key: string]: unknown;
}

// A switch request waiting for its answer: the generation it was sent at, and for direct
// voice the input that produces the voice.
type VoiceRequest = PendingVoiceRequest & { generation: number; owner?: unknown };


interface VoiceState {
    settings: VoiceSettings | null;
    status: VoiceStatus;
    route: RouteSnapshot;
    devices: VoiceOutputDevices;
    error: string | null;
    directState: DirectVoiceState;
    directSources: DirectVoiceSources;
    directError: string | null;
    selectedSource: string;
    preferredSource: string;
    modelOptions: Partial<Record<string, ModelOptions>>;
    // The last check of an installed speech engine (ADR-008): pending until its answer arrives.
    engineVoices: EngineVoices | null;
    // The model catalog's own checks, one per engine, with the saved URL. They never replace the
    // check of the engine being edited above, so the two places can be open together.
    engineChecks: Partial<Record<string, EngineCheck>>;
    ttsPending: VoiceRequest | null;
    directPending: VoiceRequest | null;
    ttsError: string | null;
    // Keep the last producer through stopping/health failure, where backend mode is already off.
    directOwner: unknown;
    directDraftBlocked: boolean;
}

export const voice = createDomainStore<VoiceState, "status" | "route" | "directState">("voice", {
    settings: null, status: {}, route: {}, devices: { devices: [], error: null }, error: null,
    directState: {}, directSources: { sources: [], error: null }, directError: null, selectedSource: "", preferredSource: "",
    modelOptions: {}, engineVoices: null, engineChecks: {}, ttsPending: null, directPending: null, ttsError: null,
    directOwner: null, directDraftBlocked: false,
}, { observed: ["status", "route", "directState"] });
let optionsSequence = 0;
let engineSequence = 0;
const CATALOG_CHECK = "catalog-";
const inputOwner = (mode: unknown, engine: unknown): unknown => mode === "converted" ? engine || "rvc" : "passthrough";
// The engine a start names in its options, as reading options.engine gave it.
const engineOf = (options: object | null | undefined): unknown => options && "engine" in options ? options.engine : undefined;
const isModelRole = (role: unknown): role is VoiceModelRole => role === "japanese" || role === "multilingual";
// Keep the complete backend identity. Refresh never rebinds a selected name.
export const sourceKey = (id: VoiceSource) => JSON.stringify([id.cookie, id.serial, id.name, id.media_class]);

const updateModelOptions = (value: ModelOptions | null | undefined) => {
    const previous = voice.get("modelOptions");
    if (!value || !isModelRole(value.role) || previous[value.role]?.request_id !== value.request_id) return;
    voice.set("modelOptions", { ...previous, [value.role]: value });
};
// Only the answer to the newest check counts; an older one may be for another engine or URL.
const updateEngineVoices = (value: EngineVoices | null | undefined) => {
    if (value?.request_id?.startsWith(CATALOG_CHECK)) {
        const checks = voice.get("engineChecks"), engine = `${value.engine}`;
        if (checks[engine]?.request_id === value.request_id)
            voice.set("engineChecks", { ...checks, [engine]: { request_id: value.request_id, pending: false,
                connected: !!value.connected, version: value.version ?? null, error_code: value.error_code ?? null } });
        return;
    }
    if (value && voice.get("engineVoices")?.request_id === value.request_id) voice.set("engineVoices", value);
};
const updateDevices = (value: VoiceOutputDevices) => voice.set("devices", value);
export const updateError = (value: string | null) => voice.set("error", value);
const setSelectedSource = voice.setters.selectedSource;
const setDirectDraftBlocked = voice.setters.directDraftBlocked;
// A refusal of a switch, whatever its status, ends the wait of a request in the same direction:
// a refused ON ends the ON's wait and a refused OFF the OFF's, never a newer one the other way.
// endpoint: the request the core refused. The notice that an answer is late names none and ends no wait.
export const updateTtsError = (value: string | null, endpoint?: string) => {
    // OFF while a bundled server was starting cancels that ON; nothing to report.
    if (value === "tts_enable_cancelled") return;
    voice.set("ttsError", value);
    if (endpoint !== undefined) voice.set("ttsPending", pending => pendingAfterVoiceFailure(pending, endpoint) ?? null);
};
export const updateDirectError = (value: string | null, endpoint?: string) => {
    voice.set("directError", value);
    if (endpoint !== undefined) voice.set("directPending", pending => pendingAfterVoiceFailure(pending, endpoint) ?? null);
};
// The Device page Mic choice (backend `preferred`) is the default input. Follow it
// until another input is picked here; never retarget an input that is running.
const updateDirectSources = (value: DirectVoiceSources) => {
    voice.set("directSources", value);
    const next = value?.preferred ? sourceKey(value.preferred) : "", state = voice.get("directState");
    if (!next || voice.get("directPending") || state.requested || state.pending || state.stopping) return;
    const selected = voice.get("selectedSource");
    if (selected === "" || selected === voice.get("preferredSource")) voice.set("selectedSource", next);
    voice.set("preferredSource", next);
};
const updateSettings = (value: VoiceSettings | null) => { voice.set("settings", value); updateError(null); };
const updateStatus = (value: VoiceStatus | null | undefined) => {
    const previous = voice.get("status"), generation = value?.tts_generation;
    if (!value || (previous.tts_generation != null && generation !== undefined && generation < previous.tts_generation) ||
        !voice.accept("status", value)) return;
    voice.set("status", newerRoute(previous, value));
    const waiting = voice.get("ttsPending");
    if (waiting && generation !== undefined && generation > waiting.generation && value.tts_enabled === waiting.intent) {
        voice.set("ttsPending", null);
        const reported = voice.get("ttsError");
        if (reported === "voice_request_unconfirmed" || reported === "backend_unavailable") voice.set("ttsError", null);
    }
};
const updateRoute = (value: RouteSnapshot | null | undefined) => {
    if (voice.accept("route", value)) voice.set("route", previous => newerRoute(previous, value));
};
const updateDirectState = (value: DirectVoiceState | null | undefined) => {
    if (!value || !voice.accept("directState", value)) return;
    const previous = voice.get("directState"), next = newerDirectState(previous, value);
    voice.set("directState", next);
    if (value.mode && value.mode !== "off")
        voice.set("directOwner", inputOwner(value.mode, value.settings?.engine));
    const waiting = voice.get("directPending"), generation = value.generation;
    if (waiting && generation !== undefined && generation > waiting.generation &&
        ((!!value.requested === waiting.intent && (waiting.intent || (!value.pending && !value.stopping))) ||
         (waiting.intent && value.error))) {
        voice.set("directPending", null);
        const reported = voice.get("directError");
        if (reported === "voice_request_unconfirmed" || reported === "backend_unavailable") voice.set("directError", null);
    }
};
const TTS_COMMANDS = ["/run/enable_tts", "/run/disable_tts"];
// The top bar's stop and the route's mute and resume, whose refusal is said where the user is as well.
const VOICE_ACTIONS = ["/run/stop_voice", "/run/mute_voice", "/run/resume_voice"];
const STATUS = "/get/data/voice_status", DIRECT_STATE = "/get/data/direct_voice_state";
// The voice's own requests, whose refusal its pages say (errors/featureRefusal.ts): the text to
// speech switch, direct voice, the voice's settings, status, route and devices, and the mute. A
// model's options and an engine's voices are not among them: their refusal is a notice.
const saysOwnRefusal = (endpoint: string) => TTS_COMMANDS.includes(endpoint) || endpoint.includes("direct_voice")
    || endpoint.includes("/voice_") || VOICE_ACTIONS.includes(endpoint);
// A refusal of one of them, given to the page that shows it. The switch reads the status again; a
// direct voice request the core may have changed reads its state again, and a save the core failed
// (500), which may have been made in part, reads the settings again. A refused mute is also said
// where the user is.
const refused = ({ endpoint, status, code }: Refusal) => {
    if (TTS_COMMANDS.includes(endpoint)) {
        updateTtsError(code || "voice_request_failed", endpoint);
        void send(STATUS);
    } else if (endpoint.includes("direct_voice")) {
        updateDirectError(code || "source_bridge_request_failed", endpoint);
        if ([404, 423, 500].includes(status) && endpoint !== DIRECT_STATE) void send(DIRECT_STATE);
    } else {
        const value = code || "voice_request_failed";
        updateError(value);
        if (VOICE_ACTIONS.includes(endpoint)) sayRefusedVoiceAction(endpoint, value);
        if (endpoint === "/set/data/voice_settings" && status === 500) void send("/get/data/voice_settings");
    }
};
const ENGINE_VOICES = "/get/data/tts_engine_voices";
// The check of an installed speech engine ends with its answer. One refused, or of another shape
// (logics/ipc/codecs, #1334), does not reach updateEngineVoices: it ends the check here, as not
// connected, with the refusal's code. The refusal is said by its notice, as before. A check whose
// answer never came ends as not confirmed, on its own: the voice page's error is not the check's.
// A check that could not be sent ends with the engine unavailable, and the page says so.
const endEngineCheck = (data: VoiceRequestData | null | undefined, error_code: string) => {
    if (!data?.request_id) return;
    const { request_id } = data, engineVoices = voice.get("engineVoices");
    if (engineVoices?.request_id === request_id) voice.set("engineVoices", { ...engineVoices, pending: false, connected: false, error_code });
    const checks = voice.get("engineChecks"), engine = `${data.engine}`;
    if (checks[engine]?.request_id === request_id)
        voice.set("engineChecks", { ...checks, [engine]: { request_id, pending: false, connected: false, error_code } });
};
// `write`: a caller that reads the answer gets it, or none (false) when no answer came; a command
// without it gets whether it was sent.
const checkEngine = async (data: VoiceRequestData, write: WriteOptions | undefined): Promise<boolean | Answer> => {
    const reply = await requestCommand(ENGINE_VOICES, data, write ?? AWAIT_ANSWER);
    const refusal = refusalOf(reply);
    if (refusal) endEngineCheck(data, refusal.code || "voice_request_failed");
    else if (!reply.ok && reply.reason === "unconfirmed") endEngineCheck(data, "voice_request_unconfirmed");
    else if (!wasSent(reply)) {
        endEngineCheck(data, "backend_unavailable");
        updateError("backend_unavailable");
    }
    return write ? lineOf(reply) : reply.ok || reply.reason !== "not_sent";
};
const deliver = async (endpoint: string, data: VoiceRequestData | null | undefined, write: WriteOptions | undefined): Promise<boolean | Answer> => {
    if (!saysOwnRefusal(endpoint)) return write ? lineOf(await requestCommand(endpoint, data, write)) : sendCommand(endpoint, data);
    const reply = await requestCommand(endpoint, data, { ...write, ...SAYS_REFUSAL });
    const refusal = refusalOf(reply);
    if (refusal) refused(refusal);
    return write ? lineOf(reply) : wasSent(reply);
};
// data: what the page sends; a settings form sends its draft as it is.
// `write`: a request whose caller reads its answer says so (AWAIT_ANSWER, #1327), and gets the
// answer; a command without it gives only whether it was sent.
export function send(endpoint: string, data?: VoiceRequestData | null): Promise<boolean>;
export function send(endpoint: string, data: VoiceRequestData | null | undefined, write: WriteOptions): Promise<Answer>;
export async function send(endpoint: string, data?: VoiceRequestData | null, write?: WriteOptions): Promise<boolean | Answer> {
    if (endpoint === "/get/data/tts_model_options") {
        const request_id = `ui-${Date.now()}-${++optionsSequence}`;
        data = { ...data, request_id };
        voice.set("modelOptions", { ...voice.get("modelOptions"), [`${data.role}`]: { request_id, options: null } });
    }
    if (endpoint === ENGINE_VOICES) {
        if (data?.catalog) {
            const request_id = `${CATALOG_CHECK}${Date.now()}-${++engineSequence}`;
            data = { engine: data.engine, url: data.url, request_id };
            voice.set("engineChecks", { ...voice.get("engineChecks"), [`${data.engine}`]: { request_id, pending: true } });
        } else {
            const request_id = `ui-${Date.now()}-${++engineSequence}`;
            data = { ...data, request_id };
            voice.set("engineVoices", { request_id, engine: data.engine, pending: true, voices: [] });
        }
        return checkEngine(data, write);
    }
    const ttsCommand = ["/run/enable_tts", "/run/disable_tts"].includes(endpoint);
    const directCommand = ["/run/start_direct_voice", "/run/stop_direct_voice"].includes(endpoint);
    const direct = endpoint.includes("direct_voice");
    const report: (value: string | null) => void = ttsCommand ? updateTtsError : direct ? updateDirectError : updateError;
    let pendingTarget: "ttsPending" | "directPending" | undefined, pendingRequest: VoiceRequest | undefined;
    if (ttsCommand || directCommand) {
        report(null);
        const target = ttsCommand ? "ttsPending" : "directPending";
        const request: VoiceRequest = { intent: endpoint === "/run/enable_tts" || endpoint === "/run/start_direct_voice",
            generation: (ttsCommand ? voice.get("status").tts_generation : voice.get("directState").generation) ?? -1 };
        if (directCommand) {
            request.owner = request.intent ? inputOwner(data?.mode, engineOf(data?.options)) : voice.get("directOwner");
            voice.set("directOwner", request.owner);
        }
        pendingTarget = target;
        pendingRequest = request;
        voice.set(target, request);
        const confirm = () => {
            if (voice.get(target) !== request) return;
            // ON may be loading a bundled server's model, which takes longer than 5 s.
            if (ttsCommand && request.intent && voice.get("status").tts_server_starting === true) {
                setTimeout(confirm, 1000);
                return;
            }
            report("voice_request_unconfirmed");
        };
        setTimeout(confirm, 5000);
    } else if (endpoint.startsWith("/set/") || endpoint === "/run/mute_voice" || endpoint === "/run/resume_voice") report(null);
    const ok = await deliver(endpoint, data, write);
    if (ok === false) {
        // A delayed transport failure must not clear a newer command's owner.
        if (pendingTarget && voice.get(pendingTarget) === pendingRequest) voice.set(pendingTarget, null);
        report("backend_unavailable");
    }
    return ok;
}
const backendStopped = () => {
    voice.set("ttsPending", null); voice.set("directPending", null);
    voice.set("status", stoppedVoiceStatus);
    voice.set("directState", stoppedDirectState);
    voice.set("route", value => ({ ...value, pending: false }));
    for (const target of ["error", "directError", "ttsError"] as const) voice.set(target, "backend_unavailable");
};
// The output devices stay as they were.
const reset = () => voice.reset(["settings", "status", "route", "error", "directState", "directSources", "directError", "selectedSource",
    "preferredSource", "modelOptions", "engineVoices", "engineChecks", "ttsPending", "directPending", "ttsError", "directOwner", "directDraftBlocked"]);
// The core has started: the settings and the inputs of direct voice are asked for again.
const ready = () => {
    reset();
    void send("/get/data/voice_settings");
    void send("/get/data/direct_voice_sources");
};

voice.receive({
    "/get/data/tts_model_options": updateModelOptions,
    "/get/data/tts_engine_voices": updateEngineVoices,
    "/get/data/voice_settings": updateSettings,
    "/set/data/voice_settings": updateSettings,
    "/get/data/voice_status": updateStatus,
    "/get/data/voice_output_devices": updateDevices,
    "/run/enable_tts": updateStatus,
    "/run/disable_tts": updateStatus,
    "/run/stop_voice": updateStatus,
    "/get/data/voice_route": updateRoute,
    "/run/mute_voice": updateRoute,
    "/run/resume_voice": updateRoute,
    "/set/disable/managed_route_rename_notice": updateRoute,
    "/get/data/direct_voice_sources": updateDirectSources,
    "/set/data/direct_voice_settings": updateDirectState,
    "/get/data/direct_voice_state": updateDirectState,
    "/run/start_direct_voice": updateDirectState,
    "/run/stop_direct_voice": updateDirectState,
});
voice.lifecycle({ backendStopped, backendReady: ready });
// Once the voice settings came: the status, the route and direct voice, at once and every second.
voice.poll({ every: 1000, now: true, fields: ["settings"], busy: () => voice.get("settings") !== null, ask: () => {
    void send(STATUS);
    void send("/get/data/voice_route");
    void send(DIRECT_STATE);
} });

export const useVoice = () => ({
    settings: voice.useValue("settings"), status: voice.useValue("status"), route: voice.useValue("route"), devices: voice.useValue("devices"),
    error: voice.useValue("error"), send, reset, backendStopped, modelOptions: voice.useValue("modelOptions"), updateModelOptions,
    engineVoices: voice.useValue("engineVoices"), updateEngineVoices, engineChecks: voice.useValue("engineChecks"),
    selectedSource: voice.useValue("selectedSource"), setSelectedSource, ttsPending: voice.useValue("ttsPending"),
    directPending: voice.useValue("directPending"), ttsError: voice.useValue("ttsError"), updateTtsError, updateStatus, updateRoute,
    updateDevices, updateError, directState: voice.useValue("directState"), directOwner: voice.useValue("directOwner"),
    directDraftBlocked: voice.useValue("directDraftBlocked"), setDirectDraftBlocked, directSources: voice.useValue("directSources"),
    directError: voice.useValue("directError"), updateDirectState, updateDirectSources, updateDirectError, updateSettings,
});
