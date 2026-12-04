import { useI18n } from "@useI18n";
import { useVr } from "@logics_configs";
import { sendCommand } from "../../../../../../logics/common/ipcClient.ts";
import RedoSvg from "@images/redo.svg?react";
import CheckMarkSvg from "@images/check_mark.svg?react";
import { ActionButtonContainer, SwitchContainer } from "../_templates/Templates";
import { SectionLabelComponent } from "../_components";

type Current = { state?: string; data?: unknown };
type VrPanelProps = { current: Current; toggle: () => unknown; resetLauncher: () => unknown };

// The VR UI: the wrist launcher and windows inside VR (#1077, decision 9 (a): out of the experimental
// features, on the VR page again). It keeps its own saved switch (OVERLAY_VR_PANEL,
// /set/enable/overlay_vr_panel), so whoever had it on keeps it on wherever it is shown.
export const VrPanelSettings = () => {
    const { currentIsEnabledOverlayVrPanel, toggleIsEnabledOverlayVrPanel } = useVr();
    return <VrPanelSection current={currentIsEnabledOverlayVrPanel} toggle={toggleIsEnabledOverlayVrPanel}
        resetLauncher={() => sendCommand("/run/vr_launcher_reset")} />;
};

// The switch, and the launcher's reset under it while it is on.
export const VrPanelSection = ({ current, toggle, resetLauncher }: VrPanelProps) => {
    const { t } = useI18n();
    return (
        <div>
            <SectionLabelComponent label={t("config_page.vr.section_label_vr_panel")} />
            <SwitchContainer
                setting_id="overlay_vr_panel"
                label={t("config_page.vr.vr_panel.label")}
                desc={t("config_page.vr.vr_panel.desc")}
                variable={current}
                toggleFunction={toggle}
            />
            {current.data === true && <ActionButtonContainer
                setting_id="overlay_vr_panel.reset_launcher"
                label={t("config_page.vr.vr_panel.reset_launcher.label")}
                desc={t("config_page.vr.vr_panel.reset_launcher.desc")}
                IconComponent={RedoSvg}
                ClickedIconComponent={CheckMarkSvg}
                clicked_duration={1000}
                onclickFunction={resetLauncher}
            />}
        </div>
    );
};
