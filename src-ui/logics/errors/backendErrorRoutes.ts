import type { ErrorPolicy } from "../common/inFlightRequests.ts";
import type { CloudTranscriptionBase } from "../configs/cloudTranscription.ts";
import type { ToggledSwitchId } from "../catalog/index.ts";
import type { RecognitionFix } from "../transcription/recognitionFix.ts";
import { keyWords, noticeWords, unexpectedWords } from "./errorText.ts";
import type { Translate, WordValues, Words } from "./errorText.ts";

// Where an error the core reports on a 400 line goes (#1328), code by code: what the UI says and
// how, the value it puts back, what it reads again and where it leads the user to fix it. The plan
// is data; _useBackendErrorHandling.ts carries it out. The words come from errorText.ts.
//
// Who says it is not the code's to decide but the request's (sayerOf below):
//  - a request whose caller says its refusal, under its field or not at all (errorPolicy "inline"
//    or "silent", requestCommand in ipcClient.ts), gets no notice;
//  - every other line gets the plan's notice: the answer to a request that leaves its refusal to
//    the notice ("notify"), the answer to a command sent without waiting for it (sendCommand), and
//    an error the core sends with no request at all. The core sends those on /run/error_* and the
//    other /run/ endpoints of its notifications (docs/spec/reference/ipc-endpoints.md), and on the
//    /set/ endpoint of a saved setting it repaired at start-up or of a switch that stopped.
// What the plan puts back, reads again or opens is done whoever says the error: the screen has to
// show what the core kept either way.

export interface BackendErrorReport {
    error_code: string | undefined;
    // The core's English message, for the log. A notice says it only for a code the locale has no
    // words for (errorText.ts, noticeWords).
    message: string | undefined;
    // The value the refused request leaves in place, or what the error is about
    // (docs/spec/cross-cutting.md).
    data: unknown;
    endpoint: string;
    // The whole answer.
    result: unknown;
    // The error policy of the waiting request the line answered (inFlightRequests.ts), or none for a
    // line that answered no waiting request.
    errorPolicy?: ErrorPolicy | null;
}

// Who says an error: the caller of the request, or the notice.
export type ErrorSayer = "caller" | "notice";
export const sayerOf = (errorPolicy: ErrorPolicy | null | undefined): ErrorSayer =>
    errorPolicy === "inline" || errorPolicy === "silent" ? "caller" : "notice";

export type NoticeLevel = "error" | "warning";

export interface PlannedNotice {
    level: NoticeLevel;
    words: Words;
    // Said when the notice is drawn, in the language of that moment, not when it comes: the repairs
    // of saved settings come at start-up, before the saved language applies.
    live: boolean;
    // The notice's kind (two of a kind do not stack), and `hide_duration: null` for one that stays
    // until it is closed (store.ts NotificationOptions).
    options: { category_id: string | undefined; hide_duration?: null };
    // Written to the log as the notice is said: a code with no route of its own, and the details the
    // notice does not show. A caller that says the refusal has the code as its own (#1328).
    log?: string;
}

// A value the screen shows that a refusal puts back to what the core kept. The names are those of
// the hooks' update functions without "update".
export type ShownValue =
    | "MicThresholdCheckStatus" | "SpeakerThresholdCheckStatus"
    | "TranslationStatus" | "TranscriptionSendStatus" | "TranscriptionReceiveStatus"
    | "OcrSourceLanguage" | "OcrCaptureStatus"
    | "SelectedCTranslate2WeightType"
    | "IsSoftwareUpdating"
    | "MicRecordTimeout" | "MicPhraseTimeout" | "MicMaxWords" | "SpeakerRecordTimeout" | "SpeakerPhraseTimeout" | "SpeakerMaxWords"
    | "RvcBlockMs" | "OscIpAddress" | "OscPort"
    | "DeepLAuthKey" | "GoogleCloudAuthKey" | "PapagoClientID" | "PapagoAuthKey" | "PlamoAuthKey" | "GeminiAuthKey"
    | "OpenAIAuthKey" | "GroqAuthKey" | "OpenRouterAuthKey" | "OpenAICompatibleAuthKey"
    | "SelectedPlamoModel" | "SelectedGeminiModel" | "SelectedOpenAIModel" | "SelectedGroqModel" | "SelectedOpenRouterModel"
    | "SelectedLMStudioModel" | "SelectedOpenAICompatibleModel" | "SelectedOllamaModel"
    | "IsLMStudioConnected" | "IsOllamaConnected"
    | "LMStudioURL" | "OllamaURL" | "OpenAICompatibleURL" | "CustomWhisperURL"
    | "WebsocketHost" | "WebsocketPort" | "WebsocketTls" | "EnableWebsocket"
    | "EnableObsBrowserSource" | "ObsBrowserSourcePort" | "ObsBrowserSourceMaxMessages" | "ObsBrowserSourceDisplayDuration"
    | "ObsBrowserSourceFadeoutDuration" | "ObsBrowserSourceFontSize" | "ObsBrowserSourceFontColor"
    | "ObsBrowserSourceFontOutlineThickness" | "ObsBrowserSourceFontOutlineColor"
    | "EnableVrcMicMuteSync";

