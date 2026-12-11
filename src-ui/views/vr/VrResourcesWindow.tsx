import { useI18n } from "@useI18n";
import { useResourceUsage } from "../../logics/resources/useResourceUsage.ts";
import { ResourceBreakdown } from "../app/resource_usage/ResourceBreakdown";
import { VrWindow } from "./VrWindow";
import { ResourcesSvg } from "./VrLauncherIcons";
import * as styles from "./VrResourcesWindow.css.ts";

// What the app uses of the PC now, in VR (#1924): the main window's breakdown, mirrored from it
// (VrPanelSyncController). The main window reads it every 2 s while the VR panel is on. It only
// reads, so the settings page being open does not lock it.
export const VrResourcesWindow = ({ onClose }: { onClose: () => void }) => {
    const { t } = useI18n();
    const { currentResourceUsage } = useResourceUsage();
    return <VrWindow Icon={ResourcesSvg} title={t("resource_usage.vr_window")} onClose={onClose} is_lockable={false}>
        <div className={styles.body}>
            <ResourceBreakdown usage={currentResourceUsage.data} />
        </div>
    </VrWindow>;
};
