import { requestCommand } from "../common/ipcClient.ts";
import type { IpcReply } from "../common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import { sameSnapshot } from "../common/polledState.ts";
import type { ObservedSnapshot } from "../common/polledState.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import type { CatalogEntry, ModelKinds, UserModel } from "./modelCatalog.ts";
import type { HardwareState, ModelGuidance, ModelValidation } from "./modelHardwareAdvice.ts";

// The model download replies of the core (docs/internals/model-downloads.md), as far as this
// hook reads them. They are checked in this shape where they come in (logics/ipc/codecs, #1334);
// the pages read the other fields.

// A model's measured guidance as the catalog sends it: always with its validation
// (native/ops/src/downloads/guidance.rs).
export interface ModelCatalogGuidance extends ModelGuidance {
    readonly validation: ModelValidation;
}

// The speech.cpp model a catalog row is a file of, with the languages it reads.
export interface CatalogSpeech extends NonNullable<CatalogEntry["speech"]> {
    readonly languages: readonly string[];
}

// One downloadable file of a model in the catalog (native/ops/src/downloads/catalog.rs), as the
// catalog page reads it.
export interface ModelCatalogRow extends CatalogEntry {
    readonly speech?: CatalogSpeech | null;
    readonly provider: string;
    readonly license: string;
    readonly licenses: readonly string[];
    readonly source: string;
    // Every place the files can be fetched from, the first being source.
    readonly sources?: readonly string[];
    readonly repo: string;
    readonly destination: string;
    readonly notice: string;
    readonly artifacts: readonly { readonly filename: string; readonly size: number }[];
    readonly guidance?: ModelCatalogGuidance | null;
    readonly restrictions?: unknown;
    // A VOICEVOX voice pack's characters (ADR-019): name, credit, terms page, restrictions, styles.
    readonly voices?: unknown;
}

// /get/data/model_download_catalog. kinds: what the app does with the models of each target, as the
// core declares it (#1579).
export interface ModelDownloadCatalog {
    readonly catalog_version: string;
    readonly models: readonly ModelCatalogRow[];
    readonly kinds: ModelKinds;
    readonly [key: string]: unknown;
}

// One download (native/ops/src/downloads/manager.rs): phase is "queued", "downloading",
// "verifying", "cancelling", "ready", "failed" and so on. paths: where an applied download put its files.
// action: what the job does, "download", "check" (the files on the PC before they are applied,
// #1263) or "verify" (the files on the PC alone, on the user's press, ending "verified", #517).
// The fields the first-run setup reads too (DownloadJob in setup/firstRunSetup.ts).
export interface ModelDownloadJob {
    readonly job_id: string;
    readonly action?: string;
    readonly phase: string;
    readonly error_code?: string | null;
    readonly received_bytes: number;
    readonly total_bytes: number;
    readonly paths?: Readonly<Record<string, string>>;
    readonly [key: string]: unknown;
}

// /get/data/model_download_state, polled. downloaded: the files of each model on disk, by role.
// unreadable: the models on the PC a speech server could not use in this run (#517).
export interface ModelDownloadState extends ObservedSnapshot {
    readonly jobs: Readonly<Record<string, ModelDownloadJob>>;
    readonly downloaded?: Readonly<Record<string, Readonly<Record<string, string>>>>;
    readonly unreadable?: readonly string[];
    readonly [key: string]: unknown;
}

// /get/data/model_download_hardware: phase is "unknown" until asked, then "probing", and so on.
export type ModelDownloadHardware = ObservedSnapshot & HardwareState;

// The models the user registered under a name (#403), as the backend sends them.
export interface UserModels {
    readonly models: readonly UserModel[];
    readonly [key: string]: unknown;
}

// What a page sends with a request, as far as it is read here: the model and its download.
export interface ModelDownloadRequestData {
    readonly id?: unknown;
    readonly job_id?: unknown;
    readonly [key: string]: unknown;
}

// A command waiting for its answer.
export interface PendingModelRequest {
    readonly endpoint: string;
    readonly id: unknown;
    readonly job_id: unknown;
}

// The phases of a download under way, which the state is asked for while one lasts. The catalogs'
// pages and the download workflow read the same (#1332).
export const ACTIVE_DOWNLOAD_PHASES: readonly string[] = ["queued", "downloading", "verifying", "cancelling"];
export const isActiveDownload = (job: Pick<ModelDownloadJob, "phase"> | null | undefined) =>
    ACTIVE_DOWNLOAD_PHASES.some(phase => phase === job?.phase);
const isActive = isActiveDownload;

