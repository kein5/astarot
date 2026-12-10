import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { CompanionAction, CompanionStatus } from "./status.ts";

// Whether the hexagram is out at its edge, where its centre is inside its window and the window's
// size (CSS px), and whether it is leaving, sliding back behind its edge (#1500). The size is 0
// while it is in. peek: it came out for a moment on its own, without the pointer (#1502); missing
// from a shell that does not say it (#1522).
export type HandleLayout = { out: boolean; edge: string; x: number; y: number; width: number; height: number; leaving: boolean; peek?: boolean };

// What the app uses of the PC now, as the hexagram shows it (#1924): its one figure with its name
// ("VRAM 3.2 GB"; empty while there is none), the level its rings are drawn in, and all of it in
// words. The main window sends it while the hexagram is on (CompanionController).
export type CompanionResources = { value: string; level: "within" | "over_line" | "nearly_full" | null };

// The companion panel and the hexagram at the screen's edge. Events carry no data: both read the
// state back through a command that checks their window label.
export type CompanionBridge = {
    status: () => Promise<CompanionStatus>;
    // open_main and open_settings bring the main window or the settings window (#1236) forward;
    // quit, from the panel only, ends the app as the tray menu's Quit does (#1538).
    request: (action: CompanionAction | "open_main" | "open_settings" | "quit") => Promise<unknown>;
    hide: () => Promise<unknown>;
    togglePanel: () => Promise<unknown>;
    // The hexagram's window shows only while it is out; the app tells it when that changes.
    layout: () => Promise<HandleLayout>;
    // The hexagram has slid back behind its edge: its window may hide (#1500).
    retracted: () => Promise<unknown>;
    onLayout: (callback: () => void) => Promise<UnlistenFn>;
    onChanged: (callback: () => void) => Promise<UnlistenFn>;
    onOpened: (callback: () => void) => Promise<UnlistenFn>;
    // The hexagram reads what the app uses again each time the main window says it changed.
    resources: () => Promise<CompanionResources | null>;
    onResources: (callback: () => void) => Promise<UnlistenFn>;
};

export const companionBridge: CompanionBridge = {
    status: () => invoke<CompanionStatus>("companion_status"),
    request: action => invoke("companion_request", { action }),
    hide: () => invoke("companion_panel_hide"),
    togglePanel: () => invoke("companion_panel_toggle"),
    layout: () => invoke<HandleLayout>("companion_handle_layout"),
    retracted: () => invoke("companion_handle_retracted"),
    onLayout: callback => listen("companion-handle-changed", () => callback()),
    onChanged: callback => listen("companion-changed", () => callback()),
    onOpened: callback => listen("companion-opened", () => callback()),
    resources: () => invoke<CompanionResources | null>("companion_resources"),
    onResources: callback => listen("companion-resources-changed", () => callback()),
};
