import { VoiceRouteSettings } from "./VoiceRouteSettings";
import { AdvancedSection } from "../_components/advanced_section/AdvancedSection";
import { PagePointer } from "../_components/page_pointer/PagePointer";
import { HintDescriptions } from "../_components/hint/Hint";
import { OutOfScope } from "../_components/preset_scope/PresetScope";
import { usePresetScope } from "../../../../../../logics/configs/usePresetScope.ts";
import { useI18n } from "@useI18n";
import * as styles from "./Device.css.ts";
import clsx from "clsx";
import { useStore_IsBreakPoint } from "@store";
import { ui_configs } from "@ui_configs";
import {
    useDevice,
    useTranscription,
} from "@logics_configs";
import { useEffect } from "react";
import { useRealtimeASR } from "../../../../../../logics/transcription/useRealtimeASR";
import { realtimeSourceInUse } from "../../../../../../logics/transcription/realtimeSourceInUse";
import { CLOUD_TRANSCRIPTION_ENGINES } from "../../../../../../logics/configs/cloudTranscription";
import type { CaptionSource } from "../../../../../../logics/transcription/realtimeCaptionState";

import {
    MultiDropdownMenuContainer,
} from "../_templates/Templates";

import {
    SectionLabelComponent,
    LabelComponent,
    DropdownMenu,
    ThresholdComponent,
    RadioButton,
    SettingSwitch,
} from "../_components";
import type { SettingSwitchValue } from "../_components/setting_switch/SettingSwitch";
import type { AtomState } from "@store";
import type { DropdownSelection } from "../_components/dropdown_menu/DropdownMenu";

// Which part of a device container a place draws: the device rows, or the sensitivity in 「詳細設定」.
type ContainerPart = "device" | "sensitivity";

export interface AutoSelectSwitchProps {
    secondary_label?: string;
    variable: SettingSwitchValue;
    toggleFunction?: () => void;
}

// "Auto select" in a device row: a settings switch with its name beside it, like every other
// on/off setting (K-02, decided on 2026-11-25). It heads the field column, over the lists it
// chooses for, on the microphone and the speaker alike, so which choice it makes is read from
// where it is.
export const AutoSelectSwitch = ({ secondary_label, variable, toggleFunction }: AutoSelectSwitchProps) => (
    <div className={styles.auto_select}>
        <SettingSwitch show_label dense label={secondary_label} variable={variable} toggleFunction={toggleFunction} />
    </div>
);

// The microphone and the speaker are chosen first; how sensitive each is, and the voice route,
// are set once, in 「詳細設定」, whose line shows them (#554). A part of MicContainer and
// SpeakerContainer is drawn in each place, so each keeps its state in one component.
export const Device = () => {
    const { t } = useI18n();
    const { currentMicVadFilter, currentEnableAutomaticMicThreshold, currentSpeakerVadFilter,
        currentEnableAutomaticSpeakerThreshold, currentVadAvailable } = useDevice();
    const mode = (vad: AtomState<boolean>, automatic: AtomState<boolean>) => currentVadAvailable.data === true && vad.data === true ? "option_vad"
        : automatic.data === true ? "option_auto" : "option_manual";
    // The uses picked (#1571): the microphone is folded when neither Mic input nor the voice changer
    // is among them (and both are off), the speaker when Listening is not (and it is off); each
    // keeps its place, closed behind its name. "Everything" shows the page whole.
    const scope = usePresetScope();
    const mic = t("config_page.device.section_label_mic"), speaker = t("config_page.device.section_label_speaker");
    // Reviewed against #614: the rows' descriptions are their labels' hints.
    return (
        <HintDescriptions>
        <div className={styles.container}>
            {scope.microphone ? <MicContainer part="device" /> : <OutOfScope name={mic}><MicContainer part="device" /></OutOfScope>}
            {scope.listening ? <SpeakerContainer part="device" /> : <OutOfScope name={speaker}><SpeakerContainer part="device" /></OutOfScope>}
            <AdvancedSection status={t("config_page.advanced_status.device", {
                mic: t(`config_page.device.mic_dynamic_energy_threshold.${mode(currentMicVadFilter, currentEnableAutomaticMicThreshold)}`),
                speaker: t(`config_page.device.speaker_dynamic_energy_threshold.${mode(currentSpeakerVadFilter, currentEnableAutomaticSpeakerThreshold)}`) })}>
                {scope.microphone ? <MicContainer part="sensitivity" /> : <OutOfScope name={mic}><MicContainer part="sensitivity" /></OutOfScope>}
                {scope.listening ? <SpeakerContainer part="sensitivity" /> : <OutOfScope name={speaker}><SpeakerContainer part="sensitivity" /></OutOfScope>}
                <VoiceRouteSettings subheading />
                {/* Mute sync lives on the VRChat page, which it is about (IA-03). */}
                <PagePointer label={t("config_page.others.vrc_mic_mute_sync.label")} description={t("config_page.device.mute_sync_pointer")}
                    tab="vrchat" target="vrc_mic_mute_sync" action={t("config_page.device.mute_sync_action")} />
            </AdvancedSection>
        </div>
        </HintDescriptions>
    );
};

