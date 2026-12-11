import { useEffect, useId, useRef, useState } from "react";
import type { MouseEvent, ReactNode } from "react";
import type { TFunction } from "i18next";
import { useI18n } from "@useI18n";
import { resolveErrorText } from "../../../logics/errors/errorText.ts";
import { isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useTranscription, useTranslation, useSettingValue, useUsagePresets } from "@logics_configs";
import { useStore_IsBackendReady } from "@store";
import { useOpenSettings } from "../../../logics/common/useOpenSettings";
import { useConsentDialog } from "../../../logics/common/useConsentDialog";
import { useRealtimeASR } from "../../../logics/transcription/useRealtimeASR";
import { useModelDownloads } from "../../../logics/voice/useModelDownloads";
import { useVirtualMic } from "../../../logics/voice/useVirtualMic";
import { useSetupNeeds } from "../../../logics/main/useSetupNeeds";
import { useFirstRunSetup } from "../../../logics/setup/useFirstRunSetup";
import { setupFocus } from "../../../logics/setup/setupUses.ts";
import type { SetupFocus } from "../../../logics/setup/setupUses.ts";
import { useTelemetryNoticeSettled } from "./TelemetryNoticeController";
import { FirstRunUsesStep } from "./FirstRunUsesStep";
import { useRecognitionState } from "../../../logics/setup/useRecognitionState";
import { setupPlan, planModels, onPcModels, stepState, recommendedRecognizer, setupSources, missingRecognition } from "../../../logics/setup/firstRunSetup.ts";
import type { SetupSources } from "../../../logics/setup/firstRunSetup.ts";
import type { RecognitionState, RunView, SetupEntry, SetupStep } from "../../../logics/setup/firstRunSetup.ts";
import { DEFAULT_TRANSLATION_WEIGHT, translationEntry, translationOffer } from "../../../logics/setup/translationSetup.ts";
import type { TranslationOffer } from "../../../logics/setup/translationSetup.ts";
import { SKIP, chosenEntry, featureOutcome, modelChoices, recognitionSwitches, recommendedSpeech, settled as isSettled, speechTargets, switchesToLead, voiceProfileFor } from "../../../logics/setup/setupChoices.ts";
import { useSetupLeads } from "../../../logics/setup/useSetupLeads";
import type { FeatureView, SetupFeature } from "../../../logics/setup/setupChoices.ts";
import { canStart, restrictionsOf } from "../../../logics/voice/modelRestrictions";
import { familyLabel } from "../../../logics/voice/modelCatalog";
import { hardwareWarning, translationDeviceMode } from "../../../logics/voice/modelHardwareWarning";
import { useSpeechServers } from "../../../logics/voice/useSpeechServers";

import type { SpeechServerProfile } from "../../../logics/catalog/index.ts";
import { ACTIVE, UNDER_WAY } from "../../../logics/setup/setupRuns.ts";
import type { ModelRun, SetupRun } from "../../../logics/setup/setupRuns.ts";
import { useModelRunner, useRunner, useSetupRuns } from "../../../logics/setup/useSetupRuns.ts";
import { useVrchatPresence } from "../others/vrchat_presence/VrchatPresence";
import type { VrchatPresenceState } from "../others/vrchat_presence/VrchatPresence";
import * as styles from "../config_page/setting_section/setting_box/advanced_settings/VoiceSettings.css.ts";
import * as dialogStyles from "../config_page/setting_section/setting_box/_components/app_dialog/AppDialog.css.ts";
import { Fold } from "../config_page/setting_section/setting_box/_components/fold/Fold";
import { Hint } from "../config_page/setting_section/setting_box/_components/hint/Hint";
import { pageLinkLabel } from "../config_page/setting_section/setting_box/_components/page_pointer/PagePointer";
import { RecommendedStatus } from "../config_page/setting_section/setting_box/_components/recommended/Recommended";
import { recognitionRecommendation, speechRecommendation, translationCatalogRecommendation } from "../../../logics/voice/recommendedModels";
import type { RecommendationReason } from "../../../logics/voice/recommendedModels";
import * as ui from "./FirstRunSetupController.css.ts";
import { Button, Dialog, DialogFooter, DialogHeader, DialogTitle, Item, ItemActions, ItemContent, ItemDescription, ItemGroup,
    ItemMedia, ItemTitle, Progress, Select, SelectOptGroup, SelectOption } from "astarot-segal";
import type { ItemState } from "astarot-segal";

const finiteNumber = (value: unknown): value is number => Number.isFinite(value);
// GiB with two decimals; a file under 0.1 GiB (the VAD model) in MiB, so it never reads "0.00 GiB".
const gib = (value: number) => value < 0.1 * 1073741824 ? `${(value / 1048576).toFixed(1)} MiB` : `${(value / 1073741824).toFixed(2)} GiB`;

// The first-run setup (#557). On a new install it opens by itself once, after the usage data notice
// (#1572, decision ★6 (a) of docs/design/information-architecture/usage-presets-review-2026-11-30.md;
// it opened only from the first screen since #935). Its first step asks the UI language, where the
// app is used and what for (FirstRunUsesStep); "Later" there keeps the defaults (both, translation).
// After that, and on an update, it opens from the first screen: while it is still suggested and the
// local speech recognition is not ready yet, the first screen's line to it stands out (EmptyState).
//
// Its second step prepares what the uses chosen need (setupUses.ts, setupFocus): the findings leave
// out what they do not use (the microphone for silent use, the virtual cable without text to speech
// or the voice changer, VRChat without its chatbox), a feature they do not use starts at "do not
// install", text to speech starts at its recommended model for silent use, and the voice changer and
// chat reading point to their pages.
//
// It shows what was found (microphone, VRChat, virtual microphone, translation, speech
// recognition), then a section per feature (speech recognition, translation, text to speech) with
// the model chosen for it, one line per model to download (its name, license and size), and what
// the preparation changes besides the download in one sentence. Under the sections, one consent
// for every model chosen and one "Start preparation" (decided on 2026-11-27, #1266): the
// providers and the model cards are in the "Breakdown" fold above the consent. Nothing is
// downloaded before that consent, and nothing turns the microphone on. What to turn on on the
// main screen is said once the preparation is over (NextSteps), not before.
//
// The features are prepared one after another, as the downloads go one at a time: the next run
// waits ("queued") until the one before it is done. A failure or a stop holds the rest, and
// "Try again" continues from the run that failed. Each run is derived from the saved settings and
// the download state (firstRunSetup.ts, translationSetup.ts), so a failed step stops it there and
// "Try again" continues from the first step not done. Downloads are verified before they are
// applied, so a failure keeps the previous settings (#517). The runs, their order and what sends
// their requests are in setupRuns.ts and useSetupRuns.ts (#1335); this dialog draws them.
//
// "Later" and Escape put it away; downloads already started go on. "Done" and "Stop highlighting
// 'Open setup'" end the suggestion: the first screen's line to it no longer stands out.
//
// The consent and the buttons that move the setup on (Later, Start setup, Stop, Try again, Done)
// stay at the dialog's foot while the sections above scroll under them (#1525), so the step to
// take and the consent it needs are always in view (DESIGN.md: dialogs keep explicit consent
// visible).
//
// The local translation's model is prepared here too (#936), never by leaving the setup: when the
// selected translation model can be downloaded, its section shows the model, the consent takes it
// in (with one acknowledgement per license restriction, as the catalogs do), and the run
// downloads it, applies it and says the translation is ready; the translation row above then
// reads as ready.
//
// It is drawn as shadcn/ui's Dialog with its parts, and what was found as an Item list: each
// row has a mark that tells at a glance whether it is ready or needs the user, the name, what was
// found in words, and its action under them (FirstRunSetupController.css.ts).

