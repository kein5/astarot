import { sessionRegistry } from "@store";
import { useEffect } from "react";
import { getDefaultStore } from "jotai";
import { useI18n } from "@useI18n";
import { send as sendRealtime, updateError as updateRealtimeError } from "./transcription/useRealtimeASR";
// The domains that register their own receivers, what they do when the core stops or starts and
// what they poll (state/createDomainStore.ts, #1326). Imported here so that they are registered in
// every window that receives the core's lines; the routes call only these functions of theirs.
import { failCheck as failVirtualMicCheck } from "./voice/useVirtualMic";
import { fail as failAudition } from "./voice/useVoiceAudition";
import { answered as stopVoiceAnswered, failed as stopVoiceFailed } from "./voice/useStopVoice";
import { fail as failGpuCheck } from "./support/useGpuCheck";
import "./setup/useFirstRunSetup";
// The settings register the answers they take where they are made (ui_config_setter.ts, imported
// below), and the hotkeys theirs.
import "./configs/config_page_setter/hotkeys/useHotkeys";
// The parts of every window that take the core's answers on their own: the start's progress, the
// version, the folders opened, the network and OSCQuery, the LLM servers, the VR panel, the
// speakers' names and the flow panel.
import "./common/useInitProgress";
import "./common/useIsVrctAvailable";
import "./common/useComputeMode";
import "./common/useSoftwareVersion";
import "./common/useOpenFolder";
import "./common/useHandleNetworkConnection";
import "./common/useHandleOscQuery";
import "./common/useLLMConnection";
import "./common/useVrPanelPointer";
import "./common/useSpeakerNames";
import "./flow/useIoFlow";
import "./flow/useGpuMemory";
// A toggle of the user's avatar (#382): the main window sets the switch or chooses the language it names.
import "./avatarParameters/useAvatarParameterControl";
// The log's messages and notices, and the meters.
import { failSentMessageLog } from "./common/useMessage";
import "./common/useVolume";
// The main page: the main switches, the rail, the composer's height and the language settings.
import "./main/useMainFunction";
// Why each main switch cannot be turned on yet, as the core answers it (#1333).
import "./main/useSwitchBlocks";
import "./main/useIsMainPageCompactMode";
import "./main/useMessageInputBoxRatio";
import "./main/useLanguageSettings";
import { fail as failTalkAi } from "./talk_ai/useTalkAiSession";
import { fail as failTalkAiProxy } from "./talk_ai/useTalkAiProxy";
import { readyDomains, stopDomains } from "./state/domainLifecycle.ts";
import { allReceivers } from "./state/domainReceivers.ts";
import { startDomainPolls } from "./state/domainPolls.ts";
import * as common from "@logics_common";
import { send as sendVoice, updateDirectError, updateError as updateVoiceError, updateTtsError } from "./voice/useVoice";
import { send as sendSpeech, updateError as updateSpeechError } from "./voice/useSpeechServers";
import { updateError as updateDownloadError } from "./voice/useModelDownloads";
import { fail as failTranslationCatalog, send as sendTranslationCatalog } from "./translation/useTranslationCatalog";
import { fail as failTranscriptionCatalog } from "./transcription/useTranscriptionCatalog";
import { updateError as updateRuntimeError } from "./voice/useVcRuntimes";
import { _useBackendErrorHandling } from "./_useBackendErrorHandling";
import { SETTINGS_ARRAY } from "./configs/config_page_setter/ui_config_setter";
import { pendingRequestRecovery, featureResyncReads } from "./common/pendingRequestRecovery.ts";
import { receiveLanguageMutation, resetLanguageMutations, isLanguageMutation } from "./main/languageMutations";
import { decodeAnswer } from "./ipc/codecs/index.ts";
import { applyInitializationFields, createInitializationValidators } from "./common/initializationFields.ts";
import { isBackendUpdate, rejectExpectedExit } from "./common/sidecarExitExpectation.ts";
import { receiveReply, sendCommand } from "./common/ipcClient.ts";
import { voiceErrorText } from "./errors/errorText.ts";
import { isSettingsWindow, noticesHere } from "./common/settingsWindow.ts";
import { withNotices } from "./common/noticeScope.ts";
import type { BackendResponse } from "./common/pendingRequestRecovery.ts";
import type { InitializationRoutes } from "./common/initializationFields.ts";

