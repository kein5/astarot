import { useEffect, useId, useState } from "react";
import type { ComponentType, ReactNode, SVGProps } from "react";
import type { TFunction } from "i18next";
import type { AtomStatus } from "@store";
import type { SwitchBlockAction, SwitchBlockId } from "../../../../../logics/main/switchBlocks";
import { useVoiceControls } from "../../../../../logics/voice/useVoiceControls.ts";
import { MIC_MUTED_KEY, micMuted } from "../../../../../logics/voice/micMuted.ts";
import { useRealtimeASR } from "../../../../../logics/transcription/useRealtimeASR";
import { CAPTION_SWITCH_STATUSES, MIC_SWITCH_STATUSES, captionSwitchStatus, micInputLevel, micInputStatus } from "../../../../../logics/transcription/realtimeCaptionState";
import type { CaptionSource } from "../../../../../logics/transcription/realtimeCaptionState";
import { serverStageOf, serverWaitAllWords, serverWaitWords } from "../../../../../logics/main/serverWait.ts";
import type { ServerStage, ServerWaitPhase } from "../../../../../logics/main/serverWait.ts";
import { useServerWaitPhase } from "../../../../../logics/main/useServerWait.ts";
import { splitFeatureLabel } from "../../../../../logics/common/featureLabel.ts";
import { useSwitchBlocks } from "../../../../../logics/main/useSwitchBlocks";
import { useSetupLeads } from "../../../../../logics/setup/useSetupLeads";
import { activeSwitchBlock, switchBlockText } from "../../../../../logics/main/switchBlocks";
import { FEATURE_SWITCHES, featureSwitch } from "../../../../../logics/catalog/index.ts";
import type { FeatureSwitchId } from "../../../../../logics/catalog/index.ts";
import { useI18n } from "@useI18n";
import { useIsBackendReady } from "@logics_common";
import { useIsStartingUp } from "../../startupContext";
import { useUsagePresets } from "@logics_configs";
import { isSwitchShown, pickedPresets } from "../../../../../logics/configs/usagePresets.ts";
import ArrowDownSvg from "@images/narrow_arrow_down.svg?react";
import clsx from "clsx";
import * as styles from "./MainFunctionSwitch.css.ts";
import TranslationSvg from "@images/translation.svg?react";
import MicSvg from "@images/mic.svg?react";
import HeadphonesSvg from "@images/headphones.svg?react";
import ChatTranscribeSvg from "@images/chat_transcribe.svg?react";
import TtsSpeakerSvg from "@images/tts_speaker.svg?react";
import VoiceConversionSvg from "@images/voice_conversion.svg?react";
import {
    useIsMainPageCompactMode,
    useMainFunction,
} from "@logics_main";
import { StableWords } from "../../../../common_components/stable_words/StableWords";
import { Button, Switch, Tooltip, wordsInSight } from "astarot-segal";
import { BlockedSwitchDialog } from "./BlockedSwitchDialog";
import type { SwitchBlock } from "../../../../../logics/main/switchBlocks";
import { useResourceForecast } from "../../../../../logics/resources/useResourceForecast.ts";
import { forecastAgrees, forecastView, type ForecastView, type ShownSwitches } from "../../../../../logics/resources/resourceForecast.ts";
import { forecastTooltip } from "../../../resource_usage/ForecastBars";

type SvgComponent = ComponentType<SVGProps<SVGSVGElement>>;

// The switches the voice controls turn (logics/voice/useVoiceControls.ts).
type VoiceFeatureId = Extract<(typeof FEATURE_SWITCHES)[number], { readonly toggle: null }>["id"];
// Each switch's icon (the catalog's switches, #1580): a switch added there does not compile until
// it has one.
const SWITCH_ICONS: Readonly<Record<FeatureSwitchId, SvgComponent>> = {
    translation: TranslationSvg, transcription_send: MicSvg, transcription_receive: HeadphonesSvg, ocr: ChatTranscribeSvg,
    tts: TtsSpeakerSvg, rvc: VoiceConversionSvg,
};

// A switch's state as the row draws it: on, and whether a change is on its way.
export interface SwitchState {
    data: boolean;
    state: AtomStatus;
}