export type Restore =
    | { shown: ShownValue; value: unknown }
    // A main switch, by the catalog's id (#1580).
    | { switch: ToggledSwitchId; value: unknown }
    // A cloud speech recognition engine's key or model: the endpoint names the engine.
    | { engine: CloudTranscriptionBase; field: "AuthKey" | "Model"; value: unknown };

// Where the UI leads the user to fix the error.
export type Fix =
    // The review that fetches the translation model, in the main window. It says what is missing.
    | { kind: "translation_setup" }
    // The speech recognition engine's choice ("choose") or its settings ("settings"), for the switch that asked.
    | { kind: "transcription_consent"; endpoint: string; mode: "choose" | "settings" }
    // The fix the main screen offers where the recognition switch is (#1225). It says what is missing.
    | { kind: "recognition_fix"; fix: RecognitionFix }
    // The chat reading models' section, whose review asks before downloading. It says what is missing.
    | { kind: "ocr_setup" }
    // Share again the window the desktop remembers, then turn chat reading on once more. The main
    // window does it; the notice is said only if the window cannot be shared again.
    | { kind: "ocr_shared_window" };

export interface ErrorPlan {
    // Said unless the request's caller says the error (sayerOf).
    notice: PlannedNotice | null;
    restore: Restore | null;
    // Read again by the main window; the settings window hears the answers it gets (#1325).
    reads: readonly string[];
    fix: Fix | null;
    // The details for the log, never shown on screen, written whoever says the error.
    log: string | null;
}

// What the plans read from the rest of the UI. The hook gives them, so the plans stay pure.
export interface PlanContext {
    // The limits the threshold notices name, and the colour the colour notices give as an example (ui_configs.ts).
    limits: {
        readonly mic_threshold_min: unknown; readonly mic_threshold_max: unknown;
        readonly speaker_threshold_min: unknown; readonly speaker_threshold_max: unknown;
        readonly brand_color_hex: unknown;
    };
    // The cloud speech recognition engine an endpoint's name points to (cloudTranscription.ts).
    cloudTranscriptionBase(key: string | undefined): CloudTranscriptionBase | undefined;
    // A translation model's or engine's name as the screen says it (translatorLabel.ts).
    translatorName(weight: unknown, engine: unknown, t: Translate): unknown;
    // Chat reading's words where the desktop's window sharing has its own, read when the notice is
    // said, and whether a code makes the main window share the remembered window again (useOcrSharedWindow.ts).
    ocrStartErrorKey(code: string): string | null | undefined;
    ocrShouldRestoreSharedWindow(code: string): boolean;
    // The fix the main screen offers for a recognition switch that is not ready (recognitionFix.ts).
    recognitionFixOf(endpoint: string, details: unknown): RecognitionFix | null;
    // The main switch an endpoint turns on (catalog/features.ts, switchOfToggleEndpoint), if it is one.
    switchTurnedOnBy(endpoint: string): ToggledSwitchId | null;
}

const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> => typeof value === "object" && value !== null;
// A field of a value the core sent, read as `value?.[name]` reads it.
const fieldOf = (value: unknown, name: string): unknown => isRecord(value) ? value[name] : undefined;

const MESSAGE_OUTPUTS = ["osc", "overlay_small", "overlay_large", "clipboard", "ui", "websocket", "logger", "history", "tts"];
// The settings the window itself sets: a refused value of theirs is not read again.
const UI_OWNED_SETTINGS = new Set(["main_window_geometry", "settings_window_geometry", "message_box_ratio"]);
// The WebSocket server and the OBS source: a failed change may have turned either off.
const SERVER_READS = ["/get/data/websocket_server", "/get/data/obs_browser_source"];

