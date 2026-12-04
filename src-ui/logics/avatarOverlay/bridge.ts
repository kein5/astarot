import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

// What the avatar's window reads (src-tauri/src/avatar_overlay.rs, Snapshot): the model's revision,
// and the cues after the one it read last. `reset`: cues were dropped, so only the last counts.
export interface AvatarSnapshot {
    model_revision: number;
    has_model: boolean;
    last_cue: number;
    reset: boolean;
    cues: unknown[];
}

export interface AvatarOverlayBridge {
    snapshot: (after: number) => Promise<AvatarSnapshot>;
    // The VRM file the main window named, as bytes.
    model: () => Promise<ArrayBuffer>;
    // The model could not be shown: the main window says why.
    report: (code: string) => Promise<unknown>;
    onChanged: (callback: () => void) => Promise<UnlistenFn>;
}

// The avatar page's side. The notice carries no data: the cues and the model are read through
// native commands that check this window's label.
export const avatarOverlayBridge: AvatarOverlayBridge = {
    snapshot: after => invoke<AvatarSnapshot>("avatar_overlay_snapshot", { after }),
    model: () => invoke<ArrayBuffer>("avatar_overlay_model"),
    report: code => invoke("avatar_overlay_report", { code }),
    onChanged: callback => listen("avatar-overlay-changed", () => callback()),
};