const INIT_FIELD_VALIDATORS = createInitializationValidators(SETTINGS_ARRAY);

const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> => typeof value === "object" && value !== null;
// A field of a value the backend sent, read as `value?.[name]` reads it.
const fieldOf = (value: unknown, name: string): unknown => isRecord(value) ? value[name] : undefined;
// The code of a failed answer (docs/spec/cross-cutting.md), when it has one.
const errorCodeOf = (result: unknown): string | undefined => {
    const code = fieldOf(result, "error_code");
    return typeof code === "string" ? code : undefined;
};

// A reply or a notice from the backend (docs/spec/ipc-protocol.md). A log (status 348) names no
// endpoint and is read with the endpoint "", as before. A message without a numeric status, or
// with an endpoint that is not a string, stops here with a TypeError; the session logs it.
const isBackendResponse = (message: unknown): message is BackendResponse =>
    isRecord(message) && typeof message.endpoint === "string" && typeof message.status === "number";
const readBackendResponse = (message: unknown): BackendResponse => {
    if (isBackendResponse(message)) return message;
    const status = fieldOf(message, "status");
    if (isRecord(message) && message.endpoint === undefined && typeof status === "number") return { ...message, endpoint: "", status };
    throw new TypeError("A backend message has a status and, unless it is a log, an endpoint");
};

// The notice that an audio device the user chose went away and another took its place.
interface SwitchedDevice {
    name: string;
    id?: unknown;
}
interface AudioDeviceSwitch {
    source: "mic" | "speaker";
    old_device: SwitchedDevice;
    new_device: SwitchedDevice;
}
const isAudioDeviceSwitch = (result: unknown): result is AudioDeviceSwitch => {
    const source = fieldOf(result, "source");
    return (source === "mic" || source === "speaker")
        && typeof fieldOf(fieldOf(result, "old_device"), "name") === "string"
        && typeof fieldOf(fieldOf(result, "new_device"), "name") === "string";
};

// The count of skipped speech the core last reported (/get/data/voice_status), for this window.
const expiredSpeech: { count: number | null } = { count: null };

const CONFIG_SAVE_FAILURES = ["disk_full", "permission_denied", "read_only", "load_failed"];

// The endpoints whose answers the UI takes and does nothing more with (#1326): the settings and the
// domains register the functions that take the others' (domainReceivers.ts). Exported for its tests.
export const ANSWER_ONLY_ENDPOINTS: readonly string[] = [
    // Talk AI (#388): stopping the answer and ending the user's turn answer true; the status says the
    // rest. Its other answers go to its domain (useTalkAiSession.ts).
    "/set/data/talk_ai_interrupt",
    "/set/data/talk_ai_end_turn",
    // Common
    "/run/feed_watchdog",

    "/run/update_software",
    "/run/audio_device_switched",
    "/run/config_file_unreadable", // Shown by receiveRoutes itself.
    "/run/config_save_failed", // Shown by receiveRoutes itself.
    // The reply goes to the button that asked (requestCommand, ipcClient.ts), which says what came of it.
    "/run/export_vocabulary",
    "/run/secret_store_failed", // A 400: shown by the error handling.
    // Fire-and-forget actions from the VR settings (sample text, sent repeatedly while
    // started, and launcher reset): the answer needs no handling, but without a route
    // each one was logged as an invalid endpoint.
    "/run/send_text_overlay",
    "/run/vr_launcher_reset",
    "/run/config_save_recovered", // Shown by receiveRoutes itself.
    "/run/translation_compute_device_fallback", // Shown by receiveRoutes itself.

    // VR UI のウィンドウ開閉の応答 (VR画面が状態を持つので受け取るだけ)
    "/run/vr_panel_windows",
    // ログウィンドウの呼び戻しの応答
    "/run/vr_panel_recall_log",
    "/run/vr_panel_layout_rendered",
    "/run/vr_panel_tooltip",
    "/run/update_cuda_software",

    // The app places the window before it shows it (src-tauri/src/window_placement.rs); moving it
    // again here, once the engine was ready, made it jump.
    "/get/data/main_window_geometry",
    "/set/data/main_window_geometry",
    // The settings window's own place, applied the same way when it is made (#1236).
    "/get/data/settings_window_geometry",
    "/set/data/settings_window_geometry",

    // Typing in the message box: the answers need no handling.
    "/run/typing_message_box",
    "/run/stop_typing_message_box",

    // Not implemented.

    "/run/shutdown", // Not implemented on UI.
    // The update channels are the two the settings offer (#466); the list adds nothing.
    "/get/data/selectable_release_channels",
    // The app updater (src-tauri/src/app_update.rs) lists releases itself; nothing asks the backend.
    "/get/data/available_releases",
];

