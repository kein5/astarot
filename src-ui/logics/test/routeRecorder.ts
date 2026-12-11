import { atom } from "jotai/vanilla";
import { hooks, loadModule, windowState } from "./hookHarness.ts";
import type { HookRuntime } from "./hookHarness.ts";
import { loadBridgeSettings, loadBridgeStore } from "./bridgeHarness.ts";
import { createPendingRequestRecovery } from "../common/pendingRequestRecovery.ts";
import * as initialization from "../common/initializationFields.ts";
import * as exitExpectation from "../common/sidecarExitExpectation.ts";
import { createInFlightRequests } from "../common/inFlightRequests.ts";
import * as virtualMicShapes from "../voice/virtualMic.ts";
import * as voiceAuditionShapes from "../voice/voiceAudition.ts";
import * as savedPhraseRecordingShapes from "../savedPhrases/savedPhraseRecording.ts";
import * as stopVoiceShapes from "../voice/stopVoice.ts";
import * as gpuCheckShapes from "../support/gpuCheck.ts";
import * as talkAiShapes from "../talk_ai/talkAi.ts";
import * as talkViewShapes from "../talk_ai/talkView.ts";
import * as talkAiActionSlots from "../talk_ai/talkAiActions.ts";
import * as talkAiProxyShapes from "../talk_ai/talkAiProxy.ts";
import * as translationCatalogShapes from "../translation/translationCatalog.ts";
import * as transcriptionCatalogShapes from "../transcription/transcriptionCatalog.ts";
import * as routeState from "../voice/routeState.ts";
import * as pendingVoiceRequest from "../voice/pendingVoiceRequest.ts";
import * as realtimeCaptionState from "../transcription/realtimeCaptionState.ts";
import * as switchBlocksModule from "../main/switchBlocks.ts";
import * as avatarCueShapes from "../avatarOverlay/cues.ts";
import { allReceivers, receiverName, registerReceivers } from "../state/domainReceivers.ts";
import { allDomainLifecycles, registerDomainLifecycle } from "../state/domainLifecycle.ts";
import type { ExitExpectingSession } from "../common/sidecarExitExpectation.ts";

// useReceiveRoutes.ts as it runs, with every hook it calls replaced by a recorder: each function a
// hook returns notes its name ("useVoice.updateStatus") and its arguments, so a test reads what the
// routes did with an answer. The routes' own code, the route table and the settings it is made
// from are the real ones.

// A call the routes made to a hook's function, a backend send (ipcClient.sendCommand) or a language
// mutation (languageMutations.receiveLanguageMutation).
export interface Call {
    name: string;
    args: unknown[];
}

// The values a hook returns besides its functions, by hook name (useVoice: { settings, status }).
export type HookValues = Record<string, Record<string, unknown>>;

export interface RecorderOptions {
    // Values for the hooks; those given replace the defaults below, which keep every poll idle.
    values?: HookValues;
    // The real settings list (ui_config_setter.ts), whose settings take most answers; without it, none.
    settings?: boolean;
    // Whether an endpoint is a language mutation (languageMutations.ts).
    isLanguageMutation?: (endpoint: string) => boolean;
    // Whether a translation key exists (i18next's exists).
    exists?: (key: string) => boolean;
    // Hooks to use in place of recorders, by name, loaded on the routes' own hook runtime.
    hooks?: (runtime: HookRuntime) => Promise<Record<string, () => unknown>>;
    // The settings window's handling (useLineHandling({ view: true }), #1325) in place of the main
    // window's routes.
    view?: boolean;
}

// An endpoint the routes take a 200 answer on, and the function that takes it as the IPC reference
// names it ("useVoice", "updateStatus"), or none for one whose answer is only taken.
export interface RouteEntry {
    endpoint: string;
    hook_name: string | null;
    method_name: string | null;
}

// A translation: the key, and the parameters when there are any.
export const translate = (key: string, params?: Record<string, unknown>) => params === undefined ? key : `${key} ${JSON.stringify(params)}`;

const IDLE: HookValues = {};

// The part of what the window shares outside the atoms (store.ts) the routes read and change.
export interface RoutesStore {
    backend_stopped?: boolean;
    backend_subprocess: unknown;
    backend_session: ExitExpectingSession | null;
}