export const FirstRunSetupController = () => {
    const { t, i18n } = useI18n();
    const setup = useFirstRunSetup();
    const leads = useSetupLeads();
    const { currentIsBackendReady } = useStore_IsBackendReady();
    const { setSelectedTranscriptionEngine } = useTranscription();
    const realtime = useRealtimeASR();
    const downloads = useModelDownloads();
    const ready = currentIsBackendReady.data === true;
    const { state: recognition, engine, server, paths } = useRecognitionState();
    // The translation's model is prepared here too (#936).
    const { needs } = useSetupNeeds();
    const translationNeed = needs.find(need => need.id === "translation");

    // On a new install it opens by itself once the usage data notice is settled (#1572): one dialog
    // at a time. Otherwise, once its state is known, the next start-up notice (the virtual microphone
    // guide) may come; when it opened by itself, closing it lets that notice come.
    const noticeSettled = useTelemetryNoticeSettled();
    const { autoOpen, opened, markSettled, openByItself } = setup;
    const known = recognition !== "unknown" && setup.notice !== null && autoOpen !== null;
    useEffect(() => { if (ready && known && autoOpen === false && !opened) markSettled(); }, [ready, known, autoOpen, opened, markSettled]);
    // What the core answers to the request is received as its state (useFirstRunSetup.ts).
    useEffect(() => { if (ready && autoOpen === true && noticeSettled && !opened) void openByItself(); },
        [ready, autoOpen, noticeSettled, opened, openByItself]);

    const open = setup.opened;
    const { dialog, close } = useConsentDialog(open);

    // Each feature is chosen on its own (#955): a model to install, or none. The recognition and the
    // translation start at the model the setup recommends; the text to speech, which needs a GPU,
    // starts at "do not install". The plan is fixed when the consent is shown, with the catalog
    // version it was shown for.
    const language = i18n?.language;
    // The inputs the chosen uses show (#1308 ★2): the recognition recommended is what they need.
    const { currentUsagePresets } = useUsagePresets();
    const sources = setupSources(currentUsagePresets.data);
    // What the uses chosen need (#1572): a feature they do not use starts at "do not install".
    const focus = setupFocus(currentUsagePresets.data);
    // The servers' settings: the device speech recognition runs on, and the text to speech's models.
    const { settings: speechServers } = useSpeechServers();
    // The recognition recommended is the strongest this PC runs (#517): the probe, read once the
    // dialog opens, and the device the engine is set to.
    const pc = { hardware: downloads.hardware, deviceMode: speechServers?.profiles?.asr?.device };
    const recommendedRecognition = recommendedRecognizer(downloads.catalog, language, sources, pc);
    // Why it is recommended, under the choice (#1514): the same model, from the same uses.
    const recognitionReason = recognitionRecommendation(downloads.catalog, language, currentUsagePresets.data, pc)?.reason;
    const recognitionChoices = modelChoices(downloads.catalog, ["asr"], recommendedRecognition?.id);
    const [recognitionChoice, setRecognitionChoice] = useState<string | null>(null);
    // null while the catalog is not known yet: nothing chosen, nothing skipped.
    const recognitionValue = recognitionChoice ?? (focus.recognition ? recommendedRecognition?.id ?? null : SKIP);
    const recognitionSkipped = recognitionValue === SKIP;
    // The consent is for the models the dialog showed when it was given, in the catalog version then:
    // when the plan changes after it, it asks again (#517: the PC's probe can make a larger model fit).
    // Each change of the plan is counted, so a plan that comes back after a change asks again too.
    const [consentFor, setConsentFor] = useState<{ key: string; plan: number } | null>(null);
    const plans = useRef({ key: "", count: 0 });
    // The runs of the preparation, one after another (useSetupRuns.ts).
    const runs = useSetupRuns();
    const { run, setRun, translationRun, setTranslationRun, speechRun, setSpeechRun } = runs;
    const draftPlan = recognitionSkipped ? null
        : setupPlan({ catalog: downloads.catalog, language, engine, server, paths, asr: chosenEntry(recognitionChoices, recognitionValue),
            sources, downloaded: downloads.state.downloaded, pc });
    const plan = run?.plan ?? draftPlan;
    const view: RunView = { engine, server, paths, jobs: downloads.state.jobs, started: run?.started ?? {}, applied: run?.applied ?? [] };

    // Ask for the catalog when the dialog opens without it (it normally comes after the start).
    useEffect(() => { if (open && !downloads.catalog) void downloads.send("/get/data/model_download_catalog"); }, [open, !!downloads.catalog]);
    // What the PC has, for the choices' warnings: read once the dialog opens, as the catalogs do.
    useEffect(() => { if (open) downloads.ensureHardware?.(); }, [open, downloads.hardware?.phase]);

    useRunner({ run, setRun, view, downloads, realtime, setSelectedTranscriptionEngine });

    // The translation's model: while the selected one is not on the PC, the setup prepares the one
    // chosen here (the default unless another is), and selects it (#936, #955).
    const { currentSelectedCTranslate2WeightType, currentCTranslate2WeightTypeStatus, setSelectedCTranslate2WeightType,
        currentSelectedTranslationComputeDevice } = useTranslation();
    const downloadedWeights = currentCTranslate2WeightTypeStatus.data.filter(item => item.is_downloaded).map(item => item.id);
    const defaultTranslation = translationEntry(downloads.catalog, DEFAULT_TRANSLATION_WEIGHT);
    const translationChoices = modelChoices(downloads.catalog, ["translation"], defaultTranslation?.id);
    const [translationChoice, setTranslationChoice] = useState<string | null>(null);
    const translationValue = translationChoice ?? (focus.translation ? defaultTranslation?.id ?? null : SKIP);
    const translationOffered = translationRun?.offer ?? (translationNeed && translationValue !== SKIP
        ? translationOffer(downloads.catalog, currentSelectedCTranslate2WeightType.data, downloadedWeights, chosenEntry(translationChoices, translationValue))
        : null);
    useModelRunner({ run: translationRun, setRun: setTranslationRun, ready: !translationNeed, downloads, expected: {},
        modelReady: !!translationRun && downloadedWeights.includes(translationRun.offer.weight), select: setSelectedCTranslate2WeightType });

    // The text to speech (#955): a model for the Japanese or the other languages' voice, downloaded
    // and written into its speech server profile, as the recognition's model is into its own.
    // The voices the core sent with the catalog (#1579), each the speech server profile of its name.
    const voices = speechTargets(downloads.catalog);
    const speechReadyBefore = voices.some(target => {
        const profile = speechServers?.profile_order?.find(profile => profile === target);
        const model = profile && speechServers?.profiles?.[profile]?.model;
        return typeof model === "string" && model.trim() !== "";
    });
    // The voice recommended is the strongest this PC runs too (decided on 2026-12-11 in PR #2135):
    // the probe, and the device the voice's speech server is set to, which takes the recognition
    // models recommended for the uses beside it.
    const voicePc = { hardware: downloads.hardware, deviceMode: speechServers?.profiles?.[voiceProfileFor(language)]?.device };
    const recommendedVoice = recommendedSpeech(downloads.catalog, language, currentUsagePresets.data, voicePc);
    const speechChoices = modelChoices(downloads.catalog, voices, recommendedVoice?.id);
    const [speechPicked, setSpeechChoice] = useState<string | null>(null);
    // "Do not install" unless the silent use is chosen (#1572): it speaks by text to speech, so the
    // recommended model is chosen, when the PC is not known to lack the GPU it needs. Its download
    // still waits for the one consent.
    const hardware = downloads.hardware;
    const needsGpu = (entry: SetupEntry) => hardwareWarning(entry, hardware)?.reason === "no_gpu";
    const speechChoice = speechPicked ?? (focus.preselectSpeech && recommendedVoice && !needsGpu(recommendedVoice) ? recommendedVoice.id : SKIP);
    const speechEntry = chosenEntry(speechChoices, speechChoice);
    const speechOffered = speechRun?.offer ?? (speechEntry
        ? { weight: speechEntry.id, name: speechEntry.name, license: speechEntry.license ?? "", entry: speechEntry, switches: false,
            restrictions: restrictionsOf(speechEntry) } : null);
    const speechTarget: SpeechServerProfile = speechOffered?.entry?.target === "multilingual" ? "multilingual" : "japanese";
    const speechJob = speechRun?.offer.entry ? downloads.state.jobs[speechRun.offer.entry.id] : undefined;
    const speechDone = !!speechRun && speechJob?.phase === "applied" && !!speechJob.job_id && speechRun.applied.includes(speechJob.job_id);
    useModelRunner({ run: speechRun, setRun: setSpeechRun, ready: speechDone, modelReady: false, downloads,
        expected: { model: String(speechServers?.profiles?.[speechTarget]?.model ?? "") } });

    // "Stop highlighting 'Open setup'" says where the setup opens again in the settings' bubble
    // (Hint), as a modal dialog draws no tooltip of the page's.
    const dontShowHint = useId();
    // The acknowledgements of the license restrictions of the translation's and the text to speech's
    // models, each taken with the one consent (#411).
    const [acknowledged, setAcknowledged] = useState<Record<ModelWords, readonly string[]>>({ translation: [], speech: [] });

    if (!open) return null;
    const running = run?.phase === "running";
    const recognitionReady = run?.phase === "done" || (!running && ["ready", "cloud", "own_server"].includes(recognition));
    const translationUnderWay = UNDER_WAY.includes(translationRun?.phase);
    // Each feature settled: ready, or not installed now, and nothing of it under way. "Done" is then
    // offered, with what to turn on on the main screen (#955).
    const features: Record<SetupFeature, FeatureView> = {
        recognition: { ready: recognitionReady, skipped: recognitionSkipped && !run, running: UNDER_WAY.includes(run?.phase) },
        translation: { ready: !translationNeed, skipped: translationValue === SKIP && !translationRun, running: translationUnderWay },
        speech: { ready: speechReadyBefore || speechRun?.phase === "done", skipped: speechChoice === SKIP && !speechRun, running: UNDER_WAY.includes(speechRun?.phase) },
    };
    const finished = Object.values(features).every(isSettled);
    const finish = (forGood: boolean) => {
        close();
        if (forGood) void setup.dismissNotice();
        // "Done" at the end: the main screen's switches of the features prepared, the recognition's
        // for the inputs in use, stand out until one is turned on or a short while has passed (#955,
        // #1526). Nothing is turned on here.
        if (forGood && finished) leads.lead(switchesToLead(features, sources));
        setup.closeSetup();
    };
    const recognitionShown = !["cloud", "own_server"].includes(recognition);
    const recognitionDone = recognitionReady;

    // What the one "Start preparation" starts: each feature with something chosen and not started.
    // A run under way or held by a failure starts nothing new until it is over. A run going: the
    // ways to the settings wait for it. A failure or a stop that holds the rest does not.
    const { underWay, failed: failedRun, running: anyRunning } = runs;
    const recognitionWork = recognitionShown && !recognitionDone && !recognitionSkipped && !run && !!draftPlan?.length;
    const translationWork = !!translationNeed && !translationRun && !!translationOffered;
    const speechWork = !speechReadyBefore && !speechRun && !!speechOffered;
    const startModels: SetupEntry[] = [
        ...(recognitionWork ? planModels(draftPlan) : []),
        ...(translationWork && translationOffered?.entry ? [translationOffered.entry] : []),
        ...(speechWork && speechOffered?.entry ? [speechOffered.entry] : []),
    ];
    // What the consent is given for: the catalog's version and the models it downloads, in order.
    const consentKey = [downloads.catalog?.catalog_version ?? "", ...startModels.map(entry => entry.id)].join("\n");
    if (plans.current.key !== consentKey) plans.current = { key: consentKey, count: plans.current.count + 1 };
    const consent = consentFor?.key === consentKey && consentFor.plan === plans.current.count;
    const setConsent = (checked: boolean) => setConsentFor(checked ? { key: consentKey, plan: plans.current.count } : null);
    const startRestrictions: StartRestriction[] = [
        ...(translationWork && translationOffered ? restrictionsToAcknowledge("translation", translationOffered) : []),
        ...(speechWork && speechOffered ? restrictionsToAcknowledge("speech", speechOffered) : []),
    ];
    // A model run may start with the consent (when it downloads) and every restriction of its
    // license acknowledged, as the catalogs' confirmation does.
    const offerReady = (offer: TranslationOffer, ticked: readonly string[]) => offer.entry
        ? canStart(offer.entry, consent, ticked) : offer.restrictions.every(kind => ticked.includes(kind));
    const startable = !underWay && !failedRun && (recognitionWork || translationWork || speechWork);
    const canBegin = startable
        && (!recognitionWork || planModels(draftPlan).length === 0 || consent)
        && (!translationWork || !translationOffered || offerReady(translationOffered, acknowledged.translation))
        && (!speechWork || !speechOffered || offerReady(speechOffered, acknowledged.speech));
    const begin = () => {
        if (!canBegin) return;
        // The first run starts, the others wait for it (useSetupRuns starts each in turn).
        runs.begin({
            version: downloads.catalog?.catalog_version,
            recognition: recognitionWork && draftPlan ? draftPlan : null,
            translation: translationWork && translationOffered ? { offer: translationOffered, acknowledged: acknowledged.translation } : null,
            speech: speechWork && speechOffered ? { offer: speechOffered, acknowledged: acknowledged.speech } : null,
        });
        // A consent is for the models it was shown with: what is chosen later asks again.
        setConsentFor(null);
        setAcknowledged({ translation: [], speech: [] });
    };
    const retry = runs.retry;
    // Stop holds the runs still queued: "Try again" continues with them.
    const stop = () => runs.stop(downloads, view);
    const acknowledge = (words: ModelWords, kind: string, checked: boolean) => setAcknowledged(previous => ({ ...previous,
        [words]: checked ? [...previous[words].filter(item => item !== kind), kind] : previous[words].filter(item => item !== kind) }));
    const choiceLabel = t("first_run_setup.choice.label");
    // A model that may be too heavy for the PC says so in its choice (#955), as in the catalogs: the
    // speech models for where the speech engine runs (automatic), the translation's for its device.
    const speechWarned = (entry: SetupEntry) => !!hardwareWarning(entry, hardware);
    const translationMode = translationDeviceMode(currentSelectedTranslationComputeDevice?.data, hardware);
    const translationWarned = (entry: SetupEntry) => translationMode !== null && !!hardwareWarning(entry, hardware, { deviceMode: translationMode });
    // No text-to-speech model to choose: none offered, or each needs a GPU the PC does not have (what
    // the PC has is known, modelHardwareWarning.ts). One line then says so instead of the section
    // (decided on 2026-11-27, #1266); the models stay in the settings' catalog.
    const speechUnavailable = !!downloads.catalog && !speechReadyBefore && !speechRun && speechChoices.every(needsGpu);
    // A model whose files are on the PC already is used, not downloaded (#1263, #1308 S-6): its
    // choice says so in place of a download's size (#1513).
    const onPc = (entry: SetupEntry) => !!downloads.state.downloaded?.[entry.id];

    // The kit's Dialog (D-23), named by its title alone: the sections' headings say what it is for.
    return <div className={`${styles.container} ${dialogStyles.host}`}>
        <Dialog ref={dialog} open={open} onOpenChange={() => finish(false)} className={ui.dialog} aria-describedby={undefined}>
            <DialogHeader>
                <DialogTitle>{t("first_run_setup.title")}</DialogTitle>
            </DialogHeader>
            {setup.step === "uses"
                ? <FirstRunUsesStep onLater={() => finish(false)} onNext={() => setup.showStep("prepare")} />
                : <>
            <Findings recognition={recognition} missing={missingRecognition(paths, sources)} onLeave={() => finish(false)} focus={focus}
                recognitionOnPc={!run && !recognitionSkipped && !!draftPlan && planModels(draftPlan).length === 0 && onPcModels(draftPlan).length > 0}
                translationPreparing={translationUnderWay} translationHere={!!translationOffered}
                translationSwitches={!!translationOffered?.switches} translationLoading={!!translationNeed && !translationOffered && !downloads.catalog && translationValue !== SKIP} />
            {recognitionShown && <section className={ui.section} aria-labelledby="first-run-recognition">
                <h4 id="first-run-recognition" className={ui.sectionTitle}>{t("first_run_setup.recognition.heading")}</h4>
                {recognitionDone
                    // Ready. Which switch to turn on is said once, in the setup's end (NextSteps, #1526).
                    ? <p role="status" className={ui.finished}>{t("first_run_setup.recognition.finished")}</p>
                    : <>
                        {!run && recognition === "needs_setup" && recognitionChoices.length > 0 && <ModelChoice label={choiceLabel} choices={recognitionChoices}
                            recommended={recommendedRecognition?.id} reason={recognitionReason} value={recognitionValue ?? SKIP} onChange={setRecognitionChoice} warned={speechWarned} onPc={onPc} />}
                        {recognitionSkipped && !run
                            ? <p className={ui.text}>{t("first_run_setup.recognition.skipped")}</p>
                            : <RecognitionSetup plan={plan} view={view} run={run} catalogReady={!!downloads.catalog} />}
                    </>}
                {!recognitionDone && !anyRunning && <div className={ui.actions}>
                    <OpenSettings tab="transcription" label={pageLinkLabel(t, "transcription", t("first_run_setup.choose_other"))} onLeave={() => finish(false)} />
                </div>}
            </section>}
            {(translationNeed || translationRun) && <ModelSetup words="translation" offer={translationOffered} run={translationRun} busy={anyRunning}
                choice={translationChoices.length > 0 && <ModelChoice label={choiceLabel} choices={translationChoices} recommended={defaultTranslation?.id}
                    reason={translationCatalogRecommendation(downloads.catalog)?.reason} value={translationValue ?? SKIP} onChange={setTranslationChoice} warned={translationWarned} onPc={onPc} />}
                modelReady={!!translationOffered && downloadedWeights.includes(translationOffered.weight)} onLeave={() => finish(false)}
                settingsTab="translation" settingsLabel={pageLinkLabel(t, "translation", t("first_run_setup.choose_other"))} jobs={downloads.state.jobs} />}
            {/* The voice changer and chat reading are set up on their pages (#1572). */}
            {focus.rvc && <PagePart words="rvc" tab="rvc" busy={anyRunning} onLeave={() => finish(false)} />}
            {focus.ocr && <PagePart words="ocr" tab="ocr" busy={anyRunning} onLeave={() => finish(false)} />}
            {speechUnavailable
                ? <p className={ui.text}>{t("first_run_setup.speech.needs_gpu")}</p>
                : <ModelSetup words="speech" offer={speechOffered} run={speechRun} alreadyReady={speechReadyBefore} busy={anyRunning}
                    choice={speechChoices.length > 0 && <ModelChoice label={choiceLabel} choices={speechChoices} recommended={recommendedVoice?.id}
                        reason={speechRecommendation(downloads.catalog, language, currentUsagePresets.data, voicePc)?.reason} value={speechChoice} onChange={setSpeechChoice} groupOf={entry => t(`first_run_setup.speech.group_${entry.target}`)} warned={speechWarned} onPc={onPc} />}
                    modelReady={speechDone} onLeave={() => finish(false)}
                    settingsTab="tts" settingsLabel={pageLinkLabel(t, "tts", t("first_run_setup.choose_other"))} jobs={downloads.state.jobs} />}
            {startable && <StartPreparation models={startModels} restrictions={startRestrictions} />}
            {/* The setup's end (#955): which switches on the main screen to turn on, for the features
                prepared; the others can stay off. Nothing is turned on here. */}
            {finished && <NextSteps features={features} sources={sources} />}
            {/* Pinned to the dialog's foot (#1525): the consent, then Later and the step the setup is at. */}
            <DialogFooter className={ui.footer}>
                {startable && <StartConsent models={startModels} restrictions={startRestrictions} acknowledged={acknowledged}
                    onAcknowledge={acknowledge} consent={consent} setConsent={setConsent} />}
                {/* Once everything is settled there is nothing left for later: only Done (#1314, M-11). */}
                {!finished && <Button onClick={() => finish(false)}>{t("first_run_setup.later")}</Button>}
                {startable && <Button tone="primary" disabled={!canBegin} onClick={begin}>{t("first_run_setup.start")}</Button>}
                {/* Stop is the kit's danger Button, as every stop (D-10). */}
                {underWay && !failedRun && <Button tone="danger" onClick={stop}>{t("first_run_setup.stop")}</Button>}
                {failedRun && <Button tone="primary" onClick={retry}>{t("first_run_setup.retry")}</Button>}
                {finished && <Button tone="primary" autoFocus onClick={() => finish(true)}>{t("first_run_setup.done")}</Button>}
                {/* Ending the suggestion: the kit's quiet Button, on its own line under the two (decided on 2026-11-25).
                    Where the setup opens again is in its bubble (#1266). */}
                {!finished && setup.notice === true && <div className={ui.footerLine} data-hint-host>
                    <Button tone="quiet" aria-describedby={dontShowHint} onClick={() => finish(true)}>{t("first_run_setup.dont_show")}</Button>
                    <Hint text={t("first_run_setup.dont_show_hint")} id={dontShowHint} />
                </div>}
            </DialogFooter>
                </>}
        </Dialog>
    </div>;
};

