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
import { RESTRICTIONS, canStart, restrictionsOf, startRequest } from "../../../../../../logics/voice/modelRestrictions";
import { catalogFamilies, showsValidation, downloadStatus, firstVariant, familyLabel, isPrepared, variantLabel } from "../../../../../../logics/voice/modelCatalog";
import * as styles from "./VoiceSettings.css.ts";
import * as cardPress from "./catalogLayout.css.ts";
import { Fold } from "../_components/fold/Fold";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { Hint, useHintDescriptions } from "../_components/hint/Hint";
import { catalogHeading } from "./catalogHeading";
import { CatalogFacts, CatalogLayoutSwitch, CatalogList, CatalogSection, CatalogState, useCatalogLayout } from "./catalogLayout";
import { Badge, Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle, Progress, Select, SelectOption } from "../../../../../kit/index.ts";
import { useConsentDialog } from "../../../../../../logics/common/useConsentDialog";
import { createLanguageNames } from "../../../../../../logics/common/languageNames";
import { EngineCatalog } from "./EngineCatalog";
import { UserModelCards, UserModelRegistration } from "./UserModels";
import { AuditionButton, AuditionNote } from "./VoiceAudition";
import { InputChoice } from "./InputChoice";
import { Button, Dialog, DialogFooter, DialogHeader, DialogTitle } from "../../../../../kit/index.ts";
import { USER_MODEL_FILES, userModelStatus } from "../../../../../../logics/voice/modelCatalog";
import type { CatalogFamily, DownloadStatus } from "../../../../../../logics/voice/modelCatalog";
import type { ModelCatalogRow, ModelDownloadJob } from "../../../../../../logics/voice/useModelDownloads";
import type { HardwareWarning, TranslationDevice } from "../../../../../../logics/voice/modelHardwareWarning";
import type { Translate } from "../../../../../../logics/voice/voiceErrorText.ts";
import type { RvcAudition } from "../../../../../../logics/voice/voiceAudition";
import type { CaptionSource } from "../../../../../../logics/transcription/realtimeCaptionState";
import { sourceOutcome } from "../../../../../../logics/transcription/listeningModel";
import type { SourceAsk } from "../../../../../../logics/transcription/listeningModel";
import { SPEECH_KINDS } from "../../../../../../logics/catalog/index.ts";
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
// The restrictions the dialog has words for, as names to compare with any kind.
const RESTRICTION_KINDS: readonly string[] = RESTRICTIONS;
const isNumber = (value: unknown): value is number => typeof value === "number" && Number.isFinite(value);
// The characters of a VOICEVOX voice pack's row (`voices`, ADR-019): their names and terms pages.
const voicesOf = (entry: { voices?: unknown }): { name: string; terms?: string }[] => (Array.isArray(entry.voices) ? entry.voices : [])
    .filter((voice): voice is { name: string; terms?: unknown } => typeof voice === "object" && voice !== null && typeof voice.name === "string")
    .map(voice => ({ name: voice.name, terms: typeof voice.terms === "string" ? voice.terms : undefined }));

const activePhases = ["queued", "downloading", "verifying", "cancelling"];
// The time of a reading in the display language, not the system's (\4:19:57 AM\ in a Japanese UI).
export const measuredTime = (ms: number, language?: string) => new Date(ms).toLocaleTimeString(language);
const bytes = (value: number, t: Translate) => `${t("model_downloads.exact_bytes", { bytes: Number(value).toLocaleString("en-US") })} (${(value / 1073741824).toFixed(2)} GiB)`;
// The page lists sizes in GiB; the consent dialog keeps the exact byte counts.
const gib = (value: number) => `${(value / 1073741824).toFixed(2)} GiB`;
// A file's size in the facts: one under 0.01 GiB (a voice activity model) in MiB, not "0.00 GiB".
const fileSize = (value: number) => value < 0.01 * 1073741824 ? `${(value / 1048576).toFixed(1)} MiB` : gib(value);

const reserveBytes = (reserve: string) => (reserve === 'vr' ? 2 : .5) * 1024 ** 3;
// The local translation runs on its own device (translationDeviceMode), mostly the CPU: the
// advice on free GPU memory for the speech models says nothing of it.
const NO_ADVICE: ModelAdvice = { recommended: null, reason: "unknown", device: null, multiple: false };

