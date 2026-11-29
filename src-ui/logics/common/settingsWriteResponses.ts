// The settings writes whose callers read the answer, which the legacy adapter (useStdoutToPython.ts)
// waits for with requestCommand (ipcClient.ts). A field that saves by itself names one of these as
// its endpoint (useSaveButtonLogic): the type refuses any other, since the adapter sends a write
// left out of here without waiting, and its field would say the save failed five seconds later
// (#1323). The list goes when those callers use requestCommand themselves (#1327).
const SET_NAMES = [
    "voice_settings", "direct_voice_settings", "speech_server_settings", "realtime_asr_settings", "hotkeys",
    "openai_compatible_auth_key_and_url", "custom_whisper_auth_key_and_url",
    "overlay_small_log_settings", "overlay_large_log_settings",
    "mic_word_filter", "send_message_format_parts", "received_message_format_parts",
    "osc_ip_address", "osc_port", "websocket_host", "websocket_port", "websocket_tls", "ocr_window_title",
    "obs_browser_source_port", "obs_browser_source_max_messages", "obs_browser_source_display_duration",
    "obs_browser_source_fadeout_duration", "obs_browser_source_font_size", "obs_browser_source_font_color",
    "obs_browser_source_font_outline_thickness", "obs_browser_source_font_outline_color", "rvc_block_ms",
    "path_logs", "llm_translation_temperature", "llm_translation_instructions", "talk_ai_local_url", "avatar_parameters",
] as const;
const RUN_ENDPOINTS = [
    // A new connection key: the button says it is done only when the backend says so.
    "/run/regenerate_websocket_auth_token",
    // The dictionary written out (#792): the button says the file's name, or that it failed.
    "/run/export_vocabulary",
] as const;
// The keys and addresses, which are set and deleted.
const TEXT_NAMES = [
    "deepl_auth_key", "plamo_auth_key", "gemini_auth_key", "openai_auth_key", "groq_auth_key", "openrouter_auth_key",
    "lmstudio_url", "openai_compatible_url", "openai_compatible_auth_key", "ollama_url",
    "google_cloud_auth_key", "papago_client_id", "papago_auth_key",
    "groq_whisper_auth_key", "openai_whisper_auth_key", "custom_whisper_url", "custom_whisper_auth_key", "deepgram_auth_key",
] as const;

export type AwaitedSettingsWrite = `/set/data/${(typeof SET_NAMES)[number]}` | (typeof RUN_ENDPOINTS)[number]
    | `/${"set" | "delete"}/data/${(typeof TEXT_NAMES)[number]}`;

const awaited = new Set<string>([
    ...SET_NAMES.map(name => `/set/data/${name}`), ...RUN_ENDPOINTS,
    ...TEXT_NAMES.flatMap(name => [`/set/data/${name}`, `/delete/data/${name}`]),
]);

export const isAwaitedSettingsWrite = (endpoint: string): endpoint is AwaitedSettingsWrite => awaited.has(endpoint);
