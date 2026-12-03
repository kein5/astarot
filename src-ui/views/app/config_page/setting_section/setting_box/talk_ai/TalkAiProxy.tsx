import { useEffect, useState } from "react";
import type { TFunction } from "i18next";
import { useI18n } from "@useI18n";
import { useTalkAi, useSaveButtonLogic } from "@logics_configs";
import type { WriteOptions } from "../../../../../../logics/common/ipcClient.ts";
import { useTalkAiSession } from "../../../../../../logics/talk_ai/useTalkAiSession.ts";
import { useTalkAiProxy } from "../../../../../../logics/talk_ai/useTalkAiProxy.ts";
import { errorKeys, isActive } from "../../../../../../logics/talk_ai/talkAi.ts";
import {
    MISSING_PAGES, PROXY_REFUSALS, READOUT_TONES, canResume, canStopAnswer, choicesOf, clockTime, localUrlProblem, modelProblem, namesFromText,
    namesProblem, namesText, noteProblem, proxyReadout, readOptions, transcriptText, typingBubbles,
} from "../../../../../../logics/talk_ai/talkAiProxy.ts";
import { useSomeoneSpeaking } from "../../../../../../logics/talk_ai/useSomeoneSpeaking.ts";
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
import { Badge, Button, Select, SelectOption, Switch } from "astarot-segal";
import { TalkAiProxyDialog } from "./TalkAiProxyDialog";
import { TalkAiProxyListening } from "./TalkAiProxyListening";
import * as styles from "./TalkAi.css.ts";

// How often the page asks what a start still needs while it is shown: speech, listening and the
// devices are set on other pages and may change meanwhile.
export const READINESS_POLL_MS = 2000;

// The proxy conversation (#980, #1563, #1564), the experimental feature talk_ai_proxy: a section of
// the Talk AI page, under the conversation's, shown only while the feature is on (TalkAi.tsx). The
// session starts from here, after the consent dialog; what a start still needs is said in sight,
// each reason with the page it is set on. The call names and the note come first, as they change
// with the user's situation; the engine is set once, in a setup fold; the recognition model
// recommended for Listening, which the proxy hears through, follows it (TalkAiProxyListening.tsx);
// the limits are in 「詳細設定」;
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
                {/* Start and End stay where they are, as the conversation's do: the outline End is
                    the pair of the filled Start and waits while no session is open (DESIGN.md
                    "Button looks", #912). */}
                <div className={`${catalogStyles.actions} ${catalogStyles.control_column}`}>
                    <Button tone="primary" disabled={!canStart} onClick={() => setConsenting(true)}>{t("talk_ai.proxy.start")}</Button>
                    <Button tone="quiet" disabled={!open || view.pending === "stop"} onClick={() => void stop()}>{t("talk_ai.proxy.stop")}</Button>
                    {open && canStopAnswer(state) && <Button onClick={() => void stopAnswer()}>{t("talk_ai.proxy.stop_answer")}</Button>}
                    {open && canResume(state) && <Button onClick={() => void resume()}>{t("talk_ai.proxy.resume")}</Button>}
                </div>
                {/* What else keeps Start waiting, under it in the control column (#1096). */}
                {otherOpen && <p className={`${styles.reason} ${catalogStyles.control_column}`}>{t("talk_ai.proxy.other_open")}</p>}
                {/* What a disabled Start waits for, under it in the control column, each reason with
                    the page it is set on under its words. */}
                {!open && missing.length > 0 && <div data-proxy-missing>
                    <p className={`${styles.reason} ${catalogStyles.control_column}`}>{t("talk_ai.proxy.needs")}</p>
                    <ul className={`${styles.missing} ${catalogStyles.control_column}`}>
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
            <TalkAiProxyListening />
            <Limits locked={open} />
            <Transcript state={state} />
            {consenting && readiness && <TalkAiProxyDialog readiness={readiness} onClose={() => setConsenting(false)} />}
        </section>
    );
};

// The readout's words for a state, with the reason a session stopped.
const readoutWords = (t: TFunction, state: ProxyReadout, error: string | null): string => state === "failed"
    ? t("talk_ai.proxy.state.failed", { reason: t(errorKeys(error ?? "other"), { code: error ?? "-" }) })
    : t(`talk_ai.proxy.state.${state}`);

