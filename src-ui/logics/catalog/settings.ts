// The settings the settings search finds, declared once (#1336): for each, the id of the element the
// search leads to (its data-setting-id, or its row's label), the page it is on and the keys of the
// texts it is found by (in en.yml and ja.yml). The search reads these keys only; it no longer walks
// the texts under config_page to guess which of them are settings.
//
// A setting added to a page is added here too: settings.test.ts checks that every setting declared
// here is drawn on its page with its id or label, that its keys have texts in both languages, and
// that every labelled text a page shows under config_page is declared or listed as not a setting.
//
// No hooks here; only the catalog's own pages are imported, so every part of the UI, its tests and
// the test harness read the same table.

import type { SettingsPageId } from "./settingsPages.ts";

// Where the names of languages come from, when a setting is also found by them: chat reading's
// languages, the display languages, and the languages of real-time recognition's models and inputs.
export type SettingLanguages = "ocr" | "ui" | "realtime";

export interface DeclaredSetting {
    // The data-setting-id of the element the search leads to. When no element has it, the search
    // looks for the row whose data-setting-label is the label.
    readonly id: string;
    readonly page: SettingsPageId;
    // The key of its label.
    readonly label: string;
    // The key of its description, if it has one.
    readonly desc: string | null;
    // The keys it is found by, each a text or a group of texts (every text in it): in the language
    // shown, then in English.
    readonly texts: readonly string[];
    // The label's variables, each filled with the texts of these keys, joined by " / ", as the page
    // fills them.
    readonly values?: Readonly<Record<string, readonly string[]>>;
    // Also found by the names of these languages.
    readonly languages?: SettingLanguages;
    // Words never translated (the services' own names) it is found by.
    readonly names?: readonly string[];
    // The setting it is shown under, only while that one is on: the search leads there until then.
    readonly under?: string;
}

interface RowOptions {
    // The element's id, when it is not the key.
    readonly id?: string;
    // The texts' namespace under config_page, when it is not the page's.
    readonly namespace?: string;
    readonly values?: DeclaredSetting["values"];
    readonly languages?: SettingLanguages;
    readonly under?: string;
}

type Row = (page: SettingsPageId) => DeclaredSetting;

const optional = ({ values, languages, under }: RowOptions) => ({
    ...(values && { values }), ...(languages && { languages }), ...(under && { under }),
});

// A setting with a group of texts of its own (config_page.<namespace>.<key>): its label and
// description are two of them, and every text in it (a choice's options, a field's hint) finds it.
const group = (key: string, options: RowOptions & { readonly label?: string; readonly desc?: string | null } = {}): Row => page => {
    const base = `config_page.${options.namespace ?? page}.${key}`;
    const desc = options.desc === undefined ? "desc" : options.desc;
    return { id: options.id ?? key, page, label: `${base}.${options.label ?? "label"}`, desc: desc === null ? null : `${base}.${desc}`,
        texts: [base], ...optional(options) };
};

// A setting named by one text (a section's heading), with the text that describes it, if any.
const text = (key: string, options: RowOptions & { readonly desc?: string } = {}): Row => page => {
    const namespace = `config_page.${options.namespace ?? page}`;
    const label = `${namespace}.${key}`;
    const desc = options.desc ? `${namespace}.${options.desc}` : null;
    return { id: options.id ?? key, page, label, desc, texts: desc ? [label, desc] : [label], ...optional(options) };
};

// A setting whose texts are elsewhere, by their full keys.
const setting = (fields: Omit<DeclaredSetting, "page">): Row => page => ({ ...fields, page });

const onPage = (page: SettingsPageId, rows: readonly Row[]): DeclaredSetting[] => rows.map(row => row(page));

