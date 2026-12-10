// The words for an error code (#1328): the one place that says which words the UI shows for a code
// and what it shows when the locale has none. The codes are the core's
// (docs/spec/reference/error-codes.md); their strings stay as they are on the wire (decided as ★5 (a)).
//
// Each context keeps one order of keys, first to last (i18next takes the first one it has):
//  1. the lists the caller names first (`first`), such as a page's own words for its codes;
//  2. the context's own lists, in their order (CONTEXTS below);
//  3. the context's general words for a refusal without words of its own (its `fallback`).
// A code that is not one (a sentence, a path) is never made into a key: only the general words
// are looked up for it. Three contexts end in something other than general words:
//  - "voice" says the code with the page to check (voiceErrorText below);
//  - a notice of the core's refusals and failures says the core's English message (noticeWords below);
//  - so does a notice in the message log, of a failed recognition or a filtered word (logNoticeWords below).

// i18next's t and exists, as the resolvers below call them.
export type Translate = (key: string, params?: Record<string, unknown>) => string;
export type KeyExists = (key: string) => boolean;
// i18next's t, as far as resolveErrorText calls it: the first key of a list it has, with the code to
// put in for the words that say it.
export type TranslateKeys = (keys: string | string[], params?: Record<string, unknown>) => string;

// The code of a refused answer (docs/spec/cross-cutting.md), when it has one.
export const errorCodeOf = (result: unknown): string | undefined => {
    const code = typeof result === "object" && result !== null && "error_code" in result ? result.error_code : undefined;
    return typeof code === "string" ? code : undefined;
};

// Codes whose words are outside backend_errors, under a field and in a notice alike.
const COMMON_ERROR_KEYS: Readonly<Record<string, string>> = {
    AUTH_DEEPL_LENGTH: "common_error.deepl_auth_key_invalid_length",
    AUTH_DEEPL_FAILED: "common_error.deepl_auth_key_failed_authentication",
    TRANSCRIPTION_API_AUTH_FAILED: "common_error.transcription_api_auth_failed",
};

// Where an error is said: a settings field's save, a model download or a model the user registered,
// a translation catalog entry, a voice feature's state, or the folder the message logs go to.
export type ErrorTextContext = "setting" | "model_download" | "user_model" | "translation_catalog" | "voice" | "log_directory";

interface ContextLists {
    // The lists a code is looked up in, as `${list}.${code}`.
    lists: readonly string[];
    // The words for a code without words of its own; none for voice, whose words then say the code
    // with the page to check (voiceErrorText).
    fallback?: string;
    // The words put the code in ({{code}}).
    withCode?: boolean;
}

const LOG_DIRECTORY_ERRORS = "config_page.others.auto_export_message_logs.errors";

const CONTEXTS: Readonly<Record<ErrorTextContext, ContextLists>> = {
    setting: { lists: ["backend_errors"], fallback: "config_page.auto_save.save_failed" },
    model_download: { lists: ["model_downloads.errors"], fallback: "model_downloads.errors.download_failed" },
    user_model: { lists: ["user_models.errors", "model_downloads.errors"], fallback: "model_downloads.errors.download_failed" },
    translation_catalog: { lists: ["translation_catalog.errors"], fallback: "translation_catalog.errors.other", withCode: true },
    voice: { lists: ["voice_ui.errors", "voice.input_errors"] },
    // The codes of /get/data/path_logs and /set/data/path_logs and the folder picker's
    // (logDestination.ts): a code the list does not have is said as an invalid path.
    log_directory: { lists: [LOG_DIRECTORY_ERRORS], fallback: `${LOG_DIRECTORY_ERRORS}.log_directory_invalid` },
};

// Codes are lower case, but a few of the core's are upper case (VOICE_SETTINGS_INVALID).
export const isErrorCode = (code: unknown): code is string => typeof code === "string" && /^[A-Za-z0-9_]+$/.test(code);

export interface ErrorTextOptions {
    // Lists to look in before the context's own.
    first?: readonly string[];
    // Other general words than the context's.
    fallback?: string;
}

