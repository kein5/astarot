// How the model catalog page groups and labels the download catalog (models/model_downloads).
// One card per model, each with its file types (quantizations); the backend's `profile`,
// `speech`, `kinds` and `state.downloaded` are read as they are, never computed again here.

// A file a model of one's own takes: its role and the suffix its path ends with.
export interface ModelKindFile {
    readonly role: string;
    readonly suffix: string;
}
// What the app does with the models of one target, as the core sends it with the catalog
// (`kinds`, native/model-catalog's KINDS, #1579). The UI declares no kind of its own.
export interface ModelKind {
    readonly id: string;
    // A voice of text to speech, read through the speech server of the same name.
    readonly speech: boolean;
    // The files a model of one's own takes, the model file first (required), then the RVC index
    // (optional); empty when the kind takes none.
    readonly user_files: readonly ModelKindFile[];
    // Its downloads hold no path in the settings: the core finds a verified download by its catalog
    // id, and the local translation marks its model downloaded when it is applied.
    readonly pathless: boolean;
}
export type ModelKinds = readonly ModelKind[];

const NO_KINDS: ModelKinds = Object.freeze([]);
// The kinds a catalog answer sends; none before the answer has come.
export const kindsOf = (catalog: { readonly kinds?: ModelKinds } | null | undefined): ModelKinds => catalog?.kinds ?? NO_KINDS;
export const modelKind = (kinds: ModelKinds, target: string): ModelKind | undefined => kinds.find(kind => kind.id === target);
// The voices of text to speech, in the core's order (the Japanese one first).
export const speechKinds = (kinds: ModelKinds): string[] => kinds.filter(kind => kind.speech).map(kind => kind.id);
export const isSpeechKind = (kinds: ModelKinds, target: string): boolean => !!modelKind(kinds, target)?.speech;
// The files a model of one's own takes for a target; none when it takes no model of one's own.
export const userModelFiles = (kinds: ModelKinds, target: string): readonly ModelKindFile[] => modelKind(kinds, target)?.user_files ?? [];

export type CatalogProfile = {
    // speech.cpp's name of the model, which `stronger` names: a voice's row has no `speech` to say
    // it. Missing from an older core's answer.
    name?: string;
    summary: string;
    languages: string[];
    recommended_for: string[];
    // The models measured more accurate than this one, the most accurate first (#517, `stronger` in
    // native/ops/data/speechcpp_asr.json), on the file the name fetches first: for a recognizer, on
    // the same test set in their pinned model cards; for a voice, in speech.cpp's own measurements
    // (decided on 2026-12-11 in PR #2135). Missing from an older core's answer.
    stronger?: readonly string[];
    // The languages for which this recognizer is recommended for the talk AI's proxy conversation,
    // which hears the people around the user through Listening's recognition (`talk_ai` in
    // native/ops/data/speechcpp_asr.json, decided on 2026-12-04 in PR #1800), on the file the name
    // fetches first. Missing from an older core's answer.
    talk_ai?: readonly string[];
    memory_bytes: number | null;
    memory_measured_on: string | null;
    tier: "light" | "medium" | "heavy" | null;
    cpu: string;
    gpu: string;
};
export type CatalogEntry = {
    id: string;
    target: string;
    name: string;
    total_bytes: number;
    profile?: CatalogProfile | null;
    // detects: whether the recognizer tells the language it hears, from speech.cpp's own languages
    // (#1242). The core sends both with every speech.cpp row (speech_model in native/ops).
    speech?: { name: string; label: string; type: string; default: boolean; languages: readonly string[]; detects: boolean } | null;
};
export type CatalogFamily<T extends CatalogEntry = CatalogEntry> = { key: string; rows: T[] };
export type DownloadJob = { phase: string; paths?: Record<string, string> };
// unreadable: on the PC, but a speech server could not use its file, which may be damaged or cut
// short (#517); getting it again is a download, reviewed as any other.
export type DownloadStatus = "working" | "ready" | "in_use" | "downloaded" | "not_downloaded" | "unreadable";

const ACTIVE = ["queued", "downloading", "verifying", "cancelling"];

// The model a row is a file of: speech.cpp's name for recognizers, the profile's summary key for
// the speech models pinned in catalog.py (one per name), the row itself otherwise (RVC).
export const familyKey = (entry: CatalogEntry): string => entry.speech?.name ?? entry.profile?.summary ?? entry.id;

// Catalog names are "<model> · <file type>".
export const familyLabel = (entry: CatalogEntry): string => entry.speech?.label ?? entry.name.split(" · ")[0];
export const variantLabel = (entry: CatalogEntry): string =>
    entry.speech?.type?.toUpperCase() ?? (entry.name.split(" · ").slice(1).join(" · ") || entry.name);

// The rows of one target as cards, in catalog order (the first row of a model is the file
// speech.cpp fetches for its name).
export function catalogFamilies<T extends CatalogEntry>(rows: T[]): CatalogFamily<T>[] {
    const families: CatalogFamily<T>[] = [];
    for (const row of rows) {
        const key = familyKey(row);
        const family = families.find(item => item.key === key);
        if (family) family.rows.push(row);
        else families.push({ key, rows: [row] });
    }
    return families;
}

