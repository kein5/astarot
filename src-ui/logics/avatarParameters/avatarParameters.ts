import { languageCodes, type LanguageCodes } from "../common/languageCodes.ts";

// The avatar link (#382): avatar parameters between ASTAROT and the user's own avatar in VRChat,
// over OSC. It is the experimental feature "avatar_parameters" (experimentalFeatures.ts); its parts
// and names are set under its switch. The core sends and hears them
// (native/core/src/controller/avatar.rs); the main window
// does what the avatar's toggles ask for, with the same code as its own switches and language
// choices. The setting is AVATAR_PARAMETERS (native/core/src/config/schema.rs, where
// AVATAR_PARAMETER_NAMES lists the same parts and default names).
//
// No hooks here but the route's: the settings page, the main window's controller and their tests
// read the same helpers.

// Each part's parameter, below /avatar/parameters/. The two languages are prefixes: a language's
// toggle is the prefix, "/" and its BCP-47 tag ("ASTAROT/Lang/Mine/ja-JP"). "proxy" is the badge of
// the talk AI's proxy conversation (#1566), on while it answers for the user.
export const AVATAR_PARAMETER_PARTS = Object.freeze([
    "speaking", "translating", "rvc",
    "toggle_translation", "toggle_tts", "toggle_captions", "your_language", "target_language",
    "proxy",
] as const);
export type AvatarParameterPart = (typeof AVATAR_PARAMETER_PARTS)[number];

export const AVATAR_PARAMETER_DEFAULT_NAMES: Readonly<Record<AvatarParameterPart, string>> = Object.freeze({
    speaking: "ASTAROT/Speaking",
    translating: "ASTAROT/Translating",
    rvc: "ASTAROT/RVC",
    toggle_translation: "ASTAROT/Toggle/Translation",
    toggle_tts: "ASTAROT/Toggle/TTS",
    toggle_captions: "ASTAROT/Toggle/Captions",
    your_language: "ASTAROT/Lang/Mine",
    target_language: "ASTAROT/Lang/Theirs",
    proxy: "ASTAROT/Proxy",
});

// The link's parts: what it sends of the app's state, whether the avatar's toggles work the app,
// and whether it shows the proxy conversation's badge (#1566, on by default as decided in PR #1649,
// ★2 (a)). The link itself is switched by its experimental feature.
export const AVATAR_PARAMETER_SWITCHES = Object.freeze(["state", "controls", "proxy"] as const);
export type AvatarParameterSwitch = (typeof AVATAR_PARAMETER_SWITCHES)[number];

// Which switch each part belongs to.
export const AVATAR_PARAMETER_GROUPS: Readonly<Record<AvatarParameterSwitch, readonly AvatarParameterPart[]>> = Object.freeze({
    state: Object.freeze(["speaking", "translating", "rvc"] as const),
    controls: Object.freeze(["toggle_translation", "toggle_tts", "toggle_captions", "your_language", "target_language"] as const),
    proxy: Object.freeze(["proxy"] as const),
});

export type AvatarParameters = {
    readonly state: boolean;
    readonly controls: boolean;
    readonly proxy: boolean;
    readonly names: Readonly<Record<AvatarParameterPart, string>>;
};

export const DEFAULT_AVATAR_PARAMETERS: AvatarParameters = Object.freeze({
    state: true, controls: true, proxy: true, names: AVATAR_PARAMETER_DEFAULT_NAMES,
});

// The longest parameter name the core keeps (AVATAR_PARAMETER_MAX_CHARS).
export const AVATAR_PARAMETER_MAX_CHARS = 64;

// The setting as the core answered it, with the defaults where it said nothing.
export const avatarParameters = (value: unknown): AvatarParameters => {
    const record = value !== null && typeof value === "object" ? value as Record<string, unknown> : {};
    const names = record.names !== null && typeof record.names === "object" ? record.names as Record<string, unknown> : {};
    const flag = (name: AvatarParameterSwitch) => typeof record[name] === "boolean" ? record[name] as boolean : DEFAULT_AVATAR_PARAMETERS[name];
    return {
        state: flag("state"), controls: flag("controls"), proxy: flag("proxy"),
        names: Object.fromEntries(AVATAR_PARAMETER_PARTS.map(part =>
            [part, typeof names[part] === "string" ? names[part] : AVATAR_PARAMETER_DEFAULT_NAMES[part]])) as Record<AvatarParameterPart, string>,
    };
};

// The name the proxy conversation's badge goes to the avatar under (#1566), or null when it does
// not go: the link (its experimental feature) off, the badge's switch off or its name empty. The
// proxy's consent says it when it goes.
export const proxyBadgeName = (linkOn: boolean, value: unknown): string | null => {
    if (!linkOn) return null;
    const settings = avatarParameters(value);
    return settings.proxy && settings.names.proxy !== "" ? settings.names.proxy : null;
};