// Language codes as names in the UI language, joined the way that language lists things.
// A long list shows its first few and how many more there are.
const useLanguageList = () => {
    const { t, i18n } = useI18n();
    const language = i18n?.language || "en";
    const names = createLanguageNames(language);
    let list: Intl.ListFormat | null;
    try { list = new Intl.ListFormat(language, { type: "conjunction" }); }
    catch { list = null; }
    return (codes: readonly string[], limit = Infinity) => {
        // A code is its own fallback, so every label is a string.
        const labels = codes.slice(0, limit).map(code => names.fromCode(code, code) ?? code);
        const more = codes.length - labels.length;
        const text = list ? list.format(labels) : labels.join(", ");
        return more > 0 ? t("model_catalog.languages_more", { languages: text, count: more }) : text;
    };
};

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
            <button type="button" disabled={hardware.phase === 'probing'} onClick={() => send('/run/refresh_model_download_hardware', {})}>
                {t('model_downloads.hardware_refresh')}</button>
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

// What a user compares before choosing (the catalog row's `profile`, docs/voice-stack/model-downloads.md):
// languages, download size, hardware and whom it is suggested for. Rows outside speech.cpp
// (RVC) have no profile and show their size and terms only.
// guidance: the measured memory and where it was checked, as the hardware term's hint (#614): the
// value says only how heavy the model is and how it runs (#1266, A-6).
// part: the whole table, or a grid card's two parts of it: "key", the size and the hardware (and a
// translation model's memory), on the card; "rest", the languages and the terms, in its fold.
type FactsPart = "all" | "key" | "rest";
const ModelFacts = ({ entry, guidance, part = "all", className }: { entry: ModelCatalogRow; guidance?: readonly string[]; part?: FactsPart; className?: string }) => {
    const { t } = useI18n();
    const languages = useLanguageList();
    const profile = entry.profile;
    const supported = profile?.languages ?? entry.speech?.languages ?? [];
    const hardware = profile && [
        profile.tier && t(`model_catalog.tier.${profile.tier}`),
        t(`model_catalog.cpu.${profile.cpu}`, { defaultValue: "" }),
        t(`model_catalog.gpu.${profile.gpu}`, { defaultValue: "" }),
    ].filter(Boolean).join(" · ");
    // A translation model says the memory it needs while translating (guidance.rs), or that it
    // has not been measured: never a figure made up for it.
    const referenceMemory = entry.guidance?.reference_memory_bytes;
    const translationMemory = entry.target === "translation" && (isNumber(referenceMemory)
        ? t("model_catalog.translation_memory", { memory: gib(referenceMemory) })
        : t("model_catalog.translation_memory_unknown"));
    const key = part !== "rest", rest = part !== "key";
    return <dl className={className ? `${styles.facts} ${className}` : styles.facts}>
        {rest && supported.length > 0 && <div><dt>{t("model_catalog.languages")}</dt><dd>{languages(supported, 12)}</dd></div>}
        {key && <div><dt>{t("model_catalog.size")}</dt><dd>{fileSize(entry.total_bytes)}</dd></div>}
        {key && hardware && <div><dt>{guidance?.length ? <span className={styles.hinted} data-hint-host><span>{t("model_catalog.hardware")}</span>
            <Hint text={guidance.join("\n")} focusable /></span> : t("model_catalog.hardware")}</dt><dd>{hardware}</dd></div>}
        {key && translationMemory && <div><dt>{t("model_catalog.memory_needed")}</dt><dd>{translationMemory}</dd></div>}
        {rest && <div><dt>{t("model_catalog.terms")}</dt><dd>{entry.provider} · {entry.license}</dd></div>}
    </dl>;
};

