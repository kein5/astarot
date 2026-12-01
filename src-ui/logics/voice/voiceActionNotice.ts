import i18next from "i18next";
import { sessionRegistry } from "@store";
import { notices } from "../common/useNotificationStatus.ts";
import { voiceErrorText } from "../errors/errorText.ts";

// The top bar's stop and the route's mute and resume. They are pressed from the top bar, a hotkey,
// the tray or the route's page, often away from the settings page that shows the voice's error, so
// a refusal of one is said where the user is as well: a notice that names the page to check
// (#1328). The request that was refused says it (useStopVoice.ts, useVoice.ts).

const t = (key: string, values?: Record<string, unknown>) => i18next.t(key, values);

export const sayRefusedVoiceAction = (endpoint: string, code: string): void => {
    // After the engine stops, its own notice already says so.
    if (code === "backend_unavailable" && !sessionRegistry.backend_subprocess) return;
    const page = t(endpoint === "/run/stop_voice" ? "main_page.tts" : "voice_ui.mute_row");
    notices.error(voiceErrorText(code, page, t, key => i18next.exists(key)), { category_id: `voice_action:${endpoint}` });
};