// The field a refused API key or translation model goes back to, by the code that refused it. The
// codes are also the cases of planBackendError that read this table, so a case without a field does
// not type-check.
const REFUSED_FIELDS = {
    AUTH_DEEPL_LENGTH: "DeepLAuthKey",
    AUTH_DEEPL_FAILED: "DeepLAuthKey",
    AUTH_GOOGLE_CLOUD_INVALID: "GoogleCloudAuthKey",
    AUTH_GOOGLE_CLOUD_FAILED: "GoogleCloudAuthKey",
    AUTH_PLAMO_LENGTH: "PlamoAuthKey",
    AUTH_PLAMO_FAILED: "PlamoAuthKey",
    AUTH_GEMINI_LENGTH: "GeminiAuthKey",
    AUTH_GEMINI_FAILED: "GeminiAuthKey",
    AUTH_OPENAI_INVALID: "OpenAIAuthKey",
    AUTH_OPENAI_FAILED: "OpenAIAuthKey",
    AUTH_GROQ_INVALID: "GroqAuthKey",
    AUTH_GROQ_FAILED: "GroqAuthKey",
    AUTH_OPENROUTER_INVALID: "OpenRouterAuthKey",
    AUTH_OPENROUTER_FAILED: "OpenRouterAuthKey",
    AUTH_OPENAI_COMPATIBLE_INVALID: "OpenAICompatibleAuthKey",
    AUTH_OPENAI_COMPATIBLE_FAILED: "OpenAICompatibleAuthKey",
    MODEL_PLAMO_INVALID: "SelectedPlamoModel",
    MODEL_GEMINI_INVALID: "SelectedGeminiModel",
    MODEL_OPENAI_INVALID: "SelectedOpenAIModel",
    MODEL_GROQ_INVALID: "SelectedGroqModel",
    MODEL_OPENROUTER_INVALID: "SelectedOpenRouterModel",
    MODEL_LMSTUDIO_INVALID: "SelectedLMStudioModel",
    MODEL_OPENAI_COMPATIBLE_INVALID: "SelectedOpenAICompatibleModel",
    MODEL_OLLAMA_INVALID: "SelectedOllamaModel",
} as const satisfies Readonly<Record<string, ShownValue>>;

const planOf = (parts: Partial<ErrorPlan>): ErrorPlan => ({ notice: null, restore: null, reads: [], fix: null, log: null, ...parts });
const put = (shown: ShownValue, value: unknown): Restore => ({ shown, value });
const notice = (level: NoticeLevel, words: Words, category_id: string | undefined,
    { sticky = false, live = false }: { sticky?: boolean; live?: boolean } = {}): PlannedNotice =>
    ({ level, words, live, options: sticky ? { category_id, hide_duration: null } : { category_id } });