// A feature the setup does not prepare itself, set up on its page (#1572): the voice changer's
// runtime and voice, and chat reading's models. What it needs in one sentence, and the way there.
const PagePart = ({ words, tab, busy, onLeave }: { words: "rvc" | "ocr"; tab: string; busy: boolean; onLeave: () => void }) => {
    const { t } = useI18n();
    return <section className={ui.section} aria-labelledby={`first-run-${words}`}>
        <h4 id={`first-run-${words}`} className={ui.sectionTitle}>{t(`first_run_setup.${words}.heading`)}</h4>
        <p className={ui.text}>{t(`first_run_setup.${words}.what`)}</p>
        {!busy && <div className={ui.actions}><OpenSettings tab={tab} label={pageLinkLabel(t, tab, t(`first_run_setup.${words}.action`))} onLeave={onLeave} /></div>}
    </section>;
};

// What to do on the main screen once the setup is settled (#955): for each feature, its switch to
// turn on when it was prepared, or that it is not used now and its switch can stay off. The rows
// are drawn as the findings' quiet list: a mark, the feature's name, then the words. It is the one
// place that says which switches to turn on (#1526); the recognition's are those of the inputs the
// chosen uses show (#1308 ★2): Mic input's, Listening's or both.
const SWITCH_WORDS: Record<Exclude<SetupFeature, "recognition">, string> = {
    translation: "first_run_setup.next.switch_translation",
    speech: "first_run_setup.next.switch_speech",
};
const RECOGNITION_SWITCH_WORDS = {
    both: "first_run_setup.next.switch_recognition",
    mic: "first_run_setup.next.switch_recognition_mic",
    speaker: "first_run_setup.next.switch_recognition_speaker",
} as const;
const switchWords = (feature: SetupFeature, sources: SetupSources) =>
    feature === "recognition" ? RECOGNITION_SWITCH_WORDS[recognitionSwitches(sources)] : SWITCH_WORDS[feature];