export const DECLARED_SETTINGS: readonly DeclaredSetting[] = Object.freeze([
    ...onPage("translation", [
        text("setup_title"),
        text("section_label_ai_translation", { id: "select_translation_engine" }),
        text("section_label_translation_engines"),
        group("select_translation_engine"),
        group("local_section"),
        group("api_section"),
        group("retired_models_folder"),
        group("ctranslate2_weight_type"),
        group("translation_compute_device", { desc: null }),
        group("gpu_runtimes"),
        group("deepl_auth_key"),
        group("google_cloud_auth_key"),
        group("papago_client_id"),
        group("papago_auth_key", { desc: null }),
        group("plamo_auth_key", { desc: null }),
        group("select_plamo_model", { desc: null }),
        group("gemini_auth_key", { desc: null }),
        group("select_gemini_model", { desc: null }),
        group("openai_auth_key", { desc: null }),
        group("select_openai_model", { desc: null }),
        group("groq_auth_key", { desc: null }),
        group("select_groq_model", { desc: null }),
        group("openrouter_auth_key", { desc: null }),
        group("select_openrouter_model", { desc: null }),
        group("lmstudio_connection_check", { desc: null }),
        group("select_lmstudio_model", { desc: null }),
        group("openai_compatible_url"),
        group("openai_compatible_auth_key", { desc: null }),
        group("select_openai_compatible_model", { desc: null }),
        group("ollama_connection_check", { desc: null }),
        group("ollama_url"),
        group("select_ollama_model", { desc: null }),
        text("section_label_llm_options"),
        group("llm_translation_temperature"),
        group("llm_translation_instructions"),
    ]),
    ...onPage("transcription", [
        text("section_label_mic"),
        text("section_label_speaker"),
        text("section_label_transcription_engines"),
        text("timing_title"),
        group("mic_record_timeout"),
        group("mic_phrase_timeout"),
        group("mic_max_phrase"),
        group("mic_confirm_before_send"),
        group("mic_word_filter"),
        group("speaker_record_timeout"),
        group("speaker_phrase_timeout"),
        group("speaker_max_phrase"),
        group("select_transcription_engine"),
        group("speechcpp_section"),
        group("cloud_section"),
        group("groq_whisper_auth_key", { desc: null }),
        group("openai_whisper_auth_key", { desc: null }),
        group("custom_whisper_url"),
        group("custom_whisper_auth_key"),
        group("deepgram_auth_key", { desc: null }),
        group("select_groq_whisper_model", { desc: null }),
        group("select_openai_whisper_model", { desc: null }),
        group("select_custom_whisper_model", { desc: null }),
        group("select_deepgram_model", { desc: null }),
        setting({ id: "source_models", label: "source_models.title", desc: "source_models.help", texts: ["source_models.title", "source_models.mic", "realtime.listening_model"] }),
        setting({ id: "realtime_asr", label: "realtime.title", desc: "realtime.auto_help", texts: ["realtime.title", "realtime.mic_language", "realtime.speaker_language"], languages: "realtime" }),
    ]),
    ...onPage("vrchat", [
        text("section_label_chatbox"),
        text("section_label_tts_output"),
        group("osc_pointer"),
        text("section_label_more"),
        text("section_label_elsewhere"),
        text("section_label_message_formats", { namespace: "others" }),
        group("send_only_translated_messages", { desc: null, namespace: "others" }),
        group("vrc_mic_mute_sync", { namespace: "others" }),
        group("send_message_to_vrc", { namespace: "others" }),
        group("notification_vrc_sfx", { namespace: "others" }),
        group("send_received_message_to_vrc", { namespace: "others" }),
        group("vrchat_presence_check", { namespace: "others" }),
        group("send_message_format", { namespace: "others" }),
        group("received_message_format", { namespace: "others" }),
    ]),
    ...onPage("vr", [
        text("single_line", { id: "vr_overlay" }),
        text("multi_lines", { id: "vr_overlay" }),
        text("overlay_enable_single"),
        text("overlay_enable_multi"),
        text("restore_default_settings"),
        text("position", { id: "vr_overlay" }),
        text("rotation", { id: "vr_overlay" }),
        text("x_position", { id: "vr_overlay" }),
        text("y_position", { id: "vr_overlay" }),
        text("z_position", { id: "vr_overlay" }),
        text("x_rotation", { id: "vr_overlay" }),
        text("y_rotation", { id: "vr_overlay" }),
        text("z_rotation", { id: "vr_overlay" }),
        group("position_rotation"),
        group("sample_text_button"),
        text("opacity", { id: "vr_overlay" }),
        text("ui_scaling", { id: "vr_overlay" }),
        text("display_duration", { id: "vr_overlay" }),
        text("fadeout_duration", { id: "vr_overlay" }),
        text("common_settings"),
        text("section_label_overlay"),
        text("section_label_overlay_look"),
        text("tracker"),
        group("overlay_show_only_translated_messages", { desc: null }),
        text("section_label_steamvr"),
        group("steamvr_auto_launch"),
        text("section_label_desktop_overlay"),
        group("desktop_overlay"),
        group("desktop_overlay_position"),
        group("desktop_overlay_font_size"),
        group("desktop_overlay_reset_adjustment"),
        group("desktop_overlay_display_duration", { desc: null }),
        group("desktop_overlay_opacity"),
        group("vr_panel_pointer"),
        group("voice_typing_mode"),
        group("overlay_font_family"),
    ]),
    ...onPage("tts", [
        group("tts_settings"),
        group("local_section"),
        group("external_section"),
    ]),
    ...onPage("rvc", [
        group("rvc_settings"),
        setting({ id: "direct_voice_settings", label: "voice.input_title", desc: "voice.input_description", texts: ["voice.input_title", "voice.input_source", "voice.input_start"] }),
    ]),
    ...onPage("ocr", [
        text("section_title", { desc: "section_desc" }),
        text("capture_target"),
        text("performance"),
        group("window_title"),
        group("source_language", { id: "ocr_source_language", languages: "ocr" }),
        group("poll_interval_ms"),
        group("min_confidence"),
        group("bubble_min_text_length"),
        text("detection"),
        group("region"),
        group("chatbox_filter"),
        group("detector"),
        group("shared_window"),
    ]),
    ...onPage("saved_phrases", [
        text("section_label"),
        group("slot", { desc: null, id: "saved_phrase_1" }),
        group("hotkey", { desc: null, id: "saved_phrase_1" }),
    ]),
    ...onPage("talk_ai", [
        setting({ id: "talk_ai", label: "talk_ai.section_label", desc: "talk_ai.intro", texts: ["talk_ai.section_label", "config_page.side_menu_labels.talk_ai"] }),
        setting({ id: "talk_ai_conversation", label: "talk_ai.conversation.title", desc: "talk_ai.partner.desc", texts: ["talk_ai.conversation.title", "talk_ai.start", "talk_ai.stop", "talk_ai.partner.label", "talk_ai.output.label"] }),
        setting({ id: "talk_ai_screen", label: "talk_ai.screen.title", desc: "talk_ai.screen.intro", texts: ["talk_ai.screen.title", "talk_ai.screen.start", "talk_ai.screen.source.label", "talk_ai.screen.interval.label", "talk_ai.screen.long_edge.label", "talk_ai.screen.detail.label"] }),
        setting({ id: "talk_ai_providers", label: "talk_ai.providers.title", desc: "talk_ai.providers.intro", texts: ["talk_ai.providers.title", "talk_ai.key.label", "talk_ai.local_url.label", "talk_ai.providers.group.api", "talk_ai.providers.group.local"], names: ["OpenAI Realtime", "vLLM-Omni", "Gemini Live"] }),
        setting({ id: "talk_ai_behavior", label: "talk_ai.behavior.title", desc: "talk_ai.behavior.desc", texts: ["talk_ai.behavior.title", "talk_ai.voice.label", "talk_ai.instructions.label"] }),
        // The proxy conversation (#1564): shown while its experimental feature is on (TalkAi.tsx).
        setting({ id: "talk_ai_proxy", label: "talk_ai.proxy.title", desc: "talk_ai.proxy.intro",
            texts: ["talk_ai.proxy.title", "talk_ai.proxy.start", "talk_ai.proxy.names.label", "talk_ai.proxy.instructions.label"] }),
        setting({ id: "talk_ai_proxy_engine", label: "talk_ai.proxy.engine.title", desc: "talk_ai.proxy.engine.desc",
            texts: ["talk_ai.proxy.engine.title", "talk_ai.proxy.backend.label", "talk_ai.proxy.model.label", "talk_ai.proxy.local_url.label"],
            names: ["Ollama", "LM Studio"] }),
        setting({ id: "talk_ai_proxy_transcript", label: "talk_ai.proxy.transcript.title", desc: "talk_ai.proxy.transcript.desc",
            texts: ["talk_ai.proxy.transcript.title"] }),
        // The rows of its 「詳細設定」, each found by its own label: no element has these ids, so the
        // search leads to the row with the label and opens the fold on its way (revealSetting.ts).
        setting({ id: "talk_ai_proxy_resume_seconds", label: "talk_ai.proxy.resume_seconds.label", desc: "talk_ai.proxy.resume_seconds.desc",
            texts: ["talk_ai.proxy.resume_seconds.label", "talk_ai.proxy.resume_seconds.desc"] }),
        setting({ id: "talk_ai_proxy_per_minute", label: "talk_ai.proxy.per_minute.label", desc: "talk_ai.proxy.per_minute.desc",
            texts: ["talk_ai.proxy.per_minute.label", "talk_ai.proxy.per_minute.desc"] }),
        setting({ id: "talk_ai_proxy_per_ten_minutes", label: "talk_ai.proxy.per_ten_minutes.label", desc: "talk_ai.proxy.per_ten_minutes.desc",
            texts: ["talk_ai.proxy.per_ten_minutes.label", "talk_ai.proxy.per_ten_minutes.desc"] }),
        setting({ id: "talk_ai_proxy_auto_stop", label: "talk_ai.proxy.auto_stop.label", desc: "talk_ai.proxy.auto_stop.desc",
            texts: ["talk_ai.proxy.auto_stop.label", "talk_ai.proxy.auto_stop.desc"] }),
        setting({ id: "talk_ai_proxy_quiet_greeting", label: "talk_ai.proxy.quiet_greeting.label", desc: "talk_ai.proxy.quiet_greeting.desc",
            texts: ["talk_ai.proxy.quiet_greeting.label", "talk_ai.proxy.quiet_greeting.desc"] }),
        setting({ id: "talk_ai_proxy_chatbox", label: "talk_ai.proxy.chatbox.label", desc: "talk_ai.proxy.chatbox.desc",
            texts: ["talk_ai.proxy.chatbox.label", "talk_ai.proxy.chatbox.desc"] }),
    ]),
    ...onPage("device", [
        text("section_label_mic"),
        text("section_label_speaker"),
        text("section_label_mic_sensitivity"),
        text("section_label_speaker_sensitivity"),
        group("realtime_mic_pointer"),
        group("realtime_speaker_pointer"),
        group("mic_host_device"),
        group("mic_dynamic_energy_threshold", { desc: "desc_for_automatic" }),
        group("speaker_device", { desc: null }),
        group("speaker_dynamic_energy_threshold", { desc: "desc_for_automatic" }),
    ]),
    ...onPage("appearance", [
        text("section_label_display_more"),
        text("section_label_display"),
        text("section_label_send_buttons"),
        group("transparency"),
        group("ui_size", { desc: null }),
        group("textbox_ui_size"),
        group("send_message_button_type", { desc: null }),
        group("show_resend_button"),
        group("font_family", { desc: null }),
        group("ui_language", { desc: null, languages: "ui" }),
        group("theme"),
        text("tray_section_label", { desc: "tray_section_desc" }),
        text("hexagram_section_label"),
        group("tray_companion_hexagram"),
        group("tray_companion_edge", { under: "tray_companion_hexagram" }),
        group("tray_companion_monitor", { under: "tray_companion_hexagram" }),
        group("tray_companion_position"),
        group("tray_companion_peek"),
        text("section_label_reading_aids", { namespace: "others" }),
        group("auto_clear_the_message_box", { desc: null, namespace: "others" }),
        group("convert_message_to_romaji", { namespace: "others" }),
        group("convert_message_to_hiragana", { desc: null, namespace: "others" }),
    ]),
    ...onPage("hotkeys", [
        text("section_label_quick_chat"),
        text("section_label_toggles"),
        text("section_label_stop"),
        text("talk_ai_section_label", { desc: "talk_ai_section_desc" }),
        group("toggle_vrct_visibility", { desc: null }),
        group("toggle_translation", { desc: null, values: { translation: ["main_page.translation"] } }),
        group("toggle_transcription_send", { desc: null, values: { transcription_send: ["main_page.transcription_send"] } }),
        group("toggle_transcription_receive", { desc: null, values: { transcription_receive: ["main_page.transcription_receive"] } }),
        group("stop_voice", { desc: null }),
        group("toggle_voice_mute", { desc: null }),
        group("toggle_voice_switch", { desc: null, id: "toggle_tts", values: { name: ["main_page.tts", "main_page.rvc"] } }),
        group("talk_ai_stop", { desc: null }),
        group("talk_ai_interrupt", { desc: null }),
        group("talk_ai_end_turn", { desc: null }),
        group("talk_ai_resume", { desc: null }),
        group("saved_phrases_pointer"),
    ]),
    // The Updater page's own texts are under app_update; the update channel's are under config_page
    // (#1537).
    ...onPage("updater", [
        group("release_channel"),
    ]),
    ...onPage("advanced_settings", [
        text("section_label_osc"),
        text("section_label_logs"),
        text("section_label_config_file"),
        text("section_label_telemetry"),
        group("telemetry"),
        text("section_label_gpu_check"),
        group("osc_ip_address", { desc: null }),
        group("osc_port", { desc: null }),
        group("osc_query"),
        group("open_config_filepath", { desc: null }),
        group("enable_websocket", { desc: null }),
        group("websocket_host"),
        group("websocket_tls_cert_file"),
        group("websocket_tls_key_file"),
        group("websocket_speaker_names"),
        group("websocket_token"),
        group("websocket_port", { desc: null }),
        group("websocket_url", { desc: null }),
        group("enable_obs_browser_source"),
        group("obs_browser_source_url"),
        group("obs_browser_source_port", { desc: null }),
        group("obs_browser_source_max_messages"),
        group("obs_browser_source_display_duration"),
        group("obs_browser_source_fadeout_duration"),
        group("obs_browser_source_font_size"),
        group("obs_browser_source_font_color", { desc: null }),
        group("obs_browser_source_font_outline_thickness"),
        group("obs_browser_source_font_outline_color", { desc: null }),
        text("section_label_rvc"),
        group("rvc_block_ms"),
        group("auto_export_message_logs", { namespace: "others" }),
    ]),
    ...onPage("experimental_features", [
        text("section_label"),
        setting({ id: "experimental_features.saved_phrases", label: "config_page.experimental_features.items.saved_phrases.label", desc: "config_page.experimental_features.items.saved_phrases.desc", texts: ["config_page.experimental_features.items.saved_phrases.label", "config_page.experimental_features.items.saved_phrases.desc"] }),
        setting({ id: "experimental_features.saved_phrases.page", label: "config_page.experimental_features.items.saved_phrases.page.label", desc: "config_page.experimental_features.items.saved_phrases.page.desc", texts: ["config_page.experimental_features.items.saved_phrases.page.label", "config_page.experimental_features.items.saved_phrases.page.desc"], under: "experimental_features.saved_phrases" }),
        setting({ id: "experimental_features.talk_ai_proxy", label: "config_page.experimental_features.items.talk_ai_proxy.label", desc: "config_page.experimental_features.items.talk_ai_proxy.desc", texts: ["config_page.experimental_features.items.talk_ai_proxy.label", "config_page.experimental_features.items.talk_ai_proxy.desc"] }),
        setting({ id: "experimental_features.avatar_parameters", label: "config_page.experimental_features.items.avatar_parameters.label", desc: "config_page.experimental_features.items.avatar_parameters.desc", texts: ["config_page.experimental_features.items.avatar_parameters.label", "config_page.experimental_features.items.avatar_parameters.desc"] }),
        setting({ id: "experimental_features.vr_panel", label: "config_page.experimental_features.items.vr_panel.label", desc: "config_page.experimental_features.items.vr_panel.desc", texts: ["config_page.experimental_features.items.vr_panel.label", "config_page.experimental_features.items.vr_panel.desc"] }),
        setting({ id: "experimental_features.vr_panel.reset_launcher", label: "config_page.experimental_features.items.vr_panel.reset_launcher.label", desc: "config_page.experimental_features.items.vr_panel.reset_launcher.desc", texts: ["config_page.experimental_features.items.vr_panel.reset_launcher.label", "config_page.experimental_features.items.vr_panel.reset_launcher.desc"], under: "experimental_features.vr_panel" }),
    ]),
]);
