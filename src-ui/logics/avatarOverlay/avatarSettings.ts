// The settings of the AI's avatar on the screen (#977) and what they make of its window. The core
// keeps them (TALK_AI_AVATAR_*, native/core/src/config/schema.rs) and checks them the same way.

export const AVATAR_CORNERS = ["bottom_right", "bottom_left"] as const;
export type AvatarCorner = (typeof AVATAR_CORNERS)[number];
// The avatar's height, in percent of the screen's work area, as the settings offer it.
export const AVATAR_SIZES = [25, 40, 60] as const;
export const DEFAULT_SIZE = 40;
export const MIN_SIZE = 20;
export const MAX_SIZE = 80;
// The longest path the core keeps.
export const MODEL_MAX_CHARS = 1024;

// Whether a path names a VRM file the core would keep: one line that ends in .vrm. Empty is no file.
export const modelProblem = (path: string): string | null => {
    if (path === "") return null;
    if ([...path].length > MODEL_MAX_CHARS) return "talk_ai.avatar.model.too_long";
    // A control character is one of the C0 or C1 controls, as the core's check reads it.
    const control = [...path].some(char => { const code = char.codePointAt(0) ?? 0; return code < 0x20 || (code >= 0x7f && code <= 0x9f); });
    if (control || path.trim() !== path) return "talk_ai.avatar.model.invalid";
    if (!/\.vrm$/i.test(path) || path.length <= 4) return "talk_ai.avatar.model.not_vrm";
    return null;
};

const corner = (value: unknown): AvatarCorner => AVATAR_CORNERS.find(item => item === value) ?? "bottom_right";
const size = (value: unknown) => typeof value === "number" && Number.isInteger(value) && value >= MIN_SIZE && value <= MAX_SIZE ? value : DEFAULT_SIZE;

export interface AvatarWindowInputs {
    // The desktop can show a window above a full-screen game.
    supported: boolean;
    ready: boolean;
    enabled: unknown;
    model: unknown;
    corner: unknown;
    size: unknown;
    // A conversation with the talk AI is open (not a proxy session).
    conversation: boolean;
}

// The avatar's window: open while the avatar is on, a file is chosen and a conversation is open;
// where it goes, how large and what it draws.
export const avatarWindow = (inputs: AvatarWindowInputs) => {
    const model = typeof inputs.model === "string" && modelProblem(inputs.model) === null ? inputs.model : "";
    return {
        open: inputs.supported && inputs.ready && inputs.enabled === true && model !== "" && inputs.conversation,
        model,
        corner: corner(inputs.corner),
        size: size(inputs.size),
    };
};

// The words for a model the avatar's window could not show (src-tauri/src/avatar_overlay.rs,
// scene.ts); any other code has the general ones.
const PROBLEMS: ReadonlySet<string> = new Set([
    "avatar_overlay_model_missing", "avatar_overlay_model_too_large", "avatar_overlay_model_unreadable", "avatar_overlay_model_invalid",
    "avatar_model_not_vrm", "avatar_model_external_image", "avatar_model_images_too_large", "avatar_model_unreadable",
]);
export const avatarProblemKey = (code: unknown): string =>
    typeof code === "string" && PROBLEMS.has(code) ? `talk_ai.avatar.problem.${code}` : "talk_ai.avatar.problem.other";
