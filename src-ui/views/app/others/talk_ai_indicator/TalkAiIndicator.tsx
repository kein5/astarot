import { useEffect } from "react";
import { useI18n } from "@useI18n";
import { useTalkAiSession } from "../../../../logics/talk_ai/useTalkAiSession.ts";
import { useTalkAiProxy } from "../../../../logics/talk_ai/useTalkAiProxy.ts";
import { isActive, isProxy } from "../../../../logics/talk_ai/talkAi.ts";
import { canResume, canStopAnswer, proxyReadout } from "../../../../logics/talk_ai/talkAiProxy.ts";
import { ProxyStateMark } from "../../../companion_panel/ProxyStateMark.tsx";
import { partnerName } from "../../../../logics/talk_ai/talkView.ts";
import { isSettingsWindow } from "../../../../logics/common/settingsWindow.ts";
import { useOpenSettings } from "../../../../logics/common/useOpenSettings.ts";
import { Badge, Button } from "../../../kit/index.ts";
import * as styles from "./TalkAiIndicator.css.ts";

// What Talk AI is sending, above the main page and the settings alike, for as long as a
// conversation is open (ADR-018, 2.4): whom it talks with, that the voice goes, and the screen
// when it is shared, with the way to end it. The main window and the settings window each draw it
// under their title bar (#1498), from the core's status: whom the conversation is with comes from
// there, so a window that did not start it says the same. The voice and the screen start only once
// this says so: they are asked for from this component's effects, which run after it is drawn
// (indicator_visible, docs/spec/ipc-protocol.md). Only the window that started the conversation
// holds the voice and the screen the user consented to (audio, screen), so only that window asks.
//
// The band tells its states apart by their words and their mark, not by colour alone (#1499):
// connecting is a hollow ring that pulses (still where motion is reduced), sending is a filled dot,
// and a shared screen has a screen mark of its own. An answer played into the virtual microphone,
// where others hear it, is said by a badge. Beside "End conversation" are the conversation's own
// controls (Stop the answer, and Done speaking where the service waits for it); "Stop speech" in
// the top bar stays for text to speech (decided on 2026-11-29 in PR #1497 ★5). From the main window
// a button opens the Talk AI page in the settings.
export const TalkAiIndicator = () => {
    const { t } = useI18n();
    const { view, sendAudio, sendScreen, stop, interrupt, endTurn } = useTalkAiSession();
    const openSettings = useOpenSettings();
    const { status, audio, screen, pending } = view;
    const shown = isActive(status) || pending === "start" || audio !== null;
    const name = partnerName(view);
    const source = status.screen_source ?? screen?.source ?? null;

    useEffect(() => { if (shown && status.phase === "ready" && audio) sendAudio(); }, [shown, status.phase, status.session_id, audio, sendAudio]);
    useEffect(() => { if (shown && status.phase === "ready" && screen && !screen.sent) sendScreen(); }, [shown, status.phase, screen, sendScreen]);

    if (!shown) return null;
    if (isProxy(status)) return <ProxyBand />;
    const connecting = status.phase !== "ready";
    const sending = connecting ? undefined : source ? "voice_screen" : "voice";
    return <div className={styles.bar} role="status" aria-live="polite" data-talk-ai-indicator={connecting ? "connecting" : "sending"} data-sending={sending}>
        <span className={styles.mark} data-state={connecting ? "connecting" : "sending"} aria-hidden="true" />
        <p className={styles.words}>
            <span className={styles.name}>{t("talk_ai.indicator.title")}</span>
            <span>{connecting ? t("talk_ai.indicator.connecting", { name }) : t("talk_ai.indicator.voice", { name })}</span>
            {!connecting && source && <span className={styles.screen} data-sent="screen">
                <svg className={styles.screenMark} viewBox="0 0 16 16" aria-hidden="true">
                    <rect x="1.5" y="2.5" width="13" height="9" rx="1.5" />
                    <path d="M5.5 14h5M8 11.5V14" />
                </svg>
                {t("talk_ai.indicator.screen", { source: t(`talk_ai.screen.source.${source}`) })}
            </span>}
            {status.share_output && <Badge tone="warning" mark="alert" data-sent="virtual_mic">{t("talk_ai.indicator.virtual_mic")}</Badge>}
        </p>
        <div className={styles.actions}>
            {!connecting && <Button size="compact" onClick={() => void interrupt()}>{t("talk_ai.interrupt")}</Button>}
            {!connecting && status.manual_turns && <Button size="compact" onClick={() => void endTurn()}>{t("talk_ai.end_turn")}</Button>}
            <Button tone="danger" size="compact" disabled={pending === "stop"} onClick={() => void stop()}>
                {t("talk_ai.stop")}
            </Button>
            {!isSettingsWindow() && <Button tone="quiet" size="compact" onClick={() => openSettings({ page: "talk_ai" })}>
                {t("talk_ai.indicator.settings")}
            </Button>}
        </div>
    </div>;
};

// The band of a proxy session (#1565): that the proxy answers people around the user into the
// virtual microphone, what it does now by its words and a mark of its own (never by colour alone),
// and its controls: "Stop the answer" while it decides or speaks, "Resume" while it holds back or is
// paused by its limit, and "End proxy conversation". Nothing of what was heard or said is shown here.
const ProxyBand = () => {
    const { t } = useI18n();
    const { view, stop } = useTalkAiSession();
    const { stopAnswer, resume } = useTalkAiProxy();
    const openSettings = useOpenSettings();
    const { status } = view;
    const state = proxyReadout(status);
    const connecting = state === "connecting";
    return <div className={styles.bar} role="status" aria-live="polite" data-talk-ai-indicator={connecting ? "connecting" : "proxy"} data-proxy-state={state}>
        <span className={styles.mark} data-state={connecting ? "connecting" : "sending"} aria-hidden="true" />
        <p className={styles.words}>
            <span className={styles.name}>{t("talk_ai.proxy.title")}</span>
            {connecting
                ? <span>{t("talk_ai.proxy.state.connecting")}</span>
                : <span className={styles.screen}>
                    <ProxyStateMark state={status.proxy_state} />
                    {t(`companion.talk_ai.proxy_state.${status.proxy_state ?? "listening"}`)}
                </span>}
            {status.share_output && <Badge tone="warning" mark="alert" data-sent="virtual_mic">{t("talk_ai.indicator.virtual_mic")}</Badge>}
        </p>
        <div className={styles.actions}>
            {canStopAnswer(state) && <Button size="compact" onClick={() => void stopAnswer()}>{t("talk_ai.proxy.stop_answer")}</Button>}
            {canResume(state) && <Button size="compact" onClick={() => void resume()}>{t("talk_ai.proxy.resume")}</Button>}
            <Button tone="danger" size="compact" disabled={view.pending === "stop"} onClick={() => void stop()}>{t("talk_ai.proxy.stop")}</Button>
            {!isSettingsWindow() && <Button tone="quiet" size="compact" onClick={() => openSettings({ page: "talk_ai" })}>
                {t("talk_ai.indicator.settings")}
            </Button>}
        </div>
    </div>;
};
