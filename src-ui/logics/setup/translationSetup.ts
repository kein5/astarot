// The local translation's model in the first-run setup (#936): reviewed, downloaded and applied
// in the setup itself, as the recognition models are (firstRunSetup.ts). As the recognition's
// section offers the model the setup recommends, this one offers the built-in default model (its
// license allows any use), and switches the selected model to it when another one is selected,
// as the recognition's section switches the server and the engine. Applying the download holds
// no path (the core finds verified downloads by catalog id) and marks the model downloaded;
// once the selected model is on the PC, the setup's need for it ends (setupNeeds.ts).
import { translationCatalogIds } from "../main/setupNeeds";
import { ctranslate2_weight_type_status } from "../ui_configs";
import { restrictionsOf } from "../voice/modelRestrictions";
import type { DownloadJob, SetupCatalog, SetupEntry } from "./firstRunSetup.ts";

const ACTIVE = ["queued", "downloading", "verifying", "cancelling"];

// The catalog's model of a translation model (CTRANSLATE2_WEIGHT_TYPE): the first of its files
// the catalog lists. null when the catalog has none or is not known yet.
export const translationEntry = (catalog: SetupCatalog, weightType: unknown): SetupEntry | null => {
    for (const id of translationCatalogIds(weightType)) {
        const entry = catalog?.models?.find(model => model.id === id && model.target === "translation");
        if (entry) return entry;
    }
    return null;
};

// The model the setup recommends: the built-in default (M2M100 418M), the one the list marks.
const [DEFAULT_WEIGHT] = ctranslate2_weight_type_status.filter(item => item.is_default);
export const DEFAULT_TRANSLATION_WEIGHT = DEFAULT_WEIGHT.id;
// The built-in models' names, by id.
const WEIGHT_NAMES: Readonly<Record<string, string>> = Object.fromEntries(ctranslate2_weight_type_status.map(item => [item.id, item.name]));

// The built-in translation model a catalog entry is a file of (its CTRANSLATE2_WEIGHT_TYPE), or
// null for an entry no built-in model has.
export const weightOfEntry = (id: string): string | null =>
    ctranslate2_weight_type_status.find(item => translationCatalogIds(item.id).includes(id))?.id ?? null;

// What the setup's section prepares while the selected model is not on the PC: the model the user
// chose in the setup (#955), the default one unless another is chosen. entry: the model to
// download (null when it is on the PC already and only the choice changes). switches: the selected
// model is another one, so the run selects the chosen one once it is on the PC. restrictions: what
// its license restricts, acknowledged on its own before anything starts (modelRestrictions.ts).
// license: the license's name as the catalog gives it ("" without one), which each restriction
// says, also when only the choice changes and there is no entry to read it from (#1648).
// null when the catalog has no such model or is not known yet: the setup then only points to the
// Translation settings.
interface OfferedModel {
    weight: string;
    name: string;
    license: string;
    restrictions: readonly string[];
}
// A model to download, then to select if another one is selected.
export interface DownloadOffer extends OfferedModel {
    entry: SetupEntry;
    switches: boolean;
}
// A model on the PC already, where only the choice changes.
export interface SwitchOffer extends OfferedModel {
    entry: null;
    switches: true;
}
export type TranslationOffer = DownloadOffer | SwitchOffer;
export const translationOffer = (catalog: SetupCatalog, selected: unknown, downloaded: readonly string[],
    chosen?: SetupEntry | null): TranslationOffer | null => {
    const weight = chosen ? weightOfEntry(chosen.id) : DEFAULT_TRANSLATION_WEIGHT;
    if (!weight) return null;
    const switches = selected !== weight;
    const entry = chosen ?? translationEntry(catalog, weight);
    const restrictions = restrictionsOf(entry ?? null);
    // weight is the default or one of the built-in models (weightOfEntry), so it has a name.
    const name = entry?.name ?? WEIGHT_NAMES[weight];
    const license = entry?.license ?? "";
    if (downloaded.includes(weight)) return switches ? { weight, name, license, entry: null, switches, restrictions } : null;
    return entry ? { weight, name, license, entry, switches, restrictions } : null;
};

// One run of the translation's preparation. started: the job id the state showed when the run
// asked for the download (null for none), so an older job's outcome is not this run's;
// undefined until it asks. applied: the job ids it asked to apply.
export interface TranslationRunView {
    job: DownloadJob | undefined;
    started: string | null | undefined;
    applied: readonly string[];
    // The setup no longer needs the model: the selected one is on the PC and the translation can use it.
    ready: boolean;
    // The offered model is on the PC.
    modelReady: boolean;
    // The run selects the offered model once it is on the PC, and has asked to.
    switches: boolean;
    switched: boolean;
}

export type TranslationAction =
    | { kind: "start" }
    | { kind: "apply"; jobId: string }
    | { kind: "switch" }
    | { kind: "wait" }
    | { kind: "failed"; code: string }
    | { kind: "done" };

// What the run does next. A download already finished (ready) is applied; one this run started
// that failed or was cancelled stops the run, and "やり直す" starts a new one. Once the offered
// model is on the PC, the run selects it (once) when another one is selected.
export const translationNext = ({ job, started, applied, ready, modelReady, switches, switched }: TranslationRunView): TranslationAction => {
    if (ready) return { kind: "done" };
    if (modelReady) return switches && !switched ? { kind: "switch" } : { kind: "wait" };
    if (job && ACTIVE.includes(job.phase)) return { kind: "wait" };
    if (job?.phase === "ready" && job.job_id) return applied.includes(job.job_id) ? { kind: "wait" } : { kind: "apply", jobId: job.job_id };
    const asked = started !== undefined;
    const ours = asked && !!job?.job_id && job.job_id !== started;
    if (ours && ["failed", "cancelled"].includes(job.phase)) {
        return { kind: "failed", code: job.error_code || (job.phase === "cancelled" ? "cancelled" : "download_failed") };
    }
    // Asked and not answered yet, or applied and waiting for the model to count as downloaded.
    if (asked) return { kind: "wait" };
    return { kind: "start" };
};

// What a run of the offer does next (translationNext), a download's start and apply with the model
// they are for. An offer of a model on the PC already has nothing to download: while the model is
// not seen on the PC, its run waits.
export type OfferAction =
    | { kind: "start"; entry: SetupEntry }
    | { kind: "apply"; entry: SetupEntry; jobId: string }
    | Exclude<TranslationAction, { kind: "start" } | { kind: "apply" }>;
export const offerNext = (offer: TranslationOffer, view: Omit<TranslationRunView, "switches">): OfferAction => {
    const action = translationNext({ ...view, switches: offer.switches });
    if (action.kind !== "start" && action.kind !== "apply") return action;
    return offer.entry ? { ...action, entry: offer.entry } : { kind: "wait" };
};
