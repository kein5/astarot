import * as styles from "./ExperimentalFeatures.css.ts";
import { useI18n } from "@useI18n";
import { useExperimentalFeatures, useVr } from "@logics_configs";
import { useStdoutToPython } from "@useStdoutToPython";
import RedoSvg from "@images/redo.svg?react";
import CheckMarkSvg from "@images/check_mark.svg?react";
import {
    EXPERIMENTAL_FEATURES,
    isExperimentalFeatureEnabled,
    experimentalFeatureLabelKey,
    experimentalFeatureDescKey,
    experimentalFeatureLeadKey,
    experimentalFeatureRequest,
} from "../../../../../../logics/configs/experimentalFeatures.ts";
import type { ExperimentalFeature, ExperimentalFeatureValues } from "../../../../../../logics/configs/experimentalFeatures.ts";
import { ActionButtonContainer, SwitchContainer, DropdownMenuContainer } from "../_templates/Templates";
import { SectionLabelComponent } from "../_components";
import { HintDescriptions } from "../_components/hint/Hint";
import { PagePointer } from "../_components/page_pointer/PagePointer";

type Current = { state?: string; data?: unknown };

type ListProps = {
    features: readonly ExperimentalFeature[];
    current: Current;
    setValues: (values: ExperimentalFeatureValues) => unknown;
    // The VR panel (VR UI), listed here with the features on trial (#554, Q-05).
    vrPanel?: VrPanelProps;
    // The update channel (#466): Stable, the default, or Beta.
    channel?: { current: Current; set: (channel: string) => unknown };
};

// The VR panel keeps its own saved switch (OVERLAY_VR_PANEL, /set/enable/overlay_vr_panel),
// so whoever had it on keeps it on after it moved here from the VR page.
type VrPanelProps = { current: Current; toggle: () => unknown; resetLauncher: () => unknown };

// Features that came from the experimental branch after their hands-on checks. Every one is
// off until the user turns it on here (Issue #361).
export const ExperimentalFeatures = () => {
    const { currentIsEnabledOverlayVrPanel, toggleIsEnabledOverlayVrPanel } = useVr();
    const { asyncStdoutToPython } = useStdoutToPython();
    const { currentExperimentalFeatures, setExperimentalFeatures, currentReleaseChannel, setReleaseChannel } = useExperimentalFeatures();
    return (
        <ExperimentalFeatureList
            features={EXPERIMENTAL_FEATURES}
            current={currentExperimentalFeatures}
            setValues={setExperimentalFeatures}
            vrPanel={{ current: currentIsEnabledOverlayVrPanel, toggle: toggleIsEnabledOverlayVrPanel,
                resetLauncher: () => asyncStdoutToPython("/run/vr_launcher_reset") }}
            channel={{ current: currentReleaseChannel, set: setReleaseChannel }}
        />
    );
};

// The rows' general descriptions and the trial notice are hints here (#614, #1013). A sentence that
// says what turning a feature on changes beyond it stays on screen.
export const ExperimentalFeatureList = ({ features, current, setValues, vrPanel, channel }: ListProps) => {
    const { t } = useI18n();
    return (
        <HintDescriptions>
        <div className={styles.container}>
            {/* Like every other page, it starts with its category heading; the trial notice is
                the heading's hint (#614, #1013). */}
            <SectionLabelComponent label={t("config_page.experimental_features.section_label")}
                desc={t("config_page.experimental_features.notice")} />
            {features.length === 0 && !vrPanel && !channel
                ? <p className={styles.empty}>{t("config_page.experimental_features.empty")}</p>
                : features.map(({ id }) => {
                    const enabled = isExperimentalFeatureEnabled(current.data, id);
                    const lead = experimentalFeatureLeadKey(id);
                    return (
                        <div key={id}>
                            <SwitchContainer
                                setting_id={`experimental_features.${id}`}
                                label={t(experimentalFeatureLabelKey(id))}
                                // What turning it on changes beyond the feature is read before it is turned
                                // on: that sentence stays on screen, and how it is used is the hint.
                                lead={lead ? t(lead) : undefined}
                                desc={t(experimentalFeatureDescKey(id))}
                                variable={{ state: current.state, data: enabled }}
                                toggleFunction={() => setValues(experimentalFeatureRequest(id, !enabled))}
                            />
                            {/* The page it adds is in another group of the menu: a row leads there
                                (DESIGN.md "Roles in settings", #1266 K-4). */}
                            {id === "saved_phrases" && enabled && <PagePointer label={t("config_page.experimental_features.items.saved_phrases.page.label")}
                                description={t("config_page.experimental_features.items.saved_phrases.page.desc")} tab="saved_phrases" />}
                        </div>
                    );
                })}
            {vrPanel && <VrPanelItem {...vrPanel} />}
            {channel && <ReleaseChannelItem {...channel} />}
        </div>
        </HintDescriptions>
    );
};

// Which releases the in-app update offers (#466): Stable (the default) only the stable ones, Beta
// the betas too. A channel set here stays; the app never goes back to an older version, so from
// Beta back to Stable it waits for the next stable release.
export const RELEASE_CHANNELS = ["stable", "beta"] as const;
const ReleaseChannelItem = ({ current, set }: NonNullable<ListProps["channel"]>) => {
    const { t } = useI18n();
    const key = "config_page.experimental_features.items.release_channel";
    const list = Object.fromEntries(RELEASE_CHANNELS.map(channel => [channel, t(`${key}.${channel}`)]));
    return (
        <DropdownMenuContainer
            setting_id="experimental_features.release_channel"
            dropdown_id="release_channel"
            label={t(`${key}.label`)}
            desc={t(`${key}.desc`)}
            selected_id={current.data === "beta" ? "beta" : "stable"}
            list={list}
            selectFunction={(selected: { selected_id: string }) => set(selected.selected_id)}
            state={current.state}
        />
    );
};

// The wrist launcher and windows inside VR, from upstream VRCT and still on trial in VR.
// The launcher's reset is shown with it while it is on.
const VrPanelItem = ({ current, toggle, resetLauncher }: VrPanelProps) => {
    const { t } = useI18n();
    const key = "config_page.experimental_features.items.vr_panel";
    return (
        <div>
            <SwitchContainer
                setting_id="experimental_features.vr_panel"
                label={t(`${key}.label`)}
                desc={t(`${key}.desc`)}
                variable={current}
                toggleFunction={toggle}
            />
            {current.data === true && <ActionButtonContainer
                setting_id="experimental_features.vr_panel.reset_launcher"
                label={t(`${key}.reset_launcher.label`)}
                desc={t(`${key}.reset_launcher.desc`)}
                IconComponent={RedoSvg}
                ClickedIconComponent={CheckMarkSvg}
                clicked_duration={1000}
                onclickFunction={resetLauncher}
            />}
        </div>
    );
};
