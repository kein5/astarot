import type { MouseEvent, ReactNode, RefObject } from "react";
import { useI18n } from "@useI18n";
import { resolveErrorText } from "../../../../../../logics/errors/errorText.ts";
import type { TranslateKeys as Translate } from "../../../../../../logics/errors/errorText.ts";
import { createLanguageNames } from "../../../../../../logics/common/languageNames";
import { archivedOn, canStart, RESTRICTIONS, restrictionsOf, restrictionValues } from "../../../../../../logics/voice/modelRestrictions";
import type { DownloadStatus } from "../../../../../../logics/voice/modelCatalog";
import type { ModelCatalogRow, ModelDownloadJob } from "../../../../../../logics/voice/useModelDownloads";
import type { CaptionSource } from "../../../../../../logics/transcription/realtimeCaptionState";
import * as styles from "./VoiceSettings.css.ts";
import * as cardPress from "./catalogLayout.css.ts";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { Fold } from "../_components/fold/Fold";
import { Hint } from "../_components/hint/Hint";
import { PathText } from "../_components/path_text/PathText.tsx";
import { CatalogFacts, CatalogState } from "./catalogLayout";
import type { CatalogLayout } from "./catalogLayout";
import { Button, Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle, Dialog, DialogFooter, DialogHeader, DialogTitle, Progress }
    from "astarot-segal";

// What the model catalogs' pages share (#1332): the model downloads' (ModelDownloads.tsx) and chat
// reading's (OcrModels.tsx). A card, its facts and the progress of its download are laid out the same
// on both, and so is the review that asks for the consent before a download; sizes and links are
// written one way. What a card offers is each page's own. The card and the review are functions
// that return their elements, as catalogHeading is, so they are drawn in the page that calls them.

const GiB = 1073741824, MiB = 1048576, KiB = 1024;
const isNumber = (value: unknown): value is number => typeof value === "number" && Number.isFinite(value);
// The catalogs compare their models in GiB. A file under 0.05 GiB (a voice activity or chat reading
// model) is in MiB, not "0.03 GiB", and one under 1 MiB (a dictionary) in KiB.
const unitOf = (value: number): [number, string, number] => value < MiB ? [KiB, "KiB", 1] : value < 0.05 * GiB ? [MiB, "MiB", 1] : [GiB, "GiB", 2];
export const gib = (value: number) => `${(value / GiB).toFixed(2)} GiB`;
// A part of a size in the unit of the whole (a download's progress), so the two read alike.
export const sizeOf = (value: number, whole: number) => {
    const [unit, name, digits] = unitOf(whole);
    return `${(value / unit).toFixed(digits)} ${name}`;
};
export const fileSize = (value: number) => sizeOf(value, value);
// The review keeps a file's exact byte count, with its size beside it.
export const exactSize = (t: Translate, value: number) =>
    `${t("model_downloads.exact_bytes", { bytes: Number(value).toLocaleString("en-US") })} (${fileSize(value)})`;

// Language codes as names in the UI language, joined the way that language lists things.
// A long list shows its first few and how many more there are.
export const useLanguageList = () => {
    const { t, i18n } = useI18n();
    const language = i18n?.language || "en";
    const names = createLanguageNames(language);
    let list: Intl.ListFormat | null;
    try { list = new Intl.ListFormat(language, { type: "conjunction" }); }
    catch { list = null; }
    return (codes: readonly string[], limit = Infinity) => {
        // A code is its own fallback, so every label is a string.
        const labels = codes.slice(0, limit).map(code => names.fromCode(code, code));
        const more = codes.length - labels.length;
        const text = list ? list.format(labels) : labels.join(", ");
        return more > 0 ? t("model_catalog.languages_more", { languages: text, count: more }) : text;
    };
};

