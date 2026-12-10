import { useEffect, useRef } from "react";
import { useI18n } from "@useI18n";
import { useIsBackendReady, useNotificationStatus } from "@logics_common";
import { sessionRegistry } from "@store";
import { useTalkAiSession } from "../../../logics/talk_ai/useTalkAiSession.ts";
import { errorKeys, isActive } from "../../../logics/talk_ai/talkAi.ts";
import { partnerIsLocal } from "../../../logics/talk_ai/talkView.ts";
import { isSettingsWindowOpen, settingsHaveAWindow } from "../../../logics/common/settingsWindow.ts";

// How often the open conversation's status is asked for: whether the screen is being sent, which
// the core says only when asked, and the voice's, which an answer may have read just before it
// changed. The core's notices (/run/talk_ai_status) say when it is ready, when the voice starts to
// be sent (RR-16) and when it ends.
export const TALK_AI_POLL_MS = 1000;

// Says once why a conversation ended when it ended by a failure (the settings page may be closed by
// then), in the window where `here` answers true at that moment. Every window sees the same status
// (#1498), so only one of them may say it.
const useFailureNotice = (here: () => Promise<boolean>) => {
    const { t } = useI18n();
    const { view } = useTalkAiSession();
    const { showNotification_Error } = useNotificationStatus();
    const previous = useRef(view.status.phase);
    const latest = useRef(here);
    latest.current = here;
    useEffect(() => {
        const before = previous.current;
        previous.current = view.status.phase;
        if (view.status.phase !== "failed" || (before !== "connecting" && before !== "ready")) return;
        const code = view.status.error ?? "other";
        const words = t("talk_ai.ended_with_error", { reason: t(errorKeys(code, partnerIsLocal(view)), { code: view.status.error ?? "-" }) });
        void latest.current().then(shown => { if (shown) showNotification_Error(words, { category_id: "talk_ai_failed" }); });
    }, [view.status.phase, view.status.error]);
};

// The main window does not say it while the settings window is open: the conversation is started,
// and its reason shown, on the settings window's Talk AI page, so the notice goes there. When the
// settings have no window of their own (a browser), or it is closed, the main window says it.
const mainWindowSaysIt = async (): Promise<boolean> =>
    !settingsHaveAWindow() || !(await isSettingsWindowOpen().catch(() => false));
const settingsWindowSaysIt = async (): Promise<boolean> => true;

// The main window's: keeps the Talk AI status current while a conversation is open, for every window
// (the settings window is sent the answers, ui_state.rs), and says why it ended by a failure while the
// settings window is not open.
export const TalkAiController = () => {
    const { view, poll } = useTalkAiSession();
    const open = isActive(view.status) || view.pending === "start" || view.pending === "audio" || view.pending === "screen";
    useEffect(() => {
        if (!open) return;
        const timer = setInterval(() => { if (!sessionRegistry.backend_stopped) void poll(); }, TALK_AI_POLL_MS);
        return () => clearInterval(timer);
    }, [open, poll]);
    useFailureNotice(mainWindowSaysIt);
    return null;
};

// The settings window's: reads the status once it is connected, so a conversation already open shows
// its band at once, and says why a conversation ended by a failure while this window is open. It does
// not poll: the main window does, and this window is sent the answers.
export const TalkAiViewController = () => {
    const { poll } = useTalkAiSession();
    const { currentIsBackendReady } = useIsBackendReady();
    const ready = currentIsBackendReady.data === true;
    useEffect(() => { if (ready) void poll(); }, [ready, poll]);
    useFailureNotice(settingsWindowSaysIt);
    return null;
};
