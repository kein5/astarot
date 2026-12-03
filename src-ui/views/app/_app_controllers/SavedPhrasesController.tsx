import { useEffect, useRef } from "react";
import { useI18n } from "@useI18n";
import { useIsBackendReady, useIsOpenedConfigPage, useIsSoftwareUpdating, useNotificationStatus } from "@logics_common";
import { useExperimentalFeature, useSavedPhrases } from "@logics_configs";
import { useMessage } from "../../../logics/common/useMessage";
import { requestCommand } from "../../../logics/common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf } from "../../../logics/errors/featureRefusal.ts";
import {
    SAVED_PHRASE_AUDIO_MAX_SECONDS, isSavedPhraseId, savedPhraseActions, savedPhraseAudioError, savedPhraseNumber, sendSavedPhrase,
} from "../../../logics/savedPhrases/savedPhrases.ts";
import type { SavedPhraseId } from "../../../logics/savedPhrases/savedPhrases.ts";

// How the main window sends a saved phrase (#445), for the hotkeys and the tray companion's control
// panel: as text typed in the main window is sent (useMessage.sendMessage), so its row shows in the
// conversation log and translation, the chatbox and speech follow the switches and settings in
// force. A slot with audio (#1746) names itself, and the core plays the audio in place of reading
// the words aloud; a slot with audio and no words asks the core to play it alone. It sends only
// while the main window could send typed text, as Quick Chat does, and while the experimental
// feature is on. A slot with neither is not sent; the user is told which one, and where to write it.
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
        // The audio of a slot without words: a refusal (speech off, muted, a file that cannot be
        // read) is said, as nothing else shows that the press did nothing.
        const play = async (id: SavedPhraseId) => {
            const refusal = refusalOf(await requestCommand("/run/play_saved_phrases_audio", { slot: id }, SAYS_REFUSAL));
            // Stop speech came first: the user stopped it, and nothing more is said.
            if (!refusal || refusal.code === "saved_phrase_audio_stopped") return;
            const now = latest.current;
            const reason = now.t(`config_page.saved_phrases.audio.errors.${savedPhraseAudioError(refusal.code)}`, { max: SAVED_PHRASE_AUDIO_MAX_SECONDS });
            now.showNotification_Warning(now.t("config_page.saved_phrases.audio.play_notice", { number: savedPhraseNumber(id), reason }),
                { category_id: "saved_phrase_audio" });
        };
        savedPhraseActions.send = id => {
            const now = latest.current;
            const send = (text: string, audioOf: SavedPhraseId | null) => { void now.sendMessage(text, undefined, audioOf); };
            if (sendSavedPhrase(now.phrases, id, now.ready, send, slot => { void play(slot); })) return true;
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