export const planBackendError = (report: BackendErrorReport, context: PlanContext): ErrorPlan => {
    const { error_code: code, message, data, endpoint, result } = report;
    // The notice most codes have: their words (errorText.ts), named by the code.
    const said = (level: NoticeLevel = "error", values?: WordValues, options?: { sticky?: boolean; live?: boolean }) =>
        notice(level, noticeWords(code, message, values), code, options);
    // A saved address the core repaired at start-up can come before the saved language applies.
    const saidLive = () => said("error", undefined, { live: true });
    // The setting a setting's own write names, to read again; not one the window itself keeps.
    const settingReads = (): string[] => {
        const name = endpoint.match(/^\/set\/data\/(\w+)$/)?.[1];
        return name && !UI_OWNED_SETTINGS.has(name) ? [`/get/data/${name}`] : [];
    };
    // A change to OBS, its port or the WebSocket host that comes with it: `data` belongs to the
    // endpoint that asked, never to a setting inferred from the code of the cause. A failed restart
    // may have turned a server off, so both are read again rather than guessed.
    const obsLifecycle = (): ErrorPlan => {
        const restore = endpoint === "/set/data/websocket_host" ? put("WebsocketHost", data)
            : endpoint === "/set/data/obs_browser_source_port" ? put("ObsBrowserSourcePort", data)
            : endpoint === "/set/enable/obs_browser_source" || endpoint === "/set/disable/obs_browser_source" ? put("EnableObsBrowserSource", data)
            : null;
        return planOf({ restore, reads: SERVER_READS, notice: said() });
    };
    const reasonOf = (): string => {
        const named = fieldOf(fieldOf(result, "details"), "reason");
        return typeof named === "string" ? named : "";
    };

    switch (code) {
        case "OVERLAY_RUNTIME_FAILED":
            return planOf({ notice: said(), reads: ["/get/data/overlay_small_log", "/get/data/overlay_large_log", "/get/data/overlay_vr_panel"] });
        case "OVERLAY_VR_PANEL_UNSUPPORTED":
            // Nothing was started or stopped; only the switch has to show what is saved.
            return planOf({ notice: said(), reads: ["/get/data/overlay_vr_panel"] });
        case "STEAMVR_AUTO_LAUNCH_UNAVAILABLE":
            // SteamVR stopped before the change reached it: the switch reads SteamVR again and
            // says why it cannot be pressed (#1384).
            return planOf({ notice: said("warning"), reads: ["/get/data/steamvr_auto_launch"] });
        case "STEAMVR_AUTO_LAUNCH_FAILED":
            // SteamVR refused the change: the switch shows what SteamVR holds now.
            return planOf({ notice: said(), reads: ["/get/data/steamvr_auto_launch"] });
        case "OVERLAY_FONT_NOT_FOUND":
            // The saved font stays; the list shows it again.
            return planOf({ notice: said("warning"), reads: ["/get/data/overlay_font_family"] });
        case "MESSAGE_OUTPUT_FAILED": {
            // A push: one output failed and the others went on. Each output has its own notice.
            const requested = fieldOf(data, "output");
            const output = typeof requested === "string" && MESSAGE_OUTPUTS.includes(requested) ? requested : "unknown";
            return planOf({ notice: notice("warning", noticeWords(code, message, t => ({ output: t(`message_outputs.${output}`) })), `${code}.${output}`) });
        }

        // No device to measure (a push on /run/error_device): the meter's check stops.
        case "DEVICE_NO_MIC":
            return planOf({ restore: put("MicThresholdCheckStatus", false), notice: said() });
        case "DEVICE_NO_SPEAKER":
            return planOf({ restore: put("SpeakerThresholdCheckStatus", false), notice: said() });

        // Translation. The GPU memory notices are pushes on /run/error_translation_*; the switch is
        // the core's to report (/run/enable_translation).
        case "TRANSLATION_ENGINE_LIMIT":
        case "TRANSLATION_VRAM_CHAT":
        case "TRANSLATION_VRAM_MIC":
        case "TRANSLATION_VRAM_SPEAKER":
        case "TRANSLATION_VRAM_ENABLE":
            return planOf({ notice: said() });
        case "TRANSLATION_MODEL_MISSING":
            // The user pressed the switch: the review that fetches the model opens where they are
            // (the main window, as the mic's engine choice does). Any other request says what is missing.
            return endpoint === "/set/enable/translation"
                ? planOf({ restore: put("TranslationStatus", data), fix: { kind: "translation_setup" } })
                : planOf({ restore: put("TranslationStatus", data), notice: said() });
        case "TRANSLATION_DISABLED_VRAM":
        case "TRANSLATION_MODEL_LOAD_FAILED":
            return planOf({ restore: put("TranslationStatus", data), notice: said() });
        case "TRANSLATION_LANGUAGE_UNSUPPORTED": {
            // The core already sent the reset language selection; this only explains why it changed.
            const languages = fieldOf(data, "languages") ?? [];
            return planOf({ notice: said("warning", t => ({
                model: context.translatorName(fieldOf(data, "weight_type"), fieldOf(data, "engine"), t),
                languages: Array.isArray(languages) ? languages.join(", ") : "",
            }), { sticky: true }) });
        }

        // Speech recognition.
        case "TRANSCRIPTION_ENGINE_NOT_SELECTED":
        case "TRANSCRIPTION_ENGINE_UNAVAILABLE": {
            // The switch whose enable was refused stays off.
            const refused = context.switchTurnedOnBy(endpoint);
            const restore: Restore | null = refused ? { switch: refused, value: false } : null;
            // No engine chosen: the choice says it. An engine that could not start: its settings
            // open and the notice says why.
            const mode = code === "TRANSCRIPTION_ENGINE_NOT_SELECTED" ? "choose" : "settings";
            return planOf({ restore, fix: { kind: "transcription_consent", endpoint, mode }, notice: mode === "choose" ? null : said() });
        }
        // Linux, and Windows with the local engine: the Mic/Speaker switch drives realtime ASR, which
        // is not configured or has stopped. details.reason names the next step.
        case "TRANSCRIPTION_SEND_NOT_READY":
        case "TRANSCRIPTION_RECEIVE_NOT_READY": {
            const restore = put(code === "TRANSCRIPTION_SEND_NOT_READY" ? "TranscriptionSendStatus" : "TranscriptionReceiveStatus", false);
            if (fieldOf(fieldOf(result, "details"), "reason") === "realtime_stale_start") return planOf({ restore });
            // Missing models or a language the model does not take: the main screen offers the fix
            // where the switch is, instead of a notice that names a settings page (#1225).
            const fix = context.recognitionFixOf(endpoint, fieldOf(result, "details"));
            if (fix) return planOf({ restore, fix: { kind: "recognition_fix", fix } });
            const reason = reasonOf();
            return planOf({ restore, notice: notice("error", keyWords(`realtime_toggle.${reason || "generic"}`,
                t => ({ reason, defaultValue: t("realtime_toggle.generic", { reason }) })), code) });
        }

        // Chat reading could not start, and the core turned it off (a push on /run/enable_ocr_capture,
        // or the answer to its switch or to its language). The notice says what to do next.
        case "OCR_DISABLED_ENGINE_UNAVAILABLE":
        case "OCR_DISABLED_MODEL_LOAD_FAILED":
        case "OCR_DISABLED_UNSUPPORTED_LANGUAGE":
        case "OCR_DISABLED_MODEL_MISSING":
        case "OCR_DISABLED_WINDOW_NOT_FOUND":
        case "OCR_DISABLED_CAPTURE_UNAVAILABLE":
        case "OCR_DISABLED_UNKNOWN": {
            const language = endpoint === "/set/data/ocr_source_language";
            const restore = put(language ? "OcrSourceLanguage" : "OcrCaptureStatus", data);
            // The user pressed the switch: say what is missing where they are and lead to the models
            // section. A language change made in the OCR settings already shows that section, so a
            // notice is enough there. The core tells why the switch could not start on
            // /run/enable_ocr_capture, and only the switch (/set/enable/ocr_capture) starts it.
            if (code === "OCR_DISABLED_MODEL_MISSING" && (endpoint === "/run/enable_ocr_capture" || endpoint === "/set/enable/ocr_capture")) {
                return planOf({ restore, fix: { kind: "ocr_setup" } });
            }
            // On a Wayland desktop the window may exist and still not be found by name: that
            // notice says how to share it. The words are found when the notice is said.
            const words: Words = (t, exists) => {
                const shared = context.ocrStartErrorKey(code);
                return (shared ? keyWords(shared, () => ({ defaultValue: message })) : noticeWords(code, message, () => ({ defaultValue: message })))(t, exists);
            };
            const ocrNotice = notice("error", words, code);
            // The user turned chat reading on and a window was shared before: share the window the
            // desktop remembers, then turn chat reading on once more. A second failure is reported.
            if (!language && context.ocrShouldRestoreSharedWindow(code)) return planOf({ restore, fix: { kind: "ocr_shared_window" }, notice: ocrNotice });
            return planOf({ restore, notice: ocrNotice });
        }

        // Model weights and their licenses.
        case "WEIGHT_CTRANSLATE2_LICENSE_CONSENT_REQUIRED":
            // Normally unreachable: Config -> Translation asks before sending. The selection the core
            // refused goes back to the one it kept (#1651).
            return planOf({
                restore: endpoint === "/set/data/selected_ctranslate2_weight_type" ? put("SelectedCTranslate2WeightType", fieldOf(data, "selected")) : null,
                notice: said("warning", t => ({ weight_type: context.translatorName(fieldOf(data, "weight_type"), null, t) })),
            });
        case "WEIGHT_CTRANSLATE2_NON_COMMERCIAL_NOTICE":
            // A push at start-up (/run/ctranslate2_license_notice), once.
            return planOf({ notice: said("warning", t => ({
                weight_type: context.translatorName(fieldOf(data, "weight_type"), null, t), license: fieldOf(data, "license"),
            }), { sticky: true }) });
        case "WEIGHT_CTRANSLATE2_RETIRED": {
            // A push at start-up (/run/translation_model_retired): the core already loaded the default,
            // and the selection the UI reads is the default.
            const name = (weight: unknown, t: Translate) => context.translatorName(typeof weight === "string" ? weight : "", null, t);
            return planOf({ notice: said("warning", t => ({ weight_type: name(fieldOf(data, "weight_type"), t), selected: name(fieldOf(data, "selected"), t) }),
                { sticky: true, live: true }) });
        }

        // The installer could not start: the updating screen goes, instead of waiting on.
        case "UPDATE_SOFTWARE_DOWNLOAD":
        case "UPDATE_SOFTWARE_VERIFY":
            return planOf({ restore: put("IsSoftwareUpdating", false), notice: said() });

        // Values a setting refused.
        case "VALIDATION_MIC_THRESHOLD":
            return planOf({ notice: said("error", () => ({ min: context.limits.mic_threshold_min, max: context.limits.mic_threshold_max })) });
        case "VALIDATION_SPEAKER_THRESHOLD":
            return planOf({ notice: said("error", () => ({ min: context.limits.speaker_threshold_min, max: context.limits.speaker_threshold_max })) });
        case "VALIDATION_MIC_RECORD_TIMEOUT":
            return planOf({ restore: put("MicRecordTimeout", data),
                notice: said("error", t => ({ mic_phrase_timeout_label: t("config_page.transcription.mic_phrase_timeout.label") })) });
        case "VALIDATION_MIC_PHRASE_TIMEOUT":
            return planOf({ restore: put("MicPhraseTimeout", data),
                notice: said("error", t => ({ mic_record_timeout_label: t("config_page.transcription.mic_record_timeout.label") })) });
        case "VALIDATION_MIC_MAX_PHRASES":
            return planOf({ restore: put("MicMaxWords", data), notice: said() });
        case "VALIDATION_SPEAKER_RECORD_TIMEOUT":
            return planOf({ restore: put("SpeakerRecordTimeout", data),
                notice: said("error", t => ({ speaker_phrase_timeout_label: t("config_page.transcription.speaker_phrase_timeout.label") })) });
        case "VALIDATION_SPEAKER_PHRASE_TIMEOUT":
            return planOf({ restore: put("SpeakerPhraseTimeout", data),
                notice: said("error", t => ({ speaker_record_timeout_label: t("config_page.transcription.speaker_record_timeout.label") })) });
        case "VALIDATION_SPEAKER_MAX_PHRASES":
            return planOf({ restore: put("SpeakerMaxWords", data), notice: said() });
        case "VALIDATION_RVC_BLOCK_MS":
            return planOf({ restore: put("RvcBlockMs", data), notice: said() });
        case "VALIDATION_INVALID_IP":
        case "VALIDATION_CANNOT_SET_IP":
            return planOf({
                restore: endpoint === "/set/data/websocket_host" ? put("WebsocketHost", data)
                    : endpoint === "/set/data/osc_ip_address" ? put("OscIpAddress", data) : null,
                notice: said(),
            });
        // A setting the config refused. The core kept the saved value (its `data`), and the screen
        // reads it again. Window geometry and the message box ratio come from the window itself and are
        // not re-applied.
        case "VALIDATION_CONFIG_VALUE_INVALID":
            return planOf({ reads: settingReads(), notice: said() });
        // A change made against a value that is no longer saved (AR-07 in docs/spec/atomicity.md):
        // the core kept what another window or request saved, so the screen reads it again.
        case "VALIDATION_CONFIG_VALUE_CHANGED":
            return planOf({ reads: settingReads(), notice: said("warning") });
        case "VALIDATION_OSC_PORT_INVALID":
            return planOf({ restore: put("OscPort", data), notice: said() });

        // API keys, and the models a translation engine refused: the field the code names goes back
        // (REFUSED_FIELDS).
        case "AUTH_DEEPL_LENGTH":
        case "AUTH_DEEPL_FAILED":
        case "AUTH_GOOGLE_CLOUD_INVALID":
        case "AUTH_GOOGLE_CLOUD_FAILED":
        case "AUTH_PLAMO_LENGTH":
        case "AUTH_PLAMO_FAILED":
        case "AUTH_GEMINI_LENGTH":
        case "AUTH_GEMINI_FAILED":
        case "AUTH_OPENAI_INVALID":
        case "AUTH_OPENAI_FAILED":
        case "AUTH_GROQ_INVALID":
        case "AUTH_GROQ_FAILED":
        case "AUTH_OPENROUTER_INVALID":
        case "AUTH_OPENROUTER_FAILED":
        case "AUTH_OPENAI_COMPATIBLE_INVALID":
        case "AUTH_OPENAI_COMPATIBLE_FAILED":
        case "MODEL_PLAMO_INVALID":
        case "MODEL_GEMINI_INVALID":
        case "MODEL_OPENAI_INVALID":
        case "MODEL_GROQ_INVALID":
        case "MODEL_OPENROUTER_INVALID":
        case "MODEL_LMSTUDIO_INVALID":
        case "MODEL_OPENAI_COMPATIBLE_INVALID":
        case "MODEL_OLLAMA_INVALID":
            return planOf({ restore: put(REFUSED_FIELDS[code], data), notice: said() });
        case "AUTH_PAPAGO_INVALID":
        case "AUTH_PAPAGO_FAILED":
            // The Client ID and the secret share the codes; the endpoint says which field goes back.
            return planOf({ restore: endpoint === "/set/data/papago_client_id" ? put("PapagoClientID", data ?? "") : put("PapagoAuthKey", data), notice: said() });
        // Cloud speech recognition: the endpoint names the engine, e.g.
        // /set/data/groq_whisper_auth_key -> GroqWhisper. A key the core no longer holds comes back empty.
        case "TRANSCRIPTION_API_AUTH_FAILED": {
            const engine = context.cloudTranscriptionBase(endpoint.match(/^\/set\/data\/(\w+?)_auth_key(?:_and_url)?$/)?.[1]);
            return planOf({ restore: engine ? { engine, field: "AuthKey", value: data ?? "" } : null, notice: said() });
        }
        case "MODEL_TRANSCRIPTION_INVALID": {
            const engine = context.cloudTranscriptionBase(endpoint.match(/^\/set\/data\/selected_(\w+?)_model$/)?.[1]);
            return planOf({ restore: engine ? { engine, field: "Model", value: data } : null, notice: said() });
        }

        // Connections and the addresses of the servers. The URL codes also come at start-up, when
        // the core repaired a saved address (on its /set/data/ endpoint, with no request).
        case "CONNECTION_LMSTUDIO_FAILED":
            return planOf({ restore: put("IsLMStudioConnected", data), notice: said() });
        case "CONNECTION_OLLAMA_FAILED":
            return planOf({ restore: put("IsOllamaConnected", data), notice: said() });
        case "CONNECTION_LMSTUDIO_URL_INVALID":
            return planOf({ restore: put("LMStudioURL", data), notice: saidLive() });
        case "CONNECTION_OLLAMA_URL_INVALID":
            return planOf({ restore: put("OllamaURL", data), notice: saidLive() });
        case "CONNECTION_OPENAI_COMPATIBLE_URL_INVALID":
            return planOf({ restore: put("OpenAICompatibleURL", data), notice: saidLive() });
        case "CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID":
            return planOf({ restore: put("CustomWhisperURL", data ?? ""), notice: saidLive() });
        case "CREDENTIAL_REENTRY_REQUIRED":
            if (endpoint === "/set/data/openai_compatible_url") return planOf({ restore: put("OpenAICompatibleURL", data), notice: saidLive() });
            if (endpoint === "/set/data/custom_whisper_url") return planOf({ restore: put("CustomWhisperURL", data), notice: saidLive() });
            // The URL's words do not fit: a new Client ID needs the secret again.
            if (endpoint === "/set/data/papago_client_id") {
                return planOf({ restore: put("PapagoClientID", data), notice: notice("error", keyWords("config_page.translation.papago_client_id.reentry_required"), code) });
            }
            return planOf({ notice: saidLive() });

        // The WebSocket server. A failed change that cannot come back on the old address either
        // turns the server and the OBS source off, so both are read again.
        case "WEBSOCKET_HOST_INVALID":
        case "WEBSOCKET_PORT_UNAVAILABLE":
        case "WEBSOCKET_PORT_INVALID":
            return planOf({ restore: put(code === "WEBSOCKET_HOST_INVALID" ? "WebsocketHost" : "WebsocketPort", data), reads: SERVER_READS, notice: said() });
        case "WEBSOCKET_SERVER_UNAVAILABLE":
            if (endpoint === "/set/enable/obs_browser_source") return obsLifecycle();
            // The servers could not restart with the new certificate and went back to the old one.
            if (endpoint === "/set/data/websocket_tls") return planOf({ restore: put("WebsocketTls", data), reads: SERVER_READS, notice: said() });
            return planOf({ restore: put("EnableWebsocket", data), notice: said() });
        // Beyond this PC only over TLS. From the host field, the certificate fields, or at start-up,
        // when a saved LAN host without a usable certificate went back to 127.0.0.1.
        case "WEBSOCKET_HOST_NEEDS_TLS":
            return planOf({ restore: put(endpoint === "/set/data/websocket_tls" ? "WebsocketTls" : "WebsocketHost", data), notice: said() });
        case "WEBSOCKET_HOST_RESET_WITHOUT_TLS":
            return planOf({ restore: put("WebsocketHost", data), notice: said("warning", undefined, { sticky: true }) });
        case "WEBSOCKET_TLS_INVALID":
            return planOf({ restore: put("WebsocketTls", data), notice: said() });

        // The OBS browser source.
        case "OBS_BROWSER_SOURCE_HOST_UNAVAILABLE":
        case "OBS_BROWSER_SOURCE_PORT_INVALID":
        case "OBS_BROWSER_SOURCE_PORT_UNAVAILABLE":
        case "OBS_BROWSER_SOURCE_SERVER_UNAVAILABLE":
            return obsLifecycle();
        case "OBS_BROWSER_SOURCE_MAX_MESSAGES_INVALID":
            return planOf({ restore: put("ObsBrowserSourceMaxMessages", data), notice: said() });
        case "OBS_BROWSER_SOURCE_DISPLAY_DURATION_INVALID":
            return planOf({ restore: put("ObsBrowserSourceDisplayDuration", data), notice: said() });
        case "OBS_BROWSER_SOURCE_FADEOUT_DURATION_INVALID":
            return planOf({ restore: put("ObsBrowserSourceFadeoutDuration", data), notice: said() });
        case "OBS_BROWSER_SOURCE_FONT_SIZE_INVALID":
            return planOf({ restore: put("ObsBrowserSourceFontSize", data), notice: said() });
        case "OBS_BROWSER_SOURCE_FONT_COLOR_INVALID":
            return planOf({ restore: put("ObsBrowserSourceFontColor", data), notice: said("error", () => ({ brand_color_hex: context.limits.brand_color_hex })) });
        case "OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS_INVALID":
            return planOf({ restore: put("ObsBrowserSourceFontOutlineThickness", data), notice: said() });
        case "OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR_INVALID":
            return planOf({ restore: put("ObsBrowserSourceFontOutlineColor", data), notice: said("error", () => ({ brand_color_hex: context.limits.brand_color_hex })) });

        // The VAD runs on the speech.cpp server of speech recognition. A switch refused while that
        // server is not set up keeps its saved value, read again; a recording that cannot use it
        // cuts by volume (a push on /run/vad_unavailable). details.reason names the next step when
        // there is one.
        case "VAD_UNAVAILABLE": {
            const refused = endpoint === "/set/enable/mic_vad_filter" || endpoint === "/set/enable/speaker_vad_filter";
            const reason = reasonOf();
            const words: Words = (t, exists) => {
                const next = reason && exists(`realtime_toggle.${reason}`) ? t(`realtime_toggle.${reason}`) : "";
                const text = refused ? noticeWords(code, message)(t, exists) : t(`backend_errors.${code}`, { context: "recording" });
                return next ? `${text} ${next}` : text;
            };
            return planOf({ reads: refused ? [endpoint.replace("/set/enable/", "/get/data/")] : [], notice: notice("warning", words, code) });
        }

        case "VRC_MIC_MUTE_SYNC_OSC_DISABLED":
            return planOf({ restore: put("EnableVrcMicMuteSync", data), notice: said() });

        // The API keys' store could not be read or written (a push on /run/secret_store_failed). The
        // keys work for this run. A key that did not move to the OS store still works where it was;
        // a store that is locked or not running needs the user's keyring, which the app does not open.
        case "SECRET_STORE_FAILED": {
            const reason = fieldOf(data, "reason");
            const situation = fieldOf(data, "operation") === "migrate" ? "moving"
                : reason === "unavailable" || reason === "locked" ? "os_store" : undefined;
            const key = `backend_errors.${code}`;
            const words: Words = (t, exists) =>
                situation && exists(`${key}_${situation}`) ? t(key, { context: situation }) : noticeWords(code, message)(t, exists);
            return planOf({ notice: notice("error", words, code, { sticky: true }) });
        }

        // The details go to the log. The screen says only what to do and the code, never the
        // exception's text.
        case "GENERAL_EXCEPTION":
        case "GENERAL_UNKNOWN":
            return planOf({
                log: `Error occurred at endpoint: ${endpoint}\nerror_code: ${code}\nmessage: ${message}\nresult: ${JSON.stringify(result)}`,
                notice: notice("error", unexpectedWords(code), code, { sticky: true }),
            });

        // A code the UI has no route for, or an answer with no code: the same, naming the endpoint
        // when there is no code. The log says so with the notice.
        default:
            return planOf({ notice: {
                ...notice("error", unexpectedWords(code ?? endpoint), code, { sticky: true }),
                log: `Invalid error_code or message: ${code}\nendpoint: ${endpoint}\nmessage: ${message}\nresult: ${JSON.stringify(result)}`,
            } });
    }
};