// The keys to say a code with, first to last.
export const errorTextKeys = (code: string | undefined, context: ErrorTextContext, { first = [], fallback }: ErrorTextOptions = {}): string[] => {
    const { lists, fallback: general } = CONTEXTS[context];
    const own = isErrorCode(code)
        ? [...(context === "setting" && COMMON_ERROR_KEYS[code] ? [COMMON_ERROR_KEYS[code]] : []),
            ...[...first, ...lists].map(list => `${list}.${code}`)]
        : [];
    const last = fallback ?? general;
    return last === undefined ? own : [...own, last];
};

export const resolveErrorText = (t: TranslateKeys, code: string | undefined, context: ErrorTextContext, options?: ErrorTextOptions): string => {
    const keys = errorTextKeys(code, context, options);
    const key = keys.length === 1 ? keys[0] : keys;
    return CONTEXTS[context].withCode ? t(key, { code }) : t(key);
};

// A voice code as the main screen's notices and the voice pages say it: its sentence, from the
// lists of the "voice" context. The code itself is not shown: a value the engine uses is said in the
// screen's words, never as its raw id (DESIGN.md "Words", #1266). A code with no sentence, or text
// that is not a code, is shown as it is with the page to check. `first` names lists to look in
// before those, e.g. voice_setup_errors for the route's own codes.
export const voiceErrorText = (code: string, page: string, t: Translate, exists: KeyExists, first?: string[]): string => {
    for (const key of errorTextKeys(code, "voice", { first })) {
        if (exists(key)) return t(key);
    }
    return `${code} · ${t("voice_ui.check_settings", { page })}`;
};

// The notices of the core's refusals and failures (errors/backendErrorRoutes.ts). A code with words
// of its own outside backend_errors is always said in them: the i18n check keeps them in every
// locale, and a notice of these codes must never fall back to the core's message, which can carry
// an exception's text (MESSAGE_OUTPUT_FAILED). Any other code is said in its backend_errors words
// when the locale has them, and in the core's English message when it does not.
const NOTICE_KEYS: Readonly<Record<string, string>> = {
    ...COMMON_ERROR_KEYS,
    MESSAGE_OUTPUT_FAILED: "backend_errors.MESSAGE_OUTPUT_FAILED",
    DEVICE_NO_MIC: "common_error.no_device_mic",
    DEVICE_NO_SPEAKER: "common_error.no_device_speaker",
    TRANSLATION_ENGINE_LIMIT: "common_error.translation_limit",
    TRANSLATION_LANGUAGE_UNSUPPORTED: "common_error.translation_language_unsupported",
    WEIGHT_CTRANSLATE2_LICENSE_CONSENT_REQUIRED: "common_error.ctranslate2_license_consent_required",
    WEIGHT_CTRANSLATE2_NON_COMMERCIAL_NOTICE: "config_page.translation.ctranslate2_weight_type.non_commercial_notice",
    WEIGHT_CTRANSLATE2_RETIRED: "config_page.translation.ctranslate2_weight_type.retired_reset",
    UPDATE_SOFTWARE_DOWNLOAD: "common_error.failed_update_software",
    UPDATE_SOFTWARE_VERIFY: "common_error.failed_update_software_verify",
    VALIDATION_MIC_THRESHOLD: "common_error.threshold_invalid_value",
    VALIDATION_SPEAKER_THRESHOLD: "common_error.threshold_invalid_value",
    VALIDATION_MIC_RECORD_TIMEOUT: "common_error.invalid_value_mic_record_timeout",
    VALIDATION_MIC_PHRASE_TIMEOUT: "common_error.invalid_value_mic_phrase_timeout",
    VALIDATION_MIC_MAX_PHRASES: "common_error.invalid_value_mic_max_phrase",
    VALIDATION_SPEAKER_RECORD_TIMEOUT: "common_error.invalid_value_speaker_record_timeout",
    VALIDATION_SPEAKER_PHRASE_TIMEOUT: "common_error.invalid_value_speaker_phrase_timeout",
    VALIDATION_SPEAKER_MAX_PHRASES: "common_error.invalid_value_speaker_max_phrase",
    VALIDATION_CONFIG_VALUE_INVALID: "common_error.invalid_config_value",
    VALIDATION_CONFIG_VALUE_CHANGED: "common_error.config_value_changed",
    MODEL_TRANSCRIPTION_INVALID: "common_error.transcription_model_invalid",
    OBS_BROWSER_SOURCE_FONT_COLOR_INVALID: "common_error.invalid_hex_color",
    OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR_INVALID: "common_error.invalid_hex_color",
    // Chat reading could not start; the notice says what to do next.
    OCR_DISABLED_ENGINE_UNAVAILABLE: "common_error.ocr_engine_unavailable",
    OCR_DISABLED_MODEL_LOAD_FAILED: "common_error.ocr_model_load_failed",
    OCR_DISABLED_UNSUPPORTED_LANGUAGE: "common_error.ocr_unsupported_language",
    OCR_DISABLED_MODEL_MISSING: "common_error.ocr_model_missing",
    OCR_DISABLED_WINDOW_NOT_FOUND: "common_error.ocr_window_not_found",
    OCR_DISABLED_CAPTURE_UNAVAILABLE: "common_error.ocr_capture_unavailable",
    OCR_DISABLED_UNKNOWN: "common_error.ocr_unknown",
};

