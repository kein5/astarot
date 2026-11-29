import { languageCodes, type LanguageCodes } from "../common/languageCodes.ts";

// The avatar link (#382): avatar parameters between ASTAROT and the user's own avatar in VRChat,
// over OSC. It is the experimental feature "avatar_parameters" (experimentalFeatures.ts); its parts
// and names are set under its switch. The core sends and hears them
// (native/core/src/controller/avatar.rs); the main window
// runs what the avatar's buttons ask for, with the same code as its own switches and language
// choices. The setting is AVATAR_PARAMETERS (native/core/src/config/schema.rs, where
// AVATAR_PARAMETER_NAMES lists the same parts and default names).
//
// No hooks here but the route's: the settings page, the main window's controller and their tests
// read the same helpers.

// Each part's parameter, below /avatar/parameters/. The two languages are prefixes: a language's
// button is the prefix, "/" and its BCP-47 tag ("ASTAROT/Lang/Mine/ja-JP").
export const AVATAR_PARAMETER_PARTS = Object.freeze([
    "speaking", "emotion", "translating", "rvc",
    "toggle_translation", "toggle_tts", "toggle_captions", "your_language", "target_language",
] as const);
export type AvatarParameterPart = (typeof AVATAR_PARAMETER_PARTS)[number];

export const AVATAR_PARAMETER_DEFAULT_NAMES: Readonly<Record<AvatarParameterPart, string>> = Object.freeze({
    speaking: "ASTAROT/Speaking",
    emotion: "ASTAROT/Emotion",
    translating: "ASTAROT/Translating",
    rvc: "ASTAROT/RVC",
    toggle_translation: "ASTAROT/Toggle/Translation",
    toggle_tts: "ASTAROT/Toggle/TTS",
    toggle_captions: "ASTAROT/Toggle/Captions",
    your_language: "ASTAROT/Lang/Mine",
    target_language: "ASTAROT/Lang/Theirs",
});

// The link's parts: what it sends of speech, what it sends of the app's state, and whether the
// avatar's buttons work the app. The link itself is switched by its experimental feature.
export const AVATAR_PARAMETER_SWITCHES = Object.freeze(["speech", "state", "controls"] as const);
export type AvatarParameterSwitch = (typeof AVATAR_PARAMETER_SWITCHES)[number];

// Which switch each part belongs to.
export const AVATAR_PARAMETER_GROUPS: Readonly<Record<AvatarParameterSwitch, readonly AvatarParameterPart[]>> = Object.freeze({
    speech: Object.freeze(["speaking", "emotion"] as const),
    state: Object.freeze(["translating", "rvc"] as const),
    controls: Object.freeze(["toggle_translation", "toggle_tts", "toggle_captions", "your_language", "target_language"] as const),
});

export type AvatarParameters = {
    readonly speech: boolean;
    readonly state: boolean;
    readonly controls: boolean;
    readonly names: Readonly<Record<AvatarParameterPart, string>>;
};

export const DEFAULT_AVATAR_PARAMETERS: AvatarParameters = Object.freeze({
    speech: true, state: true, controls: true, names: AVATAR_PARAMETER_DEFAULT_NAMES,
});

// The longest parameter name the core keeps (AVATAR_PARAMETER_MAX_CHARS).
export const AVATAR_PARAMETER_MAX_CHARS = 64;

// The setting as the core answered it, with the defaults where it said nothing.
export const avatarParameters = (value: unknown): AvatarParameters => {
    const record = value !== null && typeof value === "object" ? value as Record<string, unknown> : {};
    const names = record.names !== null && typeof record.names === "object" ? record.names as Record<string, unknown> : {};
    const flag = (name: AvatarParameterSwitch) => typeof record[name] === "boolean" ? record[name] as boolean : DEFAULT_AVATAR_PARAMETERS[name];
    return {
        speech: flag("speech"), state: flag("state"), controls: flag("controls"),
        names: Object.fromEntries(AVATAR_PARAMETER_PARTS.map(part =>
            [part, typeof names[part] === "string" ? names[part] : AVATAR_PARAMETER_DEFAULT_NAMES[part]])) as Record<AvatarParameterPart, string>,
    };
};

// Why the core would refuse a name, or null. Empty is a part that sends or hears nothing.
export type AvatarParameterNameProblem = "too_long" | "characters" | "slash";
export const avatarParameterNameProblem = (name: string): AvatarParameterNameProblem | null => {
    if (name === "") return null;
    if (name.length > AVATAR_PARAMETER_MAX_CHARS) return "too_long";
    if (!/^[A-Za-z0-9_\-./]+$/.test(name)) return "characters";
    if (name.startsWith("/") || name.endsWith("/") || name.includes("//")) return "slash";
    return null;
};

// What an avatar's button asks for (/run/avatar_parameter_control).
export type AvatarControl =
    | { readonly action: "toggle_translation" | "toggle_tts" | "toggle_captions" }
    | { readonly action: "your_language" | "target_language"; readonly language: string };

const TOGGLES = ["toggle_translation", "toggle_tts", "toggle_captions"] as const;
const LANGUAGES = ["your_language", "target_language"] as const;

export const avatarControlOf = (payload: unknown): AvatarControl | null => {
    if (payload === null || typeof payload !== "object") return null;
    const { action, language } = payload as Record<string, unknown>;
    if ((TOGGLES as readonly unknown[]).includes(action)) return { action: action as (typeof TOGGLES)[number] };
    if ((LANGUAGES as readonly unknown[]).includes(action) && typeof language === "string" && language !== "") {
        return { action: action as (typeof LANGUAGES)[number], language };
    }
    return null;
};

// The language and country of a BCP-47 tag, as the language choices name them; null for a tag no
// language has. Case does not matter ("ja-jp" is "ja-JP").
export type TaggedLanguage = { language: string; country: string };
export const languageOfTag = (tag: string, codes: LanguageCodes = languageCodes): TaggedLanguage | null => {
    const wanted = tag.toLowerCase();
    for (const [language, countries] of Object.entries(codes)) {
        for (const [country, code] of Object.entries(countries)) {
            if (code.toLowerCase() === wanted) return { language, country };
        }
    }
    return null;
};

// What the main window does for the buttons: its own switches and language choices.
export type AvatarControlActions = {
    toggleTranslation: () => unknown;
    toggleTts: (() => unknown) | null;
    toggleCaptions: () => unknown;
    setYourLanguage: (language: TaggedLanguage) => unknown;
    setTargetLanguage: (language: TaggedLanguage) => unknown;
};

// Runs a button's request: false when it asks for nothing this app knows (a language no choice
// has, among others), so nothing changed.
export const runAvatarControl = (payload: unknown, actions: AvatarControlActions): boolean => {
    const control = avatarControlOf(payload);
    if (!control) return false;
    switch (control.action) {
        case "toggle_translation": actions.toggleTranslation(); return true;
        case "toggle_tts": {
            if (!actions.toggleTts) return false;
            actions.toggleTts();
            return true;
        }
        case "toggle_captions": actions.toggleCaptions(); return true;
        case "your_language":
        case "target_language": {
            const language = languageOfTag(control.language);
            if (!language) return false;
            if (control.action === "your_language") actions.setYourLanguage(language);
            else actions.setTargetLanguage(language);
            return true;
        }
    }
};

// What runs a button's request: the main window publishes its own on every render
// (AvatarParametersController); null before that, and in the other windows, which hear the same
// notification and must not act on it as well.
export const avatarControlActions: { run: ((payload: unknown) => boolean) | null } = { run: null };

