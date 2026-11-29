// The words for an error code (#1328): one resolver for every place the UI says why something was
// refused, in one order. The codes are the core's (docs/spec/reference/error-codes.md); their
// strings stay as they are on the wire (decided as ★5 (a)).
//
// The order of the keys, first to last (i18next takes the first one it has):
//  1. the lists the caller names first (`first`), such as a page's own words for its codes;
//  2. the context's own lists, in their order (CONTEXTS below);
//  3. the context's general words for a refusal without words of its own (its `fallback`).
// A code that is not one (a sentence, a path) is never made into a key: only the general words
// are looked up for it.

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
// a translation catalog entry, or a voice feature's state.
export type ErrorTextContext = "setting" | "model_download" | "user_model" | "translation_catalog" | "voice";

interface ContextLists {
    // The lists a code is looked up in, as `${list}.${code}`.
    lists: readonly string[];
    // The words for a code without words of its own; none for voice, whose caller says the code
    // with the page to check (voiceErrorText.ts).
    fallback?: string;
    // The words put the code in ({{code}}).
    withCode?: boolean;
}

const CONTEXTS: Readonly<Record<ErrorTextContext, ContextLists>> = {
    setting: { lists: ["backend_errors"], fallback: "config_page.auto_save.save_failed" },
    model_download: { lists: ["model_downloads.errors"], fallback: "model_downloads.errors.download_failed" },
    user_model: { lists: ["user_models.errors", "model_downloads.errors"], fallback: "model_downloads.errors.download_failed" },
    translation_catalog: { lists: ["translation_catalog.errors"], fallback: "translation_catalog.errors.other", withCode: true },
    voice: { lists: ["voice_ui.errors", "voice.input_errors"] },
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

// i18next's t, as far as the resolver calls it: the first key of a list it has, with the code to
// put in for the words that say it.
export type TranslateKeys = (keys: string | string[], params?: Record<string, unknown>) => string;

export const resolveErrorText = (t: TranslateKeys, code: string | undefined, context: ErrorTextContext, options?: ErrorTextOptions): string => {
    const keys = errorTextKeys(code, context, options);
    const key = keys.length === 1 ? keys[0] : keys;
    return CONTEXTS[context].withCode ? t(key, { code }) : t(key);
};
