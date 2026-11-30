import { useTranscriptionConsent } from "./transcription/useTranscriptionConsent";
import { useRecognitionFix } from "./transcription/useRecognitionFix";
import { recognitionFixOf } from "./transcription/recognitionFix";
import { useTranslationSetup } from "./translation/useTranslationSetup";
import { useOcrSetup } from "./ocr/useOcrSetup";
import { createElement } from "react";
import { translatorName } from "./main/translatorLabel";
import { useI18n } from "@useI18n";
import { sendCommand } from "./common/ipcClient.ts";
import { switchOfToggleEndpoint } from "./catalog/index.ts";
import { planBackendError, sayerOf } from "./errors/backendErrorRoutes.ts";
import type { BackendErrorReport, PlanContext, PlannedNotice, Restore, ShownValue } from "./errors/backendErrorRoutes.ts";
import type { Words } from "./errors/errorText.ts";

import {
    useNotificationStatus,
    useVolume,
    useLLMConnection,
    useIsSoftwareUpdating,
} from "@logics_common";

import {
    useMainFunction,
} from "@logics_main";

import {
    useTranscription,

    useTranslation,

    useOthers,

    useOcr,
    ocrStartErrorKey,
    ocrShouldRestoreSharedWindow,
    useOcrSharedWindow,

    useAdvancedSettings,
} from "@logics_configs";
import { ui_configs } from "./ui_configs";
import { CLOUD_TRANSCRIPTION_ENGINES } from "./configs/cloudTranscription";
import type { CloudTranscriptionBase } from "./configs/cloudTranscription";

export type { BackendErrorReport } from "./errors/backendErrorRoutes.ts";

// The value a refused request leaves in place. The 400 answer carries it in `data`, in the form
// the setting's or the switch's own answers have (docs/spec/cross-cutting.md), and it goes back
// to the setting as it came, unchecked, as the answers to the requests that succeeded do
// (useReceiveRoutes). This overload is the one place in this file that says so: the type is the
// one the update it is passed to takes.
function keptValue<T>(data: unknown): T;
function keptValue(data: unknown): unknown {
    return data;
}
// An update as a plan's restore calls it, with the value the core kept.
const kept = <T,>(update: (value: T) => void) => (value: unknown) => update(keptValue(value));

const CLOUD_TRANSCRIPTION_BASES = Object.fromEntries(CLOUD_TRANSCRIPTION_ENGINES.map(engine => [engine.key, engine.base]));
// The engine an endpoint's name points to, e.g. "groq_whisper" in /set/data/groq_whisper_auth_key.
const cloudTranscriptionBase = (key: string | undefined): CloudTranscriptionBase | undefined =>
    key === undefined ? undefined : CLOUD_TRANSCRIPTION_BASES[key];

// A notice whose words are found when it is drawn (errors/backendErrorRoutes.ts, `live`): it says
// them in the language of that moment.
const LiveWords = ({ words }: { words: Words }) => {
    const { t, i18n } = useI18n();
    return words(t, key => i18n.exists(key));
};

