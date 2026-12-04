import { useEffect, useId, useRef, useState } from "react";
import type { MouseEvent } from "react";
import { useI18n } from "@useI18n";
import { resolveErrorText } from "../../../../../../logics/errors/errorText.ts";
import { isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useModelDownloads } from "../../../../../../logics/voice/useModelDownloads";
import type { ModelCatalogRow, Sent } from "../../../../../../logics/voice/useModelDownloads";
import { startRequest } from "../../../../../../logics/voice/modelRestrictions";
import * as voiceStyles from "../advanced_settings/VoiceSettings.css.ts";
import * as styles from "./Ocr.css.ts";
import * as cardPress from "../advanced_settings/catalogLayout.css.ts";
import { CatalogLayoutSwitch, CatalogList, CatalogSection, useCatalogLayout } from "../advanced_settings/catalogLayout";
import { jobProgress, modelCard, modelReview } from "../advanced_settings/catalogCard";
import { useConsentDialog } from "../../../../../../logics/common/useConsentDialog";
import { Badge, Button } from "astarot-segal";

const activePhases: readonly unknown[] = ["queued", "downloading", "verifying", "cancelling"];

// The model whose terms the dialog shows, with the catalog it came from.
type ReviewedModel = ModelCatalogRow & { catalog_version: string };

type OcrModelsProps = {
    // The models the page needs, and those of them not installed yet.
    ids: readonly string[];
    missing: readonly string[];
    // Asks for the page's readiness again once one of them is ready.
    onChanged: () => unknown;
    title: string;
    desc?: string;
    note: string;
    settingId?: string;
    // The page has not heard yet which models the language needs: the part's bar is drawn with
    // that in its readout, so the page does not move when the answer comes (#912).
    checking?: boolean;
    // Chat reading cannot start without these (the language's models, not the optional detector):
    // the part starts open while one is missing, so the missing models are the first thing seen (#1230).
    required?: boolean;
    // Drawn in the chat reading fix (#1241, OcrSetupController): the models in a list under their
    // heading, without the part's fold or the layout buttons, as the speech recognition fix draws
    // its model (ModelDownloads' only).
    inFix?: boolean;
    // A download was started from a card, after its review: the model's id, and the answer of that
    // start, which names the job the core accepted (#1820).
    onStart?: (id: string, started: Promise<Sent>) => void;
};

