import { useEffect, useState } from "react";
import type { TFunction } from "i18next";
import { useI18n } from "@useI18n";
import { useTalkAi, useSaveButtonLogic } from "@logics_configs";
import type { WriteOptions } from "../../../../../../logics/common/ipcClient.ts";
import { useTalkAiSession } from "../../../../../../logics/talk_ai/useTalkAiSession.ts";
import { useTalkAiProxy } from "../../../../../../logics/talk_ai/useTalkAiProxy.ts";
import { errorKeys, isActive } from "../../../../../../logics/talk_ai/talkAi.ts";
import {
    MISSING_PAGES, READOUT_TONES, canResume, canStopAnswer, choicesOf, clockTime, namesFromText, namesText, proxyReadout, readOptions, transcriptText,
} from "../../../../../../logics/talk_ai/talkAiProxy.ts";
import type { ProxyEntry, ProxyOptions, ProxyReadout } from "../../../../../../logics/talk_ai/talkAiProxy.ts";
import { SectionLabelComponent } from "../_components";
import { Lead } from "../_components/lead/Lead";
import { FormRow } from "../_components/form_row/FormRow";
import { PageLinkButton } from "../_components/page_pointer/PagePointer";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { SetupSection } from "../_components/setup_section/SetupSection";
import { AdvancedSection } from "../_components/advanced_section/AdvancedSection";
import { EntryWithSaveButtonContainer } from "../_templates/Templates";
import * as catalogStyles from "../advanced_settings/VoiceSettings.css.ts";
import { Button, Select, SelectOption, Switch } from "astarot-segal";
import { TalkAiProxyDialog } from "./TalkAiProxyDialog";
import * as styles from "./TalkAi.css.ts";

// How often the page asks what a start still needs while it is shown: speech, listening and the
// devices are set on other pages and may change meanwhile.
export const READINESS_POLL_MS = 2000;

// The proxy conversation (#980, #1563, #1564), the experimental feature talk_ai_proxy: a section of
// the Talk AI page, under the conversation's, shown only while the feature is on (TalkAi.tsx). The
// session starts from here, after the consent dialog; what a start still needs is said in sight,
// each reason with the page it is set on. The call names and the note come first, as they change
// with the user's situation; the engine is set once, in a setup fold; the limits are in 「詳細設定」;
// the transcript is folded at the end. While a session is open, the settings it started with stay
// as they are: the core ends a session when one of them changes.
export const TalkAiProxy = () => {
    const { t } = useI18n();
    const { view: talk } = useTalkAiSession();
    const { view, refresh, stop, stopAnswer, resume } = useTalkAiProxy();
    const [consenting, setConsenting] = useState(false);
    useEffect(() => {
        refresh();
        const timer = setInterval(refresh, READINESS_POLL_MS);
        return () => clearInterval(timer);
    }, [refresh]);
    const state = proxyReadout(talk.status);
    const open = talk.status.mode === "proxy" && isActive(talk.status);
    const otherOpen = isActive(talk.status) && talk.status.mode !== "proxy";
    const readiness = view.readiness;
    const missing = readiness?.missing ?? [];
    const canStart = readiness !== null && missing.length === 0 && !open && !otherOpen && view.pending === null;
    const startError = view.error && [
        "/set/enable/talk_ai_proxy", "/set/disable/talk_ai_proxy", "/set/data/talk_ai_proxy_stop_answer", "/set/data/talk_ai_proxy_resume",
    ].includes(view.error.endpoint) ? view.error.code : null;
    return (
        <section className={styles.section} aria-label={t("talk_ai.proxy.title")} data-setting-id="talk_ai_proxy">
            <div>
                <SectionLabelComponent label={t("talk_ai.proxy.title")} desc={t("talk_ai.proxy.intro")} />
                {/* What leaves the PC and what plays into VRChat, in a sentence that stays on screen. */}
                <Lead text={t("talk_ai.proxy.lead")} details={t("talk_ai.proxy.lead_details")} />
            </div>
            <div data-settings-group className={styles.group}>
                <EnvReadout tone={READOUT_TONES[state]} progress={state === "connecting" || state === "thinking" ? "working" : undefined} reserveMark>
                    <p className={styles.status} data-proxy-state={state}>{readoutWords(t, state, talk.status.error)}</p>
                </EnvReadout>
                {open && <p className={styles.note}>{t("talk_ai.proxy.locked")}</p>}
                {otherOpen && <p className={styles.note}>{t("talk_ai.proxy.other_open")}</p>}
                <div className={`${catalogStyles.actions} ${catalogStyles.control_column}`}>
                    {open
                        ? <Button tone="quiet" disabled={view.pending === "stop"} onClick={() => void stop()}>{t("talk_ai.proxy.stop")}</Button>
                        : <Button tone="primary" disabled={!canStart} onClick={() => setConsenting(true)}>{t("talk_ai.proxy.start")}</Button>}
                    {open && canStopAnswer(state) && <Button onClick={() => void stopAnswer()}>{t("talk_ai.proxy.stop_answer")}</Button>}
                    {open && canResume(state) && <Button onClick={() => void resume()}>{t("talk_ai.proxy.resume")}</Button>}
                </div>
                {/* What a disabled Start waits for, each reason with the page it is set on. */}
                {!open && missing.length > 0 && <div className={catalogStyles.control_column} data-proxy-missing>
                    <p className={styles.reason}>{t("talk_ai.proxy.needs")}</p>
                    <ul className={styles.missing}>
                        {missing.map(code => <li key={code} className={styles.missingItem}>
                            <span>{t([`talk_ai.proxy.missing.${code}`, `talk_ai.errors.${code}`, "talk_ai.errors.other"], { code })}</span>
                            {MISSING_PAGES[code] === "tts" && <PageLinkButton tab="tts" />}
                            {MISSING_PAGES[code] === "transcription" && <PageLinkButton tab="transcription" />}
                        </li>)}
                    </ul>
                </div>}
                {startError && <p role="alert" className={styles.problem}>{t(errorKeys(startError, readiness?.backend === "local"), { code: startError })}</p>}
                <Situation locked={open} />
            </div>
            <Engine locked={open} />
            <Limits locked={open} />
            <Transcript />
            {consenting && readiness && <TalkAiProxyDialog readiness={readiness} onClose={() => setConsenting(false)} />}
        </section>
    );
};