// What the UI does with an error the core reports on a 400 line: the plan of its code
// (errors/backendErrorRoutes.ts), carried out. The notice is said unless the request's caller says
// the error itself (its errorPolicy); what the plan puts back, reads again or opens is done either way.
//
// `view`: the settings window's (#1325). It says what its own requests met, as the main window does,
// and leaves to the main window what a refusal makes the UI do again: the reads that follow, and
// sharing the window chat reading reads again (Wayland). The main window hears the same lines.
export const _useBackendErrorHandling = ({ view = false }: { view?: boolean } = {}) => {
    const { t, i18n } = useI18n();
    const { showNotification_Error, showNotification_Warning } = useNotificationStatus();
    const readAgain: typeof sendCommand = view ? async () => true : sendCommand;
    const { updateIsSoftwareUpdating } = useIsSoftwareUpdating();

    const { updateMicThresholdCheckStatus, updateSpeakerThresholdCheckStatus } = useVolume();
    const transcription = useTranscription();
    const transcriptionConsent = useTranscriptionConsent();
    const recognitionFix = useRecognitionFix();
    const translationSetup = useTranslationSetup();
    const ocrSetup = useOcrSetup();
    const {
        updateMicRecordTimeout,
        updateMicPhraseTimeout,
        updateMicMaxWords,

        updateSpeakerRecordTimeout,
        updateSpeakerPhraseTimeout,
        updateSpeakerMaxWords,
    } = transcription;

    // The main switches by the catalog's id (#1580).
    const { switches } = useMainFunction();
    const { updateOcrSourceLanguage } = useOcr();
    const { restore: restoreSharedWindow } = useOcrSharedWindow();

    const {
        updateDeepLAuthKey,

        updateGoogleCloudAuthKey,
        updatePapagoClientID,
        updatePapagoAuthKey,

        updatePlamoAuthKey,
        updateSelectedPlamoModel,

        updateGeminiAuthKey,
        updateSelectedGeminiModel,

        updateOpenAIAuthKey,
        updateSelectedOpenAIModel,

        updateGroqAuthKey,
        updateSelectedGroqModel,

        updateOpenRouterAuthKey,
        updateSelectedOpenRouterModel,

        updateLMStudioURL,
        updateSelectedLMStudioModel,

        updateOpenAICompatibleURL,
        updateOpenAICompatibleAuthKey,
        updateSelectedOpenAICompatibleModel,

        updateOllamaURL,
        updateSelectedOllamaModel,

        updateSelectedCTranslate2WeightType,
        updateCTranslate2WeightTypeStatus,
    } = useTranslation();

    const { updateEnableVrcMicMuteSync } = useOthers();

    const {
        updateOscIpAddress,
        updateOscPort,
        updateEnableWebsocket,
        updateWebsocketHost,
        updateWebsocketPort,
        updateWebsocketTls,
        updateEnableObsBrowserSource,
        updateObsBrowserSourcePort,
        updateObsBrowserSourceMaxMessages,
        updateObsBrowserSourceDisplayDuration,
        updateObsBrowserSourceFadeoutDuration,
        updateObsBrowserSourceFontSize,
        updateObsBrowserSourceFontColor,
        updateObsBrowserSourceFontOutlineThickness,
        updateObsBrowserSourceFontOutlineColor,
        updateRvcBlockMs,
    } = useAdvancedSettings();

    const {
        updateIsOllamaConnected,
        updateIsLMStudioConnected,
    } = useLLMConnection();

    // Where each value a plan puts back is shown.
    const shown: Readonly<Record<ShownValue, (value: unknown) => void>> = {
        MicThresholdCheckStatus: kept(updateMicThresholdCheckStatus),
        SpeakerThresholdCheckStatus: kept(updateSpeakerThresholdCheckStatus),
        // The switches are read when a plan puts a value back, as each case read them before.
        TranslationStatus: value => switches.translation.update(keptValue(value)),
        TranscriptionSendStatus: value => switches.transcription_send.update(keptValue(value)),
        TranscriptionReceiveStatus: value => switches.transcription_receive.update(keptValue(value)),
        OcrSourceLanguage: kept(updateOcrSourceLanguage),
        OcrCaptureStatus: value => switches.ocr.update(keptValue(value)),
        SelectedCTranslate2WeightType: kept(updateSelectedCTranslate2WeightType),
        // Only the model the license stopped stops waiting.
        CTranslate2WeightDownloadStopped: weight => updateCTranslate2WeightTypeStatus((old_status) => old_status.data.map((item) =>
            item.id === weight ? { ...item, is_pending: false, progress: null } : item)),
        IsSoftwareUpdating: kept(updateIsSoftwareUpdating),
        MicRecordTimeout: kept(updateMicRecordTimeout),
        MicPhraseTimeout: kept(updateMicPhraseTimeout),
        MicMaxWords: kept(updateMicMaxWords),
        SpeakerRecordTimeout: kept(updateSpeakerRecordTimeout),
        SpeakerPhraseTimeout: kept(updateSpeakerPhraseTimeout),
        SpeakerMaxWords: kept(updateSpeakerMaxWords),
        RvcBlockMs: kept(updateRvcBlockMs),
        OscIpAddress: kept(updateOscIpAddress),
        OscPort: kept(updateOscPort),
        DeepLAuthKey: kept(updateDeepLAuthKey),
        GoogleCloudAuthKey: kept(updateGoogleCloudAuthKey),
        PapagoClientID: kept(updatePapagoClientID),
        PapagoAuthKey: kept(updatePapagoAuthKey),
        PlamoAuthKey: kept(updatePlamoAuthKey),
        GeminiAuthKey: kept(updateGeminiAuthKey),
        OpenAIAuthKey: kept(updateOpenAIAuthKey),
        GroqAuthKey: kept(updateGroqAuthKey),
        OpenRouterAuthKey: kept(updateOpenRouterAuthKey),
        OpenAICompatibleAuthKey: kept(updateOpenAICompatibleAuthKey),
        SelectedPlamoModel: kept(updateSelectedPlamoModel),
        SelectedGeminiModel: kept(updateSelectedGeminiModel),
        SelectedOpenAIModel: kept(updateSelectedOpenAIModel),
        SelectedGroqModel: kept(updateSelectedGroqModel),
        SelectedOpenRouterModel: kept(updateSelectedOpenRouterModel),
        SelectedLMStudioModel: kept(updateSelectedLMStudioModel),
        SelectedOpenAICompatibleModel: kept(updateSelectedOpenAICompatibleModel),
        SelectedOllamaModel: kept(updateSelectedOllamaModel),
        IsLMStudioConnected: kept(updateIsLMStudioConnected),
        IsOllamaConnected: kept(updateIsOllamaConnected),
        LMStudioURL: kept(updateLMStudioURL),
        OllamaURL: kept(updateOllamaURL),
        OpenAICompatibleURL: kept(updateOpenAICompatibleURL),
        CustomWhisperURL: kept(transcription.updateCustomWhisperURL),
        WebsocketHost: kept(updateWebsocketHost),
        WebsocketPort: kept(updateWebsocketPort),
        WebsocketTls: kept(updateWebsocketTls),
        EnableWebsocket: kept(updateEnableWebsocket),
        EnableObsBrowserSource: kept(updateEnableObsBrowserSource),
        ObsBrowserSourcePort: kept(updateObsBrowserSourcePort),
        ObsBrowserSourceMaxMessages: kept(updateObsBrowserSourceMaxMessages),
        ObsBrowserSourceDisplayDuration: kept(updateObsBrowserSourceDisplayDuration),
        ObsBrowserSourceFadeoutDuration: kept(updateObsBrowserSourceFadeoutDuration),
        ObsBrowserSourceFontSize: kept(updateObsBrowserSourceFontSize),
        ObsBrowserSourceFontColor: kept(updateObsBrowserSourceFontColor),
        ObsBrowserSourceFontOutlineThickness: kept(updateObsBrowserSourceFontOutlineThickness),
        ObsBrowserSourceFontOutlineColor: kept(updateObsBrowserSourceFontOutlineColor),
        EnableVrcMicMuteSync: kept(updateEnableVrcMicMuteSync),
    };

    const restore = (what: Restore) => {
        if ("shown" in what) shown[what.shown](what.value);
        else if ("switch" in what) switches[what.switch].update(keptValue(what.value));
        else if (what.field === "AuthKey") transcription[`update${what.engine}AuthKey`](keptValue(what.value));
        else transcription[`updateSelected${what.engine}Model`](keptValue(what.value));
    };

    // The main switch an endpoint turns on, by the catalog (#1580).
    const switchTurnedOnBy = (endpoint: string) => { const toggled = switchOfToggleEndpoint(endpoint); return toggled?.on ? toggled.feature.id : null; };
    const context: PlanContext = { limits: ui_configs, cloudTranscriptionBase, translatorName, ocrStartErrorKey, ocrShouldRestoreSharedWindow, recognitionFixOf, switchTurnedOnBy };

    const show = ({ level, words, live, options }: PlannedNotice) => {
        const text = live ? createElement(LiveWords, { words }) : words(t, key => i18n.exists(key));
        (level === "error" ? showNotification_Error : showNotification_Warning)(text, options);
    };

    const errorHandling_Backend = (report: BackendErrorReport) => {
        const plan = planBackendError(report, context);
        if (plan.log !== null) console.error(plan.log);
        if (plan.restore !== null) restore(plan.restore);
        for (const endpoint of plan.reads) void readAgain(endpoint);
        // The request's caller says the error under its field, or says nothing (#1111, #1328).
        const say = () => {
            if (plan.notice !== null && sayerOf(report.errorPolicy) === "notice") show(plan.notice);
        };
        const fix = plan.fix;
        switch (fix?.kind) {
            case undefined:
                say();
                return;
            case "translation_setup":
                translationSetup.open(true);
                break;
            case "transcription_consent":
                transcriptionConsent.open(fix.endpoint, fix.mode);
                break;
            case "recognition_fix":
                recognitionFix.open(fix.fix);
                break;
            case "ocr_setup":
                ocrSetup.show();
                break;
            case "ocr_shared_window": {
                // The main window shares it again and says what came of it (#1325).
                if (view) return;
                // The switch waits meanwhile (OcrSharedWindowController), so settle it when giving up.
                const giveUp = () => { switches.ocr.update(false); say(); };
                void Promise.resolve(restoreSharedWindow()).then(shared => shared === true ? switches.ocr.set(true) : giveUp(), giveUp);
                return;
            }
        }
        say();
    };

    return {
        errorHandling_Backend,
    }
};