const NextSteps = ({ features, sources }: { features: Record<SetupFeature, FeatureView>; sources: SetupSources }) => {
    const { t } = useI18n();
    return <section className={ui.section} aria-labelledby="first-run-next">
        <h4 id="first-run-next" className={ui.sectionTitle}>{t("first_run_setup.next.heading")}</h4>
        <ItemGroup variant="outline">
            {(Object.keys(features) as SetupFeature[]).map(feature => {
                const outcome = featureOutcome(features[feature]);
                return <Finding key={feature} id={`next-${feature}`} state={outcome === "use" ? "ready" : "neutral"} name={t(`first_run_setup.next.name_${feature}`)}>
                    {t(outcome === "use" ? "first_run_setup.next.use" : "first_run_setup.next.unused", { switches: t(switchWords(feature, sources)) })}
                </Finding>;
            })}
        </ItemGroup>
    </section>;
};

// The model a section prepares, chosen in the setup (#955): one file per model, the recommended
// one first and marked, and "do not install" last. A list of the forms' kind, as every choice
// from a list is; the section's facts and consent follow for the model chosen. Under it, whether
// the model chosen is the recommended one, with why it is recommended as its hint (#1514), as the
// settings' choices say it.
interface ModelChoiceProps {
    label: string;
    choices: readonly SetupEntry[];
    recommended: string | null | undefined;
    // Why the recommended model is (recommendedModels.ts); none, no status line.
    reason?: RecommendationReason | null;
    value: string;
    onChange: (value: string) => void;
    // The heading of a choice's group, when the list holds more than one kind (the text to speech's).
    groupOf?: (entry: SetupEntry) => string;
    // Whether the model may be too heavy for the user's PC (modelHardwareWarning.ts): its option
    // then says so, as the catalog's file choice does.
    warned?: (entry: SetupEntry) => boolean;
    // Whether the model's files are on the PC: its option then says so in place of a download's
    // size, as a size is said only for a download (#1513).
    onPc?: (entry: SetupEntry) => boolean;
}
const ModelChoice = ({ label, choices, recommended, reason, value, onChange, groupOf, warned, onPc }: ModelChoiceProps) => {
    const { t } = useI18n();
    // The recommended mark is part of the words, so each language places it as it writes it.
    const option = (entry: SetupEntry) => <SelectOption key={entry.id} value={entry.id}>
        {[t(`first_run_setup.choice.option${onPc?.(entry) ? "_on_pc" : ""}${entry.id === recommended ? "_recommended" : ""}`,
            { name: familyLabel(entry), size: gib(entry.total_bytes) }),
            warned?.(entry) && t("model_catalog.hardware_warning.option")].filter(Boolean).join(" · ")}
    </SelectOption>;
    const groups = groupOf ? [...new Set(choices.map(groupOf))] : [];
    const recommendedEntry = choices.find(entry => entry.id === recommended);
    return <>
        <label className={ui.choice}>
            <span>{label}</span>
            <Select value={value} onChange={event => onChange(event.target.value)}>
                {groupOf
                    ? groups.map(group => <SelectOptGroup key={group} label={group}>{choices.filter(entry => groupOf(entry) === group).map(option)}</SelectOptGroup>)
                    : choices.map(option)}
                <SelectOption value={SKIP}>{t("first_run_setup.choice.skip")}</SelectOption>
            </Select>
        </label>
        {recommendedEntry && reason && <p className={ui.choiceStatus}>
            <RecommendedStatus reason={reason} name={familyLabel(recommendedEntry)} current={value === recommendedEntry.id} /></p>}
    </>;
};