// The readout's words for a state, with the reason a session stopped.
const readoutWords = (t: TFunction, state: ProxyReadout, error: string | null): string => state === "failed"
    ? t("talk_ai.proxy.state.failed", { reason: t(errorKeys(error ?? "other"), { code: error ?? "-" }) })
    : t(`talk_ai.proxy.state.${state}`);

// The call names and the user's note, which change with the user's situation.
const Situation = ({ locked }: { locked: boolean }) => {
    const { t } = useI18n();
    const { currentTalkAiProxyNames, setTalkAiProxyNames, currentTalkAiProxyInstructions, setTalkAiProxyInstructions } = useTalkAi();
    const [more, setMore] = useState(false);
    // The names as typed, saved as a list of at most five.
    const saveNames = (value: unknown, write: WriteOptions) => {
        const parsed = namesFromText(typeof value === "string" ? value : "");
        setMore(parsed.more);
        return setTalkAiProxyNames(parsed.names, write);
    };
    const names = useSaveButtonLogic({
        variable: namesText(currentTalkAiProxyNames.data),
        state: currentTalkAiProxyNames.state,
        setFunction: (value: unknown, write: WriteOptions) => saveNames(value, write),
    });
    const note = useSaveButtonLogic({
        variable: currentTalkAiProxyInstructions.data,
        state: currentTalkAiProxyInstructions.state,
        setFunction: (value: unknown, write: WriteOptions) => setTalkAiProxyInstructions(value, write),
    });
    return <>
        <EntryWithSaveButtonContainer setting_id="talk_ai.proxy.names" label={t("talk_ai.proxy.names.label")} desc={t("talk_ai.proxy.names.desc")}
            variable={typeof names.variable === "string" ? names.variable : namesText(names.variable)}
            state={locked ? "pending" : currentTalkAiProxyNames.state}
            onChangeFunction={names.onChangeFunction} saveFunction={names.saveFunction} leaveFunction={names.leaveFunction}
            onRevert={names.revert} error={names.error} />
        {more && <p className={styles.note}>{t("talk_ai.proxy.names.more")}</p>}
        <EntryWithSaveButtonContainer setting_id="talk_ai.proxy.instructions" label={t("talk_ai.proxy.instructions.label")}
            desc={t("talk_ai.proxy.instructions.desc")}
            variable={typeof note.variable === "string" ? note.variable : ""} state={locked ? "pending" : currentTalkAiProxyInstructions.state}
            onChangeFunction={note.onChangeFunction} saveFunction={note.saveFunction} leaveFunction={note.leaveFunction}
            onRevert={note.revert} error={note.error} remove_border_bottom={true} />
    </>;
};

