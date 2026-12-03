import { SAVED_PHRASE_IDS } from "../../savedPhrases/savedPhrases.ts";
import { codec, isRecord, like, listOf, nullable, object, string } from "./decode.ts";
import type { Check, Codec } from "./decode.ts";

// The settings whose value is an object (#1334): a page takes their fields apart as it draws, so
// every answer of theirs is held to the shape their value at start-up is held to
// (initializationFields.ts). That is a setting's own rule below, or else the fields of its default
// in the settings list (SETTINGS_ARRAY in ui_config_setter.ts), each of the default's kind. The
// boundary does not read the settings list itself: what reads it hands it in (settingCodecs).

// The actions a key can be set for (HOTKEY_ACTIONS and TALK_AI_HOTKEYS in
// native/core/src/config/schema.rs, with one per saved phrase): a list of keys each, or null for none.
const HOTKEY_ACTIONS: readonly string[] = ["open_quick_chat", "toggle_vrct_visibility", "toggle_translation",
    "toggle_transcription_send", "toggle_transcription_receive", "stop_voice", "toggle_voice_mute", "toggle_tts", "toggle_rvc",
    "talk_ai_stop", "talk_ai_interrupt", "talk_ai_end_turn", "talk_ai_resume", ...SAVED_PHRASE_IDS];
const hotkeys = object(Object.fromEntries(HOTKEY_ACTIONS.map(action => [action, nullable(listOf(string))])));

// A "#rrggbb" colour.
const color: Check = (value, at) => typeof value === "string" && /^#[0-9a-f]{6}$/i.test(value) ? null : `${at} is not a colour`;

// A whole number of pixels.
const pixels: Check = (value, at) => Number.isInteger(value) ? null : `${at} is not a whole number`;

// The settings with a rule of their own.
const OWN_RULES: Readonly<Record<string, Check>> = {
    // The theme: a preset id and two colours (logics/theme/themes.ts); a preset the UI does not know
    // is kept and drawn as the default.
    theme: object({ preset: string, custom: object({ base: color, accent: color }) }),
    // Where the desktop caption window was dragged: null on both until it is, then whole pixels on
    // both. Its default ({x: null, y: null}) would let only the nulls through and drop a saved place.
    overlay_desktop_placement: (value, at) => isRecord(value) && value.x === null && value.y === null
        ? null : object({ x: pixels, y: pixels })(value, at),
    // The conversation log's folder, and why the core uses another (#1096, #1118).
    path_logs: object({ path: string, error_code: nullable(string) }),
};

// A setting of the settings list as far as its check reads it.
export interface CheckedSetting {
    readonly base_endpoint_name: string;
    readonly logics_template_id: string;
    readonly default_value?: unknown;
    readonly response_transform?: string;
    readonly add_endpoint_run_array?: readonly string[];
}

// The check of a setting whose value is an object, or null for any other.
export const objectSettingCheck = (setting: CheckedSetting): Check | null => {
    const own = OWN_RULES[setting.base_endpoint_name];
    if (own) return own;
    return isRecord(setting.default_value) && !setting.response_transform ? like(setting.default_value) : null;
};

// The answers of the settings whose value is an object, by endpoint: the read, the write (whose
// answer is the value the core kept) and the change the core sends itself. The hotkeys are not in
// the settings list (useHotkeys.ts): they are checked here as well.
export const settingCodecs = (settings: readonly CheckedSetting[]): Readonly<Record<string, Codec<unknown>>> => {
    const codecs: Record<string, Codec<unknown>> = {
        "/get/data/hotkeys": codec(hotkeys),
        "/set/data/hotkeys": codec(hotkeys),
    };
    for (const setting of settings) {
        const check = objectSettingCheck(setting);
        if (check === null) continue;
        const name = setting.base_endpoint_name;
        codecs[`/get/data/${name}`] = codec(check);
        if (!["get_only", "get_list"].includes(setting.logics_template_id)) codecs[`/set/data/${name}`] = codec(check);
        if (setting.add_endpoint_run_array?.includes("from_backend")) codecs[`/run/${name}`] = codec(check);
    }
    return codecs;
};
