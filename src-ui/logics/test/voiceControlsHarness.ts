import * as jotaiUtils from "jotai/utils";
import { loadModule } from "./hookHarness.ts";
import type { HookRuntime } from "./hookHarness.ts";
import * as pendingVoiceRequest from "../voice/pendingVoiceRequest.ts";
import * as routeState from "../voice/routeState.ts";
import * as rvcStartOptions from "../voice/rvcStartOptions.ts";
import * as stopShapes from "../voice/stopVoice.ts";
import * as virtualMicShapes from "../voice/virtualMic.ts";
import * as voiceAuditionShapes from "../voice/voiceAudition.ts";
import * as voiceErrorText from "../voice/voiceErrorText.ts";

// The voice switches, the stop and the mute as the logic works them out (useVoiceControls.ts,
// #1329), on the voice domains of the test's store. What they send goes to `send` (each request
// with its data, when it has some, as a page calls the voice module's send), and what they say to
// `notices`; the core's run is the `sessionRegistry` given.
export interface VoiceControlsWorld {
    sessionRegistry: { backend_subprocess: unknown; backend_stopped?: boolean };
    send?: (endpoint: string, data?: unknown) => unknown;
    notices?: (message: string) => void;
    // Which of i18next's keys exist (voiceErrorText.ts reads a code's own sentence only then).
    exists?: (key: string) => boolean;
}

export const loadVoiceControls = async (runtime: HookRuntime, world: VoiceControlsWorld) => {
    const sendOrRequest = async (endpoint: string, data?: unknown) => {
        const sent = data === undefined ? world.send?.(endpoint) : world.send?.(endpoint, data);
        return sent !== false;
    };
    const ipc = { sendOrRequest, sendCommand: sendOrRequest };
    const voice = await loadModule<typeof import("../voice/useVoice.ts")>(new URL("../voice/useVoice.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./pendingVoiceRequest.ts": pendingVoiceRequest, "./routeState": routeState,
    });
    const audition = await loadModule<typeof import("../voice/useVoiceAudition.ts")>(new URL("../voice/useVoiceAudition.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./voiceAudition.ts": voiceAuditionShapes,
    });
    const mic = await loadModule<typeof import("../voice/useVirtualMic.ts")>(new URL("../voice/useVirtualMic.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./virtualMic.ts": virtualMicShapes,
    });
    const stop = await loadModule<typeof import("../voice/useStopVoice.ts")>(new URL("../voice/useStopVoice.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": ipc, "./stopVoice.ts": stopShapes,
    });
    const controls = await loadModule<typeof import("../voice/useVoiceControls.ts")>(new URL("../voice/useVoiceControls.ts", import.meta.url), runtime, {
        "jotai/utils": jotaiUtils,
        // The words of a key, with its values when it has some.
        i18next: { t: (key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key, exists: world.exists ?? (() => false) },
        "@store": { sessionRegistry: world.sessionRegistry },
        "../common/useNotificationStatus.ts": { notices: { error: (message: string) => world.notices?.(message) } },
        "./useVoice.ts": voice, "./useVoiceAudition.ts": audition, "./useVirtualMic.ts": mic, "./useStopVoice.ts": stop,
        "./stopVoice.ts": stopShapes, "./routeState.ts": routeState, "./rvcStartOptions.ts": rvcStartOptions, "./voiceErrorText.ts": voiceErrorText,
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