// The phases of a runtime's setup that the routes poll for (useVcRuntimes.ts's activeSetupPhases).
export const ACTIVE_SETUP_PHASES = ["queued", "verifying"];

// The domains that register their own receivers, lifecycles and polls (state/, #1326), as the
// routes import them, with the file each is loaded from and the pure modules it reads. They are
// loaded for real, so their registrations are the real ones; each is then replaced by a recorder
// named as the hook's function was ("useVoiceAudition.updateState").
// A domain's pure modules, or the way to load them on the routes' runtime, given the domains loaded
// before it.
type DomainDependencies = Record<string, unknown>
    | ((runtime: HookRuntime, loaded: Readonly<Record<string, Record<string, unknown>>>) => Promise<Record<string, unknown>>);
// What the hotkeys' module reads as it loads, besides the store: nothing of the desktop.
const HOTKEYS_DEPENDENCIES = { "@store": {}, "@logics_common": {}, "@logics_main": {}, "@tauri-apps/plugin-global-shortcut": {},
    "@tauri-apps/api/core": {}, "@tauri-apps/api/event": {}, "../../../voice/useVoiceControls.ts": {}, "../../../talk_ai/talkAiActions.ts": {}, "../../../main/switchBlocks.ts": {},
    "../../useExperimentalFeature.ts": {} };