interface SwitchItem {
    switch_id: SwitchBlockId;
    label: string;
    SvgComponent: SvgComponent;
    currentState: SwitchState;
    toggleFunction: () => void;
    cancellable?: boolean;
    disabled?: boolean;
    statusText?: string | null;
    // Every state the switch may say under its name (the caption switches, and every switch that
    // waits for a server it starts): its row keeps the room of the longest of them (#1364, #1393).
    statusWords?: readonly string[];
    // Mic input's meter while its captions listen, 0 to 1, null while they do not (#1516).
    level?: number | null;
}

export const MainFunctionSwitch = () => {
    const { t } = useI18n();
    const { currentIsBackendReady } = useIsBackendReady();
    // While starting, the switches have no state yet: placeholders, not "disconnected".
    const starting = useIsStartingUp();

    const { switches } = useMainFunction();


    // Text to speech and the voice changer: their state and presses are the logic's, the same for the
    // hotkeys, the tray and the VR panel (useVoiceControls.ts, #1329).
    const voice = useVoiceControls();
    // Starting and failure of the caption switches, said under each (#1314, M-5).
    const { state: realtime, recorderLevel, cancelStart } = useRealtimeASR();
    const captionStatus = (source: CaptionSource) => { const key = captionSwitchStatus(realtime[source], source); return key ? t(key) : null; };
    // Mic input hears the microphone through its captions, or through the recorder in their place
    // (#1622: Windows with a cloud engine), which is heard only while the switch is on.
    const recorderMic = switches.transcription_send.current.data === true ? recorderLevel.mic : null;
    const micKey = micInputStatus(realtime.mic, recorderMic);
    // A switch that waits for the bundled server it started says how far the start has come and how
    // long it usually takes (#1393). Its row keeps the room of the longest of those words too, so
    // nothing moves as they come, change and go: text to speech's row keeps it as the caption
    // switches' do.
    const waitWords = serverWaitAllWords(t);
    const captionStatusWords = [...CAPTION_SWITCH_STATUSES.map(key => t(key)), ...waitWords];
    const micStatusWords = [...MIC_SWITCH_STATUSES.map(key => t(key)), ...waitWords];
    const ttsStage = voice.tts.serverStage;
    const micStage = serverStageOf(realtime.mic?.server_stage), speakerStage = serverStageOf(realtime.speaker?.server_stage);
    const ttsWait = useServerWaitPhase(ttsStage), micWait = useServerWaitPhase(micStage), speakerWait = useServerWaitPhase(speakerStage);
    const waitText = (stage: ServerStage | null, phase: ServerWaitPhase | null) => stage && phase ? serverWaitWords(stage, phase, t) : null;
    // Mute silences the app's voice, not the microphone's recognition: while it is on, Mic input
    // that is on says that it still recognizes, so neither switch reads as the other's (#1529). Its
    // own state comes first, but not that it hears the microphone (#1516, #1622): the mute's words
    // say that too.
    const micMutedWords = micMuted(voice.mute, switches.transcription_send.current) ? t(MIC_MUTED_KEY) : null;
    const micStatus = micKey && micKey !== "realtime.state_hearing" ? t(micKey) : micMutedWords ?? (micKey ? t(micKey) : null);
    const { blocks, prepare } = useSwitchBlocks();
    // What turning each switch on would add (#1925), read every 2 s while the main window is in sight
    // (ResourceUsageController).
    const { currentResourceForecast, readResourceForecastNow } = useResourceForecast();
    // The voice switches are the voice controls', which a press may cancel. Text to speech says how
    // far the start of its server has come (#1393).
    const voiceRows: Readonly<Record<VoiceFeatureId, Pick<SwitchItem, "currentState" | "toggleFunction" | "cancellable" | "disabled" | "statusText" | "statusWords">>> = {
        tts: { toggleFunction: voice.toggleTts, cancellable: true, disabled: !voice.tts.known,
            statusText: waitText(ttsStage, ttsWait), statusWords: waitWords,
            currentState: { data: voice.tts.on, state: voice.tts.pending ? "pending" : "ok" } },
        rvc: { toggleFunction: voice.toggleRvc, cancellable: true, disabled: !voice.rvc.known,
            currentState: { data: voice.rvc.on, state: voice.rvc.pending ? "pending" : "ok" } },
    };
    // The caption switches say how their captions start, and how far the start of their server has
    // come. Pressed while it waits for its server, a caption switch stops the start, as text to
    // speech's does (useRealtimeASR.ts, cancelCaptionStart).
    const captionRows: Partial<Record<FeatureSwitchId, Partial<Pick<SwitchItem, "statusText" | "statusWords" | "toggleFunction" | "cancellable" | "level">>>> = {
        // Mic input also says that it stays on while Mute is on (#1529).
        transcription_send: { statusText: waitText(micStage, micWait) ?? micStatus, statusWords: [...micStatusWords, t(MIC_MUTED_KEY)], level: micInputLevel(realtime.mic, recorderMic),
            cancellable: !!micStage, ...(micStage ? { toggleFunction: () => cancelStart("mic") } : {}) },
        transcription_receive: { statusText: waitText(speakerStage, speakerWait) ?? captionStatus("speaker"), statusWords: captionStatusWords,
            cancellable: !!speakerStage, ...(speakerStage ? { toggleFunction: () => cancelStart("speaker") } : {}) },
    };
    // The rows in the catalog's order: a switch the core turns has its own state and press.
    const switch_items: SwitchItem[] = FEATURE_SWITCHES.map(feature => ({
        switch_id: feature.id, label: t(`main_page.${feature.id}`), SvgComponent: SWITCH_ICONS[feature.id],
        ...(feature.toggle !== null ? { currentState: switches[feature.id].current, toggleFunction: switches[feature.id].toggle } : voiceRows[feature.id]),
        ...captionRows[feature.id],
    }));
    // The uses picked in settings choose the switches in sight (usagePresets.ts, #554). A switch
    // that is on, or on its way on or off, always stays: it can always be turned off. The others
    // are under 「ほかの機能」, which shows them all in their usual order; showing them is not
    // saved and changes no setting (Q-10). A switch the first-run setup leads to (#955) stays in
    // sight too until it is turned on, so the lead is not hidden under 「ほかの機能」.
    const { currentUsagePresets } = useUsagePresets();
    const picked = pickedPresets(currentUsagePresets.data);
    const [showOthers, setShowOthers] = useState(false);
    const { leads, settle } = useSetupLeads();
    // A greyed switch that is pressed opens why and the step that fixes it (#1314, M-1).
    // The dialog says why the switch did not turn on when it was pressed: the hold and the forecast
    // of that moment, kept together while it is open (a switch turned off meanwhile changes the
    // next forecast, not this one). `forecast` is undefined while the dialog waits for a forecast of
    // the hold's moment (forecastOf): the one it had was a moment behind the hold.
    const [blockedPress, setBlockedPress] = useState<{ id: SwitchBlockId; name: string; block: SwitchBlock; forecast: ForecastView | null | undefined } | null>(null);
    // The switches as the rows show them (forecastAgrees): a voice switch whose state is not known
    // yet is left out.
    const shown: ShownSwitches = Object.fromEntries(switch_items.filter(item => !item.disabled)
        .map(item => [item.switch_id, item.currentState.state === "pending" ? null : item.currentState.data === true]));
    // The forecast of a switch that is off and waits for nothing, which can be turned on or is held
    // off only by safe mode (#1971): for another hold, what is missing comes first. A switch that says
    // something of itself under its name (its server starting, its captions stopped on an error) is
    // described by that alone, as before (#1366): what it says comes first. Under safe mode's hold,
    // a forecast appears only when it is of the hold's moment and of the switches as the rows show
    // them (forecastAgrees): the hold is sent when it changes and the forecast read every 2 s, and
    // the two never say different things side by side.
    const forecastOf = (id: SwitchBlockId, block: SwitchBlock | undefined, state: SwitchState | undefined, said: string | null = null): ForecastView | null => {
        if (state?.data === true || state?.state === "pending" || said || (block && block.reason !== "resource_budget")) return null;
        if (block?.budget && !forecastAgrees(currentResourceForecast.data, id, block.budget, shown)) return null;
        return forecastView(currentResourceForecast.data, id, t);
    };
    // A switch held off by safe mode whose forecast was a moment behind the hold reads it again at
    // once; its dialog takes the first forecast of the hold's moment and keeps it.
    const pressBlocked = (id: SwitchBlockId, name: string, block: SwitchBlock) => {
        const forecast = block.reason === "resource_budget" ? forecastOf(id, block, undefined) : null;
        const waits = block.reason === "resource_budget" && !forecast;
        if (waits) readResourceForecastNow();
        setBlockedPress({ id, name, block, forecast: waits ? undefined : forecast });
    };
    const awaited = blockedPress?.forecast === undefined ? blockedPress : null;
    const caught = awaited ? forecastOf(awaited.id, awaited.block, undefined) : null;
    useEffect(() => { if (awaited && caught) setBlockedPress({ ...awaited, forecast: caught }); });
    const inSight = (item: SwitchItem) => isSwitchShown(picked, item.switch_id,
        item.currentState?.data === true || item.currentState?.state === "pending" || leads.includes(item.switch_id));
    const hiddenCount = switch_items.filter(item => !inSight(item)).length;
    const rows = showOthers ? switch_items : switch_items.filter(inSight);
    // The switches the first-run setup leads to (#955) stand out until one of them is turned on, or
    // a short while after "Done" (useSetupLeads.ts, #1526).
    const isOn = (id: SwitchBlockId) => switch_items.find(item => item.switch_id === id)?.currentState.data === true;
    useEffect(() => { for (const id of leads) if (isOn(id)) settle(id); });

    return (
        <div className={styles.container}>
            {/* One list of rows, the 「ほかの機能」 button last when some switch is left out. */}
            {[...rows.map(item => {
                // Only a switch that is off and waits for nothing is held off (activeSwitchBlock).
                const ready = currentIsBackendReady.data === true;
                const block = ready ? activeSwitchBlock(blocks, item.switch_id, item.currentState) : undefined;
                const blockedReason = block ? switchBlockText(block, t) : null;
                // The icon leads to the place the switch needs now, otherwise to its settings: the
                // translator list for translation, the feature's page for the others (the catalog,
                // logics/catalog/features.ts).
                const destination: SwitchBlockAction = block?.action ?? featureSwitch(item.switch_id).settings;
                const forecast = ready && !item.disabled ? forecastOf(item.switch_id, block, item.currentState, item.statusText) : null;
                return <SwitchRow
                    key={item.switch_id}
                    switch_id={item.switch_id}
                    cancellable={item.cancellable}
                    disabled={item.disabled}
                    unavailable={!ready}
                    starting={starting}
                    blockedReason={blockedReason}
                    switchLabel={item.label}
                    currentState={item.currentState}
                    statusText={ready ? item.statusText : null}
                    statusWords={item.statusWords}
                    level={item.level === undefined ? undefined : ready && item.currentState.data === true ? item.level : null}
                    unavailableText={ready || starting ? null : t("main_page.backend_disconnected")}
                    toggleFunction={item.toggleFunction}
                    SvgComponent={item.SvgComponent}
                    settingsLabel={settingsLabel(destination, t)}
                    openSettings={() => prepare(destination)}
                    onBlockedPress={block ? () => pressBlocked(item.switch_id, item.label, block) : undefined}
                    lead={leads.includes(item.switch_id) && item.currentState.data !== true}
                    forecast={forecast}
                />;
            }), ...(hiddenCount > 0 ? [<MoreFeaturesButton key="more_features" count={hiddenCount} expanded={showOthers}
                onToggle={() => setShowOthers(value => !value)} />] : []),
            // Only while it is open: the kit's dialog draws over the window, wherever it sits in the list.
            ...(blockedPress ? [<BlockedSwitchDialog key="blocked_switch_dialog" name={blockedPress.name}
                reason={switchBlockText(blockedPress.block, t)}
                fixLabel={blockedPress.block.action ? settingsLabel(blockedPress.block.action, t) : null}
                forecast={blockedPress.forecast ?? null}
                onFix={() => prepare(blockedPress.block.action)} onClose={() => setBlockedPress(null)} />] : [])]}
        </div>
    );
};

