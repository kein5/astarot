import { useEffect, useRef, useState } from "react";
import { useI18n } from "@useI18n";
import { useTranscription } from "@logics_configs";
import { useMainFunction } from "@logics_main";
import { useOpenSettings } from "../../../logics/common/useOpenSettings";
import { useTranscriptionConsent } from "../../../logics/transcription/useTranscriptionConsent";
import type { TranscriptionConsentRequest } from "../../../logics/transcription/useTranscriptionConsent";
import { useConsentDialog } from "../../../logics/common/useConsentDialog";
import { useRecognitionState } from "../../../logics/setup/useRecognitionState";
import { useFirstRunSetup } from "../../../logics/setup/useFirstRunSetup";
import { localRecognitionState } from "../../../logics/setup/firstRunSetup.ts";
import * as styles from "../config_page/setting_section/setting_box/advanced_settings/VoiceSettings.css.ts";
import * as dialogStyles from "../config_page/setting_section/setting_box/_components/download_models/LegacyModelDownloadDialog.css.ts";
import { Button, Dialog, DialogFooter, DialogHeader, DialogTitle } from "../../kit/index.ts";

// The engine the user chose, and the request it answers.
type Selection = { engine: string; request: TranscriptionConsentRequest };

export const TranscriptionConsentController = () => {
    const { t } = useI18n();
    const { request, setRequest } = useTranscriptionConsent();
    const { currentSelectedTranscriptionEngine, setSelectedTranscriptionEngine } = useTranscription();
    const { setTranscriptionSend, setTranscriptionReceive } = useMainFunction();
    const openSettingsAt = useOpenSettings();
    const { server, paths } = useRecognitionState();
    const { openSetup } = useFirstRunSetup();
    const { dialog, close } = useConsentDialog(!!request);
    const selection = useRef<Selection | null>(null);
    const [choice, setChoice] = useState<Selection | null>(null);
    const cancel = () => { selection.current = null; setChoice(null); close(); setRequest(null); };

    useEffect(() => () => { selection.current = null; setRequest(null); }, [setRequest]);
    useEffect(() => {
        const waiting = selection.current;
        if (!waiting || request !== waiting.request || currentSelectedTranscriptionEngine.state !== "ok") return;
        // A write being sent is not an acknowledgement. Continue only after the
        // saved selection comes back through the ordinary settings response.
        if (currentSelectedTranscriptionEngine.data !== waiting.engine) {
            selection.current = null;
            return;
        }
        selection.current = null;
        close();
        // Local starts at once. A missing speech.cpp model the dialog did not know of is
        // reported by the switch itself, with the way to download it after consent.
        setRequest(null);
        // The request is the one the choice answers (checked above).
        (waiting.request.endpoint.endsWith("_send") ? setTranscriptionSend : setTranscriptionReceive)(true);
    }, [request, choice, currentSelectedTranscriptionEngine.data, currentSelectedTranscriptionEngine.state]);

    if (!request) return null;
    const choose = async (engine: string) => {
        if (selection.current) return;
        const waiting = { engine, request };
        selection.current = waiting;
        setChoice(waiting);
        const sent = await setSelectedTranscriptionEngine(engine);
        if (sent === false && selection.current === waiting) selection.current = null;
    };
    const pending = currentSelectedTranscriptionEngine.state === "pending";
    const openSettings = () => { cancel(); openSettingsAt({ page: "transcription" }); };
    // Local on the bundled server without its models (#1365): choosing it here would only be
    // refused for the models. The first-run setup prepares them, as the switch's own refusal leads
    // to (RecognitionFixController): it shows what it downloads and how large it is, downloads only
    // after consent, then chooses Local. Nothing is turned on, as there.
    const setup = request.mode === "choose" && localRecognitionState({ server, paths }) === "needs_setup";
    const getModels = () => { cancel(); openSetup(); };
    // Named by its title, without a description, as before the kit (D-23, D-43).
    return <div className={`${styles.container} ${dialogStyles.host}`}>
        <Dialog ref={dialog} open={!!request} onOpenChange={cancel} aria-describedby={undefined}>
            <DialogHeader>
                <DialogTitle>{t("transcription_consent.title")}</DialogTitle>
                {request.mode === "choose" ? <>
                    <p>{t(setup ? "transcription_consent.speechcpp_setup_notice" : "transcription_consent.speechcpp_notice")}</p>
                    <p>{t("transcription_consent.cloud_notice")}</p>
                </> : <p>{t("backend_errors.TRANSCRIPTION_ENGINE_UNAVAILABLE")}</p>}
            </DialogHeader>
            <DialogFooter>
                <Button autoFocus onClick={cancel}>{t("transcription_consent.cancel")}</Button>
                <Button onClick={openSettings}>{t("transcription_consent.settings")}</Button>
                {setup ? <Button onClick={getModels}>{t("transcription_consent.get_models")}</Button>
                    : request.mode === "choose" && <Button disabled={pending} onClick={() => choose("SpeechCpp")}>{t("transcription_consent.speechcpp")}</Button>}
            </DialogFooter>
        </Dialog>
    </div>;
};
