import { useEffect, useId, useRef, useState } from "react";
import type { MouseEvent } from "react";
import { useI18n } from "@useI18n";
import { resolveErrorText } from "../../../../../../logics/errors/errorText.ts";
import { isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useModelDownloads } from "../../../../../../logics/voice/useModelDownloads";
import { useDownloadWorkflow } from "../../../../../../logics/voice/downloadWorkflow.ts";
import { modelAdvice } from "../../../../../../logics/voice/modelHardwareAdvice";
import type { ModelAdvice } from "../../../../../../logics/voice/modelHardwareAdvice";
import { hardwareWarning, translationDeviceMode } from "../../../../../../logics/voice/modelHardwareWarning";
import { limitedCharacters, restrictionsOf, startRequest } from "../../../../../../logics/voice/modelRestrictions";
import { catalogFamilies, showsValidation, downloadStatus, firstVariant, familyLabel, isPrepared, isSpeechKind, kindsOf, userModelFiles, variantLabel } from "../../../../../../logics/voice/modelCatalog";
import * as styles from "./VoiceSettings.css.ts";
import * as cardPress from "./catalogLayout.css.ts";
import { Fold } from "../_components/fold/Fold";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { useHintDescriptions } from "../_components/hint/Hint";
import { catalogHeading } from "./catalogHeading";
import { CatalogLayoutSwitch, CatalogList, CatalogSection, useCatalogLayout } from "./catalogLayout";
import { fileSize, gib, jobProgress, modelCard, modelReview, useLanguageList, voicesOf } from "./catalogCard";
import { Badge, Button, Select, SelectOption, Tooltip } from "astarot-segal";
import { useConsentDialog } from "../../../../../../logics/common/useConsentDialog";
import { EngineCatalog } from "./EngineCatalog";
import { UserModelCards, UserModelRegistration } from "./UserModels";
import { AuditionButton, AuditionNote } from "./VoiceAudition";
import { InputChoice } from "./InputChoice";
import { userModelStatus } from "../../../../../../logics/voice/modelCatalog";
import type { CatalogFamily, DownloadStatus } from "../../../../../../logics/voice/modelCatalog";
import type { ModelCatalogRow, ModelDownloadJob, Sent } from "../../../../../../logics/voice/useModelDownloads";
import type { HardwareWarning, TranslationDevice } from "../../../../../../logics/voice/modelHardwareWarning";
import type { RvcAudition } from "../../../../../../logics/voice/voiceAudition";
import type { CaptionSource } from "../../../../../../logics/transcription/realtimeCaptionState";
import { answerAsk, sourceOutcome } from "../../../../../../logics/transcription/listeningModel";
import type { SourceAsk } from "../../../../../../logics/transcription/listeningModel";
import { useUsagePresets } from "@logics_configs";
import { catalogRecommendations } from "../../../../../../logics/voice/recommendedModels";
import { RecommendedBadge } from "../_components/recommended/Recommended";

// Why the Apply of a ready download waits: the page is busy, or the field it writes was edited.
export type DownloadBlock = false | "busy" | "edited";
// The saved paths each target's Apply replaces, as the page passes them (an RVC model has an index too).
export type ExpectedPaths = Readonly<Partial<Record<string, { readonly model?: string; readonly index?: string }>>>;
// A file under review: its catalog row and the catalog version the user saw. Only a download is
// reviewed: a model already on the PC is used from its card (#1263).
type SelectedModel = ModelCatalogRow & { catalog_version: string };
const isNumber = (value: unknown): value is number => typeof value === "number" && Number.isFinite(value);

const activePhases = ["queued", "downloading", "verifying", "cancelling"];
// The time of a reading in the display language, not the system's (\4:19:57 AM\ in a Japanese UI).
export const measuredTime = (ms: number, language?: string) => new Date(ms).toLocaleTimeString(language);
// The page lists sizes in GiB, a small file in MiB, and the consent dialog keeps the exact byte
// counts (catalogCard.tsx, which chat reading's models share).

const reserveBytes = (reserve: string) => (reserve === 'vr' ? 2 : .5) * 1024 ** 3;
// The local translation runs on its own device (translationDeviceMode), mostly the CPU: the
// advice on free GPU memory for the speech models says nothing of it.
const NO_ADVICE: ModelAdvice = { recommended: null, reason: "unknown", device: null, multiple: false };

// One GPU/memory reading for a page with several TTS engines: the headroom
// choice, the refresh action and the measured device. Each engine's
// ModelDownloads takes the same reserve and reads the same shared hardware.
// reserve: "vr" keeps memory for VR beside the engines, "alone" less.
export interface HardwareReadoutProps {
    reserve: string;
    setReserve: (reserve: string) => void;
}