// Shows or hides the switches the uses picked in settings leave out: the kit's compact Button at
// the list's end. In the icon rail it is an icon whose tooltip and name say the same. What it does
// is its tooltip and its accessible description (the words stay in the page while the tooltip is
// closed).
export const MoreFeaturesButton = ({ count, expanded, onToggle }: { count: number; expanded: boolean; onToggle: () => void }) => {
    const { t } = useI18n();
    const { currentIsMainPageCompactMode } = useIsMainPageCompactMode();
    const compact = currentIsMainPageCompactMode.data;
    const label = expanded ? t("main_page.more_features_hide") : t("main_page.more_features", { number: count });
    const hint = t("main_page.more_features_hint");
    const hintId = useId();
    return (
        <Tooltip bare placement="right" title={`${label}: ${hint}`}>
            <Button size="compact" aria-expanded={expanded} aria-label={label} aria-describedby={hintId}
                data-more-features onClick={onToggle}>
                <ArrowDownSvg aria-hidden="true" className={clsx(styles.more_features_svg, { [styles.is_open]: expanded })} />
                {!compact && <span className={styles.more_features_label}>{label}</span>}
                <span id={hintId} hidden>{hint}</span>
            </Button>
        </Tooltip>
    );
};

// Why a switch cannot be turned on yet, in words (logics/main/switchBlocks.ts).
export { switchBlockText };