// A one-model section (#936, #955), laid out as the recognition's section above: the choice of the
// model, what the preparation changes besides the download in one sentence, the model's line, then
// the steps once it is started (download it; select it when another model is selected) and the way
// to the settings page for more. Its consent and start are the setup's one (StartPreparation), and
// the feature itself is not turned on. words: the section's own words (first_run_setup.<words>.*).
// offer: null while "do not install" is chosen; the section then says the feature is not used now.
type ModelWords = "translation" | "speech";
interface ModelSetupProps {
    words: ModelWords;
    choice: ReactNode;
    offer: TranslationOffer | null;
    run: ModelRun | null;
    // The offered model is on the PC.
    modelReady: boolean;
    // The section's feature was ready before it opened: no choice, only that.
    alreadyReady?: boolean;
    // A run of the setup is going: the way to the settings waits for it.
    busy: boolean;
    settingsTab: string;
    settingsLabel: string;
    onLeave: () => void;
    jobs: ReturnType<typeof useModelDownloads>["state"]["jobs"];
}
const ModelSetup = ({ words, choice, offer, run, modelReady, alreadyReady = false, busy, settingsTab, settingsLabel, onLeave, jobs }: ModelSetupProps) => {
    const { t } = useI18n();
    const key = (name: string) => `first_run_setup.${words}.${name}`;
    const shown = run?.offer ?? offer;
    const entry = shown?.entry ?? null, switches = !!shown?.switches;
    const job = entry ? jobs[entry.id] : undefined;
    const active = !!job && ACTIVE.includes(job.phase);
    const running = run?.phase === "running";
    // Why the run failed, in words: a failed run always says why (setupRuns.ts).
    const failure = run?.phase === "failed" ? failureText(t, run.failure) : null;
    const failed = failure !== null;
    // The model's name without its file's kind (Q8_0, int8), as the choice shows it.
    const name = shown ? shown.entry ? familyLabel(shown.entry) : shown.name.split(" · ")[0] : "";
    const what = !shown ? "" : !entry ? t(key("what_switch_only"), { name }) : t(key(switches ? "what_switch" : "what"));
    // The steps, as the recognition's: the download, then the choice. One that failed says why; a
    // run still queued waits.
    const modelLabel = entry ? t(key("step_model"), { name: familyLabel(entry) }) : "";
    const modelState = modelReady ? "done" : failed ? "failed" : running ? "working" : "waiting";
    const switchState = !modelReady ? "waiting" : failed ? "failed" : "working";
    const stateText = (state: string) => state === "failed" ? failure : t(`first_run_setup.recognition.state_${state}`);
    return <section className={ui.section} aria-labelledby={`first-run-${words}`}>
        <h4 id={`first-run-${words}`} className={ui.sectionTitle}>{t(key("heading"))}</h4>
        {run?.phase === "done" || (alreadyReady && !run)
            ? <p role="status" className={ui.finished}>{t(key("finished"))}</p>
            : <>
                {!run && choice}
                {!shown ? <p className={ui.text}>{t(key("skipped"))}</p> : <>
                <p className={ui.text}>{what}</p>
                {entry && <ModelLines label={t(key("model"))} models={[entry]} />}
                {run && <ol className={ui.steps} aria-label={t("first_run_setup.recognition.progress")}>
                    {entry && <li className={ui.step} data-state={modelState}>
                        <span className={ui.stepLabel}>{modelLabel}</span>
                        <span className={ui.stepState} role={modelState === "failed" ? "alert" : undefined}>
                            {modelState === "working" && active && job.phase === "downloading" && finiteNumber(job.total_bytes) && job.total_bytes > 0
                                ? t("first_run_setup.recognition.state_downloading", { done: gib(job.received_bytes ?? 0), total: gib(job.total_bytes) })
                                : modelState === "working" && active ? t(`model_downloads.phase_${job.phase}`) : stateText(modelState)}
                        </span>
                        {running && active && job.phase === "downloading" && (job.total_bytes ?? 0) > 0 &&
                            <Progress value={job.received_bytes ?? 0} max={job.total_bytes} aria-label={modelLabel} />}
                    </li>}
                    {switches && <li className={ui.step} data-state={switchState}>
                        <span className={ui.stepLabel}>{t(key("step_switch"), { name })}</span>
                        <span className={ui.stepState} role={switchState === "failed" ? "alert" : undefined}>{stateText(switchState)}</span>
                    </li>}
                </ol>}
                {failed && <p className={ui.text}>{t(key("kept"))}</p>}
                </>}
                {!busy && <div className={ui.actions}><OpenSettings tab={settingsTab} label={settingsLabel} onLeave={onLeave} /></div>}
            </>}
    </section>;
};

