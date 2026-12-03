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

// The AI's avatar over the desktop (#977): while the setting is on, a VRM file is chosen and a
// conversation with the talk AI is open, the avatar's window shows, and the core's cues are handed
// to it. A proxy session is not the AI's own conversation (it answers in the user's voice), so the
// avatar does not show for it. The window only draws; what it shows is decided here and in the core.
export const AvatarOverlayController = () => {
    const { t } = useI18n();
    const { currentTalkAiAvatarOverlay, currentTalkAiAvatarModel, currentTalkAiAvatarCorner, currentTalkAiAvatarSize } = useTalkAi();
    const { view } = useTalkAiSession();
    const { cue, count } = useTalkAiAvatar();
    const { currentIsBackendReady } = useIsBackendReady();
    const { showNotification_Error } = useNotificationStatus();
    const [supported, setSupported] = useState(false);
    // A window that cannot be opened or updated is said once, until it works again (#397).
    const failures = useRef<Record<WindowStep, FailureRun> | null>(null);
    failures.current ??= { open: failureRun(), update: failureRun() };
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

    useEffect(() => {
        if (!supported) return;
        invoke("avatar_overlay_set", { open, model: shown.model, corner: shown.corner, size: shown.size })
            .then(() => failure.open.succeeded(), error => {
                console.error("The avatar's window could not be changed", error);
                // Closing a window that is gone needs no notice; opening one that fails does.
                if (open) notifyFailure("open", error);
            });
    }, [supported, open, shown.model, shown.corner, shown.size]);

    // Each cue the core sends, while the window is open. The last one is handed over again when the
    // window opens, so it starts from what the avatar shows now.
    useEffect(() => {
        if (!open) return;
        invoke("avatar_overlay_cue", { cue }).then(() => failure.update.succeeded(), error => {
            console.error("The avatar's cue could not be handed over", error);
            notifyFailure("update", error);
        });
    }, [open, count]);

    // The avatar's window could not show the model: why, in the user's words.
    useTauriListener<unknown>("avatar-overlay-problem", ({ payload }) => {
        showNotification_Error(t(avatarProblemKey(payload)), { category_id: "avatar_overlay_model_failed" });
    }, { enabled: supported, onError: () => {} });

    return null;
};
