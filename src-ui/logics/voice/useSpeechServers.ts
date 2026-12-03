import { lineOf, requestCommand } from "../common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import type { Answer, WriteOptions } from "../common/ipcClient.ts";
import { sameValue } from "../common/polledState.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { voice } from "./useVoice.ts";
import type { AsrProfile } from "../main/setupNeeds.ts";
import type { SpeechServerProfile } from "../catalog/index.ts";

// The speech server replies of the core, as far as this hook reads them. They are not checked
// here, but for the state rows below; the settings pages read the other fields.

// The catalog's (logics/catalog/speechServers.ts).
export type SpeechProfile = SpeechServerProfile;
// A server the state lists: one for each settings profile, and Listening's own recognition server
// (#1242), which runs the asr profile's settings with Listening's model and has no profile of its own.
export type SpeechServerName = SpeechProfile | "asr_listening";
export type SpeechServerPhase = "stopped" | "preparing" | "ready" | "stopping" | "failed";

// One profile of /get/data/speech_server_settings (native/speech-server/src/settings.rs, to_json):
// the core sends every field of every profile.
export interface SpeechServerProfileSettings extends AsrProfile {
    readonly model: string;
    readonly vad_model: string;
    readonly diarization_model: string;
    // Listening's own recognition model (#1242), in the asr profile: empty, Listening uses `model`.
    // Absent from a core before it.
    readonly listening_model?: string;
    readonly voice_file: string;
    readonly device: string;
    readonly low_latency: boolean;
}

// /get/data/speech_server_settings: one profile for each server.
export interface SpeechServerSettings {
    readonly profile_order: readonly SpeechProfile[];
    readonly profiles: Readonly<Record<SpeechProfile, SpeechServerProfileSettings>>;
    readonly [key: string]: unknown;
}

// One server as /get/data/speech_server_state reports it; generation counts its starts and stops.
// low_latency: the low-latency mode of the Japanese server, notice: why it runs other than asked
// (native/core/src/controller/speech.rs). Declared, not checked.
export interface SpeechServerRow {
    readonly generation: number;
    readonly state: SpeechServerPhase;
    readonly error_code?: string | null;
    readonly low_latency?: { readonly state?: string; readonly error_code?: unknown } | null;
    readonly notice?: string | null;
    readonly [key: string]: unknown;
}

export type SpeechServerStates = Partial<Record<SpeechServerName, SpeechServerRow>>;

// One device `speech devices` lists: kind "gpu" is a separate GPU, name its device name (Vulkan0).
export interface SpeechServerDevice {
    readonly kind: string;
    readonly name: string;
    readonly label: string;
}

// /get/data/speech_server_devices: the GPUs, and what the CPU and GPU choices run on.
export interface SpeechServerDevices {
    readonly devices?: readonly SpeechServerDevice[];
    readonly cpu_build?: unknown;
    readonly gpu_build?: unknown;
    readonly [key: string]: unknown;
}

// What the CPU choice runs on ("separate": a CPU build of its own, Linux; "shared": the one Vulkan
// build, Windows) and whether the GPU choices can start ("ready", "unavailable", "missing").
export interface SpeechServerBuilds {
    readonly cpu_build: string | null;
    readonly gpu_build: string | null;
}

// What the settings pages send with a request, as far as it is read here.
export interface SpeechServerRequestData {
    readonly profile?: unknown;
    readonly [key: string]: unknown;
}

export const speechServers = createDomainStore<{
    settings: SpeechServerSettings | null; state: SpeechServerStates; pending: Partial<Record<string, { generation: number }>>;
    error: string | null; devices: readonly SpeechServerDevice[]; builds: SpeechServerBuilds;
}>("speechServers", { settings: null, state: {}, pending: {}, error: null, devices: [], builds: { cpu_build: null, gpu_build: null } });
const BUILD_STATES: Readonly<Record<keyof SpeechServerBuilds, readonly string[]>> = { cpu_build: ["separate", "shared", "missing"], gpu_build: ["ready", "unavailable", "missing"] };
const phases: Readonly<Record<SpeechServerPhase, number>> = { stopped: 0, preparing: 1, ready: 2, stopping: 3, failed: 4 };
// Listening's own server is kept too (#1396): the settings page shows it and starts it with Mic
// input's, and the state is polled while it runs.
const servers: readonly SpeechServerName[] = ["japanese", "multilingual", "asr", "asr_listening"];

// A known build state, or null for one an older backend does not send.
const knownBuild = (known: readonly string[], value: unknown): string | null =>
    typeof value === "string" && known.includes(value) ? value : null;
const isPhase = (value: unknown): value is SpeechServerPhase => typeof value === "string" && Object.hasOwn(phases, value);
// A row with a generation and a phase this page knows; any other is skipped.
const isServerRow = (row: unknown): row is SpeechServerRow => typeof row === "object" && row !== null
    && "generation" in row && Number.isSafeInteger(row.generation) && typeof row.generation === "number" && row.generation >= 0
    && "state" in row && isPhase(row.state);

