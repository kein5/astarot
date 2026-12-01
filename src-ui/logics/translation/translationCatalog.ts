// The translation catalog (#413): what translates, in two groups. "engine" holds the models
// that run on an inference engine on this PC, "api" the APIs the app calls. Each group lists
// the entries the app ships ("builtin") and the entries the user added ("user"). Models placed
// in the translation-models folder are no longer listed (#597). The backend checks everything;
// this module only shapes the requests and refuses what cannot pass before it is sent.
import { cleanPath } from "../voice/modelCatalog.ts";
import { ctranslate2_weight_type_status, retired_weight_names } from "../ui_configs.ts";

export type CatalogOrigin = "builtin" | "user";
export type EntryStatus = "ok" | "missing" | "unsupported";

// An entry's runtime and protocol stay strings: an entry saved by an earlier version may name one
// this version does not run, which the core marks "unsupported".
export type EngineItem = {
    id: string;
    origin: CatalogOrigin;
    name: string;
    runtime: string;
    weight: string;
    available: boolean;
    in_use: boolean;
    non_commercial?: boolean;
    // The model's folder (`onnx`), or the GGUF file of a `llamacpp` entry.
    folder?: string;
    file?: string;
    languages?: string[];
    // `llamacpp`: the device (`auto`, `cpu` or a Vulkan device) and whether llama.cpp's server
    // is set up.
    device?: string;
    server_ready?: boolean;
    status?: EntryStatus;
};

export type ApiItem = {
    id: string;
    origin: CatalogOrigin;
    name: string;
    kind?: "cloud" | "local_server";
    available?: boolean;
    protocol?: string;
    url?: string;
    model?: string;
    // Whether the key store holds the entry's key.
    has_key?: boolean;
    // The key store did not take the key: the app holds it until it closes, and tries again.
    key_in_memory?: boolean;
    in_use?: boolean;
    status?: EntryStatus;
};

export type TranslationCatalog = {
    engine: EngineItem[];
    api: ApiItem[];
    // The names of the core's lists this PC offers (TRANSLATION_RUNTIMES, TRANSLATION_PROTOCOLS).
    runtimes: TranslationRuntime[];
    protocols: TranslationProtocol[];
    // The translation-models folder of earlier versions holds a folder: the translation page
    // points to the add form. Only whether; never which.
    retired_folder_used?: boolean;
    error_code?: string;
    warning?: string;
};

export const ENTRY_NAME_LIMIT = 80;
const URL_LIMIT = 2048;
const MODEL_LIMIT = 200;
const LANGUAGE_CODE = /^[A-Za-z0-9_-]{1,32}$/;

// The runtime of a translation LLM (TranslateGemma) on llama.cpp's server (ADR-015): one GGUF
// file instead of a folder, and the device to run it on.
export const LLAMACPP = "llamacpp";
// The devices the form offers; the backend also takes a Vulkan device by name (`Vulkan1`).
export const LLAMA_DEVICES = ["auto", "cpu"] as const;

// The names the core knows (RUNTIMES and PROTOCOLS in native/ops/src/downloads/translation_catalog.rs):
// the runtimes an engine entry runs on and the protocols an API entry speaks.
export const TRANSLATION_RUNTIMES = ["onnx", LLAMACPP] as const;
export type TranslationRuntime = (typeof TRANSLATION_RUNTIMES)[number];
export const TRANSLATION_PROTOCOLS = ["openai_compatible"] as const;
export type TranslationProtocol = (typeof TRANSLATION_PROTOCOLS)[number];

// runtime and protocol are one of the names the core lists (TranslationCatalog's runtimes and
// protocols), which the form starts with and offers.
export type EngineForm = { name: string; folder: string; runtime: TranslationRuntime; languages: string; device?: string };
export type ApiForm = { name: string; url: string; model: string; auth_key: string; protocol: TranslationProtocol };
type Checked<T> = { request: T } | { problem: string };

const checkName = (name: string): string | { problem: string } => {
    const clean = name.trim();
    if (!clean) return { problem: "name_missing" };
    if ([...clean].length > ENTRY_NAME_LIMIT) return { problem: "name_long" };
    return clean;
};

