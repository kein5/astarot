import { useId } from "react";
import { useI18n } from "@useI18n";
import type { TalkAiAction, TalkAiState } from "../../logics/companion/status.ts";
import { Button } from "../kit/index.ts";
import { ProxyStateMark } from "./ProxyStateMark.tsx";
import * as styles from "./TalkAiStrip.css.ts";

// What an open Talk AI conversation sends (#1501): to which service, and each thing that leaves the
// PC in words of its own, so that it is read without the colour. The control panel's strip and the
// pill shown while no ASTAROT window is on screen both say it so.
export const TalkAiSending = ({ talk }: { talk: TalkAiState }) => {
    const { t } = useI18n();
    const name = talk.provider_name;
    // A proxy session (#1565): that it is on and what it does, by fixed codes, never what was said.
    if (talk.proxy) return <>
        <span className={styles.partner}>{t("companion.talk_ai.proxy", { name })}</span>
        {talk.ready && <span className={`${styles.item} ${styles.state}`} data-proxy-state={talk.proxy_state ?? "listening"}>
            <ProxyStateMark state={talk.proxy_state} />
            {t(`companion.talk_ai.proxy_state.${talk.proxy_state ?? "listening"}`)}
        </span>}
        {talk.share_output && <span className={styles.item} data-sent="virtual_mic">{t("companion.talk_ai.virtual_mic")}</span>}
    </>;
    return <>
        <span className={styles.partner}>{t(talk.ready ? "companion.talk_ai.talking" : "companion.talk_ai.connecting", { name })}</span>
        {talk.ready && talk.sending_audio && <span className={styles.item} data-sent="voice">{t("companion.talk_ai.voice")}</span>}
        {talk.ready && talk.sending_screen && <span className={styles.item} data-sent="screen">{t("companion.talk_ai.screen")}</span>}
        {talk.share_output && <span className={styles.item} data-sent="virtual_mic">{t("companion.talk_ai.virtual_mic")}</span>}
    </>;
};

// A proxy session decides or speaks an answer: "Stop the answer" applies. It holds back or is paused
// by its limit: "Resume" applies (#1565).
const proxyAnswers = (talk: TalkAiState) => talk.proxy_state === "thinking" || talk.proxy_state === "answering";
const proxyWaits = (talk: TalkAiState) => talk.proxy_state === "yielded" || talk.proxy_state === "rate_limited";

// Talk AI's strip at the top of the control panel, while a conversation is open (#1501, decided on
// 2026-11-29 in PR #1497 ★1 and ★2): what is sent, and the conversation's controls. Starting one
// stays on the Talk AI page, where the user consents to it (ADR-018).
export const TalkAiStrip = ({ talk, ask }: { talk: TalkAiState | undefined; ask: (action: TalkAiAction) => unknown }) => {
    const { t } = useI18n();
    const titleId = useId();
    if (!talk?.active) return null;
    return (
        <section className={styles.strip} aria-labelledby={titleId} data-talk-ai-strip={talk.ready ? "sending" : "connecting"}>
            <h2 id={titleId} className={styles.title}>
                <span className={styles.mark} aria-hidden="true" />
                {t(talk.proxy ? "talk_ai.proxy.title" : "talk_ai.indicator.title")}
            </h2>
            <p role="status" className={styles.words}><TalkAiSending talk={talk} /></p>
            <div className={styles.actions}>
                <Button tone="danger" size="compact" onClick={() => ask("talk_ai_stop")}>{t(talk.proxy ? "talk_ai.proxy.stop" : "talk_ai.stop")}</Button>
                {talk.ready && (!talk.proxy || proxyAnswers(talk)) && <Button size="compact" onClick={() => ask("talk_ai_interrupt")}>{t("talk_ai.interrupt")}</Button>}
                {talk.ready && talk.proxy && proxyWaits(talk) && <Button size="compact" onClick={() => ask("talk_ai_resume")}>{t("talk_ai.proxy.resume")}</Button>}
                {talk.ready && !talk.proxy && talk.manual_turns && <Button size="compact" onClick={() => ask("talk_ai_end_turn")}>{t("talk_ai.end_turn")}</Button>}
            </div>
        </section>
    );
};