// The icon button's name and tooltip: what pressing it does.
export const settingsLabel = (destination: SwitchBlockAction, t: TFunction) => {
    if (destination === "translator") return t("main_page.feature_settings.translator");
    if (destination === "translation") return t("main_page.feature_settings.translation_model");
    if (destination === "recognition_setup") return t("main_page.feature_settings.recognition_models");
    const page = destination === "ocr_models" ? "ocr" : destination === "tts_models" ? "tts" : destination;
    return t("main_page.feature_settings.open_page", { page: t(`config_page.side_menu_labels.${page}`) });
};

// One row of the wide rail: the feature's icon is a button that opens its settings, the rest
// of the row is the switch's label. The two are siblings because a label names one control
// only. The icon button is the same size in every state, so nothing moves when the engine's
// state arrives. The icon rail has no room for two targets: there the icon stays part of the
// switch's label and the settings open from the gear at the rail's foot.
type SwitchRowProps = SwitchContainerProps & {
    settingsLabel: string;
    openSettings: () => void;
};

export const SwitchRow = ({ settingsLabel: label, openSettings, ...props }: SwitchRowProps) => {
    const { currentIsMainPageCompactMode } = useIsMainPageCompactMode();
    if (currentIsMainPageCompactMode.data) return <SwitchContainer {...props} />;
    const { SvgComponent, currentState, unavailable } = props;
    const active = !unavailable && currentState.data === true;
    const pending = !unavailable && currentState.state === "pending";
    return (
        <div className={clsx(styles.switch_row, {
            [styles.is_active]: active,
            [styles.is_unavailable]: unavailable || !!props.blockedReason,
        })}>
            {/* Beside the rail, level with the row: next to the icon it would cover the switch's name. */}
            <Tooltip bare placement="right" beside={`.${styles.switch_row}`} title={label}>
                <Button size="icon-xs" className={styles.settings_button} data-feature-settings={props.switch_id}
                    aria-label={label} onClick={openSettings}>
                    <SvgComponent aria-hidden="true" className={clsx(styles.switch_svg, {
                        [styles.is_active]: active, [styles.is_pending]: pending })} />
                </Button>
            </Tooltip>
            <SwitchContainer {...props} inRow />
        </div>
    );
};

