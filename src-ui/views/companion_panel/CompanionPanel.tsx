import { useEffect, useId, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { useI18n } from "@useI18n";
import { companionBridge, type CompanionBridge } from "../../logics/companion/bridge.ts";
import { actionFor, MAIN_SCREEN_ORDER, onCount, panelState, switchLabelKey, type CompanionStatus, type PhraseButton, type Switch as SwitchState } from "../../logics/companion/status.ts";
import { savedPhraseNumber } from "../../logics/savedPhrases/savedPhrases.ts";
import { applyThemeTokens, themeSetting, themeTokens } from "../../logics/theme/themes.ts";
import { startupTheme } from "../../logics/theme/startupTheme.ts";
import { on, useTauriListeners } from "../../logics/common/useTauriListener.ts";
import { useLatestAsync } from "../../logics/common/useLatestAsync.ts";
import * as styles from "./CompanionPanel.css.ts";
import { Button, Switch } from "../kit/index.ts";
import { TalkAiStrip } from "./TalkAiStrip.tsx";
import { MIC_MUTED_KEY } from "../../logics/voice/micMuted.ts";

// The tray companion's control panel (Issue #355), there in every run: the main
// screen's feature switches, in its order and under its names (#1235), opened from the tray or from
// the handle beside the captions, and under them the saved phrases with words in them (#445). The
// hidden main window owns the state; this page only shows it and asks. A switch the main window
// cannot turn on brings it forward to say why or to set it up (CompanionController), as the
// hexagram's labels do. A phrase goes out as text typed in the main window does.
export const CompanionPanel = ({ bridge = companionBridge }: { bridge?: CompanionBridge }) => {
    const { t, i18n } = useI18n();
    const [status, setStatus] = useState<CompanionStatus | null>(null);
    const first = useRef<HTMLButtonElement>(null);
    const titleId = useId(), switchId = useId(), phrasesId = useId();
    // Until the main window's report comes, the theme the shell gave the page (#1259).
    const savedTheme = JSON.stringify(status?.theme ?? startupTheme() ?? null);

    useLayoutEffect(() => {
        applyThemeTokens(document.documentElement.style, themeTokens(themeSetting(JSON.parse(savedTheme))));
    }, [savedTheme]);

    // Of reads that cross, the newest has the last word; one that opened the panel still focuses
    // its first switch while the panel is there.
    const reads = useLatestAsync();
    const refresh = async (focus = false) => {
        await reads.run(() => bridge.status(), async (next, current) => {
            if (next.language !== i18n.language) await i18n.changeLanguage(next.language);
            if (current()) setStatus(next);
        }, error => console.warn("Companion panel could not read the state", error));
        if (focus && reads.live()) first.current?.focus();
    };
    // The first read waits for both listeners, so no change is missed in between.
    useTauriListeners([on(bridge.onChanged, () => refresh()), on(bridge.onOpened, () => refresh(true))],
        { onReady: () => { void refresh(true); }, onError: () => {} });

    useEffect(() => {
        const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") bridge.hide().catch(() => {}); };
        window.addEventListener("keydown", onKey);
        return () => window.removeEventListener("keydown", onKey);
    }, [bridge]);

    const state = panelState(status);
    const ready = status?.ready === true;
    const ask = (action: Parameters<CompanionBridge["request"]>[0]) =>
        bridge.request(action).catch(error => console.warn("Companion request failed", error));

    return (
        <main className={styles.panel} aria-labelledby={titleId}>
            <header className={styles.header}>
                <h1 id={titleId} className={styles.title}>ASTAROT</h1>
                <p role="status" className={styles.state} data-state={state}>
                    <span className={styles.dot} aria-hidden="true" />
                    {t(`companion.state_${state}`, { count: onCount(status) })}
                </p>
            </header>
            {/* While a Talk AI conversation is open: what it sends, and how to end it (#1501). */}
            <TalkAiStrip talk={status?.talk_ai} ask={ask} />
            <div className={styles.body}>
                <div className={styles.switches}>
                    {MAIN_SCREEN_ORDER.map((feature, index) => <SwitchRow key={feature} id={`${switchId}-${feature}`}
                        buttonRef={index === 0 ? first : undefined} label={t(switchLabelKey(feature))} value={status?.[feature]}
                        disabled={!ready} onClick={() => ask(actionFor(feature))} t={t} />)}
                </div>
                {!!status?.phrases?.length && <section className={styles.phrases} aria-labelledby={phrasesId}>
                    <h2 id={phrasesId} className={styles.phrasesTitle}>{t("companion.saved_phrases")}</h2>
                    <ul className={styles.phraseList}>
                        {status.phrases.map(phrase => <li key={phrase.id}>
                            <PhraseRow phrase={phrase} disabled={!ready} onClick={() => ask(phrase.id)} t={t} />
                        </li>)}
                    </ul>
                </section>}
            </div>
            <footer className={styles.footer}>
                <Button size="compact" onClick={() => ask("open_main")}>{t("companion.open_main")}</Button>
                <Button size="compact" onClick={() => ask("open_settings")}>{t("companion.open_settings")}</Button>
                <Button size="compact" onClick={() => bridge.hide().catch(() => {})}>{t("companion.close")}</Button>
            </footer>
        </main>
    );
};

type PhraseRowProps = {
    phrase: PhraseButton;
    disabled: boolean;
    onClick: () => void;
    t: (key: string, options?: Record<string, unknown>) => string;
};

// A saved phrase (#445): its slot's number and its words, cut to one line. Its name says what
// pressing it does, with the whole label, since the line may be cut.
const PhraseRow = ({ phrase, disabled, onClick, t }: PhraseRowProps) => {
    const number = savedPhraseNumber(phrase.id);
    return (
        <Button size="compact" className={styles.phrase} disabled={disabled} onClick={onClick}
            aria-label={t("companion.saved_phrase_send", { number, text: phrase.label })} title={phrase.label}>
            <span className={styles.phraseNumber} aria-hidden="true">{number}</span>
            <span className={styles.phraseLabel} aria-hidden="true">{phrase.label}</span>
        </Button>
    );
};

type SwitchRowProps = {
    id: string;
    label: string;
    value: SwitchState | undefined;
    disabled: boolean;
    onClick: () => void;
    buttonRef?: RefObject<HTMLButtonElement | null>;
    t: (key: string) => string;
};

// A switch whose main switch is greyed out (blocked) says it cannot be used and stays pressable:
// pressing it brings the main window forward with the reason, as the tray does (#562).
// The row is the switch's label, so pressing anywhere on it presses the kit's switch, and the
// switch is named by the row's words, what it switches and its state. The words are read only as
// that name, as they were inside the row's button, not once more beside it.
// Its state in words: Mic input that is on while Mute is on says that it still recognizes (#1529).
const switchWord = (value: SwitchState | undefined): string => value?.blocked === true ? "companion.unavailable"
    : value?.on !== true ? "companion.off" : value.muted === true ? MIC_MUTED_KEY : "companion.on";

const SwitchRow = ({ id, label, value, disabled, onClick, buttonRef, t }: SwitchRowProps) => {
    const on = value?.on === true, pending = value?.pending === true, blocked = value?.blocked === true;
    const unusable = disabled || pending;
    return (
        <label htmlFor={id} className={styles.switchRow} data-checked={on} data-blocked={blocked} data-busy={pending} data-disabled={unusable}>
            <span id={`${id}-label`} className={styles.switchLabel} aria-hidden="true">{label}</span>
            <span id={`${id}-state`} className={styles.switchValue} aria-hidden="true">{t(switchWord(value))}</span>
            <Switch ref={buttonRef} id={id} checked={on} aria-labelledby={`${id}-label ${id}-state`} aria-busy={pending}
                aria-disabled={blocked || undefined} disabled={unusable} onClick={onClick} />
        </label>
    );
};