// The models a section downloads, one line each: the name, the license and the size (decided on
// 2026-11-27, #1266). The provider and the model card are in the breakdown over the consent.
// onPc: the models are on the PC already and are used, not downloaded (#1308 S-6): each says so in
// place of its download's size.
const ModelLines = ({ label, models, onPc = false }: { label: string; models: readonly SetupEntry[]; onPc?: boolean }) => {
    const { t } = useI18n();
    return <ul className={ui.models} aria-label={label}>
        {models.map(entry => <li key={entry.id} className={ui.model}>
            <span className={ui.modelName}>{familyLabel(entry)}</span>
            <span className={ui.modelFacts}>
                {entry.license && <span>{entry.license}</span>}
                <span>{onPc ? t("first_run_setup.recognition.on_pc") : gib(entry.total_bytes)}</span>
            </span>
        </li>)}
    </ul>;
};

// A license restriction of a model the consent takes in (#411), with the section it is for.
interface StartRestriction {
    words: ModelWords;
    kind: string;
    license: string;
}
const restrictionsToAcknowledge = (words: ModelWords, offer: TranslationOffer): StartRestriction[] =>
    offer.restrictions.map(kind => ({ words, kind, license: offer.license }));

// The setup's one consent and one start (decided on 2026-11-27, #1266) for every feature chosen
// and not started: the total, the breakdown (each file with its provider and its model card), a
// license that restricts the use said and acknowledged on its own (#411), the consent, then
// "Start setup". Nothing to download: only the acknowledgements, if any, and the start.
//
// What is consented to is read here, among the sections: the total, the breakdown and each
// restriction. The checkboxes and the start are at the dialog's foot (StartConsent, #1525).
interface StartPreparationProps {
    models: readonly SetupEntry[];
    restrictions: readonly StartRestriction[];
}
const StartPreparation = ({ models, restrictions }: StartPreparationProps) => {
    const { t } = useI18n();
    const [linkFailed, setLinkFailed] = useState<string | null>(null);
    const openLink = async (event: MouseEvent<HTMLAnchorElement>, url: string) => {
        if (!isTauri()) return;
        event.preventDefault();
        try { await openUrl(url); setLinkFailed(null); } catch { setLinkFailed(url); }
    };
    // Each size is a number the catalog's reading checked (modelDownloadCatalog.ts).
    const bytes = models.reduce((sum, entry) => sum + entry.total_bytes, 0);
    if (models.length === 0 && restrictions.length === 0) return null;
    return <div className={ui.section}>
        {models.length > 0 && <>
            <p className={ui.total}>{t("first_run_setup.total", { size: gib(bytes) })}</p>
            <Fold size="link" summary={t("first_run_setup.breakdown")}>
                <ul className={ui.models} aria-label={t("first_run_setup.breakdown")}>
                    {models.map(entry => {
                        const card = entry.source ?? entry.licenses?.[0];
                        return <li key={entry.id} className={ui.model}>
                            <span className={ui.modelName}>{entry.name}</span>
                            {/* Each fact keeps its label and value together; a long provider name wraps inside its own item. */}
                            <span className={ui.modelFacts}>
                                {entry.provider && <span>{t("first_run_setup.recognition.model_provider", { provider: entry.provider })}</span>}
                                {card && <a href={card} target="_blank" rel="noreferrer" onClick={event => openLink(event, card)}>
                                    {t("first_run_setup.recognition.model_card")}</a>}
                            </span>
                        </li>;
                    })}
                </ul>
                {linkFailed && <p role="alert">{t("model_downloads.link_error")} <code className={dialogStyles.path}>{linkFailed}</code></p>}
            </Fold>
        </>}
        {restrictions.map(item => <p key={`${item.words}-${item.kind}`} className={ui.text}>
            <strong>{t([`model_downloads.restriction.${item.kind}.title`, "model_downloads.restriction.other.title"])}</strong>{" "}
            {t([`model_downloads.restriction.${item.kind}.note`, "model_downloads.restriction.other.note"], { license: item.license })}</p>)}
    </div>;
};