export const HardwareReadout = ({ reserve, setReserve }: HardwareReadoutProps) => {
    const { t, i18n } = useI18n();
    const { hardware, send, ensureHardware } = useModelDownloads();
    const [, setNow] = useState(Date.now());
    useEffect(() => { ensureHardware(); }, [hardware.phase, ensureHardware]);
    useEffect(() => {
        const timer = setInterval(() => setNow(Date.now()), 5000);
        return () => clearInterval(timer);
    }, []);
    // The device line uses the same pick as the per-engine advice (first GPU).
    const reading = modelAdvice([], hardware, { now: Date.now(), reserveBytes: reserveBytes(reserve) });
    const memory = (value: number | null) => isNumber(value) ? gib(value) : t('model_downloads.hardware_unknown');
    return <div className={styles.hardware} aria-label={t('model_downloads.hardware_title')} role="group">
        <h3>{t('model_downloads.hardware_title')}</h3>
        <label>{t('model_downloads.headroom')}<Select aria-label={t('model_downloads.headroom')} value={reserve} onChange={event => setReserve(event.target.value)}>
            <SelectOption value="vr">{t('model_downloads.headroom_vr')}</SelectOption>
            <SelectOption value="alone">{t('model_downloads.headroom_alone')}</SelectOption>
        </Select></label>
        <div className={` ${styles.control_column}`}>
            <Button disabled={hardware.phase === 'probing'} onClick={() => send('/run/refresh_model_download_hardware', {})}>
                {t('model_downloads.hardware_refresh')}</Button>
            {hardware.phase === 'probing' && <span aria-busy="true">{t('model_downloads.hardware_probing')}</span>}
        </div>
        {(reading.device || hardware.measured_at_ms) && <EnvReadout live={false}>
            {reading.device && <p>{reading.device.name}: {reading.device.description} · {t('model_downloads.hardware_free')}: {memory(reading.device.memory_free)} / {t('model_downloads.hardware_total')}: {memory(reading.device.memory_total)}</p>}
            {hardware.measured_at_ms && <p>{t('model_downloads.hardware_measured')}: {measuredTime(hardware.measured_at_ms, i18n?.language)}</p>}
            {reading.multiple && <p>{t('model_downloads.multiple_gpus')}</p>}
        </EnvReadout>}
        <Fold size="link" className={styles.more} summary={t('model_downloads.memory_boundary_summary')}>
            <p>{t('model_downloads.memory_boundary')}</p>
        </Fold>
    </div>;
};


// A model that looks too heavy for the user's PC (modelHardwareWarning.ts): a mark on the card's
// head, and a plain note that says why. Only guidance: nothing here stops the choice or download.
const WarningBadge = () => {
    const { t } = useI18n();
    return <Badge tone="warning" mark="alert">{t("model_catalog.hardware_warning.badge")}</Badge>;
};
const WarningNote = ({ warning }: { warning: HardwareWarning }) => {
    const { t } = useI18n();
    const key = warning.reason === "low_memory" ? `low_memory_${warning.device?.kind === "cpu" ? "cpu" : "gpu"}` : warning.reason;
    // The note's own pattern joins the sentences: with spaces in English, without in Japanese.
    return <p className={styles.hardware_warning}>
        <span className={styles.warning_mark} aria-hidden="true" />
        <span>{t("model_catalog.hardware_warning.note", {
            reason: t(`model_catalog.hardware_warning.${key}`, { required: gib(warning.required ?? 0),
                available: gib(warning.available ?? 0), reserve: gib(warning.reserve ?? 0) }) })}</span>
    </p>;
};

// The files of a model on the PC checked on the user's press alone (#517): their SHA-256, for a file
// damaged without its size changing, which the state's look at the sizes cannot see. Nothing is
// downloaded, changed or applied. What it does is the app's tooltip, on the pointer and on keyboard
// focus, and the button's description, as the audition's is; its name names the model, as the
// card's main action's does.
const VerifyFiles = ({ name, disabled, onVerify }: { name: string; disabled: boolean; onVerify: () => void }) => {
    const { t } = useI18n();
    const aboutId = useId();
    const about = t("model_catalog.verify_tooltip");
    return <Tooltip bare title={about}>
        <Button data-verify-model aria-label={t("model_catalog.verify_named", { name })} aria-describedby={aboutId} disabled={disabled}
            onClick={onVerify}>
            {t("model_catalog.verify")}
            <span id={aboutId} hidden>{about}</span>
        </Button>
    </Tooltip>;
};

// Every downloadable model of one use (a target), one card per model with its file types.
// The download, verification and apply steps are the same as before; only the choice is laid out
// as a catalog. Nothing here starts a download by itself; a download taken here is applied once it
// is ready (#1308 ★3), as the first-run setup's is.
// only: the catalog ids to show, when the caller asks about one model (a translation weight's row).
// reserve: the headroom a page with a shared HardwareReadout chose; without it the catalog asks itself.
// engines: also list the speech engines a user installs (the Japanese TTS catalog).
// translationDevice: the saved device of the local translation, which the translation models'
// warnings compare with (deviceMode is the speech engine's).
// usable: the catalog ids of the models that hold no path and the app can use (the translation's
// that count as downloaded in the core). On the PC, such a model is ready, and its card offers no
// check or preparation (#947).
// onStart: told the catalog id of each download the user starts here, and of each model on the PC
// the user chooses to use, for a caller that goes on once that model is there (the switch that
// asked for the translation model, #1015). Such a caller applies what is ready itself (the
// recognition fix); without one, a model chosen to use is applied here once its files are checked.
// It is handed the answer of that start or check as well, which names the job the core accepted:
// the recognition fix follows that job and no other (#517).
// applySource: "speaker" when the caller fixes Listening's own recognition model (#1242, #517): a
// ready download's Apply on the card then writes Listening's field, which `expected` names, not
// Mic input's.
// reviewAtOnce: with `only`, the review of that one model opens at once when its card would offer
// it, so the one press that asked reaches the consent (#1266 T-3); onReviewDone hears how it ended,
// started or not, for a caller that closes with it.
// chooseIn: the targets whose model is chosen for each input (the recognition models, #1308 ★1):
// their cards download and say which inputs use them (usedBy, by file path). With `inputs`, their
// "Use this model" asks which input the model is for, and applies it for that input alone with the
// same check and apply as Mic input's and Listening's fields above the catalog (listeningModel.ts):
// `paths` are the saved files each input's apply is checked against, and `running` says a
// recognition server keeps its model now, which keeps the choice waiting as it keeps the fields.
// Without `inputs`, they offer no "Use this model".
export interface ModelDownloadsProps {
    targets: readonly string[];
    expected?: ExpectedPaths;
    blocked?: DownloadBlock;
    deviceMode?: string;
    reserve?: string;
    engines?: boolean;
    only?: readonly string[];
    translationDevice?: TranslationDevice;
    usable?: readonly string[];
    // What an RVC card's audition uses (#415): the RVC form's pitch and index rate, and the input
    // chosen on the page, which the user's voice is recorded from.
    audition?: RvcAudition | null;
    onStart?: (id: string, started: Promise<Sent>) => void;
    applySource?: "speaker";
    reviewAtOnce?: boolean;
    onReviewDone?: (started: boolean) => void;
    chooseIn?: readonly string[];
    usedBy?: Readonly<Record<string, readonly CaptionSource[]>>;
    inputs?: { readonly paths: { readonly mic: string; readonly speaker: string }; readonly running: boolean };
}

