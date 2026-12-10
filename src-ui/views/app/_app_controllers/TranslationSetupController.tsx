import { useEffect, useRef } from "react";
import { useI18n } from "@useI18n";
import { useTranslation } from "@logics_configs";
import { useMainFunction } from "@logics_main";
import { useNotificationStatus } from "@logics_common";
import { useTranslationSetup } from "../../../logics/translation/useTranslationSetup";
import { useOpenTranslatorList } from "../../../logics/translation/useOpenTranslatorList";
import { translationCatalogIds } from "../../../logics/main/setupNeeds";
import { useModelDownloads } from "../../../logics/voice/useModelDownloads";
import { followedJob } from "../../../logics/voice/acceptedJob.ts";
import { useStore_SwitchBlocks } from "@store";
import { switchBlockText } from "../../../logics/main/switchBlocks.ts";
import { TranslationModelReviewDialog } from "../config_page/setting_section/setting_box/_components/download_models/TranslationModelReviewDialog";

// Turning Translation on without its model used to fail with a notice that
// named a settings path and vanished. The review settings use (the translation
// models of the catalog) now opens where the user is. When they pressed the
// switch to get here, the switch is turned on once the model has arrived (#1015):
// the catalog's download is applied once it is verified, as the first-run setup
// applies its downloads. The user asked for the switch and agreed to the download,
// and applying a translation model writes no setting (the core finds it by its catalog id).
// Only the job the core accepted for the review's start is this download (#1820): another download
// of the same model, started elsewhere, is neither applied for it nor ends the wait.
export const TranslationSetupController = () => {
    const { t } = useI18n();
    const { request, setRequest, waiting, setWaiting, follow, unanswered, clearUnanswered, outstanding, chooseRequests } = useTranslationSetup();
    // Nothing is applied or turned on by itself while a start's answer is found missing (its notice
    // says to do it by hand), or is still to come, as it may yet be found missing (#1820).
    const held = unanswered > 0 || outstanding > 0;
    const { currentCTranslate2WeightTypeStatus, currentSelectedCTranslate2WeightType, currentSelectedTranslationComputeDevice } = useTranslation();
    const { current: currentTranslationStatus, set: setTranslation } = useMainFunction().switches.translation;
    const { showNotification_Success, showNotification_Warning } = useNotificationStatus();
    const openTranslatorList = useOpenTranslatorList();
    const { state: downloads, send: sendDownload } = useModelDownloads();
    // Safe mode's hold of the switch (#1971), as the core answers it now.
    const { currentSwitchBlocks } = useStore_SwitchBlocks();

    // An open review closes with the page; the wait for the model outlives it.
    useEffect(() => () => { setRequest(null); }, [setRequest]);
    // A model that cannot be downloaded yet: the empty conversation and the switch offer the translator list.
    // Only requests made while mounted: drawing the page again does not reopen the list.
    const handledChoose = useRef(chooseRequests);
    useEffect(() => {
        if (chooseRequests === handledChoose.current) return;
        handledChoose.current = chooseRequests;
        openTranslatorList();
    }, [chooseRequests]);
    const weights = currentCTranslate2WeightTypeStatus.data;
    const awaited = waiting ? weights.find(item => item.id === waiting.weightType) : undefined;
    // The download's own job, once the start's answer names it: a job of an earlier try, or of a
    // download started elsewhere, is not it.
    const followed = followedJob(waiting?.model, waiting, downloads);
    const ours = followed === "gone" ? undefined : followed ?? undefined;
    // Its apply went through, as the apply's answer or the job's phase says. The wait keeps it, so a
    // later job of the model that takes its place does not lose it.
    const applied = !!waiting?.applied || ours?.phase === "applied";
    const appliedJob = ours?.phase === "applied" ? ours.job_id : null;
    useEffect(() => {
        if (appliedJob) setWaiting(now => now && !now.applied && now.job === appliedJob ? { ...now, applied: true } : now);
    }, [appliedJob, setWaiting]);
    // The model is here once the core has it after the download's own apply (#1820): a model that
    // came by another download, or a start whose answer never came, turns nothing on.
    const arrived = applied && awaited?.is_downloaded === true;
    // Cancelled, failed, or a later download or check of the model took its place before its apply
    // went through: its own card says why.
    const abandoned = !applied && (followed === "gone" || ours?.phase === "failed" || ours?.phase === "cancelled");
    // Applied once; the core then marks the weight downloaded, and the switch goes on.
    const ready = ours?.phase === "ready" ? ours.job_id : null;
    const sent = useRef<string | null>(null);
    // Not while a start's answer is found missing, or is still to come (held): its notice says to
    // apply the model by hand, and ends the wait (below).
    useEffect(() => {
        if (!ready || !waiting || sent.current === ready || held) return;
        sent.current = ready;
        void sendDownload("/run/apply_model_download", { id: waiting.model, job_id: ready, expected: {} }).then(reply => {
            if (reply?.ok) setWaiting(now => now && now.job === ready ? { ...now, applied: true } : now);
        });
    }, [ready, setWaiting, held]);
    // The core's answer for the switch once the model is here: while it still says a setup is
    // missing it has not seen the model yet, and the switch waits for the answer that has, which
    // also says whether safe mode holds it (#1971).
    const block = currentSwitchBlocks.data?.translation;
    const blockReason = block?.reason ?? null;
    useEffect(() => {
        if (!waiting || held) return;
        if (arrived) {
            // The core's answer is about the model selected now: it is waited for only while that is
            // still the model that arrived. Another model selected since turns nothing on.
            const selectedStill = currentSelectedCTranslate2WeightType.data === waiting.weightType;
            if (selectedStill && block && block.reason !== "resource_budget") return;
            setWaiting(null);
            // Only a switch this turns on is said to be turned on: with another model selected since,
            // safe mode's hold, or the switch already on, the notice says only that the model is here.
            const turnsOn = selectedStill && !block && currentTranslationStatus.data !== true;
            showNotification_Success(turnsOn ? t("studio.setup_translation_ready") : t("studio.setup_translation_downloaded"),
                { category_id: "translation_setup_ready" });
            if (turnsOn) setTranslation(true);
            // Not turned on by itself while safe mode holds it: the model stays, and the switch says why.
            else if (selectedStill && block) {
                showNotification_Warning(`${t("main_page.translation")}: ${switchBlockText(block, t)}`, { category_id: "translation_setup_budget" });
            }
        } else if (abandoned) {
            setWaiting(null);  // cancelled or failed; its own notice says why
        }
    }, [arrived, abandoned, held, blockReason, currentSelectedCTranslate2WeightType.data]);
    // A start whose answer never came, wherever it was: nothing is applied or turned on by itself,
    // and the notice says how to go on, whatever became of its wait in the meantime, also one that
    // came while this controller was not drawn (the engine starting again takes it away). As it says
    // to apply the model and turn Translation on, whatever wait there is now ends, and the review
    // closes, so no later start carries on by itself. Said once: the store forgets it then.
    useEffect(() => {
        if (unanswered === 0) return;
        clearUnanswered();
        setWaiting(null);
        setRequest(null);
        showNotification_Warning(t("studio.setup_translation_unanswered"), { category_id: "translation_setup_unanswered" });
    }, [unanswered, clearUnanswered, setWaiting, setRequest, showNotification_Warning, t]);

    if (!request) return null;
    const close = () => setRequest(null);
    const reviewed = request.weightType ?? currentSelectedCTranslate2WeightType.data;
    return <TranslationModelReviewDialog weightType={reviewed}
        onCancel={close} computeDevice={currentSelectedTranslationComputeDevice?.data}
        onCatalogStart={(model, started) => {
            // Only a variant of the reviewed model brings the weight the switch asked for; another
            // model the review lists is only fetched.
            if (!request.resume || !translationCatalogIds(reviewed).includes(model)) return;
            follow({ weightType: reviewed, model, job: null }, started);
        }}
        note={request.resume ? t("studio.setup_translation_resume") : null}
        extraAction={{ label: t("studio.setup_other_translator"), onClick: openTranslatorList }} />;
};
