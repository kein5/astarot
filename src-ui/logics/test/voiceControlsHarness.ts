import { atom } from "jotai";
import * as jotaiUtils from "jotai/utils";
import { loadModule } from "./hookHarness.ts";
import type { HookRuntime } from "./hookHarness.ts";
import * as pendingVoiceRequest from "../voice/pendingVoiceRequest.ts";
import * as routeState from "../voice/routeState.ts";
import * as rvcStartOptions from "../voice/rvcStartOptions.ts";
import * as stopShapes from "../voice/stopVoice.ts";
import * as virtualMicShapes from "../voice/virtualMic.ts";
import * as voiceAuditionShapes from "../voice/voiceAudition.ts";
import { replyOf } from "./featureAnswers.ts";
import type { FeatureAnswer } from "./featureAnswers.ts";

// The voice switches, the stop and the mute as the logic works them out (useVoiceControls.ts,
// #1329), on the voice domains of the test's store. What they send goes to `send` (each request
// with its data, when it has some, as a page calls the voice module's send), which answers it: false
// when it could not be sent, the core's refusal ({ status, result }), or anything else when the core
// took it. What they say goes to `notices`; the core's run is the `sessionRegistry` given.
export interface VoiceControlsWorld {
    sessionRegistry: { backend_subprocess: unknown; backend_stopped?: boolean };
    send?: (endpoint: string, data?: unknown) => unknown;
    notices?: (message: string) => void;
    // Which of i18next's keys exist (voiceErrorText in errors/errorText.ts reads a code's own sentence only then).
    exists?: (key: string) => boolean;
    // Why each main switch is held off, as the core answered it (switchBlocks.ts); none by default.
    switchBlocks?: Record<string, { reason: string; action: string | null }>;
}

export const loadVoiceControls = async (runtime: HookRuntime, world: VoiceControlsWorld) => {
    const answerOf = (endpoint: string, data?: unknown): FeatureAnswer => {
        const answer = data === undefined ? world.send?.(endpoint) : world.send?.(endpoint, data);
        if (answer === false) return false;
        return typeof answer === "object" && answer !== null && "status" in answer && typeof answer.status === "number"
            ? { status: answer.status, result: "result" in answer ? answer.result : undefined } : true;
    };
    const sendCommand = async (endpoint: string, data?: unknown) => answerOf(endpoint, data) !== false;
    // The features' requests wait for the core's answer and say its refusal (errors/featureRefusal.ts).
    const requestCommand = async (endpoint: string, data?: unknown) => replyOf(endpoint, answerOf(endpoint, data));
    const ipc = { sendCommand, requestCommand };
    // The words of a key, with its values when it has some.
    const i18next = { t: (key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key, exists: world.exists ?? (() => false) };
    const said = { notices: { error: (message: string) => world.notices?.(message) } };
    // A refused stop, mute or resume, said where the user is (#1328).
    const voiceActionNotice = await loadModule<typeof import("../voice/voiceActionNotice.ts")>(new URL("../voice/voiceActionNotice.ts", import.meta.url), runtime, {
        i18next, "@store": { sessionRegistry: world.sessionRegistry }, "../common/useNotificationStatus.ts": said,
    });
    const voice = await loadModule<typeof import("../voice/useVoice.ts")>(new URL("../voice/useVoice.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./pendingVoiceRequest.ts": pendingVoiceRequest, "./routeState": routeState,
        "./voiceActionNotice.ts": voiceActionNotice,
    });
    const audition = await loadModule<typeof import("../voice/useVoiceAudition.ts")>(new URL("../voice/useVoiceAudition.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./voiceAudition.ts": voiceAuditionShapes,
    });
    const mic = await loadModule<typeof import("../voice/useVirtualMic.ts")>(new URL("../voice/useVirtualMic.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./virtualMic.ts": virtualMicShapes,
    });
    const stop = await loadModule<typeof import("../voice/useStopVoice.ts")>(new URL("../voice/useStopVoice.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./stopVoice.ts": stopShapes, "./useVoice.ts": voice, "./voiceActionNotice.ts": voiceActionNotice,
    });
    const controls = await loadModule<typeof import("../voice/useVoiceControls.ts")>(new URL("../voice/useVoiceControls.ts", import.meta.url), runtime, {
        "jotai/utils": jotaiUtils,
        i18next,
        "@store": { sessionRegistry: world.sessionRegistry, Atom_SwitchBlocks: atom({ state: "ok", data: world.switchBlocks ?? {} }) },
        "../common/useNotificationStatus.ts": said,
        "./useVoice.ts": voice, "./useVoiceAudition.ts": audition, "./useVirtualMic.ts": mic, "./useStopVoice.ts": stop,
        "./stopVoice.ts": stopShapes, "./routeState.ts": routeState, "./rvcStartOptions.ts": rvcStartOptions,
    });
    // The modules, for a view that reads them as well, and their domains, for the test to set.
    return { controls, voiceModule: voice, voice: voice.voice, audition: audition.voiceAudition, mic: mic.virtualMic, stop: stop.stopVoice };
};

// The fields of the voice domain a test sets at once, as the core would have reported them.
const VOICE_FIELDS = ["settings", "status", "route", "directState", "directSources", "selectedSource", "ttsPending", "directPending",
    "directOwner", "directDraftBlocked", "ttsError", "directError"] as const;
export const seedVoice = (voice: Awaited<ReturnType<typeof loadVoiceControls>>["voice"], fields: Readonly<Record<string, unknown>>) => {
    for (const field of VOICE_FIELDS) if (field in fields) voice.set(field, Reflect.get(fields, field));
};