// The top bar's stop and mute (StopActions.tsx), which hotkeys press as well.
const STOP_ACTIONS = ["/run/stop_voice", "/run/mute_voice", "/run/resume_voice"];
const TRANSCRIPTION_TOGGLES = ["/set/enable/transcription_send", "/set/disable/transcription_send",
    "/set/enable/transcription_receive", "/set/disable/transcription_receive"];
// Talk AI's own requests: a refusal of one is said on its page (useTalkAiSession.fail). Its
// settings are not among them: a refused setting is said under its field or as a notice.
const TALK_AI_REQUESTS = ["/get/data/talk_ai_catalog", "/get/data/talk_ai_auth_key", "/set/data/talk_ai_auth_key",
    "/get/data/talk_ai_gemini_auth_key", "/set/data/talk_ai_gemini_auth_key",
    "/get/data/talk_ai_screen_sources", "/get/data/talk_ai_status", "/set/enable/talk_ai", "/set/disable/talk_ai",
    "/set/enable/talk_ai_audio", "/set/enable/talk_ai_screen", "/set/disable/talk_ai_screen",
    "/set/data/talk_ai_interrupt", "/set/data/talk_ai_end_turn", "/run/check_talk_ai_local_server"];
// The proxy conversation's own requests (#1564): a refusal of one is said in its section
// (useTalkAiProxy.fail). Its settings are not among them, as Talk AI's are not.
const TALK_AI_PROXY_REQUESTS = ["/get/data/talk_ai_proxy_readiness", "/get/data/talk_ai_proxy_transcript", "/set/enable/talk_ai_proxy",
    "/set/disable/talk_ai_proxy", "/set/data/talk_ai_proxy_stop_answer", "/set/data/talk_ai_proxy_resume", "/set/data/talk_ai_proxy_clear_transcript"];
// The proxy's settings: a change also changes what a start still needs.
const TALK_AI_PROXY_SETTINGS = ["/set/data/talk_ai_proxy_names", "/set/data/talk_ai_proxy_backend", "/set/data/talk_ai_proxy_model",
    "/set/data/talk_ai_proxy_local_url", "/set/data/talk_ai_proxy_notice_ack", "/set/data/talk_ai_auth_key"];
// The settings whose change moves the local entry's address or ends a conversation.
const TALK_AI_DESTINATIONS = ["/set/data/talk_ai_provider", "/set/data/talk_ai_local_url", "/set/data/talk_ai_gemini_model"];
const TRANSLATION_CATALOG_CHANGES = ["/run/register_translation_catalog_entry", "/run/remove_translation_catalog_entry",
    "/run/use_translation_catalog_entry"];
// Using a speech recognition API the user added points the custom Whisper server at it (#414).
const TRANSCRIPTION_CATALOG_USE = "/run/use_transcription_catalog_entry";
const TRANSCRIPTION_CATALOG_READS = ["/get/data/custom_whisper_url", "/get/data/custom_whisper_auth_key",
    "/get/data/selectable_custom_whisper_model_list", "/get/data/selected_custom_whisper_model",
    "/get/data/selectable_transcription_engines"];