// Chat reading downloads (PP-OCR for the current language, or the optional chatbox
// detector). The same review and consent as the other default models (catalogCard.tsx): source,
// terms, size and destination, then agree. Nothing needs applying afterwards: chat
// reading finds verified files by id.
// The models are a part of a catalog, drawn as the model catalogs' (catalogLayout.tsx): a bar with
// the part's name and readout, cards in the layout chosen for every catalog (the buttons at the top
// of the part), each with its name and state, its size, its details and its download, laid out as
// the model downloads' cards are (catalogCard.tsx). The part starts closed as the catalogs' parts
// do; its readout says how many are on the PC, and the chat reading guide opens it on its way to a
// model's download (focusOcrModels).
export const OcrModels = ({ ids, missing, onChanged, title, desc, note, settingId, checking = false, required = false, inFix = false, onStart }: OcrModelsProps) => {
    const { t } = useI18n();
    const { catalog: downloadCatalog, state, error, pending, send } = useModelDownloads();
    const catalog = downloadCatalog;
    const [selected, setSelected] = useState<ReviewedModel | null>(null), [consent, setConsent] = useState(false);
    // The restrictions of the selected model the user ticked, apart from the consent (none of chat
    // reading's models has one today).
    const [acknowledged, setAcknowledged] = useState<string[]>([]);
    const restrictionId = useId();
    const [linkError, setLinkError] = useState<string | null>(null);
    const section = useRef<HTMLElement>(null);
    const { dialog, close: closeDialog } = useConsentDialog(!!selected, section);
    const hasCatalog = !!catalog;

    useEffect(() => {
        if (!hasCatalog) void send("/get/data/model_download_catalog");
        void send("/get/data/model_download_state");
    }, [hasCatalog, send]);

    const entries = (catalog?.models ?? []).filter(entry => entry.target === "ocr" && ids.includes(entry.id));
    const readyIds = entries.filter(entry => state.jobs[entry.id]?.phase === "ready").map(entry => entry.id).join(",");
    useEffect(() => { if (readyIds) onChanged(); }, [readyIds, onChanged]);

    const busy = !!pending || Object.values(state.jobs).some(job => activePhases.includes(job.phase));
    const close = () => { closeDialog(); setSelected(null); setConsent(false); setAcknowledged([]); setLinkError(null); };
    const acknowledge = (kind: string, checked: boolean) => setAcknowledged(previous => checked ? [...previous.filter(k => k !== kind), kind] : previous.filter(k => k !== kind));
    const failure = (code: unknown) => resolveErrorText(t, typeof code === "string" ? code : undefined, "model_download");
    const openLink = async (event: MouseEvent<HTMLAnchorElement>, url: string) => {
        if (!isTauri()) return;
        event.preventDefault();
        try { await openUrl(url); setLinkError(null); }
        catch { setLinkError(url); }
    };

    const chosenLayout = useCatalogLayout();
    const layout = inFix ? "list" : chosenLayout;
    const installedOf = (entry: ModelCatalogRow) => !missing.includes(entry.id) || state.jobs[entry.id]?.phase === "ready";
    const obtained = entries.filter(installedOf).length;
    return <section ref={section} tabIndex={-1} className={`${voiceStyles.container} ${styles.models}`} aria-label={title} data-setting-id={settingId}>
        <CatalogSection level={3} title={title} help={desc ? [desc] : []} fold={!inFix} needed={required && !checking && missing.length > 0}
            readout={checking ? t("config_page.ocr.readiness.checking") : t("model_catalog.group_readout", { count: entries.length, obtained })}>
            {!inFix && <div className={styles.layout}><CatalogLayoutSwitch /></div>}
            {!catalog && <p aria-busy="true">{t("model_downloads.loading")}</p>}
            <CatalogList layout={layout}>
                {entries.map(entry => {
                    const job = state.jobs[entry.id], active = activePhases.includes(job?.phase);
                    const installed = installedOf(entry);
                    const status = active ? "working" : installed ? "downloaded" : "not_downloaded";
                    // A model not on the PC is pressed anywhere on its card to review its download,
                    // as in the other catalogs (#1254). Nothing here is switched: what reading needs
                    // is used once it is on the PC.
                    const pressable = status === "not_downloaded";
                    // The card's parts in the order they are read (#614), as a model catalog's card:
                    // what it is and its state, why the page lists it (needed for the reading language,
                    // or optional), its size and terms, then what runs and the download.
                    return modelCard({ id: entry.id, name: entry.name, entry, status, layout, pressable, badges: <Badge>{note}</Badge>,
                        run: <>
                            {job && (active || job.phase === "failed") && jobProgress(t, job)}
                            {/* Opening a review is not the download itself: the same plain button as everywhere (#474). */}
                            <div className={voiceStyles.actions}>
                                {active && job && <Button disabled={!!pending || job.phase === "cancelling"}
                                    onClick={() => send("/run/cancel_model_download", { id: entry.id, job_id: job.job_id })}>{t("model_downloads.cancel")}</Button>}
                                {!installed && !active && catalog && <Button disabled={busy} className={pressable ? cardPress.press : undefined}
                                    aria-label={t("model_catalog.review_named", { name: entry.name })}
                                    onClick={() => { setConsent(false); setAcknowledged([]); setSelected({ ...entry, catalog_version: catalog.catalog_version }); }}>
                                    {t("model_downloads.review")}</Button>}
                            </div>
                        </> });
                })}
            </CatalogList>
        </CatalogSection>
        {/* The review, as the model downloads' (catalogCard.tsx). */}
        {selected && modelReview({ t, dialog, onClose: close, selected, consent, setConsent, acknowledged, acknowledge, restrictionId,
            linkError, openLink, busy, onStart: () => {
                // A start that failed to be sent at all made no job.
                const started = send("/run/start_model_download", startRequest(selected, acknowledged))
                    .catch((error: unknown) => { console.error(error); return null; });
                onStart?.(selected.id, started);
                close();
            } })}
        {error && <p role="alert">{failure(error)}</p>}
    </section>;
};