const MicContainer = ({ part }: { part: ContainerPart }) => {
    const { t } = useI18n();
    const {
        currentEnableAutoMicSelect,
        toggleEnableAutoMicSelect,
        currentMicDeviceOptions,
        currentMicHostList,

        currentSelectedMicHost,
        setSelectedMicHost,
        currentSelectedMicDeviceId,
        setSelectedMicDeviceId,

        currentMicVadFilter,
        toggleMicVadFilter,
        currentEnableAutomaticMicThreshold,
        toggleEnableAutomaticMicThreshold,
        currentVadAvailable,
    } = useDevice();

    const selectFunction_host = (selected_data: DropdownSelection) => {
        void setSelectedMicHost(selected_data.selected_id);
    };

    const selectFunction_device = (selected_data: DropdownSelection) => {
        void setSelectedMicDeviceId(selected_data.selected_id);
    };

    const is_disabled_selector = currentEnableAutoMicSelect.data === true || currentEnableAutoMicSelect.state === "pending";

    // Without a VAD engine a saved VAD switch cuts nothing: show the mode that applies.
    const is_vad_available = currentVadAvailable.data === true;
    const is_mic_vad_active = is_vad_available && currentMicVadFilter.data === true;

    const getMicSensitivityMode = () => {
        if (is_mic_vad_active) return "vad";
        if (currentEnableAutomaticMicThreshold.data === true) return "auto";
        return "manual";
    };

    const setMicSensitivityMode = (id: string) => {
        if (id === "vad") {
            if (!currentMicVadFilter.data) toggleMicVadFilter();
            return;
        }
        if (currentMicVadFilter.data) toggleMicVadFilter();
        if (currentEnableAutomaticMicThreshold.data !== (id === "auto")) {
            toggleEnableAutomaticMicThreshold();
        }
    };

    const mic_sensitivity_mode = getMicSensitivityMode();
    const mic_sensitivity_variable = {
        data: mic_sensitivity_mode,
        state: currentMicVadFilter.state === "pending" || currentEnableAutomaticMicThreshold.state === "pending" ? "pending" : currentMicVadFilter.state,
    };

    if (part === "device") return (
        <div className={styles.mic_container}>
            <SectionLabelComponent label={t("config_page.device.section_label_mic")} />
            <MultiDropdownMenuContainer
                setting_id="mic_host_device"
                label={t("config_page.device.mic_host_device.label")}
                // Say what this choice drives; only Linux lists PipeWire inputs.
                desc={currentSelectedMicHost.data === "PipeWire" ? t("config_page.device.mic_host_device.desc_pipewire") : t("config_page.device.mic_host_device.desc")}
                dropdown_settings={[
                    // First in the column of lists, over the host and the device it chooses.
                    {
                        insert_component: AutoSelectSwitch,
                        insert_component_props: {
                            secondary_label: t("config_page.device.label_auto_select"),
                            variable: currentEnableAutoMicSelect,
                            toggleFunction: toggleEnableAutoMicSelect,
                        },
                    },
                    {
                        dropdown_id: "mic_host",
                        secondary_label: t("config_page.device.label_host"),
                        selected_id: currentSelectedMicHost.data,
                        list: currentMicHostList.data,
                        selectFunction: selectFunction_host,
                        state: currentSelectedMicHost.state,
                        is_disabled: is_disabled_selector,
                    },
                    {
                        dropdown_id: "mic_device",
                        secondary_label: t("config_page.device.label_device"),
                        selected_id: currentSelectedMicDeviceId.data,
                        list: currentMicDeviceOptions.data,
                        selectFunction: selectFunction_device,
                        state: currentSelectedMicDeviceId.state,
                        is_disabled: is_disabled_selector,
                    }
                ]}
            />
            {/* The speech recognition on this PC listens to this microphone, unless its realtime
                captions override it on the speech recognition page: then a row says which one it
                hears and leads there (#1510; DESIGN.md "Roles in settings"). */}
            <RealtimeSourcePointer source="mic" label={t("config_page.device.realtime_mic_pointer.label")}
                description={t("config_page.device.realtime_mic_pointer.desc")} action={t("config_page.device.realtime_mic_pointer.action")} />
        </div>
    );

    return (
        <div className={styles.mic_container}>
            <SectionLabelComponent sub label={t("config_page.device.section_label_mic_sensitivity")} />
            <div className={styles.threshold_container} data-setting-id="mic_dynamic_energy_threshold">
                <div className={styles.threshold_switch_section}>
                    <LabelComponent label={t("config_page.device.mic_dynamic_energy_threshold.label")} />
                    <RadioButton
                        name="mic_sensitivity_mode"
                        checked_variable={mic_sensitivity_variable}
                        selectFunction={setMicSensitivityMode}
                        options={[
                            {
                                id: "vad",
                                label: t("config_page.device.mic_dynamic_energy_threshold.option_vad"),
                                desc: is_vad_available
                                    ? t("config_page.device.mic_dynamic_energy_threshold.desc_for_vad")
                                    : t("config_page.device.desc_vad_unavailable"),
                                disabled: !is_vad_available,
                            },
                            {
                                id: "auto",
                                label: t("config_page.device.mic_dynamic_energy_threshold.option_auto"),
                                desc: t("config_page.device.mic_dynamic_energy_threshold.desc_for_automatic"),
                            },
                            {
                                id: "manual",
                                label: t("config_page.device.mic_dynamic_energy_threshold.option_manual"),
                                desc: t("config_page.device.mic_dynamic_energy_threshold.desc_for_manual"),
                            },
                        ]}
                    />
                </div>
                <div className={styles.threshold_section}>
                    <ThresholdComponent
                        id="mic_threshold"
                        min={ui_configs.mic_threshold_min}
                        max={ui_configs.mic_threshold_max}
                        is_vad_active={is_mic_vad_active}
                    />
                </div>
            </div>
        </div>
    );
};

