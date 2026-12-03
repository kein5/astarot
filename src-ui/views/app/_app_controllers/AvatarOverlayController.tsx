import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useI18n } from "@useI18n";
import { useIsBackendReady, useNotificationStatus } from "@logics_common";
import { useTalkAi } from "@logics_configs";
import { useTalkAiSession } from "../../../logics/talk_ai/useTalkAiSession.ts";
import { isActive, isProxy } from "../../../logics/talk_ai/talkAi.ts";
import { useTalkAiAvatar } from "../../../logics/avatarOverlay/useTalkAiAvatar.ts";
import { avatarProblemKey, avatarWindow } from "../../../logics/avatarOverlay/avatarSettings.ts";
import { failureRun, windowFailureKey } from "../../../logics/common/windowFailures.ts";
import type { FailureRun, WindowStep } from "../../../logics/common/windowFailures.ts";
import { useTauriListener } from "../../../logics/common/useTauriListener.ts";
import { useLatestAsync } from "../../../logics/common/useLatestAsync.ts";

// How often, and how far apart, a failed close is asked again.
const CLOSE_RETRIES = 3;
const CLOSE_RETRY_MS = 1000;

// The AI's avatar over the desktop (#977): while the setting is on, a VRM file is chosen and a
// conversation with the talk AI is open, the avatar's window shows, and the core's cues are handed
// to it. A proxy session is not the AI's own conversation (it answers in the user's voice), so the
// avatar does not show for it. The window only draws; what it shows is decided here and in the core.
export const AvatarOverlayController = () => {
    const { t } = useI18n();
    const { currentTalkAiAvatarOverlay, currentTalkAiAvatarModel, currentTalkAiAvatarCorner, currentTalkAiAvatarSize } = useTalkAi();
    const { view } = useTalkAiSession();
    const { recent, count } = useTalkAiAvatar();
    const { currentIsBackendReady } = useIsBackendReady();
    const { showNotification_Error } = useNotificationStatus();
    const [supported, setSupported] = useState(false);
    // A window that cannot be opened or updated is said once, until it works again (#397).
    const failures = useRef<Record<WindowStep | "close", FailureRun> | null>(null);
    failures.current ??= { open: failureRun(), update: failureRun(), close: failureRun() };
    const failure = failures.current;
    const notifyFailure = (step: WindowStep, error: unknown) => failure[step].failed(() => showNotification_Error(
        t(windowFailureKey("avatar_overlay", step, error)), { category_id: `avatar_overlay_${step}_failed` }));

    const asking = useLatestAsync();
    useEffect(() => {
        // The avatar needs what the captions need: a window above a full-screen game.
        void asking.run(() => invoke("caption_overlay_supported"), value => setSupported(value === true), () => {});
    }, [asking]);

    const conversation = isActive(view.status) && !isProxy(view.status);
    const shown = avatarWindow({
        supported, ready: currentIsBackendReady.data === true, enabled: currentTalkAiAvatarOverlay.data, model: currentTalkAiAvatarModel.data,
        corner: currentTalkAiAvatarCorner.data, size: currentTalkAiAvatarSize.data, conversation,
    });
    const open = shown.open;
    // A close that failed is asked again, a few times, so the avatar does not stay on the screen
    // after the user turned it off or the conversation ended; then the user is told.
    const [closeRetry, setCloseRetry] = useState(0);

    useEffect(() => {
        if (!supported) return undefined;
        // A request that a newer one replaced does nothing when it settles: no notice, no retry.
        let current = true;
        let retry: ReturnType<typeof setTimeout> | undefined;
        invoke("avatar_overlay_set", { open, model: shown.model, corner: shown.corner, size: shown.size })
            .then(() => {
                if (!current) return;
                failure.open.succeeded();
                failure.close.succeeded();
            }, error => {
                if (!current) return;
                console.error("The avatar's window could not be changed", error);
                if (open) notifyFailure("open", error);
                else if (closeRetry < CLOSE_RETRIES) retry = setTimeout(() => setCloseRetry(count => count + 1), CLOSE_RETRY_MS);
                else failure.close.failed(() => showNotification_Error(t("common_error.window.avatar_overlay_close_failed"),
                    { category_id: "avatar_overlay_close_failed" }));
            });
        return () => {
            current = false;
            clearTimeout(retry);
        };
    }, [supported, open, shown.model, shown.corner, shown.size, closeRetry]);
    // Each new wish starts the retries again.
    useEffect(() => { setCloseRetry(0); }, [open]);

    // Each cue the core sends while the window is open, in order, also several that came between
    // two draws. When the window opens it gets the last cue of this conversation, so it starts from
    // what the avatar shows now and never from an earlier conversation's.
    // The number of the last cue handed over; null until the window has its first since it opened.
    const sent = useRef<number | null>(null);
    // Counts the times the window was closed: a cue still waiting to be handed over when it closed
    // is dropped, so it cannot reach the next window.
    const closings = useRef(0);
    const handing = useRef(Promise.resolve());
    const session = view.status.session_id;
    useEffect(() => {
        if (!open) {
            if (sent.current !== null) closings.current += 1;
            sent.current = null;
            return;
        }
        const opening = closings.current;
        const after = sent.current;
        const due = after === null
            ? recent.filter(entry => entry.session === session).slice(-1)
            : recent.filter(entry => entry.number > after);
        sent.current = count;
        for (const { cue } of due) {
            handing.current = handing.current.then(() => opening === closings.current ? invoke("avatar_overlay_cue", { cue }) : undefined).then(() => failure.update.succeeded(), error => {
                console.error("The avatar's cue could not be handed over", error);
                notifyFailure("update", error);
            });
        }
    }, [open, count]);

    // The avatar's window could not show the model: why, in the user's words.
    useTauriListener<unknown>("avatar-overlay-problem", ({ payload }) => {
        showNotification_Error(t(avatarProblemKey(payload)), { category_id: "avatar_overlay_model_failed" });
    }, { enabled: supported, onError: () => {} });

    return null;
};
