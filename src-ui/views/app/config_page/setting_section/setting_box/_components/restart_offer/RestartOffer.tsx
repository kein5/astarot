import { useState } from "react";
import { useI18n } from "@useI18n";
import { restartApp } from "../../../../../../../logics/common/useRestartNeeded";
import { Badge, Button } from "../../../../../../kit/index.ts";
import * as styles from "./RestartOffer.css.ts";

// Where a change waits for ASTAROT to start again (#1533): the "Restart needed" tag, what waits in
// one sentence when the row does not say it already, and "Restart now". Restarting is the user's
// choice: nothing restarts by itself, and the change stays saved either way.
export const RestartOffer = ({ text }: { text?: string }) => {
    const { t } = useI18n();
    const [failed, setFailed] = useState(false);
    const [asked, setAsked] = useState(false);
    const restart = async () => {
        setAsked(true);
        const refused = await restartApp();
        setFailed(refused !== null);
        if (refused !== null) setAsked(false);
    };
    return <div className={styles.offer} data-restart-offer role="status">
        <div className={styles.line}>
            <Badge tone="warning">{t("config_page.common.restart_offer.badge")}</Badge>
            {text && <p className={styles.text}>{text}</p>}
        </div>
        <Button className={styles.action} disabled={asked} onClick={restart}>{t("config_page.common.restart_offer.restart_now")}</Button>
        {failed && <p role="alert" className={styles.text}>{t("config_page.common.restart_offer.failed")}</p>}
    </div>;
};