const SpeakerContainer = ({ part }: { part: ContainerPart }) => {
    const { t } = useI18n();
    const {
        currentEnableAutoSpeakerSelect,
        toggleEnableAutoSpeakerSelect,
        currentSpeakerDeviceOptions,
        currentSelectedSpeakerDeviceId,
        setSelectedSpeakerDeviceId,
        currentSpeakerVadFilter,
        toggleSpeakerVadFilter,
        currentEnableAutomaticSpeakerThreshold,
        toggleEnableAutomaticSpeakerThreshold,
        currentVadAvailable,
    } = useDevice();

    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedSpeakerDeviceId(selected_data.selected_id);
    };

    const is_disabled_selector = currentEnableAutoSpeakerSelect.data === true || currentEnableAutoSpeakerSelect.state === "pending";

    const is_vad_available = currentVadAvailable.data === true;
    const is_speaker_vad_active = is_vad_available && currentSpeakerVadFilter.data === true;

    const getSpeakerSensitivityMode = () => {
        if (is_speaker_vad_active) return "vad";
        if (currentEnableAutomaticSpeakerThreshold.data === true) return "auto";
        return "manual";
    };

    const setSpeakerSensitivityMode = (id: string) => {
        if (id === "vad") {
            if (!currentSpeakerVadFilter.data) toggleSpeakerVadFilter();
            return;
        }
        if (currentSpeakerVadFilter.data) toggleSpeakerVadFilter();
        if (currentEnableAutomaticSpeakerThreshold.data !== (id === "auto")) {
            toggleEnableAutomaticSpeakerThreshold();
        }
    };

    const { currentIsBreakPoint } = useStore_IsBreakPoint();
    const device_container_class = clsx(styles.device_container, {
        [styles.is_break_point]: currentIsBreakPoint.data,
    });

    const speaker_sensitivity_mode = getSpeakerSensitivityMode();
    const speaker_sensitivity_variable = {
        data: speaker_sensitivity_mode,
        state: currentSpeakerVadFilter.state === "pending" || currentEnableAutomaticSpeakerThreshold.state === "pending" ? "pending" : currentSpeakerVadFilter.state,
    };

    if (part === "device") return (
        <div className={styles.speaker_container}>
            <SectionLabelComponent label={t("config_page.device.section_label_speaker")} />
            <div className={device_container_class} data-setting-id="speaker_device">
                <LabelComponent label={t("config_page.device.speaker_device.label")} />
                <div className={styles.device_contents}>
                    <AutoSelectSwitch
                        secondary_label={t("config_page.device.label_auto_select")}
                        variable={currentEnableAutoSpeakerSelect}
                        toggleFunction={toggleEnableAutoSpeakerSelect}
                    />
                    <DropdownMenu
                        dropdown_id="speaker_device"
                        secondary_label={t("config_page.device.label_device")}
                        label={t("config_page.device.speaker_device.label")}
                        selected_id={currentSelectedSpeakerDeviceId.data}
                        list={currentSpeakerDeviceOptions.data}
                        selectFunction={selectFunction}
                        state={currentSelectedSpeakerDeviceId.state}
                        is_disabled={is_disabled_selector}
                    />
                </div>
            </div>
            {/* What the realtime captions hear of the game follows this speaker the same way (#1510). */}
            <RealtimeSourcePointer source="speaker" label={t("config_page.device.realtime_speaker_pointer.label")}
                description={t("config_page.device.realtime_speaker_pointer.desc")} action={t("config_page.device.realtime_speaker_pointer.action")} />
        </div>
    );

    return (
        <div className={styles.speaker_container}>
            <SectionLabelComponent sub label={t("config_page.device.section_label_speaker_sensitivity")} />
            <div className={styles.threshold_container} data-setting-id="speaker_dynamic_energy_threshold">
                <div className={styles.threshold_switch_section}>
                    <LabelComponent label={t("config_page.device.speaker_dynamic_energy_threshold.label")} />
                    <RadioButton
                        name="speaker_sensitivity_mode"
                        checked_variable={speaker_sensitivity_variable}
                        selectFunction={setSpeakerSensitivityMode}
                        options={[
                            {
                                id: "vad",
                                label: t("config_page.device.speaker_dynamic_energy_threshold.option_vad"),
                                desc: is_vad_available
                                    ? t("config_page.device.speaker_dynamic_energy_threshold.desc_for_vad")
                                    : t("config_page.device.desc_vad_unavailable"),
                                disabled: !is_vad_available,
                            },
                            {
                                id: "auto",
                                label: t("config_page.device.speaker_dynamic_energy_threshold.option_auto"),
                                desc: t("config_page.device.speaker_dynamic_energy_threshold.desc_for_automatic"),
                            },
                            {
                                id: "manual",
                                label: t("config_page.device.speaker_dynamic_energy_threshold.option_manual"),
                                desc: t("config_page.device.speaker_dynamic_energy_threshold.desc_for_manual"),
                            },
                        ]}
                    />
                </div>
                <div className={styles.threshold_section}>
                    <ThresholdComponent
                        id="speaker_threshold"
                        min={ui_configs.speaker_threshold_min}
                        max={ui_configs.speaker_threshold_max}
                        is_vad_active={is_speaker_vad_active}
                    />
                </div>
            </div>
        </div>
    );
};