// The answers after which the translation catalog's built-in models are in use or usable otherwise:
// the model in use was set, or a downloaded model was counted as on the PC.
const TRANSLATION_WEIGHT_CHANGES = ["/set/data/selected_ctranslate2_weight_type", "/run/downloaded_ctranslate2_weight"];
const TRANSLATION_CATALOG_READS = ["/get/data/selectable_ctranslate2_weight_type_dict", "/get/data/selected_ctranslate2_weight_type",
    "/get/data/openai_compatible_url", "/get/data/openai_compatible_auth_key",
    "/get/data/selectable_openai_compatible_model_list", "/get/data/selected_openai_compatible_model"];

// How a window handles the core's lines (#1325). `view`: the settings window's, which shows what
// the core sends and what its own requests met, and asks nothing again; the main window handles
// every line.
export interface LineHandlingOptions {
    view: boolean;
}

// What the settings window gives for a read that a line asks again: it asks nothing.
const quiet = async (..._args: unknown[]): Promise<true> => true;

export const useLineHandling = ({ view }: LineHandlingOptions) => {
    const { showNotification_Error, showNotification_Warning, showNotification_Success, dismissNotification } = common.useNotificationStatus();
    const { t, i18n } = useI18n();
    const { errorHandling_Backend } = _useBackendErrorHandling({ view });
    const { updateIsBackendReady } = common.useIsBackendReady();
    const { updateIsSoftwareUpdating } = common.useIsSoftwareUpdating();
    // What a line makes the UI ask again: the main window's alone. It hears every line, the settings
    // window's answers too, so the settings window asks nothing again (#1325).
    const readAgain = view ? quiet : sendCommand;
    const voiceRead: (endpoint: string) => unknown = view ? quiet : sendVoice;
    const speechRead: (endpoint: string) => unknown = view ? quiet : sendSpeech;
    const realtimeRead: (endpoint: string) => unknown = view ? quiet : sendRealtime;
    const catalogRead: (endpoint: string) => unknown = view ? quiet : sendTranslationCatalog;
    // A read a line asks again. When it does not go out while the core runs, what the window shows
    // may be old, so it says the request was not sent, as ipcClient.ts does for a request whose
    // control it gives back; one that failed on the way is logged too. With the core stopped nothing
    // is said: the stop says it.
    const askAgain = (endpoint: string) => {
        const notSent = (error?: unknown) => {
            if (error !== undefined) console.error("A read the core's answer called for could not be sent", endpoint, error);
            if (sessionRegistry.backend_stopped === true) return;
            showNotification_Error(t("common_error.request_send_failed"), { category_id: "request_send_failed" });
        };
        Promise.resolve(readAgain(endpoint)).then(sent => { if (sent === false) notSent(); }, notSent);
    };

    const handleInvalidEndpoint = (parsed_data: { endpoint: string; result?: unknown }) => {
        console.error(`Invalid endpoint: ${parsed_data.endpoint}\nresult: ${JSON.stringify(parsed_data.result)}`);
    };

    const noop = () => {};

    // The endpoints whose answers are only taken, and the receivers the settings and the domains
    // registered (state/domainReceivers.ts). The value goes to the receiver as the backend sent it,
    // checked only by the endpoint's codec when it has one (logics/ipc/codecs,
    // docs/spec/ipc-protocol.md).
    const routes: InitializationRoutes = Object.fromEntries([
        ...ANSWER_ONLY_ENDPOINTS.map((endpoint): [string, (value: unknown) => void] => [endpoint, noop]),
        ...[...allReceivers(getDefaultStore())].map(([endpoint, receiver]): [string, (value: unknown) => void] =>
            [endpoint, value => receiver.receive(value, endpoint)]),
    ]);


    // Speech that waited too long is skipped without any other sign, so warn when
    // the backend's count rises. The first reading and a restarted backend do not.
    const noticeExpiredSpeech = (expired: unknown) => {
        // The main window says it; the settings window only shows the settings.
        if (view || typeof expired !== "number" || !Number.isSafeInteger(expired)) return;
        if (expiredSpeech.count !== null && expired > expiredSpeech.count)
            showNotification_Warning(t("voice_ui.speech_expired"), { category_id: "speech_expired" });
        expiredSpeech.count = expired;
    };

    // The main window reads every line, and the settings window those that change what it shows
    // and those that answer it (#1236, #1325): each shows the notices of the lines that answer it.
    const settingsWindow = view || isSettingsWindow();
    const receiveRoutes = (message: unknown) =>
        withNotices(noticesHere(fieldOf(message, "origin"), settingsWindow), () => receiveLine(message));

    // The settings the core sent at its start (/run/initialization_complete), or those the settings
    // window read when it opened (its snapshot, settingsView.ts): every domain goes back to how it
    // was before any answer and asks once for what it shows, and the settings are taken in.
    const applyStart = (result: unknown) => {
        readyDomains(getDefaultStore());
        const failedFields = applyInitializationFields(result, routes, INIT_FIELD_VALIDATORS, handleInvalidEndpoint);
        updateIsBackendReady(true);
        resetLanguageMutations();
        if (failedFields.length > 0) {
            // The UI language from this same result is applied later by an effect.
            const language = fieldOf(result, "/get/data/ui_language");
            const translate = typeof language === "string" && i18n?.getFixedT ? i18n.getFixedT(language) : t;
            showNotification_Warning(translate("common_warning.startup_degraded"),
                { hide_duration: null, category_id: "startup_degraded" });
        }
    };

    const receiveLine = (message: unknown) => {
        const parsed_data = readBackendResponse(message);
        const { endpoint, status, result } = parsed_data;
        // The answer to a request that waits for it (requestCommand, ipcClient.ts) settles that
        // request first; the routes below still handle the line as any other. Its error policy says
        // who says a refusal (400): the notice, or the request's caller; a line that answers no
        // waiting request has none (errors/backendErrorRoutes.ts, #1328).
        const errorPolicy = receiveReply(parsed_data);
        if (endpoint === "/get/data/voice_status" && status === 200) noticeExpiredSpeech(fieldOf(result, "expired"));
        if (status !== 200 && (isBackendUpdate(endpoint) || endpoint === "/run/shutdown")) {
            rejectExpectedExit(sessionRegistry.backend_session, endpoint);
            if (isBackendUpdate(endpoint)) updateIsSoftwareUpdating(false);
        }
        if (!pendingRequestRecovery.acceptResponse(endpoint)) return;
        pendingRequestRecovery.receive(parsed_data, readAgain);
        if (endpoint === "/run/send_message_box" && [400, 404, 423, 500].includes(status)) {
            failSentMessageLog(fieldOf(result, "data") ?? result);
        }
        if (status === 500 && featureResyncReads[endpoint]) askAgain(featureResyncReads[endpoint]);
        if (status !== 200 && endpoint.includes("vc_runtime")) {
            updateRuntimeError(errorCodeOf(result) || "vc_runtime_failed");
            return;
        }
        if (status !== 200 && endpoint.includes("translation_catalog")) {
            failTranslationCatalog(errorCodeOf(result));
            return;
        }
        if (status !== 200 && endpoint.includes("transcription_catalog")) {
            failTranscriptionCatalog(errorCodeOf(result));
            return;
        }
        // An entry was used: the custom Whisper server's address, key and models changed with it.
        if (status === 200 && endpoint === TRANSCRIPTION_CATALOG_USE) {
            for (const read of TRANSCRIPTION_CATALOG_READS) askAgain(read);
        }
        // The dictionary could not be written out: the button that asked says so (#792).
        if (status !== 200 && endpoint === "/run/export_vocabulary") return;
        // A refused log destination already reset the backend to its default and carries the
        // effective path + error_code for inline validation beside the input (#1096, #1118).
        if (status === 400 && endpoint === "/set/data/path_logs") {
            if (isRecord(result) && typeof result.path === "string" && (result.error_code === null || typeof result.error_code === "string")) {
                routes["/get/data/path_logs"](result);
            }
            return;
        }
        // A name the core refused: the names stay as they were, and the editor is closed.
        if (status !== 200 && endpoint === "/set/data/speaker_names") {
            showNotification_Error(t("main_page.message_log.speaker_names_failed"), { category_id: "speaker_names" });
            return;
        }
        // An entry came, went or was used: the local models and the OpenAI-compatible engine
        // the settings show may have changed with it.
        if (status === 200 && TRANSLATION_CATALOG_CHANGES.includes(endpoint)) {
            for (const read of TRANSLATION_CATALOG_READS) askAgain(read);
        }
        // The translation model in use changed, from the model list or a catalog card, or a model
        // came to be on the PC (a download of the model catalog, which the core applied and
        // counts as downloaded): the catalog's cards say which one is in use and which can be used,
        // so they are read again (#1228). Without the second, a model downloaded from its card
        // stayed "Not downloaded" there, and pressing the card opened its review again.
        if (status === 200 && TRANSLATION_WEIGHT_CHANGES.includes(endpoint)) catalogRead("/get/data/translation_catalog");
        if (status !== 200 && (endpoint.includes("model_download") || endpoint.includes("user_model"))) {
            updateDownloadError(errorCodeOf(result) || "download_failed", endpoint);
            return;
        }
        // Enabling OBS also starts the WebSocket server it depends on.
        if (status === 200 && endpoint === "/set/enable/obs_browser_source") askAgain("/get/data/websocket_server");
        // On Linux the Device page Mic choice is the default RVC input (`preferred`).
        if (status === 200 && ["/set/data/selected_mic_host", "/set/data/selected_mic_device",
            "/run/selected_mic_host", "/run/selected_mic_device"].includes(endpoint)) {
            voiceRead("/get/data/direct_voice_sources");
        }
        if (status === 200 && ["/run/apply_model_download", "/run/apply_user_model"].includes(endpoint)) {
            speechRead("/get/data/speech_server_settings");
            voiceRead("/get/data/direct_voice_state");
        }
        // Saving the speech settings stops what is being read and starts a new TTS generation
        // (native/tts/src/scheduler.rs). The switch sends the generation it knows, so it must
        // learn the new one now: at the next poll, a press made before it would be refused.
        if (status === 200 && endpoint === "/set/data/voice_settings") voiceRead("/get/data/voice_status");
        // The main TTS toggle can start or stop a bundled server; keep Settings in step.
        if (["/run/enable_tts", "/run/disable_tts"].includes(endpoint)) speechRead("/get/data/speech_server_state");
        if (status !== 200 && ["/run/enable_tts", "/run/disable_tts"].includes(endpoint)) {
            updateTtsError(errorCodeOf(result) || "voice_request_failed", endpoint, status);
            voiceRead("/get/data/voice_status");
            return;
        }
        if (status !== 200 && endpoint.includes("speech_server")) {
            updateSpeechError(errorCodeOf(result) || "speech_server_request_failed");
            if (endpoint !== "/get/data/speech_server_state") speechRead("/get/data/speech_server_state");
            return;
        }
        // On Linux these switches drive realtime ASR and may start or stop the
        // bundled ASR server; keep Settings in step with them.
        if (TRANSCRIPTION_TOGGLES.includes(endpoint)) {
            speechRead("/get/data/speech_server_state");
            realtimeRead("/get/data/realtime_asr_state");
        }
        if (status !== 200 && endpoint === "/run/virtual_mic_test") {
            failVirtualMicCheck(fieldOf(result, "error_code"));
            return;
        }
        // A Talk AI request that was refused says why on its page; a voice that could not start
        // also ends the conversation (useTalkAiSession.fail).
        if (status !== 200 && TALK_AI_REQUESTS.includes(endpoint)) {
            failTalkAi(errorCodeOf(result) || "talk_request_failed", endpoint);
            return;
        }
        if (status !== 200 && TALK_AI_PROXY_REQUESTS.includes(endpoint)) {
            failTalkAiProxy(errorCodeOf(result) || "talk_request_failed", endpoint);
            return;
        }
        if (status === 200 && TALK_AI_PROXY_SETTINGS.includes(endpoint)) askAgain("/get/data/talk_ai_proxy_readiness");
        // The address of the local entry is in the catalog; a new one is read with it.
        if (status === 200 && TALK_AI_DESTINATIONS.includes(endpoint)) askAgain("/get/data/talk_ai_catalog");
        // Another partner starts with its own voice: the core cleared the voice (#1504).
        if (status === 200 && endpoint === "/set/data/talk_ai_provider") askAgain("/get/data/talk_ai_voice");
        // The microphone is Talk AI's while it talks (#969, decision 9): turning recognition on
        // then is refused, and the switch goes back. Say why where the user pressed it.
        if (status === 409 && errorCodeOf(result) === "talk_microphone_in_use") {
            showNotification_Warning(t("talk_ai.errors.talk_microphone_in_use"), { category_id: "talk_microphone_in_use" });
        }
        // A refused audition says why on its card; a failed stop or poll leaves it as it is.
        if (status !== 200 && endpoint.includes("gpu_check")) {
            if (endpoint === "/run/start_gpu_check") failGpuCheck(fieldOf(result, "error_code"));
            return;
        }
        if (status !== 200 && endpoint.includes("voice_audition")) {
            if (endpoint === "/run/start_voice_audition") failAudition(fieldOf(result, "error_code"));
            return;
        }
        if (status !== 200 && endpoint.includes("realtime_asr")) {
            updateRealtimeError(errorCodeOf(result) || "realtime_request_failed");
            return;
        }
        if (status !== 200 && endpoint.includes("direct_voice")) {
            updateDirectError(errorCodeOf(result) || "source_bridge_request_failed", endpoint, status);
            if ([404, 423, 500].includes(status) && endpoint !== "/get/data/direct_voice_state") voiceRead("/get/data/direct_voice_state");
            return;
        }
        if (status !== 200 && (endpoint.includes("/voice_") || STOP_ACTIONS.includes(endpoint))) {
            const code = errorCodeOf(result) || "voice_request_failed";
            updateVoiceError(code);
            // Stop and mute are pressed from the top bar or a hotkey, away from the settings
            // page that shows the error above: say it where the user is. After the engine
            // stops, its own notice already says so.
            if (endpoint === "/run/stop_voice") stopVoiceFailed();
            if (STOP_ACTIONS.includes(endpoint) && !(code === "backend_unavailable" && !sessionRegistry.backend_subprocess)) {
                const page = t(endpoint === "/run/stop_voice" ? "main_page.tts" : "voice_ui.mute_row");
                showNotification_Error(voiceErrorText(code, page, t, key => i18n.exists(key)), { category_id: `voice_action:${endpoint}` });
            }
            return;
        }

        if (endpoint === "/run/initialization_complete") {
            applyStart(result);
            return;
        }

        // config.json could not be read: the app runs on defaults and the old
        // file was kept beside it.
        if (status === 200 && endpoint === "/run/audio_device_switched") {
            if (isAudioDeviceSwitch(result)) {
                const sameName = result.old_device.name === result.new_device.name;
                const label = (device: SwitchedDevice) => sameName && device.id ? `${device.name} (${device.id})` : device.name;
                showNotification_Warning(t(`common_warning.audio_device_switched.${result.source}`, {
                    old: label(result.old_device), new: label(result.new_device),
                }), { category_id: `audio_device_switched.${result.source}` });
            }
            return;
        }
        if (status === 200 && endpoint === "/run/translation_compute_device_fallback") {
            // Translation is on, on the CPU: the chosen device could not start the model.
            showNotification_Warning(t("common_warning.translation_device_fallback", { device: String(fieldOf(result, "requested") ?? "") }),
                { category_id: "translation_device_fallback" });
            return;
        }
        if (endpoint === "/run/config_save_failed") {
            // Failed writes retry; failed loads preserve the original until restart.
            const failure = fieldOf(result, "reason");
            const reason = typeof failure === "string" && CONFIG_SAVE_FAILURES.includes(failure) ? failure : "write_failed";
            showNotification_Error(t(`common_error.config_save_failed.${reason}`, { file: fieldOf(result, "path") ?? "" }),
                { hide_duration: null, category_id: "config_save_failed" });
            return;
        }
        if (endpoint === "/run/config_save_recovered") {
            dismissNotification("config_save_failed");
            showNotification_Success(t("common_error.config_save_failed.recovered"), { category_id: "config_save_recovered" });
            return;
        }
        if (endpoint === "/run/config_file_unreadable") {
            showNotification_Warning(t("common_warning.config_file_unreadable", { file: fieldOf(result, "backup") ?? "" }),
                { hide_duration: null, category_id: "config_file_unreadable" });
            return;
        }

        if (status !== 200) receiveLanguageMutation(parsed_data, readAgain);

        switch (status) {
            case 200:
                if (endpoint in routes) {
                    // An answer the UI checks (logics/ipc/codecs) is applied only in its shape:
                    // one of another shape leaves what the UI had, and says only where it differs.
                    const answer = decodeAnswer(endpoint, result);
                    if (!answer.ok) {
                        console.error("An answer of another shape was not applied", endpoint, answer.error);
                        // What waits for this answer takes it as a failed one: a value held
                        // pending, and a language write, let go of the request and read again.
                        const failed = { ...parsed_data, status: 500 };
                        pendingRequestRecovery.receive(failed, readAgain);
                        receiveLanguageMutation(failed, readAgain);
                        break;
                    }
                    routes[endpoint](answer.value);
                    // The top bar's stop (#937): its answer, the voice status above, also says the
                    // core has stopped, which the button shows.
                    if (endpoint === "/run/stop_voice") stopVoiceAnswered();
                } else {
                    handleInvalidEndpoint(parsed_data);
                }
                receiveLanguageMutation(parsed_data, readAgain);
                break;

            case 400: {
                // The error is in result (docs/spec/cross-cutting.md); a 400 without one stops here, as reading it did.
                if (result === null || result === undefined) throw new TypeError("A 400 answer carries its error in result");
                const code = fieldOf(result, "error_code"), text = fieldOf(result, "message");
                errorHandling_Backend({
                    error_code: typeof code === "string" ? code : undefined,
                    message: typeof text === "string" ? text : undefined,
                    data: fieldOf(result, "data"),
                    endpoint: parsed_data.endpoint,
                    result: parsed_data.result,
                    errorPolicy,
                });
                break;
            }

            case 348:
                break;

            case 403:
                // The backend refused a request relayed for the VR panel (vrPanelWire.ts lists what
                // is relayed; the backend keeps the same list). The pending value was restored above.
                console.warn("The backend refused a request relayed for the VR panel", endpoint);
                break;

            case 404:
            case 423:
                // Language mutations already publish their own failure notice.
                if (!isLanguageMutation(endpoint)) showNotification_Error(t(`common_error.request_${status}`),
                    { category_id: `request_${status}` });
                console.error("Sidecar request rejected", parsed_data);
                break;

            case 500:
                console.error("Unexpected sidecar error", parsed_data);
                showNotification_Error(t("common_error.unexpected_error", { code: parsed_data.endpoint }), { hide_duration: null });
                break;

            default:
                console.log("Received data status does not match.", parsed_data);
        }
    };

    const backendStopped = () => {
        pendingRequestRecovery.stop();
        failSentMessageLog();
        resetLanguageMutations();
        stopDomains(getDefaultStore());
    };
    return { receiveRoutes, backendStopped, applyStart };
};

// The main window's (#1325): it owns the core's run, so it handles every line, asks again what a
// line calls for, and keeps the polls the domains need while they are busy (the voice once its
// settings came, a speech server that runs, a download under way, a caption session), for as long
// as the routes are drawn. The settings window does none of this: it shows what the core sends
// (settingsView.ts).
export const useReceiveRoutes = () => {
    useEffect(() => startDomainPolls(getDefaultStore(), () => sessionRegistry.backend_stopped === true), []);
    const { receiveRoutes, backendStopped } = useLineHandling({ view: false });
    return { receiveRoutes, backendStopped };
};