// "ja, en ja" → ["ja", "en"]: codes separated by commas or spaces, duplicates dropped.
export const languageCodes = (text: string): string[] | null => {
    const codes = [...new Set(text.split(/[\s,、]+/).filter(Boolean))];
    return codes.every(code => LANGUAGE_CODE.test(code)) ? codes : null;
};

type EngineRequest = { group: "engine"; name: string; runtime: TranslationRuntime; folder?: string; file?: string; languages: string[]; device?: string };

// The request for /run/register_translation_catalog_entry of an engine entry. A `llamacpp`
// entry names a .gguf file in `file` (not `folder`) and its device. The form keeps either path
// in its `folder` field.
export function engineRequest(form: EngineForm): Checked<EngineRequest> {
    const name = checkName(form.name);
    if (typeof name !== "string") return name;
    const runtime = form.runtime;
    const llamacpp = runtime === LLAMACPP;
    const folder = cleanPath(form.folder);
    if (!folder) return { problem: llamacpp ? "file_missing" : "folder_missing" };
    if (llamacpp && !/\.gguf$/i.test(folder)) return { problem: "file_missing" };
    const languages = languageCodes(form.languages);
    if (!languages) return { problem: "languages_invalid" };
    const request: EngineRequest = llamacpp
        ? { group: "engine", name, runtime, file: folder, languages, device: form.device || "auto" }
        : { group: "engine", name, runtime, folder, languages };
    return { request };
}

// The request for /run/register_translation_catalog_entry of an API entry. The key goes to
// the backend once, which keeps it in the secret store; it is never shown again.
export function apiRequest(form: ApiForm): Checked<{ group: "api"; name: string; protocol: TranslationProtocol; url: string; model: string; auth_key: string }> {
    const name = checkName(form.name);
    if (typeof name !== "string") return name;
    const url = form.url.trim();
    if (!url) return { problem: "url_missing" };
    if (url.length > URL_LIMIT || /\s/.test(url) || !/^https?:\/\//i.test(url)) return { problem: "url_invalid" };
    const model = form.model.trim();
    if ([...model].length > MODEL_LIMIT) return { problem: "model_long" };
    const auth_key = form.auth_key.trim();
    if (!auth_key) return { problem: "key_missing" };
    return { request: { group: "api", name, protocol: form.protocol, url, model, auth_key } };
}

// A user's local weight (`user:<id>`), as the settings name it.
export const isUsersWeight = (weight: string): boolean => weight.startsWith("user:");

// A built-in weight's name (#565): the download catalog's name of the model ("NLLB-200 distilled
// 600M · int8"), also for a weight the app no longer offers. Not a built-in weight: undefined.
export function builtinWeightName(weight: string): string | undefined {
    return ctranslate2_weight_type_status.find(item => item.id === weight)?.name ?? retired_weight_names[weight];
}

// The name to show for a local weight: an entry's own name, a built-in weight's name, else the weight.
export function weightLabel(weight: string, catalog: TranslationCatalog | null | undefined): string {
    const item = catalog?.engine?.find(entry => entry.weight === weight);
    if (item && item.origin !== "builtin") return item.name;
    return builtinWeightName(weight) ?? weight;
}

// Where the button of the note about the translation-models folder leads: the catalog's form
// that adds a model of one's own (revealSetting opens the folds around it and focuses it).
export const ENGINE_FORM_SETTING_ID = "translation_catalog_add_engine";

// What an entry's card says, in order: a problem first, then whether it is in use. An API
// entry whose key the store never took has no key once the app was closed ("no_key").
// A translation LLM whose file is fine but whose llama.cpp server is not set up yet is
// "no_server": the server is fetched apart.
export function entryState(item: EngineItem | ApiItem): "unsupported" | "missing" | "unavailable" | "no_server" | "no_key" | "in_use" | "ready" {
    if (item.status === "unsupported" || item.status === "missing") return item.status;
    if ("weight" in item && item.origin === "user" && !item.available) return item.runtime === LLAMACPP && item.server_ready === false ? "no_server" : "unavailable";
    if ("has_key" in item && item.origin === "user" && item.has_key === false && !item.key_in_memory) return "no_key";
    return item.in_use ? "in_use" : "ready";
}