// The service that decides each answer, set once: a setup fold, open while it has no model.
const Engine = ({ locked }: { locked: boolean }) => {
    const { t } = useI18n();
    const { currentTalkAiProxyBackend, setTalkAiProxyBackend, currentTalkAiProxyModel, setTalkAiProxyModel,
        currentTalkAiProxyLocalUrl, setTalkAiProxyLocalUrl } = useTalkAi();
    const backend = currentTalkAiProxyBackend.data === "local" ? "local" : "openai";
    const model = useSaveButtonLogic({
        variable: currentTalkAiProxyModel.data,
        state: currentTalkAiProxyModel.state,
        setFunction: (value: unknown, write: WriteOptions) => setTalkAiProxyModel(value, write),
    });
    const url = useSaveButtonLogic({
        variable: currentTalkAiProxyLocalUrl.data,
        state: currentTalkAiProxyLocalUrl.state,
        setFunction: (value: unknown, write: WriteOptions) => setTalkAiProxyLocalUrl(value, write),
    });
    const named = typeof currentTalkAiProxyModel.data === "string" && currentTalkAiProxyModel.data !== "";
    const status = t("talk_ai.proxy.engine.status", {
        service: t(`talk_ai.proxy.backend.${backend}`),
        model: named ? currentTalkAiProxyModel.data : t("talk_ai.proxy.model.none"),
    });
    return <div data-setting-id="talk_ai_proxy_engine">
        <SetupSection title={t("talk_ai.proxy.engine.title")} desc={t("talk_ai.proxy.engine.desc")} status={status}
            needed={currentTalkAiProxyModel.state === "ok" && !named}>
            <FormRow label={t("talk_ai.proxy.backend.label")} description={t("talk_ai.proxy.backend.desc")}>
                <Select value={backend} disabled={locked || currentTalkAiProxyBackend.state === "pending"}
                    onChange={event => void setTalkAiProxyBackend(event.target.value === "local" ? "local" : "openai")}>
                    <SelectOption value="openai">{t("talk_ai.proxy.backend.openai")}</SelectOption>
                    <SelectOption value="local">{t("talk_ai.proxy.backend.local")}</SelectOption>
                </Select>
            </FormRow>
            <EntryWithSaveButtonContainer setting_id="talk_ai.proxy.model" label={t("talk_ai.proxy.model.label")} desc={t("talk_ai.proxy.model.desc")}
                variable={typeof model.variable === "string" ? model.variable : ""} state={locked ? "pending" : currentTalkAiProxyModel.state}
                onChangeFunction={model.onChangeFunction} saveFunction={model.saveFunction} leaveFunction={model.leaveFunction}
                onRevert={model.revert} error={model.error} remove_border_bottom={backend !== "local"} />
            {backend === "local" && <EntryWithSaveButtonContainer setting_id="talk_ai.proxy.local_url" label={t("talk_ai.proxy.local_url.label")}
                desc={t("talk_ai.proxy.local_url.desc")}
                variable={typeof url.variable === "string" ? url.variable : ""} state={locked ? "pending" : currentTalkAiProxyLocalUrl.state}
                onChangeFunction={url.onChangeFunction} saveFunction={url.saveFunction} leaveFunction={url.leaveFunction}
                onRevert={url.revert} error={url.error} remove_border_bottom={true} />}
        </SetupSection>
    </div>;
};

type NumberOption = "resume_seconds" | "per_minute" | "per_ten_minutes" | "auto_stop_minutes";

// The words of a number's choice: seconds, a count, or minutes with "off" for 0.
const choiceWords = (t: TFunction, name: NumberOption, value: number): string => {
    if (name === "auto_stop_minutes") return value === 0 ? t("talk_ai.proxy.auto_stop.off") : t("talk_ai.proxy.auto_stop.value", { minutes: value });
    if (name === "resume_seconds") return t("talk_ai.proxy.resume_seconds.value", { seconds: value });
    return t("talk_ai.proxy.count_value", { count: value });
};

