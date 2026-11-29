import { errorTextKeys } from "../errors/errorText.ts";

// i18next's t and exists, as far as voiceErrorText calls them.
export type Translate = (key: string, params?: Record<string, unknown>) => string;
export type KeyExists = (key: string) => boolean;

// The main screen's notice for a voice code: its sentence, from voice_ui.errors or, failing that,
// voice.input_errors (the voice pages' list). The code itself is not shown: a value the engine uses
// is said in the screen's words, never as its raw id (DESIGN.md "Words", #1266). A code with no
// sentence, or text that is not a code, is shown as it is with the page to check. Codes are
// lower case, but a few of the backend's error codes are upper case (VOICE_SETTINGS_INVALID).
// `first` names lists to look in before those two, e.g. voice_setup_errors for the route's own codes.
// The lists and their order are the resolver's (errors/errorText.ts, context "voice").
export const voiceErrorText = (code: string, page: string, t: Translate, exists: KeyExists, first: string[] = []): string => {
    for (const key of errorTextKeys(code, "voice", { first })) {
        if (exists(key)) return t(key);
    }
    return `${code} · ${t("voice_ui.check_settings", { page })}`;
};