// The file a card shows before the user picks one: the one in use, then the one that fits the
// free GPU memory, then the default (speech.cpp's own, or the one with a recommendation).
export function firstVariant<T extends CatalogEntry>(rows: T[], recommended: string | null | undefined, inUse: (entry: T) => boolean): T {
    return rows.find(inUse)
        ?? rows.find(entry => entry.id === recommended)
        ?? rows.find(entry => entry.speech?.default)
        ?? rows.find(entry => (entry.profile?.recommended_for?.length ?? 0) > 0)
        ?? rows[0];
}

type GuidedEntry = { target: string; guidance?: { reference_memory_bytes?: number | null; validation?: { state: string } | null } | null };

// Whether a card says where its model was checked (native/ops/src/downloads/guidance.rs). A model
// with a measured memory always does, beside the figure. Without one the record stands on its own
// when it says something: a check that passed (the voice changer's), or a speech model's check
// still to come. Other models without a figure (speech recognition, voice activity…) say nothing.
// The manual's table lists each speech output model (TTS) with its check (#566), so each card says
// it too, checked or not yet.
export const showsValidation = (kinds: ModelKinds, entry: GuidedEntry): boolean => {
    const guidance = entry.guidance;
    if (!guidance?.validation) return false;
    if (typeof guidance.reference_memory_bytes === "number") return true;
    return guidance.validation.state === "passed" || isSpeechKind(kinds, entry.target);
};

// A model the user registered under a name (models/model_downloads/user_models.py, #403).
// The backend checks the files; `status` is its answer, never computed again here.

export type UserModel = {
    id: string;
    target: string;
    name: string;
    paths: Record<string, string>;
    total_bytes: number;
    registered_at: string | null;
    status: "ok" | "missing" | "changed";
};
export type UserModelStatus = "in_use" | "registered" | "missing" | "changed";

export const USER_MODEL_NAME_LIMIT = 80;

// What a registered model's card says. "in_use" needs the saved path to be its file, as for
// a download; a file that is gone or was changed is shown so before anything else.
export function userModelStatus(model: UserModel, expected: { model?: string } | undefined): UserModelStatus {
    if (model.status === "missing" || model.status === "changed") return model.status;
    return expected?.model && model.paths.model === expected.model ? "in_use" : "registered";
}

// A path as typed or pasted: Windows' "Copy as path" wraps it in double quotes.
export const cleanPath = (value: string): string => {
    const text = value.trim();
    return text.length > 1 && text.startsWith('"') && text.endsWith('"') ? text.slice(1, -1).trim() : text;
};

// The request for /run/register_user_model, or the reason it cannot be sent yet. The files a target
// takes are its kind's (userModelFiles): the model file first (required), then the RVC index.
export function registrationRequest(kinds: ModelKinds, target: string, name: string, paths: Record<string, string>):
    { request: { target: string; name: string; paths: Record<string, string> } } | { problem: string } {
    const files = userModelFiles(kinds, target);
    if (!files.length) return { problem: "target" };
    const cleanName = name.trim();
    if (!cleanName) return { problem: "name_missing" };
    if ([...cleanName].length > USER_MODEL_NAME_LIMIT) return { problem: "name_long" };
    const chosen: Record<string, string> = {};
    for (const { role, suffix } of files) {
        const path = cleanPath(paths[role] ?? "");
        if (!path) {
            if (role === "model") return { problem: "model_missing" };
            continue;
        }
        if (!path.toLowerCase().endsWith(suffix)) return { problem: `${role}_kind` };
        chosen[role] = path;
    }
    return { request: { target, name: cleanName, paths: chosen } };
}

// Whether a card's model is ready to use, with nothing left to check or prepare (#947): set in
// the settings ("in_use"), or, for a target whose kind holds no path (the core finds a verified
// download by its catalog id, `apply_model_paths`), on the PC and usable (`usable`:
// the translation's model counts as downloaded in the core, which checks every file's SHA-256
// before it does; the card's "downloaded" checks only the sizes, so a damaged file still offers
// its check). A file on the PC that the settings do not point at (a recognition, speech or voice
// model) still needs its check and its path applied, and one not on the PC needs its download.
export const isPrepared = (kinds: ModelKinds, target: string, status: DownloadStatus, usable = false): boolean =>
    status === "in_use" || (status === "downloaded" && usable && !!modelKind(kinds, target)?.pathless);

// What the card says about one file. "in_use" needs the saved path (`expected.model`) to be the
// downloaded file: a file that is on disk but not set anywhere is only "downloaded". `unreadable`:
// the ids the core found a speech server cannot use (the download state's list, #517), until a
// download, a check or a verification verifies them again. It goes before a "ready" job: a download
// or a check that is ready takes the id off the list as it verifies the files, so a listed id is a
// newer failure. A verification that passed ("verified") leaves nothing to apply: the file reads as
// it would without it.
export function downloadStatus(entry: CatalogEntry, job: DownloadJob | undefined,
    downloaded: Record<string, Record<string, string>> | undefined, expected: { model?: string } | undefined,
    unreadable?: readonly string[]): DownloadStatus {
    if (job && ACTIVE.includes(job.phase)) return "working";
    if (unreadable?.includes(entry.id)) return "unreadable";
    if (job?.phase === "ready") return "ready";
    const paths = downloaded?.[entry.id] ?? (job?.phase === "applied" ? job.paths : undefined);
    if (paths?.model && expected?.model && paths.model === expected.model) return "in_use";
    if (paths || job?.phase === "applied") return "downloaded";
    return "not_downloaded";
}