export const modelDownloads = createDomainStore<{
    catalog: ModelDownloadCatalog | null; state: ModelDownloadState; error: string | null; pending: PendingModelRequest[] | null;
    hardware: ModelDownloadHardware; userModels: UserModels | null;
}, "state" | "hardware">("modelDownloads", {
    catalog: null, state: { observation_id: "0", jobs: {} }, error: null, pending: null,
    hardware: { phase: "unknown", devices: [], observation_id: "0" },
    // The models the user registered under a name (#403): {models: [...]} as the backend sends it,
    // null until the first answer.
    userModels: null,
}, { observed: ["state", "hardware"] });

const hasDevices = (value: ModelDownloadHardware | null | undefined): value is ModelDownloadHardware => Array.isArray(value?.devices);
const hasModels = (value: UserModels | null | undefined): value is UserModels => Array.isArray(value?.models);

const updateCatalog = (value: ModelDownloadCatalog | null) => modelDownloads.set("catalog", value);
const updateHardware = (value: ModelDownloadHardware | null | undefined) => {
    if (!hasDevices(value) || !modelDownloads.accept("hardware", value)) return;
    modelDownloads.set("hardware", previous => sameSnapshot(previous, value) ? previous : value);
};
const updateState = (value: ModelDownloadState | null | undefined) => {
    if (!value?.jobs || !modelDownloads.accept("state", value)) return false;
    modelDownloads.set("state", previous => sameSnapshot(previous, value) ? previous : value);
    return true;
};
const settle = (endpoint: string) => {
    modelDownloads.set("pending", previous => {
        if (!previous?.some(request => request.endpoint === endpoint)) return previous;
        const remaining = previous?.filter(request => request.endpoint !== endpoint);
        return remaining?.length ? remaining : null;
    });
};
const acknowledge = (value: ModelDownloadState | null | undefined, endpoint: string) => {
    // A poll can overtake the command response; it must not roll back state.
    updateState(value);
    settle(endpoint);
    modelDownloads.set("error", previous => previous === "request_unconfirmed" ? null : previous);
};
const updateUserModels = (value: UserModels | null | undefined) => {
    if (hasModels(value)) modelDownloads.set("userModels", value);
};
// The answer to a registration, a removal or a switch: the list as it is now.
const acknowledgeUserModels = (value: UserModels | null | undefined, endpoint: string) => {
    updateUserModels(value);
    settle(endpoint);
    modelDownloads.set("error", previous => previous === "request_unconfirmed" ? null : previous);
};
export const updateError = (value: string | null, endpoint = "") => {
    modelDownloads.set("error", value); settle(endpoint);
    if (value && endpoint.includes("model_download_hardware"))
        modelDownloads.set("hardware", previous => ({ ...previous, phase: "failed", error_code: value }));
};
// No reply in time (#431): say so, and release every command, Apply included (#563), so the
// buttons work again; the state poll shows what each one did. An Apply may still be
// verifying then: a start or another Apply sent meanwhile is refused by the core
// (download_busy), and its Cancel is still allowed.
// How long a command waits for its reply before that: the request's clock in the tracker counts it
// from the command's own send (ipcClient.ts, RequestOptions.late, #1327), and the request still
// takes its reply after it.
const COMMAND_REPLY_WAIT_MS = 10000;
const expireUnconfirmed = () => {
    modelDownloads.set("error", "request_unconfirmed");
    modelDownloads.set("pending", null);
};
const backendStopped = () => {
    updateError("backend_unavailable");
    modelDownloads.set("pending", null);
    modelDownloads.set("state", value => ({ ...value, jobs: Object.fromEntries(Object.entries(value.jobs).map(([id, job]) =>
        [id, isActive(job) ? { ...job, phase: "failed", error_code: "backend_unavailable" } : job])) }));
    modelDownloads.set("hardware", value => value.phase === "probing" ? { ...value, phase: "failed", error_code: "backend_unavailable" } : value);
};
const reset = () => modelDownloads.reset();
const STATE = "/get/data/model_download_state", HARDWARE = "/get/data/model_download_hardware", USER_MODELS = "/get/data/user_models";
// What a command reads again when the core failed it (500): it may have been done in part.
const READ_AFTER_FAILURE: Readonly<Record<string, string>> = {
    "/run/start_model_download": STATE, "/run/check_model_download": STATE, "/run/verify_model_download": STATE, "/run/cancel_model_download": STATE,
    "/run/apply_model_download": STATE, "/run/refresh_model_download_hardware": HARDWARE,
    "/run/register_user_model": USER_MODELS, "/run/remove_user_model": USER_MODELS, "/run/apply_user_model": USER_MODELS,
};
// What became of a request (#517): the core's answer as requestCommand gives it, or null when it was
// not sent because another command waits for its answer. A caller that goes on once its request
// is done reads it: the answer to a start or a check names the job the core accepted
// (transcription/recognitionFix.ts acceptedJob), and an apply that was not sent is sent again.
export type Sent = IpcReply | null;