// The words of a code's notice outside backend_errors, when it has them.
export const noticeKeyOf = (code: string | undefined): string | undefined =>
    code !== undefined && Object.hasOwn(NOTICE_KEYS, code) ? NOTICE_KEYS[code] : undefined;

// What a notice says, found when it is said: with the t and exists of that moment, so a notice
// drawn later says it in the language of then (backendErrorRoutes.ts, `live`). Undefined only for a
// code the locale has no words for, sent without a message.
export type Words = (t: Translate, exists: KeyExists) => string | undefined;
// What words put in. A value that is words itself, such as a label, is said with the same t.
export type WordValues = (t: Translate) => Record<string, unknown>;

// The words under a key, with what they put in.
export const keyWords = (key: string, values?: WordValues): Words => t => values ? t(key, values(t)) : t(key);

// A code's notice by the rule above: its own words, or its backend_errors words, or the core's message.
export const noticeWords = (code: string | undefined, message: string | undefined, values?: WordValues): Words => {
    const own = noticeKeyOf(code);
    if (own !== undefined) return keyWords(own, values);
    return (t, exists) => {
        const key = `backend_errors.${code}`;
        return isErrorCode(code) && exists(key) ? keyWords(key, values)(t, exists) : message;
    };
};

// The codes the message log names words by: capitals, digits and "_" only, as the core's codes of a
// failed recognition are. Anything else, even a key of backend_errors such as AUDIO_OPEN_ERROR_mic,
// is the core's text.
const isLogCode = (code: unknown): code is string => typeof code === "string" && /^[A-Z0-9_]+$/.test(code);

// A notice in the message log (common/useMessage.ts): a failed recognition, or a word the filter
// caught. The log says the first of its codes that has backend_errors words, the engine's reason
// for failing (`cause`) before the failure's own code. The words are those for the side that failed
// (`source`: `_mic`, `_speaker`) when the locale has them. With no such code, it says the core's
// English message. A code's words outside backend_errors (noticeKeyOf) are not the log's: the log
// says that recognition stopped, and those words say only what was refused
// (TRANSCRIPTION_API_AUTH_FAILED).
export const logNoticeWords = (codes: readonly unknown[], source: unknown, message: string | undefined): Words => (t, exists) => {
    const known = (code: unknown): code is string => isLogCode(code) && exists(`backend_errors.${code}`);
    const code = codes.find(known);
    return code === undefined ? message : t(`backend_errors.${code}`, { context: source });
};

// A failure the UI has no route for, or one the core names only as general: what to do and the
// code (or, without one, the endpoint), never the core's message, which is an exception's text.
export const unexpectedWords = (code: string): Words => keyWords("common_error.unexpected_error", () => ({ code }));