// A short word on the card's head for the state of the shown file; the readout below says more.
// It ends the name's line, in the same place on every card.
// A recognition model in use says by which inputs (#1308 ★1): Mic input, Listening, or both.
const StatusBadge = ({ status, sources = [] }: { status: DownloadStatus; sources?: readonly CaptionSource[] }) => {
    const { t } = useI18n();
    const text = status === "in_use" && sources.length ? t(`model_catalog.status.in_use_${sources.length > 1 ? "both" : sources[0]}`) : t(`model_catalog.status.${status}`);
    return <CatalogState state={status}>{text}</CatalogState>;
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

// What a model's license restricts (modelRestrictions.ts), said before the consent: marked
// like a warning, and naming the license. The checkbox under the consent acknowledges it.
const RestrictionNote = ({ kind, license, id }: { kind: string; license: string; id: string }) => {
    const { t } = useI18n();
    const key = RESTRICTION_KINDS.includes(kind) ? kind : "other";
    // The title on its own line, so the two sentences need no joining rule per language; the
    // space between them is kept for the text a screen reader reads.
    return <p id={id} className={styles.restriction}>
        <span className={styles.warning_mark} aria-hidden="true" />
        <span className={styles.restriction_text}>
            <strong>{t(`model_downloads.restriction.${key}.title`)}</strong>{" "}
            <span>{t(`model_downloads.restriction.${key}.note`, { license })}</span>
        </span>
    </p>;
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
    onStart?: (id: string) => void;
    reviewAtOnce?: boolean;
    onReviewDone?: (started: boolean) => void;
    chooseIn?: readonly string[];
    usedBy?: Readonly<Record<string, readonly CaptionSource[]>>;
    inputs?: { readonly paths: { readonly mic: string; readonly speaker: string }; readonly running: boolean };
}

export const ModelDownloads = ({ targets, expected, blocked = false, deviceMode = 'auto', reserve: sharedReserve, engines = false, only, translationDevice, usable, audition, onStart, reviewAtOnce = false, onReviewDone, chooseIn, usedBy, inputs }: ModelDownloadsProps) => {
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
    // stays open or not. `paired`: the VAD taken with a recognition model, whose progress its card shows.
    const { paired, follow, holdApplies } = useDownloadWorkflow();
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
    const ttsTargets = targets.filter(target => SPEECH_KINDS.some(kind => kind === target));
    const hasTTS = ttsTargets.length > 0;
    const section = useRef<HTMLElement>(null);
    const { dialog, close: closeDialog } = useConsentDialog(!!selected, section);
    useEffect(() => {
        send("/get/data/model_download_catalog"); send("/get/data/model_download_state"); send("/get/data/user_models");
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
    // A file in the model's repository is named by its file name (GEMMA_TERMS_OF_USE.md,
    // LICENSE-MIT…), so several terms of one model can be told apart.
    // A VOICEVOX voice pack's other links are its characters' own terms, named by the characters.
    const linkLabel = (model: SelectedModel, url: string, i: number) => {
        if (i === 0) return t("model_downloads.model_card");
        const names = voicesOf(model).filter(voice => voice.terms === url).map(voice => voice.name);
        if (names.length) return t("model_catalog.voicevox_terms", { names: names.join(", ") });
        return url.startsWith("https://huggingface.co/") ? url.split("/").pop() : `${model.license} (${i})`;
    };
    const request = (endpoint: string, entry: ModelCatalogRow, job: ModelDownloadJob) => send(endpoint, { id: entry.id, job_id: job.job_id });
    const failure = (code: string) => resolveErrorText(t, code, "model_download");
    const matching = catalog?.models.filter(entry => targets.includes(entry.target) && (!only || only.includes(entry.id))) ?? [];
    const advice = Object.fromEntries(targets.map(target => [target, target === "translation" ? NO_ADVICE
        : modelAdvice(matching.filter(entry => entry.target === target), hardware, { now: Date.now(), deviceMode, reserveBytes: reserveBytes(reserve) })]));
    const memory = (value: number | null) => isNumber(value) ? `${(value / 1024 ** 3).toFixed(2)} GiB` : t('model_downloads.hardware_unknown');
    // The models the app recommends (#1514): the setup's for the screen's language and the uses
    // chosen, and the built-in translation model. Their cards carry the mark first in their line of
    // badges, and their file in the list of files says it.
    const { currentUsagePresets } = useUsagePresets();
    const recommendations = catalogRecommendations(catalog, i18n?.language, currentUsagePresets?.data);
    // A model chosen for each input is in use by the inputs whose saved file it is (#1308 ★1).
    const chosenElsewhere = (target: string) => !!chooseIn?.includes(target);
    const sourcesOf = (entry: ModelCatalogRow): readonly CaptionSource[] => {
        const path = chosenElsewhere(entry.target) ? state.downloaded?.[entry.id]?.model : undefined;
        return path ? usedBy?.[path] ?? [] : [];
    };
    const status = (entry: ModelCatalogRow): DownloadStatus => {
        if (!chosenElsewhere(entry.target)) return downloadStatus(entry, state.jobs[entry.id], state.downloaded, expected?.[entry.target]);
        const shown = downloadStatus(entry, state.jobs[entry.id], state.downloaded, undefined);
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
    const selectedRestrictions = restrictionsOf(selected);
    // The bundled speech recognition server needs a VAD model too (decided on 2026-11-27, #1266):
    // a recognition model taken here takes the VAD with it, as the first-run setup does, while no
    // VAD is set. A caller that goes on by itself (onStart, the recognition fix) prepares its own.
    const vadRow = targets.includes("vad") && !onStart ? catalog?.models.find(entry => entry.target === "vad") ?? null : null;
    const vadNeeded = !!vadRow && !String(expected?.vad?.model ?? "").trim() && status(vadRow) !== "in_use" && restrictionsOf(vadRow).length === 0;
    const companion = selected?.target === "asr" && vadNeeded ? vadRow : null;
    // The consent and every restriction ticked: only then may the review start.
    const agreed = !!selected && canStart(selected, consent, acknowledged);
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
        if (!onStart && savedPaths) follow({ id: entry.id, before: state.jobs[entry.id]?.job_id ?? null, target: entry.target, apply: savedPaths });
        send("/run/check_model_download", { id: entry.id, catalog_version: version });
        onStart?.(entry.id);
    };
    // A model chosen for an input is applied for it once its check is ready, with the saved file
    // of that input; a check that failed or was stopped applies nothing and says why on its card.
    const assigned = sourceOutcome(assigning, state.jobs, inputs?.paths ?? { mic: "", speaker: "" });
    useEffect(() => {
        if (!assigned) return;
        setAssigning(null);
        if (assigned !== "ended") send("/run/apply_model_download", assigned);
    }, [assigned === "ended" ? "ended" : assigned?.job_id]);
    const assign = (entry: ModelCatalogRow, version: string, source: CaptionSource) => {
        setAssigning({ id: entry.id, before: state.jobs[entry.id]?.job_id ?? null, source });
        send("/run/check_model_download", { id: entry.id, catalog_version: version });
    };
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
        const current = family.rows.find(entry => entry.id === choices[family.key])
            ?? firstVariant(family.rows, hint.recommended, entry => status(entry) === "in_use");
        const job = state.jobs[current.id];
        const shownStatus = status(current);
        const downloaded = ["downloaded", "in_use"].includes(shownStatus);
        // Ready to use: nothing to check or prepare, so no button offers it (#947).
        const prepared = isPrepared(current.target, shownStatus, !!usable?.includes(current.id));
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
                <EnvReadout tone={job.phase === "ready" ? "active" : job.phase === "failed" ? "failed" : "neutral"}
                    progress={active && job.phase !== "cancelling" ? "working" : ["ready", "applied"].includes(job.phase) ? "done" : undefined}>
                    <p>{!own && `${entry.name}: `}{t(`model_downloads.phase_${job.phase}`)}{active && ` · ${gib(job.received_bytes)} / ${gib(job.total_bytes)}`}</p>
                </EnvReadout>
                {/* The bar spans the card under its readout; the actions share one row below. */}
                {active && <Progress aria-label={t("model_downloads.progress")} value={job.received_bytes} max={job.total_bytes} />}
                {job.error_code && <p role="alert">{failure(job.error_code)}</p>}
                {job.phase === "ready" && <p>{t(!chosenElsewhere(entry.target) ? "model_downloads.apply_hint"
                    : inputs ? "model_catalog.choose_input" : "model_catalog.choose_above")}</p>}
                {(active || job.phase === "ready") && <div className={styles.actions}>
                    {active && <button type="button" disabled={job.phase === "cancelling" || !!pending?.some(request =>
                        request.endpoint !== "/run/apply_model_download" || request.id !== entry.id || request.job_id !== job.job_id)}
                        onClick={() => request("/run/cancel_model_download", entry, job)}>{t("model_downloads.cancel")}</button>}
                    {job.phase === "ready" && !chosenElsewhere(entry.target) && <button type="button" className="primary" disabled={busy || !!blocked || !savedPaths}
                        onClick={() => send("/run/apply_model_download", { id: entry.id, job_id: job.job_id, expected: savedPaths })}>{t("model_downloads.apply")}</button>}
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
        const checks = record && showsValidation(current) ? [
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
                        {[variantLabel(entry), gib(entry.total_bytes), entry.speech?.default && t("model_downloads.asr_type_default"),
                            recommendations.has(entry.id) && t("recommended.file"),
                            ["downloaded", "in_use"].includes(status(entry)) && t(`model_catalog.status.${status(entry)}`),
                            warningOf(entry) && t("model_catalog.hardware_warning.option")].filter(Boolean).join(" · ")}
                    </SelectOption>)}
                </Select></label>}
            {/* One file: its type as the first fact, in the terms' column and the values'. */}
            {family.rows.length === 1 && variantLabel(current) !== current.name &&
                <p className={styles.variant}><span>{t("model_catalog.variant")}</span><span>{variantLabel(current)}</span></p>}
            {/* A VOICEVOX voice pack: the characters it holds (ADR-019). */}
            {voicesOf(current).length > 0 && <p>{t("model_catalog.voicevox_characters", { names: voicesOf(current).map(voice => voice.name).join(", ") })}</p>}
        </>;
        const factsGuidance = guidanceHint ? guidance : undefined;
        // Only after the user picks another file; the file in use shown first is not a choice.
        const manualChoice = choices[family.key] && hint.recommended && family.rows.some(entry => entry.id === hint.recommended) && current.id !== hint.recommended &&
            <p>{t('model_downloads.manual_choice')}</p>;
        // A check of the files on the PC found them changed: getting them again is a download, reviewed.
        const changed = job?.phase === "failed" && ["model_files_changed", "model_not_downloaded"].includes(job.error_code ?? "");
        // A model chosen for each input (#1308 ★1): in its input's field above, and, with `inputs`,
        // from its card, for the input the user picks.
        const choosesAbove = chosenElsewhere(current.target);
        const usedFor = sourcesOf(current);
        // Its card chooses it for an input while it is on the PC (or checked and not applied) and
        // an input does not use it yet: its "Use this model" opens the menu of the two inputs.
        const choosesInput = choosesAbove && !!inputs && !changed && (downloaded || shownStatus === "ready") && usedFor.length < 2;
        const useHint = downloaded && !prepared && !job && (!choosesAbove || shownStatus === "downloaded") &&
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
        const run = <>
            {jobView(current, true)}
            {others.map(entry => jobView(entry, false))}
            {/* The VAD taken with this model (#1266): its download and check, here where it was asked for. */}
            {paired[current.id] && (() => {
                const vad = catalog?.models.find(model => model.id === paired[current.id]);
                const vadJob = vad && state.jobs[vad.id];
                return vad && vadJob && (activePhases.includes(vadJob.phase) || vadJob.phase === "ready" || vadJob.phase === "failed") ? jobView(vad, false) : null;
            })()}
            <div className={styles.actions}>
                {choosesInput ? <InputChoice name={label} id={current.id} used={usedFor} waiting={inputsWait} disabled={busy}
                    className={press} onChoose={source => assign(current, version, source)} />
                : !prepared && !(choosesAbove && downloaded && !changed) && (downloaded && !changed
                    // On the PC: used at once, with its files checked (#1263). Its Apply needs the
                    // saved paths and an unchanged field, as a download's does.
                    ? <button type="button" className={press ? `primary ${press}` : "primary"} data-use-model={current.id}
                        aria-label={t("model_catalog.use_named", { name: label })}
                        disabled={busy || (!onStart && (!!blocked || !expected?.[current.target]))}
                        onClick={() => use(current, version)}>{t("model_catalog.use")}</button>
                    : <button type="button" className={press} aria-label={t("model_catalog.review_named", { name: label })} disabled={busy} onClick={() => {
                        setConsent(false);
                        setAcknowledged([]);
                        setSelected({ ...current, catalog_version: version });
                    }}>{t("model_downloads.review")}</button>)}
                {/* The TTS models: a short sentence on the monitor output only; the RVC models: that sentence converted (#415). */}
                <AuditionButton target={target} status={shownStatus} entry={current.id} values={audition?.values} input={audition?.input} />
            </div>
            {/* Why Use waits, as a ready download's Apply says it. */}
            {!prepared && downloaded && !changed && !onStart && blocked && !job && !choosesAbove &&
                <p>{t(blocked === "edited" ? "model_downloads.blocked_edited" : "model_downloads.blocked")}</p>}
        </>;
        const auditionNote = <AuditionNote target={target} status={shownStatus} entry={current.id} values={audition?.values} input={audition?.input} />;
        // The card's parts in the order they are read (#614): what it is, its state and a warning,
        // the file and its facts, then what runs and what can be done. In the grid a card keeps
        // what it is, its size and hardware, and what can be done; the file's choice, the
        // languages, the terms and the notes are in its fold.
        return <Card as="li" key={family.key} data-model-download tabIndex={-1} role="group" aria-label={label}
            active={shownStatus === "in_use"} data-status={shownStatus} className={pressable ? cardPress.pressable : undefined}>
            <CardHeader>
                {/* The name and the state on one line, so every card's state is at the same place;
                    what speaks for or against the model under it. */}
                <div className={styles.card_head}>
                    <CardTitle>{label}</CardTitle>
                    <StatusBadge status={shownStatus} sources={sourcesOf(current)} />
                </div>
                {(recommendation || suggested.length > 0 || fits || warning) && <div className={styles.card_badges}>
                    {recommendation && <RecommendedBadge reason={recommendation.reason} />}
                    {suggested.length > 0 && <Badge tone="accent">{recommended}</Badge>}
                    {fits && <Badge tone="accent">{t("model_catalog.fits_memory")}</Badge>}
                    {warning && <WarningBadge />}
                </div>}
                {current.profile?.summary && <CardDescription>{t(`model_downloads.summary.${current.profile.summary}`)}</CardDescription>}
                {!grid && warning && <WarningNote warning={warning} />}
            </CardHeader>
            {grid && <ModelFacts entry={current} guidance={factsGuidance} part="key" className={styles.card_key} />}
            {grid
                ? <CatalogFacts layout="grid" summary={variantLabel(current) !== current.name
                    ? t("model_catalog.layout.facts_of", { file: variantLabel(current) }) : undefined}>
                    {warning && <WarningNote warning={warning} />}
                    {file}<ModelFacts entry={current} part="rest" />{manualChoice}{useHint}
                    {auditionNote}
                    {guidanceFold}
                </CatalogFacts>
                : <CardContent>{file}<ModelFacts entry={current} guidance={factsGuidance} />{manualChoice}</CardContent>}
            <CardFooter>
                {run}
                {!grid && useHint}
                {!grid && auditionNote}
                {!grid && guidanceFold}
            </CardFooter>
        </Card>;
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
                <button type="button" disabled={hardware.phase === 'probing'} onClick={() => send('/run/refresh_model_download_hardware', {})}>
                    {t('model_downloads.hardware_refresh')}</button>
                {hardware.phase === 'probing' && <span aria-busy="true">{t('model_downloads.hardware_probing')}</span>}
            </div>
        </>}
        {catalog && targets.map(target => {
            const families = catalogFamilies(matching.filter(entry => entry.target === target));
            const own = !!USER_MODEL_FILES[target];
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
                    {own && <UserModelCards target={target} expected={expected} blocked={blocked} busy={busy} layout={layout} audition={audition} />}
                </CatalogList>
                {own && <UserModelRegistration target={target} busy={busy} />}
            </CatalogSection>;
        })}
        {hasTTS && !shared && <Fold size="link" className={styles.more} summary={t('model_downloads.memory_boundary_summary')}>
            <p>{t('model_downloads.memory_boundary')}</p>
        </Fold>}
        {engines && targets.includes("japanese") && <EngineCatalog layout={layout} />}
        {/* Named by its title, without a description, as before the kit (D-23, D-43). */}
        {selected && <Dialog ref={dialog} open={!!selected} onOpenChange={close} aria-describedby={undefined}>
            <DialogHeader>
                <DialogTitle>{t("model_downloads.warning_title")}</DialogTitle>
                {/* One line per file: its name, license and size (decided on 2026-11-27, #1266). */}
                {[selected, ...(companion ? [companion] : [])].map(model =>
                    <p key={model.id}>{[model.name, model.license, fileSize(model.total_bytes)].filter(Boolean).join(" · ")}</p>)}
                {companion && <p>{t("model_downloads.with_vad")}</p>}
                {selectedRestrictions.map(kind => <RestrictionNote key={kind} kind={kind} license={selected.license} id={`${restrictionId}-${kind}`} />)}
                {selectedWarning && <WarningNote warning={selectedWarning} />}
                <p>{t(`model_downloads.notice_${selected.notice}`)}</p>
                {selected.target === "rvc" && <p>{t("model_downloads.rvc_requirements")}</p>}
                {selected.target === "vad" && <p>{t("model_downloads.vad_requirements")}</p>}
                {selected.target === "diarization" && <p>{t("model_downloads.diarization_requirements")}</p>}
                {/* Hugging Face, or GitHub's releases for a VOICEVOX voice pack (ADR-019). */}
                <p>{t(selected.target === "voicevox" ? "model_downloads.connection_notice_voicevox" : "model_downloads.connection_notice")}</p>
                {/* The rest is in the breakdown (#1266): who provides it, its pages, where it goes,
                    each file's exact size, and what the download does not do. */}
                <Fold size="link" summary={t("model_downloads.breakdown")}>
                    {[selected, ...(companion ? [{ ...companion, catalog_version: selected.catalog_version }] : [])].map(model => <div key={model.id}>
                        {companion && <p><strong>{model.name}</strong></p>}
                        {model.provider && <p>{t("model_downloads.provider", { provider: model.provider })}</p>}
                        <p>{t("model_downloads.source")}: <a href={model.source} onClick={event => openLink(event, model.source)} target="_blank" rel="noreferrer">{model.repo}</a></p>
                        <p>{t("model_downloads.license_links")}: {model.licenses.map((url, i) => <span key={url}> <a href={url} onClick={event => openLink(event, url)} target="_blank" rel="noreferrer">{linkLabel(model, url, i)}</a> </span>)}</p>
                        <p>{t("model_downloads.destination")}: <code style={{ overflowWrap: "anywhere" }}>{model.destination}</code></p>
                        <ul className={styles.dialog_files}>{model.artifacts.map(file => <li key={file.filename}>{file.filename} · {bytes(file.size, t)}</li>)}</ul>
                    </div>)}
                    <p>{t("model_downloads.no_start")}</p>
                </Fold>
                {linkError && <div role="alert"><p>{t("model_downloads.link_error")}</p><code style={{ overflowWrap: "anywhere" }}>{linkError}</code></div>}
            </DialogHeader>
            <label className={styles.checkLabel}><input type="checkbox" checked={consent} onChange={event => setConsent(event.target.checked)} />{t("model_downloads.consent")}</label>
            {/* One more checkbox per restriction, each ticked on its own (#411). */}
            {selectedRestrictions.filter(kind => RESTRICTION_KINDS.includes(kind)).map(kind => <label key={kind} className={styles.checkLabel}>
                <input type="checkbox" checked={acknowledged.includes(kind)} aria-describedby={`${restrictionId}-${kind}`}
                    onChange={event => acknowledge(kind, event.target.checked)} />
                {t(`model_downloads.restriction.${kind}.acknowledge`, { license: selected.license })}</label>)}
            <DialogFooter>
                <Button autoFocus onClick={close}>{t("model_downloads.back")}</Button>
                <Button tone="primary" disabled={!agreed || busy} onClick={() => {
                    if (!agreed || busy) return;
                    const before = state.jobs[selected.id]?.job_id ?? null, savedPaths = expected?.[selected.target];
                    send("/run/start_model_download", startRequest(selected, acknowledged)); onStart?.(selected.id);
                    if (askedReview.current) askedReview.current = "started";
                    // Applied once ready, and the VAD follows with the same consent (#1266).
                    const apply = appliesOnceReady(selected) ? savedPaths : undefined;
                    if (apply || companion) follow({ id: selected.id, before, target: selected.target, ...(apply && { apply }),
                        ...(companion && { companion: { id: companion.id, version: selected.catalog_version,
                            onPc: status(companion) === "downloaded", ...(expected?.vad && { expected: expected.vad }) } }) });
                    close();
                }}>{t("model_downloads.start")}</Button>
            </DialogFooter>
        </Dialog>}
        {error && <p role="alert">{resolveErrorText(t, error, "user_model")}</p>}
        {!catalog && <button type="button" onClick={() => send("/get/data/model_download_catalog")}>{t("voice.retry")}</button>}
    </section>;
};