// Mic input's and Listening's switches, which the realtime domain watches through the store's table
// of the main switches (Atom_SwitchStates, #1580): it is asked while one waits for its answer
// (#1393). A test sets them on the routes' store.
const transcriptionSend = atom({ data: false, state: "ok" }), transcriptionReceive = atom({ data: false, state: "ok" });
export const captionSwitchAtoms = {
    transcription_send: transcriptionSend,
    transcription_receive: transcriptionReceive,
    Atom_SwitchStates: atom(get => ({ transcription_send: get(transcriptionSend), transcription_receive: get(transcriptionReceive) })),
};
const DOMAINS: readonly (readonly [string, string, DomainDependencies])[] = [
    ["./voice/useModelDownloads", "../voice/useModelDownloads.ts", {}],
    ["./translation/useTranslationCatalog", "../translation/useTranslationCatalog.ts", async runtime => ({
        "./translationCatalogState.ts": await loadModule(new URL("../translation/translationCatalogState.ts", import.meta.url), runtime,
            { "./translationCatalog.ts": translationCatalogShapes }) })],
    ["./transcription/useTranscriptionCatalog", "../transcription/useTranscriptionCatalog.ts", { "./transcriptionCatalog.ts": transcriptionCatalogShapes }],
    ["./voice/useVcRuntimes", "../voice/useVcRuntimes.ts", {}],
    ["./voice/useVirtualMic", "../voice/useVirtualMic.ts", { "./virtualMic.ts": virtualMicShapes }],
    ["./voice/useVoiceAudition", "../voice/useVoiceAudition.ts", { "./voiceAudition.ts": voiceAuditionShapes }],
    ["./savedPhrases/useSavedPhraseRecording", "../savedPhrases/useSavedPhraseRecording.ts", { "./savedPhraseRecording.ts": savedPhraseRecordingShapes }],
    // The stop gives a refusal to the voice's page (#1328), which its own tests read.
    ["./voice/useStopVoice", "../voice/useStopVoice.ts", { "./stopVoice.ts": stopVoiceShapes, "./useVoice.ts": { updateError: () => {} } }],
    ["./support/useGpuCheck", "../support/useGpuCheck.ts", { "./gpuCheck.ts": gpuCheckShapes }],
    ["./setup/useFirstRunSetup", "../setup/useFirstRunSetup.ts", {}],
    ["./talk_ai/useTalkAiSession", "../talk_ai/useTalkAiSession.ts", { "./talkAi.ts": talkAiShapes, "./talkView.ts": talkViewShapes,
        "./talkAiActions.ts": talkAiActionSlots }],
    // The proxy conversation (#1564) writes the session's status the start answers with.
    ["./talk_ai/useTalkAiProxy", "../talk_ai/useTalkAiProxy.ts", async (_runtime, loaded) => ({ "./useTalkAiSession.ts": loaded["./talk_ai/useTalkAiSession"],
        "./talkView.ts": talkViewShapes, "./talkAiProxy.ts": talkAiProxyShapes, "./talkAiActions.ts": talkAiActionSlots })],
    ["./voice/useVoice", "../voice/useVoice.ts", { "./routeState": routeState, "./pendingVoiceRequest.ts": pendingVoiceRequest }],
    // The speech servers read the voice status (the TTS switch starting a bundled server).
    ["./voice/useSpeechServers", "../voice/useSpeechServers.ts", async (_runtime, loaded) => ({ "./useVoice.ts": loaded["./voice/useVoice"] })],
    ["./transcription/useRealtimeASR", "../transcription/useRealtimeASR.ts", { "@store": { Atom_SwitchStates: captionSwitchAtoms.Atom_SwitchStates }, "./realtimeCaptionState": realtimeCaptionState }],
    // The hotkeys register the answers of their keys (#1326); the rest of the module is not used here.
    ["./configs/config_page_setter/hotkeys/useHotkeys", "../configs/config_page_setter/hotkeys/useHotkeys.ts", HOTKEYS_DEPENDENCIES],
    // The parts of every window that take the core's answers on their own (#1326).
    ["./common/useInitProgress", "../common/useInitProgress.ts", { "@store": {} }],
    ["./common/useIsVrctAvailable", "../common/useIsVrctAvailable.ts", { "@store": {} }],
    ["./common/useComputeMode", "../common/useComputeMode.ts", { "@store": {} }],
    ["./common/useSoftwareVersion", "../common/useSoftwareVersion.ts", { "@store": {} }],
    ["./common/useOpenFolder", "../common/useOpenFolder.ts", { i18next: {}, "./useNotificationStatus.ts": {} }],
    ["./common/useHandleNetworkConnection", "../common/useHandleNetworkConnection.ts", { i18next: {}, "./useNotificationStatus.ts": {}, "./endpointPrivacy": {} }],
    ["./common/useHandleOscQuery", "../common/useHandleOscQuery.ts", { "@store": {}, "./useNotificationStatus.ts": {}, "./TranslatedNotice": {} }],
    ["./common/useLLMConnection", "../common/useLLMConnection.ts", { "@store": {} }],
    ["./common/useVrPanelPointer", "../common/useVrPanelPointer.ts", { "@store": {}, "@tauri-apps/api/event": {} }],
    ["./common/useSpeakerNames", "../common/useSpeakerNames.ts", { "@store": {}, "./speakerNames.ts": {}, i18next: {}, "./useNotificationStatus.ts": {},
        "./ipcClient.ts": {} }],
    ["./flow/useIoFlow", "../flow/useIoFlow.ts", { "@store": {}, "./ioFlow.ts": {} }],
    ["./flow/useGpuMemory", "../flow/useGpuMemory.ts", { "@store": {}, "./gpuMemory.ts": {} }],
    ["./resources/useResourceUsage", "../resources/useResourceUsage.ts", { "@store": {}, "./resourceUsage.ts": {} }],
    ["./resources/useResourceForecast", "../resources/useResourceForecast.ts", { "@store": {}, "./resourceForecast.ts": {} }],
    ["./common/useMessage", "../common/useMessage.ts", { "@store": {}, i18next: {}, "../transcription/useRealtimeASR": {},
        "../transcription/realtimeCaptionState": {}, "./messageLogLimit": {} }],
    ["./common/useVolume", "../common/useVolume.ts", { "@store": {} }],
    ["./avatarParameters/useAvatarParameterControl", "../avatarParameters/useAvatarParameterControl.ts", { "./avatarParameters.ts": { avatarControlActions: {} } }],
    ["./avatarOverlay/useTalkAiAvatar", "../avatarOverlay/useTalkAiAvatar.ts", { "./cues.ts": avatarCueShapes }],
    ["./main/useMainFunction", "../main/useMainFunction.ts", { "@store": {} }],
    ["./main/useSwitchBlocks", "../main/useSwitchBlocks.ts", { "@store": {}, "./switchBlocks.ts": switchBlocksModule,
        "../translation/useTranslationSetup": {}, "../ocr/useOcrSetup": {}, "../setup/useFirstRunSetup": {} }],
    ["./main/useIsMainPageCompactMode", "../main/useIsMainPageCompactMode.ts", { "@store": {} }],
    ["./main/useMessageInputBoxRatio", "../main/useMessageInputBoxRatio.ts", { "@store": {}, "@utils": {} }],
    ["./main/useLanguageSettings", "../main/useLanguageSettings.ts", { "@store": {}, "./languageMutations": {}, "@ui_configs": {} }],
];
// A recorder under the name of the function it stands in for, so the route table names it so too.
const named = <F extends (...args: never[]) => unknown>(name: string, fn: F): F => Object.defineProperty(fn, "name", { value: name });