// The pages say a refusal of any of these requests, the reads too (errors/featureRefusal.ts).
export const send = async (endpoint: string, data?: ModelDownloadRequestData): Promise<Sent> => {
    const isHardware = endpoint.includes("model_download_hardware");
    let request: PendingModelRequest | undefined;
    if (endpoint.startsWith("/run/") && !isHardware) {
        const pending = modelDownloads.get("pending");
        // Every /run/ command but the hardware probe names its model (data.id).
        if (pending && !(endpoint === "/run/cancel_model_download" && pending.every(item =>
            item.endpoint === "/run/apply_model_download" && item.id === data?.id && item.job_id === data?.job_id))) return null;
        request = { endpoint, id: data?.id, job_id: data?.job_id };
        modelDownloads.set("error", null); modelDownloads.set("pending", [...(pending ?? []), request]);
    }
    if (isHardware && endpoint.startsWith("/run/")) modelDownloads.set("hardware", { ...modelDownloads.get("hardware"), phase: "probing" });
    // A command still waiting for its reply then lets go of every command (expireUnconfirmed).
    const command = request;
    const reply = await requestCommand(endpoint, data, command ? { ...SAYS_REFUSAL, late: { afterMs: COMMAND_REPLY_WAIT_MS,
        run: () => { if (modelDownloads.get("pending")?.includes(command)) expireUnconfirmed(); } } } : SAYS_REFUSAL);
    const refusal = refusalOf(reply);
    if (refusal) {
        updateError(refusal.code || "download_failed", endpoint);
        const read = refusal.status === 500 ? READ_AFTER_FAILURE[endpoint] : undefined;
        if (read) void send(read);
    } else if (!wasSent(reply)) {
        if (isHardware) modelDownloads.set("hardware", { ...modelDownloads.get("hardware"), phase: "failed", error_code: "backend_unavailable" });
        else if (!request || modelDownloads.get("pending")?.includes(request)) updateError("backend_unavailable", endpoint);
    }
    return reply;
};
const ensureHardware = () => {
    if (modelDownloads.get("hardware").phase === "unknown") void send("/run/refresh_model_download_hardware", {});
};
// The core has started: the catalog, the downloads and the user's models are asked for again.
const ready = () => {
    reset();
    void send("/get/data/model_download_catalog");
    void send(STATE);
    void send(USER_MODELS);
};

modelDownloads.receive({
    "/get/data/model_download_catalog": updateCatalog,
    "/get/data/model_download_hardware": updateHardware,
    "/run/refresh_model_download_hardware": updateHardware,
    "/get/data/model_download_state": updateState,
    "/run/start_model_download": acknowledge,
    // A model already on the PC, checked instead of downloaded (#1263).
    "/run/check_model_download": acknowledge,
    // Its files verified on the user's press, with nothing applied after (#517).
    "/run/verify_model_download": acknowledge,
    "/run/cancel_model_download": acknowledge,
    "/run/apply_model_download": acknowledge,
    // Models the user registers under a name (#403).
    "/get/data/user_models": updateUserModels,
    "/run/register_user_model": acknowledgeUserModels,
    "/run/remove_user_model": acknowledgeUserModels,
    "/run/apply_user_model": acknowledgeUserModels,
});
modelDownloads.lifecycle({ backendStopped, backendReady: ready });
// The hardware while it is probed, and the downloads while one is asked for or under way. The
// commands' answers are given up after 10 s without one by their own requests (send).
modelDownloads.poll({ every: 500, fields: ["hardware"], busy: () => modelDownloads.get("hardware").phase === "probing",
    ask: () => send(HARDWARE) });
modelDownloads.poll({ every: 750, fields: ["pending", "state"], ask: () => send(STATE),
    busy: () => !!modelDownloads.get("pending") || Object.values(modelDownloads.get("state").jobs).some(isActive) });

// The kinds of model the core sent with the catalog, for a page that reads no more of it; none until
// the catalog's answer has come (kindsOf in modelCatalog.ts, for a page that has the catalog).
const NO_KINDS: ModelKinds = Object.freeze([]);
export const useModelKinds = (): ModelKinds => modelDownloads.useValue("catalog")?.kinds ?? NO_KINDS;

export const useModelDownloads = () => ({
    catalog: modelDownloads.useValue("catalog"), state: modelDownloads.useValue("state"), hardware: modelDownloads.useValue("hardware"),
    error: modelDownloads.useValue("error"), pending: modelDownloads.useValue("pending"), userModels: modelDownloads.useValue("userModels"),
    send, ensureHardware, updateHardware, updateCatalog, updateState, acknowledge, updateUserModels, acknowledgeUserModels, updateError,
    expireUnconfirmed, reset, backendStopped,
});
