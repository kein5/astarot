import { useI18n } from "@useI18n";
import { useStartupProgress, STARTUP_STEPS } from "../../../../../../logics/common/useStartupProgress";
import * as styles from "./LogBox.css.ts";

// The first screen's list while the engine starts: how far it has come, in the setup
// list's place and form. It is inside the inert page; StartupAnnouncer says that the
// app is starting to screen readers.
export const StartupProgress = () => {
    const { t } = useI18n();
    const { step } = useStartupProgress();
    return <ul className={styles.setup} aria-label={t("studio.startup_label")}>
        <li>
            <span>{t("studio.startup_status")}</span>
            {step > 0 && <span className={styles.progress}>{t("studio.startup_step", { step, total: STARTUP_STEPS })}</span>}
        </li>
    </ul>;
};