export const loadRecordedRoutes = async (options: RecorderOptions = {}) => {
    const calls: Call[] = [];
    const values: HookValues = { ...IDLE, ...options.values };
    const record = (name: string) => (...args: unknown[]) => { calls.push({ name, args }); };
    // The same function for the same name on every render, as the hooks' useCallback keeps them.
    const functions = new Map<string, (...args: unknown[]) => void>();
    const recorded = (name: string) => {
        const known = functions.get(name);
        if (known) return known;
        const made = record(name);
        functions.set(name, made);
        return made;
    };
    // What a hook returns: its values, and for any other name a recorded function.
    const recorder = (hook: string): Record<string, unknown> => new Proxy<Record<string, unknown>>({}, {
        get: (_, key) => {
            if (typeof key !== "string") return undefined;
            const own = values[hook];
            return own && key in own ? own[key] : recorded(`${hook}.${key}`);
        },
    });
    const runtime = hooks();
    const real = await options.hooks?.(runtime) ?? {};
    // A module of hooks: its own values, the real hooks given, and for any other name use... a hook
    // that returns a recorder.
    const namespace = (own: Record<string, unknown> = {}) => new Proxy<Record<string | symbol, unknown>>({ __esModule: true, ...own }, {
        get: (target, key) => {
            if (key in target) return target[key];
            if (typeof key !== "string") return undefined;
            if (key in real) return real[key];
            return key.startsWith("use") ? () => recorder(key) : undefined;
        },
    });
    // A domain's module as the routes import it: each function they call from it is recorded under
    // the hook's name ("useVoiceAudition.fail").
    const domainModule = (hook: string) => new Proxy<Record<string | symbol, unknown>>({ __esModule: true }, {
        get: (target, key) => key in target ? target[key] : typeof key === "string" ? recorded(`${hook}.${key}`) : undefined,
    });
    // The domains as loaded, by the path the routes import them from: a test sets a domain's state
    // through them, as it set a hook's values.
    const domains: Record<string, Record<string, unknown>> = {};
    // A domain's request that waits for its answer (requestCommand) is recorded and gets none: what a
    // feature does with its answer is its own tests' (errors/featureRefusal.ts, #1328).
    const request = (...args: unknown[]) => { calls.push({ name: "ipcClient.requestCommand", args }); return new Promise<never>(() => {}); };
    // A refused stop, mute or resume, said where the user is: recorded.
    const voiceActionNotice = { sayRefusedVoiceAction: record("voiceActionNotice.sayRefusedVoiceAction") };
    for (const [module, file, dependencies] of DOMAINS) {
        const given = typeof dependencies === "function" ? await dependencies(runtime, domains) : dependencies;
        domains[module] = await loadModule(new URL(file, import.meta.url), runtime,
            { "../common/ipcClient.ts": { sendCommand: record("ipcClient.sendCommand"), requestCommand: request },
                "./voiceActionNotice.ts": voiceActionNotice, ...given });
    }
    // The real settings list, on the routes' store: the settings register the answers they take
    // (ui_config_setter.ts), and are replaced by recorders below as the domains are.
    const settings = options.settings ? (await loadBridgeSettings(await loadBridgeStore(runtime))).SETTINGS_ARRAY : [];
    for (const [endpoint, { owner, handler }] of allReceivers(runtime.store)) {
        registerReceivers(runtime.store, owner, { [endpoint]: named(handler.name, recorded(receiverName(owner, handler))) });
    }
    for (const [name, { backendStopped, backendReady }] of allDomainLifecycles(runtime.store)) {
        registerDomainLifecycle(runtime.store, name, {
            backendStopped: backendStopped && recorded(receiverName(name, backendStopped)),
            backendReady: backendReady && recorded(receiverName(name, backendReady)),
        });
    }
    const store: RoutesStore = {
        backend_subprocess: null, backend_session: null,
    };
    const recovery = createPendingRequestRecovery(), requests = createInFlightRequests();
    // The read a control held pending asks again (pendingRequestRecovery.ts): recorded, and sent
    // under a request_id of its own (read-again-1, read-again-2 and so on), which its answer repeats.
    let readsAgain = 0;
    const sendRead = (endpoint: string) => {
        calls.push({ name: "ipcClient.sendRead", args: [endpoint] });
        return { requestId: `read-again-${++readsAgain}`, sent: Promise.resolve(true) };
    };
    const exists = options.exists ?? (() => false);
    const module = await loadModule<typeof import("../useReceiveRoutes.ts")>(new URL("../useReceiveRoutes.ts", import.meta.url), runtime, {
        "@store": windowState(store),
        "@useI18n": { useI18n: () => ({ t: translate, i18n: { exists, getFixedT: (language: string) => (key: string) => `${language}:${key}` } }) },
        "@logics_common": namespace(),
        ...Object.fromEntries(DOMAINS.map(([module]) => [module, domainModule(module.slice(module.lastIndexOf("/") + 1))])),
        "./_useBackendErrorHandling": { _useBackendErrorHandling: () => recorder("_useBackendErrorHandling") },
        "./configs/config_page_setter/ui_config_setter": { SETTINGS_ARRAY: settings },
        "./common/pendingRequestRecovery.ts": { pendingRequestRecovery: recovery },
        "./common/initializationFields.ts": initialization,
        "./common/sidecarExitExpectation.ts": exitExpectation,
        // The reads the routes ask again: recorded, unless the test gave what they give (values.ipcClient).
        "./common/ipcClient.ts": { receiveReply: requests.receive, sendCommand: recorder("ipcClient").sendCommand, sendRead, stopRequests: requests.stop },
        "./main/languageMutations": {
            receiveLanguageMutation: record("languageMutations.receiveLanguageMutation"),
            resetLanguageMutations: record("languageMutations.resetLanguageMutations"),
            isLanguageMutation: options.isLanguageMutation ?? (() => false),
        },
    });
    // Drawn again, as after a hook's values changed: the routes and their effects of this render.
    const handling = options.view === true ? () => module.useLineHandling({ view: true }) : module.useReceiveRoutes;
    let routes: { receiveRoutes: (message: unknown) => void; backendStopped: () => void; applyStart?: (result: unknown) => void } = runtime.render(handling);
    const render = () => { routes = runtime.render(handling); };
    // The arguments of each call to one function, in order.
    const argsOf = (name: string) => calls.filter(call => call.name === name).map(call => call.args);
    // The names called, in order.
    const names = () => calls.map(call => call.name);
    // The route table the routes run with: the endpoints whose answers are only taken, and the
    // receivers the settings and the domains registered, named as the hooks' functions are.
    const routeTable: RouteEntry[] = [...module.ANSWER_ONLY_ENDPOINTS.map(endpoint => ({ endpoint, hook_name: null, method_name: null })),
        ...[...allReceivers(runtime.store)].map(([endpoint, { owner, handler }]) => {
            const [hook_name, method_name] = receiverName(owner, handler).split(".");
            return { endpoint, hook_name, method_name };
        })];
    // The endpoints whose receivers the domains registered: each is told the endpoint it answers.
    const domainRoutes = new Set(allReceivers(runtime.store).keys());
    return { calls, argsOf, names, values, store, recovery, requests, runtime, render, routeTable, domainRoutes, domains,
        receiveRoutes: (message: unknown) => routes.receiveRoutes(message),
        backendStopped: () => routes.backendStopped(),
        // The settings window's snapshot, taken as the start-up's (view only).
        applyStart: (result: unknown) => routes.applyStart?.(result),
        // The answer as the backend sends it.
        receive: (endpoint: string, status: number, result?: unknown) => routes.receiveRoutes({ endpoint, status, result }),
        clear: () => { calls.length = 0; } };
};
export type RecordedRoutes = Awaited<ReturnType<typeof loadRecordedRoutes>>;