// Why the core would refuse a name, or null. Empty is a part that sends or hears nothing. `others`
// are the other parts' names: two parts under one name are refused, as the link would send that
// parameter both values in turn; empty names may repeat.
export type AvatarParameterNameProblem = "too_long" | "characters" | "slash" | "taken";
export const avatarParameterNameProblem = (name: string, others: readonly string[] = []): AvatarParameterNameProblem | null => {
    if (name === "") return null;
    if (name.length > AVATAR_PARAMETER_MAX_CHARS) return "too_long";
    if (!/^[A-Za-z0-9_\-./]+$/.test(name)) return "characters";
    if (name.startsWith("/") || name.endsWith("/") || name.includes("//")) return "slash";
    if (others.includes(name)) return "taken";
    return null;
};

// What an avatar's toggle asks for (/run/avatar_parameter_control): a switch set to the toggle's
// value, or a language chosen as its toggle turned on. The core also says there that the avatar
// changed ("avatar_changed"), before the new avatar's toggles: the old one's values that wait for
// their switches are dropped, as the new avatar may have no such toggle.
export type AvatarControl =
    | { readonly action: "toggle_translation" | "toggle_tts" | "toggle_captions"; readonly on: boolean }
    | { readonly action: "your_language" | "target_language"; readonly language: string }
    | { readonly action: "avatar_changed" };

const TOGGLES = ["toggle_translation", "toggle_tts", "toggle_captions"] as const;
const LANGUAGES = ["your_language", "target_language"] as const;

export const avatarControlOf = (payload: unknown): AvatarControl | null => {
    if (payload === null || typeof payload !== "object") return null;
    const { action, on, language } = payload as Record<string, unknown>;
    if ((TOGGLES as readonly unknown[]).includes(action) && typeof on === "boolean") return { action: action as (typeof TOGGLES)[number], on };
    if ((LANGUAGES as readonly unknown[]).includes(action) && typeof language === "string" && language !== "") {
        return { action: action as (typeof LANGUAGES)[number], language };
    }
    if (action === "avatar_changed") return { action };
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

// What the main window does for the toggles: its own switches, set to a value, and language
// choices; and, when the avatar changed, it drops every value that waits for its switch.
export type AvatarControlActions = {
    setTranslation: (on: boolean) => unknown;
    setTts: ((on: boolean) => unknown) | null;
    setCaptions: (on: boolean) => unknown;
    setYourLanguage: (language: TaggedLanguage) => unknown;
    setTargetLanguage: (language: TaggedLanguage) => unknown;
    dropWaiting: () => unknown;
};

// A switch as a toggle reads it: whether it is still changing ("pending"), and its value.
export type SwitchStatus = { readonly state: string; readonly data: unknown };
export type ToggleFollower = {
    follow: (status: SwitchStatus, toggle: () => unknown) => (on: boolean) => void;
    settle: (status: SwitchStatus, toggle: () => unknown) => void;
    // The toggles no longer work the app (the link or its controls turned off), or the avatar
    // changed: a value that waits is dropped.
    forget: () => void;
};

// One switch set to its toggle's value through its own toggle, so its checks and notices apply: it
// is pressed only when it is not already there (follow). A value that comes while the switch is
// still changing waits, and the last one is applied once the switch has settled (settle): the core
// says a toggle's value once, so a value dropped here would leave the switch off its toggle until
// the toggle moved again.
export const createToggleFollower = (): ToggleFollower => {
    let waiting: boolean | null = null;
    const reach = (status: SwitchStatus, toggle: () => unknown, on: boolean) => {
        waiting = null;
        if (status.data !== on) toggle();
    };
    return {
        follow: (status, toggle) => on => {
            if (status.state === "pending") waiting = on;
            else reach(status, toggle, on);
        },
        settle: (status, toggle) => {
            if (waiting !== null && status.state !== "pending") reach(status, toggle, waiting);
        },
        forget: () => { waiting = null; },
    };
};

// Runs a toggle's request, or drops the values that wait when the avatar changed: false when it
// asks for nothing this app knows (a language no choice has, among others), so nothing changed.
export const runAvatarControl = (payload: unknown, actions: AvatarControlActions): boolean => {
    const control = avatarControlOf(payload);
    if (!control) return false;
    switch (control.action) {
        case "toggle_translation": actions.setTranslation(control.on); return true;
        case "toggle_tts": {
            if (!actions.setTts) return false;
            actions.setTts(control.on);
            return true;
        }
        case "toggle_captions": actions.setCaptions(control.on); return true;
        case "your_language":
        case "target_language": {
            const language = languageOfTag(control.language);
            if (!language) return false;
            if (control.action === "your_language") actions.setYourLanguage(language);
            else actions.setTargetLanguage(language);
            return true;
        }
        case "avatar_changed": actions.dropWaiting(); return true;
    }
};

// What runs a toggle's request: the main window publishes its own on every render
// (AvatarParametersController); null before that, and in the other windows, which hear the same
// notification and must not act on it as well.
export const avatarControlActions: { run: ((payload: unknown) => boolean) | null } = { run: null };