// The call names and the user's note, which change with the user's situation. A value the field's
// check refuses is not sent; what is wrong is said under the field, as a refusal by the core is.
const Situation = ({ locked }: { locked: boolean }) => {
    const { t } = useI18n();
    const { currentTalkAiProxyNames, setTalkAiProxyNames, currentTalkAiProxyInstructions, setTalkAiProxyInstructions } = useTalkAi();
    // The names as typed, saved as a list.
    const names = useSaveButtonLogic({
        variable: namesText(currentTalkAiProxyNames.data),
        state: currentTalkAiProxyNames.state,
        setFunction: (value: unknown, write: WriteOptions) => setTalkAiProxyNames(namesFromText(typeof value === "string" ? value : ""), write),
        validate: value => { const key = namesProblem(value); return key ? t(key, { count: namesFromText(value).length }) : null; },
        refusals: PROXY_REFUSALS.names,
    });
    const note = useSaveButtonLogic({
        variable: currentTalkAiProxyInstructions.data,
        state: currentTalkAiProxyInstructions.state,
        setFunction: (value: unknown, write: WriteOptions) => setTalkAiProxyInstructions(value, write),
        validate: value => { const key = noteProblem(value); return key ? t(key, { count: [...value].length }) : null; },
        refusals: PROXY_REFUSALS.instructions,
    });
    return <>
        <EntryWithSaveButtonContainer setting_id="talk_ai.proxy.names" label={t("talk_ai.proxy.names.label")} desc={t("talk_ai.proxy.names.desc")}
            variable={typeof names.variable === "string" ? names.variable : namesText(names.variable)}
            state={locked ? "pending" : currentTalkAiProxyNames.state}
            onChangeFunction={names.onChangeFunction} saveFunction={names.saveFunction} leaveFunction={names.leaveFunction}
            onRevert={names.revert} error={names.error} />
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
        validate: value => { const key = modelProblem(value); return key ? t(key) : null; },
        refusals: PROXY_REFUSALS.model,
    });
    const url = useSaveButtonLogic({
        variable: currentTalkAiProxyLocalUrl.data,
        state: currentTalkAiProxyLocalUrl.state,
        setFunction: (value: unknown, write: WriteOptions) => setTalkAiProxyLocalUrl(value, write),
        validate: value => { const key = localUrlProblem(value); return key ? t(key) : null; },
        refusals: PROXY_REFUSALS.local_url,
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

// The limits (★5 (a), ★10 (a)) and the two options (★1 (a), ★4 (a)), set once to taste: folded,
// with the values in use on the fold's line. Each row is found by the settings search by its label
// (catalog/settings.ts), which opens the fold on its way. A choice or a switch saves at once, and a
// switch shows on only once the core has taken it.
const Limits = ({ locked }: { locked: boolean }) => {
    const { t } = useI18n();
    const { currentTalkAiProxyOptions, setTalkAiProxyOptions } = useTalkAi();
    const options = readOptions(currentTalkAiProxyOptions.data);
    const busy = locked || currentTalkAiProxyOptions.state === "pending";
    const change = (field: Partial<ProxyOptions>) => void setTalkAiProxyOptions(field);
    const choice = (name: NumberOption) =>
        <Select value={String(options[name])} disabled={busy} onChange={event => change({ [name]: Number(event.target.value) })}>
            {choicesOf(name, options[name]).map(value => <SelectOption key={value} value={String(value)}>{choiceWords(t, name, value)}</SelectOption>)}
        </Select>;
    const toggle = (name: "quiet_greeting" | "chatbox", label: string) =>
        <Switch checked={options[name]} disabled={busy} aria-label={label} onCheckedChange={on => change({ [name]: on })} />;
    const summary = t("talk_ai.proxy.summary", {
        resume: options.resume_seconds,
        per_minute: options.per_minute,
        auto_stop: choiceWords(t, "auto_stop_minutes", options.auto_stop_minutes),
    });
    return <AdvancedSection status={summary}>
        <FormRow label={t("talk_ai.proxy.resume_seconds.label")} description={t("talk_ai.proxy.resume_seconds.desc")}>{choice("resume_seconds")}</FormRow>
        <FormRow label={t("talk_ai.proxy.per_minute.label")} description={t("talk_ai.proxy.per_minute.desc")}>{choice("per_minute")}</FormRow>
        <FormRow label={t("talk_ai.proxy.per_ten_minutes.label")} description={t("talk_ai.proxy.per_ten_minutes.desc")}>{choice("per_ten_minutes")}</FormRow>
        <FormRow label={t("talk_ai.proxy.auto_stop.label")} description={t("talk_ai.proxy.auto_stop.desc")}>{choice("auto_stop_minutes")}</FormRow>
        <FormRow label={t("talk_ai.proxy.quiet_greeting.label")} description={t("talk_ai.proxy.quiet_greeting.desc")}>
            {toggle("quiet_greeting", t("talk_ai.proxy.quiet_greeting.label"))}
        </FormRow>
        <FormRow label={t("talk_ai.proxy.chatbox.label")} description={t("talk_ai.proxy.chatbox.desc")}>
            {toggle("chatbox", t("talk_ai.proxy.chatbox.label"))}
        </FormRow>
    </AdvancedSection>;
};

// Who said a line, in the transcript's words.
const whoSaid = (t: TFunction, entry: ProxyEntry): string => entry.role === "proxy"
    ? t("talk_ai.proxy.transcript.proxy")
    : entry.speaker ? t("talk_ai.proxy.transcript.heard_speaker", { speaker: entry.speaker }) : t("talk_ai.proxy.transcript.heard");

// What the proxy heard and answered in this session (★7 (a)): in the core's memory only, folded at
// the end, with Copy and Clear. A conversation of bubbles (decided on 2026-12-03): what was heard
// on the left, the proxy's answers, spoken in the user's voice, on the right as the main log puts
// what the user sends. Bubbles of three dots end it while someone around speaks and while the
// proxy decides its answer; they say what is under way, never the words.
const Transcript = ({ state }: { state: ProxyReadout }) => {
    const { t, i18n } = useI18n();
    const { view, clearTranscript } = useTalkAiProxy();
    const { entries, silent } = view.transcript;
    const typing = typingBubbles(state, useSomeoneSpeaking());
    const copy = () => { void navigator.clipboard?.writeText(transcriptText(view.transcript, entry => whoSaid(t, entry), i18n?.language)).catch(() => {}); };
    return <div data-setting-id="talk_ai_proxy_transcript">
        <SetupSection title={t("talk_ai.proxy.transcript.title")} desc={t("talk_ai.proxy.transcript.desc")}
            status={t("talk_ai.proxy.transcript.status", { count: entries.length, silent })}>
            {entries.length === 0 && typing.length === 0
                ? <p className={styles.note}>{t("talk_ai.proxy.transcript.empty")}</p>
                : <ol className={styles.transcript}>
                    {entries.map(entry => <li key={entry.id} className={styles.turn} data-role={entry.role}>
                        <p className={styles.turnMeta}>
                            {/* The proxy's own answers carry its badge, so they are told from what was heard at a glance. */}
                            {entry.role === "proxy"
                                ? <Badge>{whoSaid(t, entry)}</Badge>
                                : <span className={styles.who}>{whoSaid(t, entry)}</span>}
                            <span className={styles.time}>{clockTime(entry.atMs, i18n?.language)}</span>
                        </p>
                        <p className={styles.bubble}>{entry.text}</p>
                        {entry.outcome && entry.outcome !== "spoken" &&
                            <p className={styles.outcome}>{t(`talk_ai.proxy.transcript.outcome.${entry.outcome}`)}</p>}
                    </li>)}
                    {typing.map(side => <li key={`typing-${side}`} className={styles.turn} data-role={side} data-typing>
                        <span className={`${styles.bubble} ${styles.typing}`} role="img" aria-label={t(`talk_ai.proxy.transcript.typing.${side}`)}>
                            <span className={styles.dot} /><span className={styles.dot} /><span className={styles.dot} />
                        </span>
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