// What a user compares before choosing (the catalog row's `profile`, docs/internals/model-downloads.md):
// languages, download size, hardware and whom it is suggested for. Rows outside speech.cpp
// (RVC, chat reading) have no profile and show their size and terms only.
// guidance: the measured memory and where it was checked, as the hardware term's hint (#614): the
// value says only how heavy the model is and how it runs (#1266, A-6).
// part: the whole table, or a grid card's two parts of it: "key", the size and the hardware (and a
// translation model's memory), on the card; "rest", the languages and the terms, in its fold.
type FactsPart = "all" | "key" | "rest";
export const ModelFacts = ({ entry, guidance, part = "all", className }: { entry: ModelCatalogRow; guidance?: readonly string[]; part?: FactsPart; className?: string }) => {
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
export const StatusBadge = ({ status, sources = [] }: { status: DownloadStatus; sources?: readonly CaptionSource[] }) => {
    const { t } = useI18n();
    const text = status === "in_use" && sources.length ? t(`model_catalog.status.in_use_${sources.length > 1 ? "both" : sources[0]}`) : t(`model_catalog.status.${status}`);
    return <CatalogState state={status}>{text}</CatalogState>;
};

const ACTIVE = ["queued", "downloading", "verifying", "cancelling"];
// What a download does, on its card: its phase and how much has come, its bar while it runs, and why
// it failed. `name` names another file's download on the card; the page adds what follows it. The
// parts are a list, so they sit among the page's own as its children.
// A verification of the files on the PC (#517) downloads nothing: its phases and its failure are
// said in its own words where a download's would not be true of it, and its bar is the bytes hashed.
export const jobProgress = (t: Translate, job: ModelDownloadJob, name?: string) => {
    const active = ACTIVE.includes(job.phase);
    const verification = job.action === "verify";
    const phase = `model_downloads.phase_${job.phase}`;
    return [
        <EnvReadout key="readout" tone={["ready", "verified"].includes(job.phase) ? "active" : job.phase === "failed" ? "failed" : "neutral"}
            progress={active && job.phase !== "cancelling" ? "working" : ["ready", "applied", "verified"].includes(job.phase) ? "done" : undefined}>
            <p>{name && `${name}: `}{t(verification ? [`model_downloads.verify.phase_${job.phase}`, phase] : phase)}{active && ` · ${sizeOf(job.received_bytes, job.total_bytes)} / ${sizeOf(job.total_bytes, job.total_bytes)}`}</p>
        </EnvReadout>,
        // The bar spans the card under its readout; the actions share one row below.
        active && <Progress key="progress" aria-label={t("model_downloads.progress")} value={job.received_bytes} max={job.total_bytes} />,
        job.error_code && <p key="error" role="alert">{resolveErrorText(t, job.error_code, "model_download",
            verification ? { first: ["model_downloads.verify.errors"] } : undefined)}</p>,
    ];
};

// One model's card (#614): what it is, its state and what speaks for or against it, its facts, then
// what runs and what can be done. In the grid a card keeps what it is, its size (and hardware), and
// what can be done; the rest of its facts and its notes are in its fold.
export interface ModelCardParts {
    // The card's model, by its key in the list, and the file whose facts it shows.
    id: string;
    name: string;
    entry: ModelCatalogRow;
    status: DownloadStatus;
    // The inputs that use a recognition model (#1308 ★1).
    sources?: readonly CaptionSource[];
    layout: CatalogLayout;
    // Its main action is pressed anywhere on it (#1254).
    pressable: boolean;
    // What speaks for or against the model, under its name.
    badges?: ReactNode;
    description?: ReactNode;
    // That it may be too heavy for the PC: under its name in the list, first in the grid's fold.
    warning?: ReactNode;
    // The hardware term's hint, on a reviewed page.
    guidance?: readonly string[];
    // What the grid's fold names, when the facts are of one of the model's files.
    factsSummary?: string;
    // The file's choice before the facts, and a note on it after them.
    before?: ReactNode;
    after?: ReactNode;
    // What runs and the actions, in the card's foot.
    run: ReactNode;
    // The notes that follow: under the actions in the list, last in the grid's fold.
    notes?: ReactNode;
}

export const modelCard = ({ id, name, entry, status, sources, layout, pressable, badges, description, warning, guidance, factsSummary, before, after, run, notes }: ModelCardParts) => {
    const grid = layout === "grid";
    return <Card as="li" key={id} data-model-download tabIndex={-1} role="group" aria-label={name}
        active={status === "in_use"} data-status={status} className={pressable ? cardPress.pressable : undefined}>
        <CardHeader>
            {/* The name and the state on one line, so every card's state is at the same place;
                what speaks for or against the model under it. */}
            <div className={styles.card_head}>
                <CardTitle>{name}</CardTitle>
                <StatusBadge status={status} sources={sources} />
            </div>
            {badges && <div className={styles.card_badges}>{badges}</div>}
            {description && <CardDescription>{description}</CardDescription>}
            {!grid && warning}
        </CardHeader>
        {grid && <ModelFacts entry={entry} guidance={guidance} part="key" className={styles.card_key} />}
        {grid
            ? <CatalogFacts layout="grid" summary={factsSummary}>
                {warning}
                {before}<ModelFacts entry={entry} part="rest" />{after}
                {notes}
            </CatalogFacts>
            : <CardContent>{before}<ModelFacts entry={entry} guidance={guidance} />{after}</CardContent>}
        <CardFooter>
            {run}
            {!grid && notes}
        </CardFooter>
    </Card>;
};

// What a model's license restricts (modelRestrictions.ts), said before the consent: marked
// like a warning, and naming the license, or for a VOICEVOX voice pack the characters whose terms
// restrict it (`names`). The checkbox under the consent acknowledges it.
const RESTRICTION_KINDS: readonly string[] = RESTRICTIONS;
const RestrictionNote = ({ kind, license, names, id }: { kind: string; license: string; names?: string; id: string }) => {
    const { t } = useI18n();
    const key = RESTRICTION_KINDS.includes(kind) ? kind : "other";
    // The title on its own line, so the two sentences need no joining rule per language; the
    // space between them is kept for the text a screen reader reads.
    return <p id={id} className={styles.restriction}>
        <span className={styles.warning_mark} aria-hidden="true" />
        <span className={styles.restriction_text}>
            <strong>{t(`model_downloads.restriction.${key}.title`)}</strong>{" "}
            <span>{t(`model_downloads.restriction.${key}.note`, names === undefined ? { license } : { license, names })}</span>
        </span>
    </p>;
};

const HUB = "https://huggingface.co/";
// The catalog lists a model's card first; a model of several repositories has a card in each
// (README.md), as chat reading's PP-OCRv6 has.
const isCard = (url: string, index: number) => index === 0 || (url.startsWith(HUB) && /\/README\.md$/i.test(url));
// A license link by what it is: a model card (numbered when the model has several), a file of the
// repository by its name (LICENSE-MIT, GEMMA_TERMS_OF_USE.md…), so the terms of one model can be told
// apart, or the license's own page by the license's name (numbered when it has several).
// The characters of a VOICEVOX voice pack's row (`voices`, ADR-019): their names and terms pages.
export const voicesOf = (entry: { voices?: unknown }): { name: string; terms?: string }[] => (Array.isArray(entry.voices) ? entry.voices : [])
    .filter((voice): voice is { name: string; terms?: unknown } => typeof voice === "object" && voice !== null && typeof voice.name === "string")
    .map(voice => ({ name: voice.name, terms: typeof voice.terms === "string" ? voice.terms : undefined }));
// A VOICEVOX voice pack's other links are its characters' own terms, named by the characters.
export const licenseLabel = (t: Translate, model: Pick<ModelCatalogRow, "license" | "licenses" | "voices">, url: string) => {
    const cards = model.licenses.filter((link, index) => isCard(link, index));
    if (isCard(url, model.licenses.indexOf(url))) return cards.length > 1 ? `${t("model_downloads.model_card")} (${cards.indexOf(url) + 1})` : t("model_downloads.model_card");
    const names = voicesOf(model).filter(voice => voice.terms === url).map(voice => voice.name);
    const date = archivedOn(url);
    if (names.length) return date ? t("model_catalog.voicevox_terms_archived", { names: names.join(", "), date }) : t("model_catalog.voicevox_terms", { names: names.join(", ") });
    if (url.startsWith(HUB)) return url.split("/").pop() || url;
    const pages = model.licenses.filter((link, index) => !isCard(link, index) && !link.startsWith(HUB));
    return pages.length > 1 ? `${model.license} (${pages.indexOf(url) + 1})` : model.license;
};
// A place the files come from: the model's own repository by its name, another by its path.
const sourceLabel = (model: Pick<ModelCatalogRow, "repo" | "source">, url: string) =>
    url === model.source ? model.repo : url.replace(HUB, "").replace(/\/tree\/.*/, "");

// The review of a download (the consent dialog): the files and what they are, what their license
// restricts, where they come from and go, then the consent, one more checkbox per restriction (#411),
// and Back and Start. Nothing in it starts a download: the page's onStart does, once the consent and
// every restriction are ticked (canStart).
export interface ModelReviewParts {
    t: Translate;
    dialog: RefObject<HTMLDialogElement | null>;
    onClose: () => void;
    // The model reviewed, and a file that comes with it under the same consent (a recognition
    // model's VAD, #1266).
    selected: ModelCatalogRow;
    companion?: ModelCatalogRow | null;
    // The page's own lines: after the files' (the companion's), before the notice (a warning that the
    // model may be too heavy), after the notice (what the use requires), and at the breakdown's end
    // (what the download does not do).
    withFiles?: ReactNode;
    warning?: ReactNode;
    requirements?: ReactNode;
    breakdownEnd?: ReactNode;
    consent: boolean;
    setConsent: (consent: boolean) => void;
    acknowledged: readonly string[];
    acknowledge: (kind: string, checked: boolean) => void;
    // The prefix of the restriction notes' ids, which their checkboxes point to.
    restrictionId: string;
    // The UI language, which lists the characters a restriction names.
    language?: string;
    linkError: string | null;
    openLink: (event: MouseEvent<HTMLAnchorElement>, url: string) => void;
    busy: boolean;
    onStart: () => void;
}

export const modelReview = ({ t, dialog, onClose, selected, companion, withFiles, warning, requirements, breakdownEnd, consent, setConsent,
    acknowledged, acknowledge, restrictionId, language, linkError, openLink, busy, onStart }: ModelReviewParts) => {
    const models = [selected, ...(companion ? [companion] : [])];
    const restrictions = restrictionsOf(selected);
    // The words of each restriction: the license, and the characters of a voice pack it names.
    const values = (kind: string) => restrictionValues(selected, kind, language);
    // The consent and every restriction ticked: only then may the review start.
    const agreed = canStart(selected, consent, acknowledged);
    const link = (url: string, label: string) => <a href={url} onClick={event => openLink(event, url)} target="_blank" rel="noreferrer">{label}</a>;
    // Named by its title, without a description, as before the kit (D-23, D-43).
    return <Dialog ref={dialog} open onOpenChange={onClose} aria-describedby={undefined}>
        <DialogHeader>
            <DialogTitle>{t("model_downloads.warning_title")}</DialogTitle>
            {/* One line per file: its name, license and size (decided on 2026-11-27, #1266). */}
            {models.map(model => <p key={model.id}>{[model.name, model.license, fileSize(model.total_bytes)].filter(Boolean).join(" · ")}</p>)}
            {withFiles}
            {restrictions.map(kind => <RestrictionNote key={kind} kind={kind} license={selected.license} names={values(kind).names}
                id={`${restrictionId}-${kind}`} />)}
            {warning}
            <p>{t(`model_downloads.notice_${selected.notice}`)}</p>
            {requirements}
            {/* Hugging Face, or GitHub's releases for a VOICEVOX voice pack (ADR-019). */}
            <p>{t(selected.target === "voicevox" ? "model_downloads.connection_notice_voicevox" : "model_downloads.connection_notice")}</p>
            {/* The rest is in the breakdown (#1266): who provides it, its pages, where it goes,
                and each file's exact size. */}
            <Fold size="link" summary={t("model_downloads.breakdown")}>
                {models.map(model => <div key={model.id}>
                    {companion && <p><strong>{model.name}</strong></p>}
                    {model.provider && <p>{t("model_downloads.provider", { provider: model.provider })}</p>}
                    <p>{t("model_downloads.source")}: {(model.sources ?? [model.source]).map(url => <span key={url}> {link(url, sourceLabel(model, url))} </span>)}</p>
                    <p>{t("model_downloads.license_links")}: {model.licenses.map(url => <span key={url}> {link(url, licenseLabel(t, model, url))} </span>)}</p>
                    {/* Where it goes is a path, which breaks only after a separator (#1535). */}
                    <p>{t("model_downloads.destination")}: <PathText path={model.destination} /></p>
                    <ul className={styles.dialog_files}>{model.artifacts.map(file => <li key={file.filename}>{file.filename} · {exactSize(t, file.size)}</li>)}</ul>
                </div>)}
                {breakdownEnd}
            </Fold>
            {linkError && <div role="alert"><p>{t("model_downloads.link_error")}</p><code style={{ overflowWrap: "anywhere" }}>{linkError}</code></div>}
        </DialogHeader>
        <label className={styles.checkLabel}><input type="checkbox" checked={consent} onChange={event => setConsent(event.target.checked)} />{t("model_downloads.consent")}</label>
        {/* One more checkbox per restriction, each ticked on its own (#411). */}
        {restrictions.filter(kind => RESTRICTION_KINDS.includes(kind)).map(kind => <label key={kind} className={styles.checkLabel}>
            <input type="checkbox" checked={acknowledged.includes(kind)} aria-describedby={`${restrictionId}-${kind}`}
                onChange={event => acknowledge(kind, event.target.checked)} />
            {t(`model_downloads.restriction.${kind}.acknowledge`, values(kind))}</label>)}
        <DialogFooter>
            <Button autoFocus onClick={onClose}>{t("model_downloads.back")}</Button>
            {/* Start is the dialog's main action: blue (#462). */}
            <Button tone="primary" disabled={!agreed || busy} onClick={() => {
                if (!agreed || busy) return;
                onStart();
            }}>{t("model_downloads.start")}</Button>
        </DialogFooter>
    </Dialog>;
};
