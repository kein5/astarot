import { useEffect, useRef } from "react";
import { useI18n } from "@useI18n";
import { useIsBackendReady, useIsOpenedConfigPage, useIsSoftwareUpdating, useNotificationStatus } from "@logics_common";
import { useExperimentalFeature, useSavedPhrases } from "@logics_configs";
import { useMessage } from "../../../logics/common/useMessage";
import { isSavedPhraseId, savedPhraseActions, savedPhraseNumber, sendSavedPhrase } from "../../../logics/savedPhrases/savedPhrases.ts";

// How the main window sends a saved phrase (#445), for the hotkeys and the tray companion's control
// panel: as text typed in the main window is sent (useMessage.sendMessage), so its row shows in the
// conversation log and translation, the chatbox and speech follow the switches and settings in
// force. It sends only while the main window could send typed text, as Quick Chat does, and while
// the experimental feature is on. A slot without a phrase is not sent; the user is told which one,
// and where to write it.
export const SavedPhrasesController = () => {
    const { t } = useI18n();
    const { sendMessage } = useMessage();
    const { currentSavedPhrases } = useSavedPhrases();
    const { currentIsBackendReady } = useIsBackendReady();
    const { currentIsSoftwareUpdating } = useIsSoftwareUpdating();
    const { currentIsOpenedConfigPage } = useIsOpenedConfigPage();
    const { showNotification_Warning } = useNotificationStatus();
    const on = useExperimentalFeature("saved_phrases");
    const ready = on && currentIsBackendReady.data === true && !currentIsSoftwareUpdating.data && !currentIsOpenedConfigPage.data;
    // Read when a phrase is asked for, not when the sender was published.
    const latest = useRef({ phrases: currentSavedPhrases.data, ready, sendMessage, t, showNotification_Warning });
    latest.current = { phrases: currentSavedPhrases.data, ready, sendMessage, t, showNotification_Warning };
    useEffect(() => {
        savedPhraseActions.send = id => {
            const now = latest.current;
            if (sendSavedPhrase(now.phrases, id, now.ready, text => { void now.sendMessage(text); })) return true;
            if (now.ready && isSavedPhraseId(id)) {
                now.showNotification_Warning(now.t("config_page.saved_phrases.empty_notice", { number: savedPhraseNumber(id) }),
                    { category_id: "saved_phrase_empty" });
            }
            return false;
        };
        return () => { savedPhraseActions.send = null; };
    }, []);
    return null;
};
