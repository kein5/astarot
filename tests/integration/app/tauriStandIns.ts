// Answers to the Tauri commands the app calls besides the core's, as a desktop without the
// features of the app's shell would give them (ADR-017): no Quick Chat window, caption window,
// companion, VR panel, screen sharing or updater. A command without an answer here is recorded,
// and the tests fail on it, so a new command the app calls is noticed instead of answered by
// accident.
//
// The page is the main window, with the settings as its page: in a browser there is no settings
// window, so its view of the core (settings_view_open) is never asked for. The main window tells
// the shell only what it alone works out (the companion's switches and the menu's words,
// companion_publish); the shell reads the settings the other windows show from the core (#1352),
// so nothing here stands in for that.

export interface IntegrationRecord {
    // Commands this file has no answer for.
    unknown: string[];
    // Links the app asked the system to open.
    opened: string[];
}

declare global {
    interface Window {
        __integration: IntegrationRecord;
        // Answers a run puts before the page loads, over the ones below: the documentation's
        // screenshots show the app's version and a desktop that can draw the caption window.
        __integrationAnswers?: Record<string, unknown>;
    }
}

const answers: Record<string, unknown> = {
    get_font_list: ["Noto Sans", "Noto Sans JP"],
    pick_folder: null,
    pick_file: null,
    caption_overlay_supported: false,
    // The hexagram can come out here: the settings say nothing of Wayland (#1503).
    companion_hexagram_supported: true,
    screencast_support: { supported: false, active: false },
    quick_chat_shortcut_platform: "x11",
    // Nothing waits in the Quick Chat window or the companion.
    quick_chat_take: null,
    companion_take: [],
    companion_monitors: [],
    // The page is the main window, in sight as a page in a browser is (decision set 311).
    main_window_in_sight: true,
    app_update_info: { kind: "development", mode: "disabled", channel: "stable", current_version: "0.0.0", package_manager: null },
};

// Commands that only change something in the shell; they answer nothing. companion_publish takes
// the switches and the menu's words, companion_publish_resources the hexagram's figure of what the
// app uses (#1924).
const settings = new Set([
    "companion_publish", "companion_publish_resources", "companion_close_hides", "companion_handle_layout", "companion_panel_hide",
    "companion_panel_toggle", "companion_hide_main", "companion_show_main", "companion_peek", "caption_overlay_set", "caption_overlay_update",
    "quick_chat_hide", "main_window_restore", "set_vr_panel_window", "vr_panel_state_push",
    "vr_panel_send", "screencast_stop", "app_restart",
]);

// The window is the page: its size and scale are those the browser gives the page, in physical
// pixels as Tauri answers them. The app divides them by the page's scale for its breakpoint
// (src-ui/logics/common/useWindow.ts), so a fixed answer would turn a browser with a scale of 2
// into a narrow window.
function windowAnswers(): Record<string, unknown> {
    const scale = window.devicePixelRatio || 1;
    const size = { width: Math.round(window.innerWidth * scale), height: Math.round(window.innerHeight * scale) };
    return {
        is_visible: true, is_focused: true, is_minimized: false, is_maximized: false, is_fullscreen: false, is_decorated: true,
        scale_factor: scale, inner_size: size, outer_size: size,
        inner_position: { x: 0, y: 0 }, outer_position: { x: 0, y: 0 }, title: "ASTAROT", theme: "dark",
    };
}

export function standIn(command: string, payload: Record<string, unknown>): unknown {
    const given = window.__integrationAnswers ?? {};
    if (command in given) return given[command];
    if (command in answers) return answers[command];
    if (settings.has(command)) return null;
    const [plugin, name = ""] = command.split("|");
    if (plugin === "plugin:window" || plugin === "plugin:webview") {
        // Setters and listeners of the window answer nothing; its state is that of a shown window.
        const state = windowAnswers();
        return name in state ? state[name] : null;
    }
    if (plugin === "plugin:global-shortcut") return name === "is_registered" ? false : null;
    if (plugin === "plugin:opener") {
        window.__integration.opened.push(String(payload.url ?? payload.path ?? ""));
        return null;
    }
    if (plugin === "plugin:app" && name === "version") return "0.0.0";
    window.__integration.unknown.push(command);
    return null;
}