// The row that leads from this page's microphone or speaker to the input the speech recognition on
// the PC (speech.cpp) listens to instead, while "Realtime captions" on the speech recognition page
// overrides this page's choice (#1510; it follows this page by default). It says which input that is
// now: the system's default, the one chosen, or that the one chosen is not connected. Without an
// override, or with an API engine in use, recognition records this page's choice, so the row is not
// shown; nor is it while the captions' settings are not known.
type RealtimeSourcePointerProps = { source: CaptionSource; label: string; description: string; action: string };
export const RealtimeSourcePointer = ({ source, label, description, action }: RealtimeSourcePointerProps) => {
    const { t } = useI18n();
    const { currentSelectedTranscriptionEngine } = useTranscription();
    const { settings, endpoints, send } = useRealtimeASR();
    useEffect(() => {
        // Asked once the page opens; the answers arrive through the realtime captions' store.
        void send("/get/data/realtime_asr_settings");
        void send("/get/data/realtime_asr_endpoints", { source });
    }, [send, source]);
    if (CLOUD_TRANSCRIPTION_ENGINES.some(engine => engine.id === currentSelectedTranscriptionEngine.data)) return null;
    const key = `config_page.device.realtime_${source}_pointer`;
    const inUse = realtimeSourceInUse(settings, endpoints, source);
    if (inUse === null || inUse.kind === "devices") return null;
    const device = inUse.kind === "device" ? inUse.label : t(`${key}.${inUse.kind}`);
    return <PagePointer label={label} status={t(`${key}.in_use`, { device })}
        description={description} tab="transcription" target={`realtime_${source}`} action={action} />;
};
