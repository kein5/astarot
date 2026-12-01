import { useLayoutEffect, useState } from "react";
import { useI18n } from "@useI18n";
import { companionBridge, type CompanionBridge } from "../../logics/companion/bridge.ts";
import type { CompanionStatus } from "../../logics/companion/status.ts";
import { applyThemeTokens, themeSetting, themeTokens } from "../../logics/theme/themes.ts";
import { startupTheme } from "../../logics/theme/startupTheme.ts";
import { on, useTauriListeners } from "../../logics/common/useTauriListener.ts";
import { useLatestAsync } from "../../logics/common/useLatestAsync.ts";
import { Button } from "astarot-segal";
import { TalkAiSending } from "../companion_panel/TalkAiStrip.tsx";
import * as styles from "./TalkAiPill.css.ts";

// The Talk AI sending pill (#1501, decided on 2026-11-29 in PR #1497 ★1): while a conversation is
// open and neither the main window nor the settings window is on screen, the shell keeps this small
// window above the others without taking the focus (src-tauri/src/companion/talk_ai.rs). It says
// what leaves the PC and ends the conversation in one press, so the sending band ADR-018 asks for
// stays in sight while ASTAROT lives in the tray. The main window owns the conversation; this page
// reads what it reported and asks it to end.
export const TalkAiPill = ({ bridge = companionBridge }: { bridge?: CompanionBridge }) => {
    const { t, i18n } = useI18n();
    const [status, setStatus] = useState<CompanionStatus | null>(null);
    const savedTheme = JSON.stringify(status?.theme ?? startupTheme() ?? null);
    useLayoutEffect(() => {
        applyThemeTokens(document.documentElement.style, themeTokens(themeSetting(JSON.parse(savedTheme))));
    }, [savedTheme]);

    const reads = useLatestAsync();
    const refresh = () => reads.run(() => bridge.status(), async (next, current) => {
        if (next.language !== i18n.language) await i18n.changeLanguage(next.language);
        if (current()) setStatus(next);
    }, error => console.warn("Talk AI pill could not read the state", error));
    // Without the listener the pill never reads the state and stays hidden; the console says so (#1645 ★2).
    useTauriListeners([on(bridge.onChanged, () => { void refresh(); })], { onReady: () => { void refresh(); },
        onError: error => console.warn("Talk AI pill could not listen for changes to the state", error) });

    const talk = status?.talk_ai;
    if (!talk?.active) return null;
    return (
        <main className={styles.pill} aria-label={t(talk.proxy ? "companion.talk_ai.proxy_pill" : "companion.talk_ai.pill", { name: talk.provider_name })}
            data-talk-ai-pill={talk.ready ? "sending" : "connecting"}>
            <span className={styles.mark} aria-hidden="true" />
            <p role="status" className={styles.words}>
                <span className={styles.title}>{t(talk.proxy ? "talk_ai.proxy.title" : "talk_ai.indicator.title")}</span>
                <TalkAiSending talk={talk} />
            </p>
            <Button tone="danger" size="compact" className={styles.stop}
                onClick={() => { bridge.request("talk_ai_stop").catch(error => console.warn("Talk AI could not be ended", error)); }}>
                {t(talk.proxy ? "talk_ai.proxy.stop" : "talk_ai.stop")}
            </Button>
        </main>
    );
};
