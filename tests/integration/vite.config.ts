// The app's own build (vite.config.js) with the main window, its Tauri IPC replaced
// (app/index.html), two sample pages for the user guide's screenshots and the hexagram's page.
// Built into build/integration/ui and served by `vite preview` for the tests.
import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import type { UserConfig } from "vite";
import app from "../../vite.config.js";

const here = path.dirname(fileURLToPath(import.meta.url));
export const PORT = 4317;

export default defineConfig(async env => {
    const base: UserConfig = await (typeof app === "function" ? app(env) : app);
    return {
        ...base,
        root: path.resolve(here, "app"),
        build: {
            ...base.build,
            outDir: path.resolve(here, "../../build/integration/ui"),
            emptyOutDir: true,
            // Two pages draw the caption window and the VR panel's flow window from sample data,
            // for the user guide's screenshots (docsScreenshots.spec.ts); one draws the tray
            // companion's hexagram out at an edge, for its layout (hexagramLayout.spec.ts); one draws the AI's avatar.
            rollupOptions: { input: {
                main: path.resolve(here, "app/index.html"),
                caption_overlay: path.resolve(here, "app/caption-overlay.html"),
                vr_flow: path.resolve(here, "app/vr-flow.html"),
                // The VR panel's route window in its tallest state (vrRoutesWindow.spec.ts, #1077).
                vr_routes: path.resolve(here, "app/vr-routes.html"),
                companion_handle: path.resolve(here, "app/companion-handle.html"),
                // The AI's avatar drawing a VRM made in the page (avatarOverlay.spec.ts, #977).
                avatar_overlay: path.resolve(here, "app/avatar-overlay.html"),
            } },
        },
        preview: { host: "127.0.0.1", port: PORT, strictPort: true },
    };
});