// blockedReason: why the switch cannot be turned on yet and where to provide it. The switch is
// then greyed and says so in its tooltip and to screen readers; it keeps its place in the tab
// order so that the reason can be heard. Pressed, it opens the reason with the step that fixes it
// (onBlockedPress, #1314 M-1); without that, it does nothing.
// starting: the engine has not sent the switch's state yet; the switch is a placeholder.
// unavailableText: why no switch can be used (the engine is gone). The rail says it once at its
// head (EngineReadout); the switch adds no line for it, and keeps it in its name and tooltip.
// inRow: the icon is drawn by SwitchRow as its own button; the row draws the background.
type SwitchContainerProps = {
    switchLabel: string;
    switch_id: SwitchBlockId;
    children?: ReactNode;
    currentState: SwitchState;
    toggleFunction: () => void;
    SvgComponent: SvgComponent;
    cancellable?: boolean;
    disabled?: boolean;
    unavailable?: boolean;
    starting?: boolean;
    statusText?: string | null;
    // Every state statusText may be. The row keeps the room the longest of them needs under the name,
    // empty while there is none, so that neither the row nor the rows under it move when the state
    // comes or goes (#1364), also where the longest takes two lines.
    statusWords?: readonly string[];
    // Mic input's meter (#1516): how loud the microphone is while its captions listen, 0 to 1; null
    // keeps its room empty; undefined for a switch without one.
    level?: number | null;
    unavailableText?: string | null;
    blockedReason?: string | null;
    inRow?: boolean;
    // The first-run setup leads here (#955): for a while after its end, a ring round the toggle, or in
    // the icon rail, where the toggle is hidden, round the icon (data-lead).
    lead?: boolean;
    // A greyed switch's press: opens why it cannot be turned on yet and the step that fixes it.
    onBlockedPress?: () => void;
    // What turning it on would add (#1925): bars in its tooltip, words in its description.
    forecast?: ForecastView | null;
};