export const ModelDownloads = ({ targets, expected, blocked = false, deviceMode = 'auto', reserve: sharedReserve, engines = false, only, translationDevice, usable, audition, onStart, applySource, reviewAtOnce = false, onReviewDone, chooseIn, usedBy, inputs }: ModelDownloadsProps) => {
    const { t, i18n } = useI18n();
    const hints = useHintDescriptions();
    const languages = useLanguageList();
    const { catalog, state, hardware, error, pending, send, ensureHardware, userModels } = useModelDownloads();
    const [selected, setSelected] = useState<SelectedModel | null>(null), [consent, setConsent] = useState(false);
    // The restrictions of the selected model the user ticked, apart from the consent.
    const [acknowledged, setAcknowledged] = useState<string[]>([]);
    const restrictionId = useId();
    const [linkError, setLinkError] = useState<string | null>(null);
    const [choices, setChoices] = useState<Readonly<Record<string, string>>>({}), [ownReserve, setReserve] = useState('vr');
    // What follows a download or a check asked for here (downloadWorkflow.ts, #1332): a model on the
    // PC the user chose to use (#1263) and a download taken here (#1308 ★3) are applied once ready,
    // and a recognition model's VAD (#1266) follows its download, in the logic, whether this page
    // stays open or not. `paired`: the VAD taken with a recognition model, whose progress its card shows;
    // `missed`: the VAD that could not be started with it, which its card says (#517).
    const { paired, missed, follow, holdApplies } = useDownloadWorkflow();
    // While the page holds them (a field an Apply writes is edited, the page is busy), a ready
    // download of its uses is not applied by itself: its card offers the Apply, with the reason.
    const owner = useId();
    const targetsKey = targets.join(",");
    const holding = !!blocked;
    useEffect(() => {
        const held = targetsKey.split(",");
        holdApplies(owner, held, holding);
        return () => holdApplies(owner, held, false);
    }, [owner, targetsKey, holding, holdApplies]);
    // The recognition model on the PC the user chose for an input from its card, checked before it
    // is applied for that input, as the fields above check theirs: one at a time.
    const [assigning, setAssigning] = useState<SourceAsk | null>(null);
    const shared = sharedReserve !== undefined, reserve = shared ? sharedReserve : ownReserve;
    const [, setNow] = useState(Date.now());
    // What the core does with each target's models (#1579): the voices of text to speech among them.
    const kinds = kindsOf(catalog);
    const ttsTargets = targets.filter(target => isSpeechKind(kinds, target));
    const hasTTS = ttsTargets.length > 0;
    const section = useRef<HTMLElement>(null);
    const { dialog, close: closeDialog } = useConsentDialog(!!selected, section);
    useEffect(() => {
        void send("/get/data/model_download_catalog"); void send("/get/data/model_download_state"); void send("/get/data/user_models");
    }, [send]);
    // Every catalog reads the probe: the per-model warnings need it, not only the TTS advice.
    useEffect(() => { ensureHardware(); }, [hardware.phase, ensureHardware]);
    useEffect(() => {
        if (!hasTTS) return;
        const timer = setInterval(() => setNow(Date.now()), 5000);
        return () => clearInterval(timer);
    }, [hasTTS]);
    const busy = !!pending || Object.values(state.jobs).some(job => activePhases.includes(job.phase));
    // The review opened at once for the model asked about (reviewAtOnce): whether it is still open or
    // its download was started, told to the caller when it closes.
    const askedReview = useRef<"open" | "started" | null>(null), reviewAsked = useRef(false);
    const close = () => {
        closeDialog(); setSelected(null); setConsent(false); setAcknowledged([]); setLinkError(null);
        if (!askedReview.current) return;
        const started = askedReview.current === "started";
        askedReview.current = null;
        onReviewDone?.(started);
    };
    const openLink = async (event: MouseEvent<HTMLAnchorElement>, url: string) => {
        if (!isTauri()) return;
        event.preventDefault();
        try { await openUrl(url); setLinkError(null); }
        catch { setLinkError(url); }
    };
    const request = (endpoint: string, entry: ModelCatalogRow, job: ModelDownloadJob) => send(endpoint, { id: entry.id, job_id: job.job_id });
    const matching = catalog?.models.filter(entry => targets.includes(entry.target) && (!only || only.includes(entry.id))) ?? [];
    const advice = Object.fromEntries(targets.map(target => [target, target === "translation" ? NO_ADVICE
        : modelAdvice(matching.filter(entry => entry.target === target), hardware, { now: Date.now(), deviceMode, reserveBytes: reserveBytes(reserve) })]));
    const memory = (value: number | null) => isNumber(value) ? `${(value / 1024 ** 3).toFixed(2)} GiB` : t('model_downloads.hardware_unknown');
    // The models the app recommends (#1514): the setup's for the screen's language and the uses
    // chosen, and the built-in translation model. Their cards carry the mark first in their line of
    // badges, and their file in the list of files says it.
    const { currentUsagePresets } = useUsagePresets();
    // The recognition recommended is the strongest this PC runs (#517), on the engine's device.
    const recommendations = catalogRecommendations(catalog, i18n?.language, currentUsagePresets?.data, { hardware, deviceMode });
    // A model chosen for each input is in use by the inputs whose saved file it is (#1308 ★1).
    const chosenElsewhere = (target: string) => !!chooseIn?.includes(target);
    const sourcesOf = (entry: ModelCatalogRow): readonly CaptionSource[] => {
        const path = chosenElsewhere(entry.target) ? state.downloaded?.[entry.id]?.model : undefined;
        return path ? usedBy?.[path] ?? [] : [];
    };
    const status = (entry: ModelCatalogRow): DownloadStatus => {
        if (!chosenElsewhere(entry.target)) return downloadStatus(entry, state.jobs[entry.id], state.downloaded, expected?.[entry.target], state.unreadable);
        const shown = downloadStatus(entry, state.jobs[entry.id], state.downloaded, undefined, state.unreadable);
        return shown === "downloaded" && sourcesOf(entry).length ? "in_use" : shown;
    };
    // A download taken here is applied once it is ready (#1308 ★3, decided on 2026-11-28), as the
    // first-run setup's is. A model chosen for each input is applied so only while Mic input has none
    // yet: a model already set is changed in its input's field, never by a download.
    const appliesOnceReady = (entry: ModelCatalogRow) => !onStart && !(chosenElsewhere(entry.target) && String(expected?.[entry.target]?.model ?? "").trim());
    const translationMode = translationDeviceMode(translationDevice, hardware);
    const warningOf = (entry: ModelCatalogRow) => entry.target !== "translation" ? hardwareWarning(entry, hardware, { deviceMode })
        : translationMode === null ? null : hardwareWarning(entry, hardware, { deviceMode: translationMode });
    const selectedWarning = selected && warningOf(selected);
    // The bundled speech recognition server needs a VAD model too (decided on 2026-11-27, #1266):
    // a recognition model taken here takes the VAD with it, as the first-run setup does, while no
    // VAD is set. A caller that goes on by itself (onStart, the recognition fix) prepares its own.
    const vadRow = targets.includes("vad") && !onStart ? catalog?.models.find(entry => entry.target === "vad") ?? null : null;
    const vadNeeded = !!vadRow && !String(expected?.vad?.model ?? "").trim() && status(vadRow) !== "in_use" && restrictionsOf(vadRow).length === 0;
    const companion = selected?.target === "asr" && vadNeeded ? vadRow : null;
    // The cards' layout: chosen on the heading's line, except for one model asked about (the
    // translation review), which stays a list.
    const chosenLayout = useCatalogLayout();
    const layout = only ? "list" : chosenLayout;
    const acknowledge = (kind: string, checked: boolean) => setAcknowledged(previous => checked ? [...previous.filter(k => k !== kind), kind] : previous.filter(k => k !== kind));
    // A model already on the PC is used from its card (#1263): its files are checked, never
    // downloaded, and no review or consent comes in between; the consent was given when it was
    // downloaded. A caller that goes on once the model is there applies it itself.
    const use = (entry: ModelCatalogRow, version: string) => {
        const savedPaths = expected?.[entry.target];
        const started = send("/run/check_model_download", { id: entry.id, catalog_version: version });
        if (!onStart && savedPaths) follow({ id: entry.id, job: null, target: entry.target, apply: savedPaths }, started);
        onStart?.(entry.id, started);
    };
    // A model chosen for an input is applied for it once its check is ready, with the saved file
    // of that input; a check that failed or was stopped applies nothing and says why on its card.
    // Only the check asked for here is applied: the wait follows the job the core accepted for it (#1820).
    const assigned = sourceOutcome(assigning, state, inputs?.paths ?? { mic: "", speaker: "" });
    useEffect(() => {
        if (!assigned) return;
        setAssigning(null);
        if (assigned !== "ended") void send("/run/apply_model_download", assigned);
    }, [assigned === "ended" ? "ended" : assigned?.job_id]);
    const assign = (entry: ModelCatalogRow, version: string, source: CaptionSource) => {
        const ask = { id: entry.id, job: null, source };
        setAssigning(ask);
        void send("/run/check_model_download", { id: entry.id, catalog_version: version }).then(reply => setAssigning(answerAsk(ask, reply)));
    };
    // The user asks for the files of a model on the PC to be checked (#517). The job says how it went
    // on the card: the files match, or they do not and the card offers the download's review, which
    // gets them again. A caller that goes on once a model is there (onStart: the recognition fix, the
    // translation review) asks about the model it needs and offers no such check.
    const verify = (entry: ModelCatalogRow, version: string) => void send("/run/verify_model_download", { id: entry.id, catalog_version: version });
    // Why no input can take a model now, said in the card's menu: a recognition server keeps its
    // model (the fields above wait for it too), or the page holds the paths it would replace.
    const inputsWait = inputs?.running ? t("source_models.running")
        : blocked ? t(blocked === "edited" ? "model_downloads.blocked_edited" : "model_downloads.blocked") : null;
    // The model a caller asks about (reviewAtOnce, `only`): its review opens once the catalog is
    // here, when the model is one file not on the PC, as its card's 「取得内容を確認」 would open it.
    // A model with several files keeps its card, where the file is chosen first.
    useEffect(() => {
        if (!reviewAtOnce || !only || reviewAsked.current || !catalog) return;
        reviewAsked.current = true;
        const families = targets.flatMap(target => catalogFamilies(matching.filter(entry => entry.target === target)));
        const row = families.length === 1 && families[0].rows.length === 1 ? families[0].rows[0] : null;
        if (!row || ["downloaded", "in_use"].includes(status(row)) || activePhases.includes(state.jobs[row.id]?.phase)) return;
        askedReview.current = "open";
        setConsent(false); setAcknowledged([]);
        setSelected({ ...row, catalog_version: catalog.catalog_version });
    });

    // One card: the chosen file of a model, its facts and its download. `version` is the catalog's.
    const card = (target: string, family: CatalogFamily<ModelCatalogRow>, version: string) => {
        const hint = advice[target];
        // A file a server could not use is shown first, as the one in use is: it is the one to get again (#517).
        const current = family.rows.find(entry => entry.id === choices[family.key])
            ?? firstVariant(family.rows, hint.recommended, entry => ["in_use", "unreadable"].includes(status(entry)));
        const job = state.jobs[current.id];
        const shownStatus = status(current);
        const downloaded = ["downloaded", "in_use"].includes(shownStatus);
        // A check or a verification of the files on the PC found them changed: getting them again is
        // a download, reviewed, even for the model in use (#517).
        const changed = job?.phase === "failed" && ["model_files_changed", "model_not_downloaded"].includes(job.error_code ?? "");
        // Ready to use: nothing to check or prepare, so no button offers it (#947).
        const prepared = !changed && isPrepared(kinds, current.target, shownStatus, !!usable?.includes(current.id));
        // Its files are on the PC and no job of it runs or waits to be applied: they can be checked (#517).
        const verifiable = !onStart && !!state.downloaded?.[current.id] && !activePhases.includes(job?.phase) && job?.phase !== "ready";
        // A verification that passed leaves nothing to do: the card reads as it did before it.
        const settled = !job || job.phase === "verified";
        // A download of another file of this model keeps its progress and actions in view.
        const others = family.rows.filter(entry => entry.id !== current.id &&
            (activePhases.includes(state.jobs[entry.id]?.phase) || state.jobs[entry.id]?.phase === "ready"));
        const suggested = family.rows.flatMap(entry => entry.profile?.recommended_for ?? []);
        const label = familyLabel(current);
        const warning = warningOf(current);
        const fits = !!hint.recommended && family.rows.some(entry => entry.id === hint.recommended);
        const recommendation = family.rows.map(entry => recommendations.get(entry.id)).find(item => item !== undefined);
        const jobView = (entry: ModelCatalogRow, own: boolean) => {
            const job = state.jobs[entry.id], active = activePhases.includes(job?.phase);
            if (!job) return null;
            const savedPaths = expected?.[entry.target];
            return <div key={entry.id} className={styles.download_entry}>
                {jobProgress(t, job, own ? undefined : entry.name)}
                {job.phase === "ready" && <p>{t(!chosenElsewhere(entry.target) ? "model_downloads.apply_hint"
                    : inputs ? "model_catalog.choose_input" : "model_catalog.choose_above")}</p>}
                {/* The kit's buttons, as chat reading's cards have (#1636 ★2): Cancel plain, Apply primary. */}
                {(active || job.phase === "ready") && <div className={styles.actions}>
                    {active && <Button disabled={job.phase === "cancelling" || !!pending?.some(request =>
                        request.endpoint !== "/run/apply_model_download" || request.id !== entry.id || request.job_id !== job.job_id)}
                        onClick={() => request("/run/cancel_model_download", entry, job)}>{t("model_downloads.cancel")}</Button>}
                    {job.phase === "ready" && !chosenElsewhere(entry.target) && <Button tone="primary" disabled={busy || !!blocked || !savedPaths}
                        onClick={() => send("/run/apply_model_download", { id: entry.id, job_id: job.job_id, expected: savedPaths,
                            ...(applySource && { source: applySource }) })}>{t("model_downloads.apply")}</Button>}
                </div>}
                {job.phase === "ready" && blocked && <p>{t(blocked === "edited" ? "model_downloads.blocked_edited" : "model_downloads.blocked")}</p>}
            </div>;
        };
        // The measured memory and where it was checked (guidance.rs): the hardware term's hint on a
        // reviewed page (#614), a fold at the card's foot elsewhere. A model checked without a
        // figure says where it was checked alone (showsValidation, #566).
        const record = current.guidance;
        const measured = isNumber(record?.reference_memory_bytes) ? record.reference_memory_bytes : null;
        // The memory speech.cpp measured for the file, and on what, goes with them, out of the
        // hardware's value (DESIGN.md "Components", #1266 A-6).
        const profileMemory = current.profile && isNumber(current.profile.memory_bytes) ? t("model_catalog.memory",
            { memory: gib(current.profile.memory_bytes), device: current.profile.memory_measured_on }) : null;
        const checks = record && showsValidation(kinds, current) ? [
            // A tier's own wording where the speech models' (a GPU, a provider's figure) does not fit.
            measured !== null && `${t(`model_downloads.tier_${record.tier}`)} · ${t([`model_downloads.memory_reference_${record.tier}`, 'model_downloads.memory_reference'])}: ${memory(measured)}`,
            // A check that names no device (the voice changer's) says what it covered in its scope.
            (record.validation.state !== "passed" || record.validation.device)
                && `${t([`model_downloads.validation_${record.validation.state}_${record.tier}`, `model_downloads.validation_${record.validation.state}`])} ${record.validation.device ?? ''}`.trim(),
            record.validation.scope && t(`model_downloads.scope_${record.validation.scope}`),
            measured !== null && hint.device && hint.device.description !== record.validation.device && t('model_downloads.gpu_unverified'),
        ].filter((line): line is string => typeof line === "string") : [];
        const guidance = profileMemory || checks.length ? [...(profileMemory ? [profileMemory] : []), ...checks] : null;
        // The hint needs the hardware row, which a row with a profile has.
        const guidanceHint = hints && !!guidance && !!current.profile;
        const grid = layout === "grid";
        // Whom the model is suggested for: the languages in the list; in the grid, one language or
        // how many, so the badge stays one short word.
        const forLanguages = [...new Set(suggested)];
        const recommended = !grid || forLanguages.length === 1
            ? t("model_catalog.recommended_for", { languages: languages(suggested, 3) })
            : t("model_catalog.recommended_for_count", { count: forLanguages.length });
        // The file shown and the choice of the others.
        const file = <>
            {family.rows.length > 1 && <label className={styles.variant_choice}>{t("model_catalog.variant")}
                <Select aria-label={t("model_catalog.variant_of", { model: label })} value={current.id}
                    onChange={event => setChoices(previous => ({ ...previous, [family.key]: event.target.value }))}>
                    {family.rows.map(entry => <SelectOption key={entry.id} value={entry.id}>
                        {[variantLabel(entry), fileSize(entry.total_bytes), entry.speech?.default && t("model_downloads.asr_type_default"),
                            recommendations.has(entry.id) && t("recommended.file"),
                            ["downloaded", "in_use"].includes(status(entry)) && t(`model_catalog.status.${status(entry)}`),
                            warningOf(entry) && t("model_catalog.hardware_warning.option")].filter(Boolean).join(" · ")}
                    </SelectOption>)}
                </Select></label>}
            {/* One file: its type as the first fact, in the terms' column and the values'. */}
            {family.rows.length === 1 && variantLabel(current) !== current.name &&
                <p className={styles.variant}><span>{t("model_catalog.variant")}</span><span>{variantLabel(current)}</span></p>}
            {/* A VOICEVOX voice pack: the characters it holds (ADR-019), and those whose terms limit
                how the voice may be used (Issue #1747), which its review asks about. */}
            {voicesOf(current).length > 0 && <p>{t("model_catalog.voicevox_characters", { names: voicesOf(current).map(voice => voice.name).join(", ") })}</p>}
            {limitedCharacters(current).length > 0 && <p>{t("model_catalog.voicevox_limited", { names: limitedCharacters(current).join(", ") })}</p>}
        </>;
        const factsGuidance = guidanceHint ? guidance : undefined;
        // Only after the user picks another file; the file in use shown first is not a choice.
        const manualChoice = choices[family.key] && hint.recommended && family.rows.some(entry => entry.id === hint.recommended) && current.id !== hint.recommended &&
            <p>{t('model_downloads.manual_choice')}</p>;
        // A model chosen for each input (#1308 ★1): in its input's field above, and, with `inputs`,
        // from its card, for the input the user picks.
        const choosesAbove = chosenElsewhere(current.target);
        const usedFor = sourcesOf(current);
        // Its card chooses it for an input while it is on the PC (or checked and not applied) and
        // an input does not use it yet: its "Use this model" opens the menu of the two inputs.
        const choosesInput = choosesAbove && !!inputs && !changed && (downloaded || shownStatus === "ready") && usedFor.length < 2;
        // A server could not use its file (#517): its download, reviewed, gets it again in the same place.
        const unreadableHint = shownStatus === "unreadable" && <p>{t("model_catalog.unreadable")}</p>;
        const useHint = downloaded && !prepared && settled && (!choosesAbove || shownStatus === "downloaded") &&
            <p>{t(!choosesAbove ? "model_catalog.use_hint" : inputs ? "model_catalog.choose_input" : "model_catalog.choose_above")}</p>;
        // The card's main action is pressed anywhere on it (#1254): a model on the PC is used (a
        // recognition model, for the input chosen in its menu), one that is not has its download
        // reviewed. The card in use, or one being downloaded or checked, has nothing to press: its
        // readout's Cancel or Apply is what it offers. A recognition model used by one input can
        // still be chosen for the other.
        const pressable = choosesInput || (!prepared && !["working", "ready"].includes(shownStatus) && !(choosesAbove && downloaded && !changed));
        const press = pressable ? cardPress.press : undefined;
        const guidanceFold = guidance && !guidanceHint && <Fold size="link" className={styles.more}
            summary={t(measured !== null || profileMemory ? 'model_downloads.guidance_summary' : 'model_downloads.validation_summary')}>
            {guidance.map(line => <p key={line}>{line}</p>)}
        </Fold>;
        // What runs comes first, with its own actions; the card's actions follow, as before.
        const missedVad = String(expected?.vad?.model ?? "").trim() ? undefined : family.rows.map(entry => missed[entry.id])
            .find(item => !!item && (state.jobs[item.id]?.job_id ?? null) === item.before);
        const run = <>
            {jobView(current, true)}
            {others.map(entry => jobView(entry, false))}
            {/* The VAD taken with this model (#1266): its download and check, here where it was asked for. */}
            {paired[current.id] && (() => {
                const vad = catalog?.models.find(model => model.id === paired[current.id]);
                const vadJob = vad && state.jobs[vad.id];
                return vad && vadJob && (activePhases.includes(vadJob.phase) || vadJob.phase === "ready" || vadJob.phase === "failed") ? jobView(vad, false) : null;
            })()}
            {/* The VAD that could not be started with a file of this model (#517), whichever file the card
                shows now: why, and where to get it, while no VAD is set and the VAD has no job of its own since. */}
            {missedVad && <p role="alert">{t("model_downloads.with_vad_failed", { reason: resolveErrorText(t, missedVad.code, "model_download"),
                section: t("model_catalog.group.vad") })}</p>}
            <div className={styles.actions}>
                {choosesInput ? <InputChoice name={label} id={current.id} used={usedFor} waiting={inputsWait} disabled={busy}
                    className={press} onChoose={source => assign(current, version, source)} />
                : !prepared && !(choosesAbove && downloaded && !changed) && (downloaded && !changed
                    // On the PC: used at once, with its files checked (#1263). Its Apply needs the
                    // saved paths and an unchanged field, as a download's does. Both are the kit's
                    // buttons, as chat reading's cards have (#1636 ★2): Use primary, the review plain.
                    ? <Button tone="primary" className={press} data-use-model={current.id}
                        aria-label={t("model_catalog.use_named", { name: label })}
                        disabled={busy || (!onStart && (!!blocked || !expected?.[current.target]))}
                        onClick={() => use(current, version)}>{t("model_catalog.use")}</Button>
                    : <Button className={press} aria-label={t("model_catalog.review_named", { name: label })} disabled={busy} onClick={() => {
                        setConsent(false);
                        setAcknowledged([]);
                        setSelected({ ...current, catalog_version: version });
                    }}>{t("model_downloads.review")}</Button>)}
                {/* The TTS models: a short sentence on the monitor output only; the RVC models: that sentence converted (#415). */}
                <AuditionButton target={target} status={shownStatus} entry={current.id} values={audition?.values} input={audition?.input} />
                {/* Last: it only reads the files, and is seldom needed (#517). */}
                {verifiable && <VerifyFiles name={label} disabled={busy} onVerify={() => verify(current, version)} />}
            </div>
            {/* Why Use waits, as a ready download's Apply says it. */}
            {!prepared && downloaded && !changed && !onStart && blocked && settled && !choosesAbove &&
                <p>{t(blocked === "edited" ? "model_downloads.blocked_edited" : "model_downloads.blocked")}</p>}
        </>;
        const auditionNote = <AuditionNote target={target} status={shownStatus} entry={current.id} values={audition?.values} input={audition?.input} />;
        // The card's parts in the order they are read (#614), laid out as chat reading's are
        // (catalogCard.tsx): in the grid, the file's choice, the languages, the terms and the notes
        // are in its fold. A model the app recommends (#1514) carries the mark first in its badges.
        return modelCard({ id: family.key, name: label, entry: current, status: shownStatus, sources: sourcesOf(current), layout, pressable,
            // The badges are the line's own items, the recommendation's first.
            badges: (recommendation || suggested.length > 0 || fits || warning) && [
                recommendation && <RecommendedBadge key="recommended" reason={recommendation.reason} />,
                suggested.length > 0 && <Badge key="suggested" tone="accent">{recommended}</Badge>,
                fits && <Badge key="fits" tone="accent">{t("model_catalog.fits_memory")}</Badge>,
                warning && <WarningBadge key="warning" />,
            ],
            description: current.profile?.summary && t(`model_downloads.summary.${current.profile.summary}`),
            warning: warning && <WarningNote warning={warning} />, guidance: factsGuidance,
            factsSummary: variantLabel(current) !== current.name ? t("model_catalog.layout.facts_of", { file: variantLabel(current) }) : undefined,
            before: file, after: manualChoice, run, notes: <>{unreadableHint}{useHint}{auditionNote}{guidanceFold}</> });
    };

    return <section ref={section} tabIndex={-1} className={styles.container} aria-label={t("model_downloads.title")}>
        {catalogHeading(hints, "h3", t("model_downloads.title"), [t("model_downloads.help")], undefined, !only && <CatalogLayoutSwitch />)}
        {!catalog && <p aria-busy="true">{t("model_downloads.loading")}</p>}
        {hasTTS && !shared && <>
            <label>{t('model_downloads.headroom')}<Select aria-label={t('model_downloads.headroom')} value={reserve} onChange={event => setReserve(event.target.value)}>
                <SelectOption value="vr">{t('model_downloads.headroom_vr')}</SelectOption>
                <SelectOption value="alone">{t('model_downloads.headroom_alone')}</SelectOption>
            </Select></label>
            <div className={` ${styles.control_column}`}>
                <Button disabled={hardware.phase === 'probing'} onClick={() => send('/run/refresh_model_download_hardware', {})}>
                    {t('model_downloads.hardware_refresh')}</Button>
                {hardware.phase === 'probing' && <span aria-busy="true">{t('model_downloads.hardware_probing')}</span>}
            </div>
        </>}
        {catalog && targets.map(target => {
            const families = catalogFamilies(matching.filter(entry => entry.target === target));
            const roles = userModelFiles(kinds, target);
            const own = roles.length > 0;
            if (!families.length && !own) return null;
            const hint = advice[target], tts = ttsTargets.includes(target);
            const heading = `model-catalog-${target}`;
            // The part's bar reads out how many models it has and how many are on the PC (a
            // registered model's files are, unless they went missing).
            const ownRows = own ? userModels?.models?.filter(model => model.target === target) ?? [] : [];
            const obtained = families.filter(family => family.rows.some(entry => ["downloaded", "in_use", "ready"].includes(status(entry)))).length
                + ownRows.filter(model => userModelStatus(model, expected?.[target]) !== "missing").length;
            // What the use is for and how to choose in it; on a reviewed page, the heading's hint.
            const help = [t(`model_catalog.group_help.${target}`),
                tts && families.length > 1 && t(`model_downloads.choice_${target}`),
                target === "asr" && t("model_downloads.asr_choice"),
                ["rvc", "asr", "vad", "diarization"].includes(target) && t(`model_downloads.${target}_requirements`)]
                .filter((text): text is string => typeof text === "string");
            // A part of its own, folded; the translation review's one model is not.
            return <CatalogSection key={target} id={heading} level={4} fold={!only} title={t(`model_catalog.group.${target}`)} help={help}
                readout={t("model_catalog.group_readout", { count: families.length + ownRows.length, obtained })}>
                {/* What the GPU reading says for this use: a readout of this session, so it stays on screen. */}
                {tts && <div className={styles.catalog_advice}>
                    {!shared && hint.device && <p>{hint.device.name}: {hint.device.description} · {t('model_downloads.hardware_free')}: {memory(hint.device.memory_free)} / {t('model_downloads.hardware_total')}: {memory(hint.device.memory_total)}</p>}
                    {!shared && hardware.measured_at_ms && <p>{t('model_downloads.hardware_measured')}: {measuredTime(hardware.measured_at_ms, i18n?.language)}</p>}
                    <p>{t(`model_downloads.advice_${hint.reason}`)}</p>
                    {!shared && hint.multiple && <p>{t('model_downloads.multiple_gpus')}</p>}
                    {hint.recommended && <p><strong>{t('model_downloads.recommended')}</strong>: {matching.find(entry => entry.id === hint.recommended)?.name}</p>}
                </div>}
                {/* The models of one's own sit in the same list, after the reviewed ones (#403). */}
                <CatalogList layout={layout}>
                    {families.map(family => card(target, family, catalog.catalog_version))}
                    {own && <UserModelCards target={target} roles={roles} expected={expected} blocked={blocked} busy={busy} layout={layout} audition={audition} />}
                </CatalogList>
                {own && <UserModelRegistration target={target} busy={busy} />}
            </CatalogSection>;
        })}
        {hasTTS && !shared && <Fold size="link" className={styles.more} summary={t('model_downloads.memory_boundary_summary')}>
            <p>{t('model_downloads.memory_boundary')}</p>
        </Fold>}
        {engines && targets.includes("japanese") && <EngineCatalog layout={layout} />}
        {/* The review, as chat reading's (catalogCard.tsx), with what this page's uses add: the VAD
            that comes with a recognition model, a warning that the model may be too heavy, what the use
            requires and what the download does not do. */}
        {selected && modelReview({ t, dialog, onClose: close, selected, companion,
            withFiles: companion && <p>{t("model_downloads.with_vad")}</p>,
            warning: selectedWarning && <WarningNote warning={selectedWarning} />,
            requirements: ["rvc", "vad", "diarization"].includes(selected.target) && <p>{t(`model_downloads.${selected.target}_requirements`)}</p>,
            breakdownEnd: <p>{t("model_downloads.no_start")}</p>,
            consent, setConsent, acknowledged, acknowledge, restrictionId, language: i18n?.language, linkError, openLink, busy,
            onStart: () => {
                const savedPaths = expected?.[selected.target];
                const started = send("/run/start_model_download", startRequest(selected, acknowledged));
                onStart?.(selected.id, started);
                if (askedReview.current) askedReview.current = "started";
                // Applied once ready, and the VAD follows with the same consent (#1266): only the
                // job the core accepted for this start (#1820).
                const apply = appliesOnceReady(selected) ? savedPaths : undefined;
                if (apply || companion) follow({ id: selected.id, job: null, target: selected.target, ...(apply && { apply }),
                    ...(companion && { companion: { id: companion.id, version: selected.catalog_version,
                        onPc: status(companion) === "downloaded", ...(expected?.vad && { expected: expected.vad }) } }) }, started);
                close();
            } })}
        {error && <p role="alert">{resolveErrorText(t, error, "user_model")}</p>}
        {/* In a row of its own, so the kit's Button keeps its width in the section's grid. */}
        {!catalog && <div className={styles.actions}>
            <Button onClick={() => send("/get/data/model_download_catalog")}>{t("model_downloads.reload_catalog")}</Button>
        </div>}
    </section>;
};