export const updateError = (value: string | null) => {
    speechServers.set("error", value);
    if (value) speechServers.set("pending", {});
};
// The error stays as it is: a request of the user's cleared it when it was sent, and the read after a
// save the core failed keeps that save's refusal on the page.
const updateSettings = (value: SpeechServerSettings | null) => { speechServers.set("settings", value); };
const updateDevices = (value: SpeechServerDevices | null | undefined) => {
    if (!value || !Array.isArray(value.devices)) return;
    speechServers.set("devices", value.devices);
    // Unknown or absent values (an older backend) show nothing extra.
    speechServers.set("builds", { cpu_build: knownBuild(BUILD_STATES.cpu_build, value.cpu_build), gpu_build: knownBuild(BUILD_STATES.gpu_build, value.gpu_build) });
};
const updateState = (value: Readonly<Record<string, unknown>> | null | undefined) => {
    const current = speechServers.get("state"), pending = speechServers.get("pending");
    let next = current, waiting = pending;
    for (const name of servers) {
        const row = value?.[name], previous = next[name];
        if (!isServerRow(row)) continue;
        if (previous && (row.generation < previous.generation ||
            (row.generation === previous.generation && phases[row.state] < phases[previous.state]))) continue;
        if (!sameValue(previous, row)) {
            if (next === current) next = { ...current };
            next[name] = row;
        }
        const asked = waiting[name];
        if (asked && row.generation > asked.generation) {
            if (waiting === pending) waiting = { ...pending };
            delete waiting[name];
        }
    }
    speechServers.set("state", next);
    speechServers.set("pending", waiting);
};
const backendStopped = () => {
    updateError("backend_unavailable");
    speechServers.set("state", value => {
        const stopped: SpeechServerStates = {};
        for (const name of servers) {
            const row = value[name];
            if (row) stopped[name] = { ...row, state: "failed", error_code: "backend_unavailable" };
        }
        return stopped;
    });
};
const reset = () => speechServers.reset();
const STATE = "/get/data/speech_server_state", SETTINGS = "/get/data/speech_server_settings";
// data: what the page sends; a settings form sends its draft as it is.
// `write`: a request whose caller reads its answer says so (AWAIT_ANSWER, #1327), and gets the
// answer; a command without it gives only whether it was sent. The settings page says a refusal of
// any of these requests, the reads too (errors/featureRefusal.ts): the state is read again after
// it, and the settings after a save the core failed (500), which may have been made in part.
export function send(endpoint: string, data?: SpeechServerRequestData | null): Promise<boolean>;
export function send(endpoint: string, data: SpeechServerRequestData | null | undefined, write: WriteOptions): Promise<Answer>;
export async function send(endpoint: string, data?: SpeechServerRequestData | null, write?: WriteOptions): Promise<boolean | Answer> {
    if (![STATE, "/get/data/speech_server_devices"].includes(endpoint)) speechServers.set("error", null);
    return deliver(endpoint, data, write);
}
// A request sent without clearing the error: what send does after it, and the reads after a refusal,
// which are not the user's and leave the refusal on the page.
async function deliver(endpoint: string, data?: SpeechServerRequestData | null, write?: WriteOptions): Promise<boolean | Answer> {
    if (["/run/start_speech_server", "/run/stop_speech_server"].includes(endpoint)) {
        const known = servers.find(name => name === data?.profile);
        const generation = (known ? speechServers.get("state")[known]?.generation : undefined) ?? -1;
        speechServers.set("pending", { ...speechServers.get("pending"), [`${data?.profile}`]: { generation } });
    }
    const reply = await requestCommand(endpoint, data, { ...write, ...SAYS_REFUSAL });
    const refusal = refusalOf(reply);
    if (refusal) {
        updateError(refusal.code || "speech_server_request_failed");
        if (endpoint !== STATE) void deliver(STATE);
        if (endpoint === "/set/data/speech_server_settings" && refusal.status === 500) void deliver(SETTINGS);
    } else if (!wasSent(reply)) updateError("backend_unavailable");
    return write ? lineOf(reply) : wasSent(reply);
}
// The core has started: the settings and the servers' state are asked for again.
const ready = () => {
    reset();
    void send(SETTINGS);
    void send(STATE);
};

speechServers.receive({
    "/get/data/speech_server_settings": updateSettings,
    "/set/data/speech_server_settings": updateSettings,
    "/get/data/speech_server_devices": updateDevices,
    "/get/data/speech_server_state": updateState,
    "/run/start_speech_server": updateState,
    "/run/stop_speech_server": updateState,
});
speechServers.lifecycle({ backendStopped, backendReady: ready });
// Asked while a server prepares, runs or stops, while a start or stop waits, and while the TTS
// switch is starting a bundled server (the voice status says so).
speechServers.poll({ every: 500, fields: ["state", "pending"], watch: [voice.atoms.status], ask: () => send(STATE),
    busy: () => Object.values(speechServers.get("state")).some(row => row !== undefined && ["preparing", "ready", "stopping"].includes(row.state))
        || Object.keys(speechServers.get("pending")).length > 0 || voice.get("status").tts_server_starting === true });

export const useSpeechServers = () => ({
    settings: speechServers.useValue("settings"), state: speechServers.useValue("state"), devices: speechServers.useValue("devices"),
    builds: speechServers.useValue("builds"), pending: speechServers.useValue("pending"), error: speechServers.useValue("error"),
    send, updateSettings, updateState, updateDevices, updateError, reset, backendStopped,
});
