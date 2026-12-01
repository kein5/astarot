import { useState } from "react";
import { useI18n } from "@useI18n";
import { useExperimentalFeature, useSettingValue, useTalkAi } from "@logics_configs";
import { AWAIT_ANSWER } from "../../../../../../logics/common/ipcClient.ts";
import { useConsentDialog } from "../../../../../../logics/common/useConsentDialog";
import { useTalkAiProxy } from "../../../../../../logics/talk_ai/useTalkAiProxy.ts";
import { NOTICE_VERSION, readOptions } from "../../../../../../logics/talk_ai/talkAiProxy.ts";
import { proxyBadgeName } from "../../../../../../logics/avatarParameters/avatarParameters.ts";
import type { ProxyReadiness } from "../../../../../../logics/talk_ai/talkAiProxy.ts";
import * as dialogStyles from "../_components/app_dialog/AppDialog.css.ts";
import * as voiceStyles from "../advanced_settings/VoiceSettings.css.ts";
import { Button, Dialog, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "astarot-segal";
import * as styles from "./TalkAi.css.ts";

// The checks of the first-run notice (★8 (a)): each one ticked before the first start.
export const FIRST_RUN_CHECKS = ["check_automatic", "check_heard", "check_limits"] as const;

// The consent of the proxy conversation (#1564, ADR-018, 2.4), asked anew at every start. It says
// what goes where, what plays into VRChat and how the people around are told, what is kept and how
// to stop, before anything leaves the PC; Cancel is where the focus starts. The first start also
// asks for the three checks of the first-run notice, and records them (TALK_AI_PROXY_NOTICE_ACK)
// before it starts.
export const TalkAiProxyDialog = ({ readiness, onClose }: { readiness: ProxyReadiness; onClose: () => void }) => {
    const { t } = useI18n();
    const { start } = useTalkAiProxy();
    const { currentTalkAiProxyOptions, setTalkAiProxyNoticeAck } = useTalkAi();
    const { dialog, close } = useConsentDialog(true);
    const firstRun = !readiness.noticeAcknowledged;
    const [checked, setChecked] = useState<readonly string[]>([]);
    const ready = !firstRun || FIRST_RUN_CHECKS.every(check => checked.includes(check));
    const { chatbox } = readOptions(currentTalkAiProxyOptions.data);
    // How the people around are told (★1 (a)): the spoken notice, the chatbox prefix when that is on,
    // and the avatar's badge when the avatar link sends it (#1566), under the name it goes by.
    const badge = proxyBadgeName(useExperimentalFeature("avatar_parameters"), useSettingValue("AvatarParameters").data);
    const told = t(chatbox ? "talk_ai.proxy.consent.disclosure_chatbox" : "talk_ai.proxy.consent.disclosure_value");
    const disclosure = badge === null ? told : t("talk_ai.proxy.consent.disclosure_avatar", { told, name: badge });
    const toggle = (check: string, on: boolean) => setChecked(list => on ? [...list, check] : list.filter(item => item !== check));
    const cancel = () => { close(); onClose(); };
    const agree = async () => {
        close();
        onClose();
        if (firstRun) {
            const acknowledged = await setTalkAiProxyNoticeAck(NOTICE_VERSION, AWAIT_ANSWER);
            if (typeof acknowledged === "object" && acknowledged !== null && "status" in acknowledged && acknowledged.status !== 200) return;
        }
        void start(readiness);
    };
    return <div className={`${voiceStyles.container} ${dialogStyles.host}`}>
        <Dialog ref={dialog} open onOpenChange={cancel}>
            <DialogHeader>
                <DialogTitle>{t("talk_ai.proxy.consent.title")}</DialogTitle>
                <DialogDescription>{t("talk_ai.proxy.consent.what", { name: readiness.providerName })}</DialogDescription>
            </DialogHeader>
            <dl className={dialogStyles.facts}>
                <div className={dialogStyles.fact}><dt>{t("talk_ai.proxy.consent.heard")}</dt><dd>{t("talk_ai.proxy.consent.heard_value")}</dd></div>
                <div className={dialogStyles.fact}><dt>{t("talk_ai.proxy.consent.destination")}</dt>
                    <dd><code className={dialogStyles.path}>{readiness.destination}</code></dd></div>
                <div className={dialogStyles.fact}><dt>{t("talk_ai.proxy.consent.answer")}</dt><dd>{t("talk_ai.proxy.consent.answer_value")}</dd></div>
                <div className={dialogStyles.fact} data-fact="disclosure"><dt>{t("talk_ai.proxy.consent.disclosure")}</dt>
                    <dd>{disclosure}</dd></div>
                <div className={dialogStyles.fact}><dt>{t("talk_ai.proxy.consent.records")}</dt><dd>{t("talk_ai.proxy.consent.records_value")}</dd></div>
                <div className={dialogStyles.fact}><dt>{t("talk_ai.proxy.consent.stop")}</dt><dd>{t("talk_ai.proxy.consent.stop_value")}</dd></div>
            </dl>
            {readiness.cloud && <p data-consent="cloud">{t("talk_ai.proxy.consent.cloud")}</p>}
            {firstRun && <fieldset data-consent="first_run">
                <legend>{t("talk_ai.proxy.consent.first_title")}</legend>
                {FIRST_RUN_CHECKS.map(check => <label key={check} className={styles.check}>
                    <input type="checkbox" checked={checked.includes(check)} onChange={event => toggle(check, event.target.checked)} />
                    <span>{t(`talk_ai.proxy.consent.${check}`)}</span>
                </label>)}
            </fieldset>}
            <DialogFooter>
                <Button autoFocus onClick={cancel}>{t("talk_ai.proxy.consent.cancel")}</Button>
                <Button tone="primary" disabled={!ready} onClick={() => void agree()}>{t("talk_ai.proxy.consent.agree")}</Button>
            </DialogFooter>
        </Dialog>
    </div>;
};