// The consent and each restriction's acknowledgement, at the dialog's foot over its buttons
// (#1525): each a line of its own, so "Start setup" beside them waits in view for what it needs.
interface StartConsentProps extends StartPreparationProps {
    acknowledged: Readonly<Record<ModelWords, readonly string[]>>;
    onAcknowledge: (words: ModelWords, kind: string, checked: boolean) => void;
    consent: boolean;
    setConsent: (consent: boolean) => void;
}
const StartConsent = ({ models, restrictions, acknowledged, onAcknowledge, consent, setConsent }: StartConsentProps) => {
    const { t } = useI18n();
    return <>
        {models.length > 0 && <label className={`${styles.checkLabel} ${ui.footerWhole}`}>
            <input type="checkbox" autoFocus checked={consent} onChange={event => setConsent(event.target.checked)} />
            {t("first_run_setup.consent")}
        </label>}
        {restrictions.map(item => <label key={`${item.words}-${item.kind}`} className={`${styles.checkLabel} ${ui.footerWhole}`}>
            <input type="checkbox" checked={acknowledged[item.words].includes(item.kind)} onChange={event => onAcknowledge(item.words, item.kind, event.target.checked)} />
            {t(`model_downloads.restriction.${item.kind}.acknowledge`, { license: item.license })}
        </label>)}
    </>;
};

// What was found. Each row only reads; its button leads to the place where it is set.
// Whether a row needs the user is told by the layout before the words are read (#614): what
// needs the user comes first, each row a card of its own with the warning's amber rule and tint,
// a larger mark and its name in full strength; the rest follow in one quiet frame, smaller and
// muted. The words are the same in both.
// translationHere: the translation's model is prepared in the setup's own section below (#936);
// translationSwitches: that section selects the default model, another one being selected;
// translationPreparing: that section's run is under way; translationLoading: the model's list
// is not read yet.
interface FindingsProps {
    recognition: RecognitionState;
    // What the uses chosen need (#1572): a row they do not use is left out.
    focus?: SetupFocus;
    // What the recognition still lacks, by input (#1308 N-3).
    missing?: ReturnType<typeof missingRecognition>;
    // What it lacks is on the PC already: the setup puts it in the settings and downloads nothing
    // (#1513). The row then says that, not that a model is missing.
    recognitionOnPc?: boolean;
    onLeave: () => void;
    translationHere?: boolean;
    translationSwitches?: boolean;
    translationPreparing?: boolean;
    translationLoading?: boolean;
}
const Findings = ({ recognition, focus = setupFocus(null), missing = null, recognitionOnPc = false, onLeave, translationHere = false, translationSwitches = false,
    translationPreparing = false, translationLoading = false }: FindingsProps) => {
    const { t } = useI18n();
    const mic = useSettingValue("SelectedMicDevice");
    const vrchat = useVrchatPresence();
    const { status: virtualMic, openGuide } = useVirtualMic();
    const { needs } = useSetupNeeds();
    const openSettings = useOpenSettings();
    const micName = mic?.state === "ok" && typeof mic.data === "string" && mic.data && mic.data !== "NoDevice" ? mic.data : null;
    const translation = needs.find(need => need.id === "translation");
    // The section below prepares the model the setup recommends, without leaving the setup
    // (#936), and the row says where. With another model selected, the row also leads to the
    // Translation settings, where an API key is registered or another model prepared (decided in
    // #938). The model's list not read yet: the row waits for it. Nothing to prepare here: only
    // the Translation settings.
    const openTranslationSettings = <Button onClick={() => { onLeave(); openSettings({ page: "translation" }); }}>
        {pageLinkLabel(t, "translation")}</Button>;
    const translationRow = (): Pick<FindingProps, "state" | "action" | "children"> => {
        if (!translation) return { state: "ready", children: t("first_run_setup.found.translation_ready") };
        if (translationPreparing) return { state: "checking", children: t("first_run_setup.found.translation_preparing") };
        if (translationHere && translationSwitches) return { state: "attention", children: t("first_run_setup.found.translation_switch_here"),
            action: openTranslationSettings };
        if (translationHere) return { state: "attention", children: t("first_run_setup.found.translation_model_missing") };
        if (translationLoading) return { state: "checking", children: t("first_run_setup.recognition.loading") };
        return { state: "attention", children: t("first_run_setup.found.translation_missing"), action: openTranslationSettings };
    };
    const cables = virtualMic?.supported === true && virtualMic.error === null ? virtualMic.cables.length : null;
    // No virtual cable needs the user, like the other things the setup looks for (decided in #759):
    // its row goes to the cards, and its words say when it is needed.
    const virtualMicRow: FindingProps | null = cables === null ? null : { id: "virtual_mic", state: cables > 0 ? "ready" : "attention",
        name: t("first_run_setup.found.virtual_mic"),
        action: <Button onClick={() => { onLeave(); openGuide(); }}>{t("first_run_setup.found.virtual_mic_open")}</Button>,
        children: t(cables > 0 ? "first_run_setup.found.virtual_mic_found" : "first_run_setup.found.virtual_mic_missing") };
    // Only what the uses chosen need (#1572): no microphone row for the silent use, no virtual cable
    // without text to speech or the voice changer, no VRChat without its chatbox.
    const rows: FindingProps[] = [
        ...(focus.mic ? [{ id: "mic", state: micName ? "ready" : "attention", name: t("first_run_setup.found.mic"),
            children: micName ?? t("first_run_setup.found.mic_missing") } satisfies FindingProps] : []),
        // The readout's words, as the other rows' (its frame stays on the VRChat page). They
        // change by themselves while the dialog is open, so they are announced.
        ...(focus.vrchat ? [{ id: "vrchat", state: VRCHAT_STATES[vrchat.state], name: t("first_run_setup.found.vrchat"), live: true,
            children: vrchat.lines.map(line => <span key={line}>{line}</span>) } satisfies FindingProps] : []),
        ...(virtualMicRow && focus.virtualMic ? [virtualMicRow] : []),
        ...(focus.translation ? [{ id: "translation", name: t("first_run_setup.found.translation"), ...translationRow() } satisfies FindingProps] : []),
        ...(focus.recognition ? [{ id: "recognition", state: RECOGNITION_STATES[recognition], name: t("first_run_setup.found.recognition"),
            children: t(recognition !== "needs_setup" ? `first_run_setup.found.recognition_${recognition}`
                : recognitionOnPc ? "first_run_setup.found.recognition_on_pc"
                : missing ? `first_run_setup.found.recognition_missing_${missing}` : "first_run_setup.found.recognition_needs_setup") } satisfies FindingProps] : []),
    ];
    const urgent = rows.filter(row => row.state === "attention");
    const settled = rows.filter(row => row.state !== "attention");
    return <section className={ui.section} aria-labelledby="first-run-found">
        <h4 id="first-run-found" className={ui.sectionTitle}>{t("first_run_setup.found.heading")}</h4>
        {urgent.length > 0 && <ItemGroup data-state="attention">
            {urgent.map(row => <Finding key={row.id} {...row} />)}</ItemGroup>}
        {settled.length > 0 && <ItemGroup variant="outline">
            {settled.map(row => <Finding key={row.id} {...row} />)}</ItemGroup>}
    </section>;
};