// The row is the label of the kit's switch at its end (D-19, decided on 2026-11-25): pressing
// anywhere on it presses the switch, once. The switch is named as the row was (aria-label), and
// the row's name and icon are read only as that name, not once more beside it: they are
// aria-hidden, as they were inside the row that was the switch. The icon rail has no room for the
// switch: there it is visually hidden, still focused and pressed through the row, whose ring shows
// its focus.
// The state line under the name is read as it is shown (#1366): it is in the page for screen
// readers, a status that is told when its words change, with the switch's name before them, since
// the words alone do not say which switch they are about. The switch is described by the words
// alone, as the tooltip that shows them in the icon rail requires (DESIGN.md, Tooltip). The line
// is there for every switch whatever its words, so that the first words it gets are told too; with
// no words and no room to keep, it takes no room.
// A switch that is off shows under its tooltip's words what turning it on would add (#1925), and is
// described by the same in words after its reason and its state.
export const SwitchContainer = ({ switchLabel, switch_id, children, currentState, toggleFunction, SvgComponent, cancellable = false, disabled = false, unavailable = false, starting = false, statusText = null, statusWords, level, unavailableText = null, blockedReason = null, inRow = false, lead = false, onBlockedPress, forecast = null }: SwitchContainerProps) => {
    const { currentIsMainPageCompactMode } = useIsMainPageCompactMode();
    const switchId = `main_switch_${switch_id}`;
    const reasonId = `${switchId}_reason`;
    const statusId = `${switchId}_status`;
    const forecastId = `${switchId}_forecast`;
    const outlook = unavailable ? null : forecast;
    // Why it is held off, then its state, then what turning it on would add: each read after the
    // switch's name and state.
    const describedBy = [blockedReason ? reasonId : null, statusText ? statusId : null, outlook ? forecastId : null]
        .filter(Boolean).join(" ") || undefined;
    // A long name breaks before its short name in brackets, never in the middle of a word.
    const label = splitFeatureLabel(switchLabel);
    const active = !unavailable && currentState.data === true;
    const pending = !unavailable && currentState.state === "pending";
    const greyed = unavailable || !!blockedReason;
    // The icon rail has no label: its tooltip names the switch before the reason.
    const blockedTitle = blockedReason && (currentIsMainPageCompactMode.data ? `${switchLabel}: ${blockedReason}` : blockedReason);
    const unavailableTitle = unavailable && unavailableText && (currentIsMainPageCompactMode.data ? `${switchLabel}: ${unavailableText}` : unavailableText);
    // The tooltip: why the switch is held off or cannot be used, else its state, else its name in
    // the icon rail. A state the wide rail prints under the name is not repeated in a bubble (Tooltip).
    // Under those words, what turning it on would add.
    const words = blockedTitle ?? (unavailableTitle || null) ?? statusText ?? (currentIsMainPageCompactMode.data ? switchLabel : undefined);
    const tooltip = outlook ? forecastTooltip(words, outlook) : words;
    const blocked = greyed || disabled || (!cancellable && pending);
    // A switch held off for a missing setup answers its press with why and the fix (#1314, M-1); a
    // switch that cannot be used for another reason (the engine is gone, a change on its way) does not.
    const explains = !!blockedReason && !unavailable && !!onBlockedPress;
    const press = () => { if (explains) onBlockedPress?.(); else if (!blocked) toggleFunction(); };

    const getClassNames = (baseClass: string | undefined) => clsx(baseClass, {
        [styles.is_compact_mode]: currentIsMainPageCompactMode.data,
        [styles.is_active]: active,
        [styles.is_pending]: pending,
        [styles.is_unavailable]: greyed,
        [styles.cancellable]: cancellable,
        [styles.in_row]: inRow,
    });

    return (
        // The tooltip's wrapper stays while its words and the forecast come and go (inSight), so the
        // switch is not drawn anew, nor loses the focus, when it is turned on and the forecast goes.
        <Tooltip bare placement="right" title={tooltip} inSight={control => typeof tooltip === "string" && wordsInSight(control, tooltip)}>
            <label htmlFor={switchId} className={getClassNames(styles.switch_container)} data-lead={(lead && currentIsMainPageCompactMode.data) || undefined}>
                <div className={clsx(styles.label_wrapper, { [styles.has_level]: level !== undefined })}>
                    {!inRow && <SvgComponent aria-hidden="true" className={getClassNames(styles.switch_svg)} />}
                    <p className={getClassNames(styles.switch_label)} aria-hidden="true">
                        {label.name}
                        {label.abbr && <span className={getClassNames(styles.switch_label_abbr)}
                            data-bracket={label.abbr.startsWith("（") || undefined}>{label.abbr}</span>}
                    </p>
                    <span role="status" aria-atomic="true"
                        className={statusText || statusWords ? getClassNames(styles.switch_status) : styles.visually_hidden}>
                        {/* A no-break space: a plain one at the end of the hidden name is dropped by the
                            layout, which the browser reads the words from. */}
                        {statusText && <span className={styles.visually_hidden}>{`${switchLabel}:\u00a0`}</span>}
                        <span id={statusId}>
                            {statusWords ? <StableWords align="start" words={statusWords} current={statusText ?? ""} /> : statusText}
                        </span>
                    </span>
                    {/* A picture of the level at the end of the words' line, which say that the captions listen. */}
                    {typeof level === "number" && <span className={styles.switch_level} data-level aria-hidden="true">
                        <span className={styles.switch_level_fill} style={{ "--level": level }} />
                    </span>}
                    {/* Read only as the switch's description. */}
                    {blockedReason && <span id={reasonId} className={styles.visually_hidden} aria-hidden="true">{blockedReason}</span>}
                    {outlook && <span id={forecastId} className={styles.visually_hidden} aria-hidden="true">{outlook.said}</span>}
                    {children}
                </div>

                <span className={currentIsMainPageCompactMode.data ? styles.visually_hidden : styles.switch_slot}
                    data-lead={(lead && !currentIsMainPageCompactMode.data) || undefined}>
                    <Switch
                        id={switchId}
                        checked={active}
                        aria-label={unavailable && unavailableText ? `${switchLabel}: ${unavailableText}` : switchLabel}
                        aria-busy={pending} aria-disabled={blocked && !explains}
                        aria-haspopup={explains ? "dialog" : undefined}
                        aria-describedby={describedBy}
                        // Greyed out as the kit draws a switch that cannot be used, still in the tab order.
                        data-disabled={greyed ? "" : undefined}
                        // While the engine starts, a flat block of the switch's size (MainPage.css.ts).
                        data-skeleton={starting ? "" : undefined}
                        // A press anywhere on the row reaches the switch through its label: one press, one toggle.
                        onClick={press}
                        onKeyDown={event => {
                            if (event.key === " " || event.key === "Enter") {
                                event.preventDefault();
                                if (!event.repeat) press();
                            }
                        }}
                    />
                </span>

                <div className={getClassNames(styles.switch_indicator)}></div>
                {pending && (
                    <span className={styles.loader}></span>
                )}
            </label>
        </Tooltip>
    );
};