// The limits (★5 (a), ★10 (a)) and the options (★1 (a), ★4 (a)): the quiet greeting, the chatbox
// and the avatar's badge (#1566). Set once to taste: folded, with the values in use on the fold's line.
const Limits = ({ locked }: { locked: boolean }) => {
    const { t } = useI18n();
    const { currentTalkAiProxyOptions, setTalkAiProxyOptions } = useTalkAi();
    const options = readOptions(currentTalkAiProxyOptions.data);
    const busy = locked || currentTalkAiProxyOptions.state === "pending";
    const change = (field: Partial<ProxyOptions>) => void setTalkAiProxyOptions(field);
    const numberRow = (name: NumberOption) => <FormRow key={name} label={t(`talk_ai.proxy.${name === "auto_stop_minutes" ? "auto_stop" : name}.label`)}
        description={t(`talk_ai.proxy.${name === "auto_stop_minutes" ? "auto_stop" : name}.desc`)}>
        <Select value={String(options[name])} disabled={busy} onChange={event => change({ [name]: Number(event.target.value) })}>
            {choicesOf(name, options[name]).map(value => <SelectOption key={value} value={String(value)}>{choiceWords(t, name, value)}</SelectOption>)}
        </Select>
    </FormRow>;
    const switchRow = (name: "quiet_greeting" | "chatbox" | "avatar_parameter") => <FormRow key={name} label={t(`talk_ai.proxy.${name}.label`)} description={t(`talk_ai.proxy.${name}.desc`)}>
        <Switch checked={options[name]} disabled={busy} aria-label={t(`talk_ai.proxy.${name}.label`)} onCheckedChange={on => change({ [name]: on })} />
    </FormRow>;
    const summary = t("talk_ai.proxy.summary", {
        resume: options.resume_seconds,
        per_minute: options.per_minute,
        auto_stop: choiceWords(t, "auto_stop_minutes", options.auto_stop_minutes),
    });
    return <div data-setting-id="talk_ai_proxy_limits">
        <AdvancedSection status={summary}>
            {(["resume_seconds", "per_minute", "per_ten_minutes", "auto_stop_minutes"] as const).map(numberRow)}
            {(["quiet_greeting", "chatbox", "avatar_parameter"] as const).map(switchRow)}
        </AdvancedSection>
    </div>;
};

// Who said a line, in the transcript's words.
const whoSaid = (t: TFunction, entry: ProxyEntry): string => entry.role === "proxy"
    ? t("talk_ai.proxy.transcript.proxy")
    : entry.speaker ? t("talk_ai.proxy.transcript.heard_speaker", { speaker: entry.speaker }) : t("talk_ai.proxy.transcript.heard");

// What the proxy heard and answered in this session (★7 (a)): in the core's memory only, folded at
// the end, with Copy and Clear.
const Transcript = () => {
    const { t, i18n } = useI18n();
    const { view, clearTranscript } = useTalkAiProxy();
    const { entries, silent } = view.transcript;
    const copy = () => { void navigator.clipboard?.writeText(transcriptText(view.transcript, entry => whoSaid(t, entry), i18n?.language)).catch(() => {}); };
    return <div data-setting-id="talk_ai_proxy_transcript">
        <SetupSection title={t("talk_ai.proxy.transcript.title")} desc={t("talk_ai.proxy.transcript.desc")}
            status={t("talk_ai.proxy.transcript.status", { count: entries.length, silent })}>
            {entries.length === 0
                ? <p className={styles.note}>{t("talk_ai.proxy.transcript.empty")}</p>
                : <ol className={styles.transcript}>
                    {entries.map(entry => <li key={entry.id} className={styles.line} data-role={entry.role}>
                        <span className={styles.time}>{clockTime(entry.atMs, i18n?.language)}</span>
                        <span className={styles.who}>{whoSaid(t, entry)}</span>
                        <span>{entry.text}{entry.outcome && entry.outcome !== "spoken" && ` (${t(`talk_ai.proxy.transcript.outcome.${entry.outcome}`)})`}</span>
                    </li>)}
                </ol>}
            {silent > 0 && <p className={styles.note}>{t("talk_ai.proxy.transcript.silent", { count: silent })}</p>}
            <div className={`${catalogStyles.actions} ${catalogStyles.control_column}`}>
                <Button disabled={entries.length === 0} onClick={copy}>{t("talk_ai.proxy.transcript.copy")}</Button>
                <Button tone="danger" disabled={(entries.length === 0 && silent === 0) || view.pending === "clear"}
                    onClick={() => void clearTranscript()}>{t("talk_ai.proxy.transcript.clear")}</Button>
            </div>
        </SetupSection>
    </div>;
};
