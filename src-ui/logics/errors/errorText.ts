// The words for an error code (#1328): the one place that says which words the UI shows for a code
// and what it shows when the locale has none. The codes are the core's
// (docs/spec/reference/error-codes.md); their strings stay as they are on the wire (decided as ★5 (a)).
//
// Each context keeps one order of keys, first to last (i18next takes the first one it has):
//  1. the lists the caller names first (`first`), such as a page's own words for its codes;
//  2. the context's own lists, in their order (CONTEXTS below);
//  3. the context's general words for a refusal without words of its own (its `fallback`).
// A code that is not one (a sentence, a path) is never made into a key: only the general words
// are looked up for it. The "voice" context ends in something other than general words: it says the
// code with the page to check (voiceErrorText below).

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

// Codes whose words are outside backend_errors.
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