// How a row reads at a glance, as the kit's Item marks it. ready: nothing to do; attention: the
// user has something to do (its words say what); checking: not known yet; neutral: neither, such as
// a choice made elsewhere.
type FindingState = ItemState;
const VRCHAT_STATES: Record<VrchatPresenceState, FindingState> = {
    found: "ready", not_found: "attention", checking: "checking", unknown: "neutral", sending_off: "neutral", check_off: "neutral",
    osc_query_off: "neutral",
};
const RECOGNITION_STATES: Record<RecognitionState, FindingState> = {
    ready: "ready", needs_setup: "attention", unknown: "checking", cloud: "neutral", own_server: "neutral",
};

// One row, the kit's Item (shadcn/ui's): the mark, the name over what was found, and the row's
// action under the words. A row that needs the user is the attention card.
interface FindingProps {
    id: string;
    state: FindingState;
    name: string;
    live?: boolean;
    action?: ReactNode;
    children: ReactNode;
}
const Finding = ({ state, name, live = false, action, children }: FindingProps) =>
    <Item variant={state === "attention" ? "attention" : "default"} data-state={state}>
        <ItemMedia state={state} />
        <ItemContent>
            <ItemTitle>{name}</ItemTitle>
            <ItemDescription role={live ? "status" : undefined}>{children}</ItemDescription>
        </ItemContent>
        {action && <ItemActions>{action}</ItemActions>}
    </Item>;

// The recognition's models, one line each, then each step's progress once it is started.
interface RecognitionSetupProps {
    plan: SetupStep[] | null;
    view: RunView;
    run: SetupRun | null;
    catalogReady: boolean;
}
const RecognitionSetup = ({ plan, view, run, catalogReady }: RecognitionSetupProps) => {
    const { t } = useI18n();
    if (!catalogReady || !plan) return <p role="status" className={ui.text}>{t("first_run_setup.recognition.loading")}</p>;
    const models = planModels(plan), onPc = onPcModels(plan);
    const listening = plan.find((step): step is Extract<SetupStep, { kind: "model" }> => step.kind === "model" && step.target === "listening");
    const failedAt = run?.phase === "failed" ? run.failure.step : null;
    return <>
        {(models.length > 0 || onPc.length > 0) && <p className={ui.text}>{t("first_run_setup.recognition.what")}</p>}
        {/* Why a second recognition model comes along (#1242): the first cannot tell the language. */}
        {listening && <p className={ui.text}>{t("first_run_setup.recognition.listening_why", { name: familyLabel(listening.entry) })}</p>}
        {models.length > 0 && <ModelLines label={t("first_run_setup.recognition.models")} models={models} />}
        {/* Models on the PC already are used, not downloaded (#1308 S-6): listed apart, by their state. */}
        {onPc.length > 0 && <ModelLines label={t("first_run_setup.recognition.models_on_pc")} models={onPc} onPc />}
        {!run && models.length === 0 && onPc.length === 0 && plan.length > 0 && <p className={ui.text}>{t("first_run_setup.recognition.no_download")}</p>}
        {run && <ol className={ui.steps} aria-label={t("first_run_setup.recognition.progress")}>
            {plan.map((step, index) => {
                const state = stepState(plan, index, view, failedAt);
                const job = step.kind === "model" ? view.jobs[step.entry.id] : null;
                const active = job && ACTIVE.includes(job.phase);
                const onPcStep = step.kind === "model" && !!step.onPc;
                const label = step.kind === "model"
                    ? t(`first_run_setup.recognition.step_${step.target === "listening" ? "listening_model" : "model"}${step.onPc ? "_on_pc" : ""}`, { name: familyLabel(step.entry) })
                    : t(`first_run_setup.recognition.step_${step.kind}`);
                return <li key={index} className={ui.step} data-state={state}>
                    <span className={ui.stepLabel}>{label}</span>
                    <span className={ui.stepState} role={state === "failed" ? "alert" : undefined}>
                        {state === "working" && active && !onPcStep && job.phase === "downloading" && finiteNumber(job.total_bytes) && job.total_bytes > 0
                            ? t("first_run_setup.recognition.state_downloading", { done: gib(job.received_bytes ?? 0), total: gib(job.total_bytes) })
                            // A model on the PC is only checked: its step never says it waits for or makes a download (#1513).
                            : state === "working" && active && onPcStep ? t(job.phase === "verifying" ? "model_downloads.phase_verifying" : "first_run_setup.recognition.state_working")
                            : state === "working" && active ? t(`model_downloads.phase_${job.phase}`)
                            : state === "failed" ? failureText(t, run.failure?.code)
                            : t(`first_run_setup.recognition.state_${state}`)}
                    </span>
                    {state === "working" && active && !onPcStep && job.phase === "downloading" && (job.total_bytes ?? 0) > 0 &&
                        <Progress value={job.received_bytes ?? 0} max={job.total_bytes} aria-label={label} />}
                </li>;
            })}
        </ol>}
        {run?.phase === "failed" && <p className={ui.text}>{t("first_run_setup.recognition.kept")}</p>}
    </>;
};

// A failure in words: the download's own message when it has one, else a general one.
const failureText = (t: TFunction, code: string | undefined) => {
    if (code === "stopped" || code === "cancelled") return t("first_run_setup.recognition.state_stopped");
    return resolveErrorText(t, code, "model_download", { fallback: "first_run_setup.recognition.state_failed" });
};

const OpenSettings = ({ tab, label, onLeave }: { tab: string; label: string; onLeave: () => void }) => {
    const openSettings = useOpenSettings();
    return <Button onClick={() => { onLeave(); openSettings({ page: tab }); }}>{label}</Button>;
};
