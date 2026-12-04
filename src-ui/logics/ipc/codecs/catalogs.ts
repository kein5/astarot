import type { TranscriptionCatalog } from "../../transcription/transcriptionCatalog.ts";
import type { TranslationCatalog } from "../../translation/translationCatalog.ts";
import { boolean, codec, listOf, object, oneOf, optional, string } from "./decode.ts";

// The translation and speech recognition catalogs (#413, #414): the entries the app ships and those
// the user added, as their pages draw them. An entry keeps the strings it was saved with (a runtime
// or protocol of an earlier version is marked "unsupported"), so only their kind is held here.

const origin = oneOf(["builtin", "user"], "an entry's origin");
const status = optional(oneOf(["ok", "missing", "unsupported"], "an entry's state"));
const languages = optional(listOf(string));

// A model that runs on this PC (translation_catalog_view in
// native/core/src/controller/translation_catalog.rs): a built-in weight, or a folder or GGUF file
// the user added.
const engineItem = object({
    id: string, origin, name: string, runtime: string, weight: string, available: boolean, in_use: boolean,
    folder: optional(string), file: optional(string), languages, device: optional(string), status,
});
// An API the app calls: a built-in engine, or a server the user added.
const apiItem = object({
    id: string, origin, name: string, kind: optional(oneOf(["cloud", "local_server"], "a kind of API")), available: optional(boolean),
    protocol: optional(string), url: optional(string), model: optional(string), status,
});

// /get/data/translation_catalog, and the answers to adding, using and removing an entry (with a
// warning when the model it names is not listed).
export const translationCatalog = codec<TranslationCatalog>(object({
    engine: listOf(engineItem), api: listOf(apiItem), runtimes: listOf(string), protocols: listOf(string),
    retired_folder_used: optional(boolean), error_code: optional(string), warning: optional(string),
}));

// /get/data/transcription_catalog (transcription_catalog_view in
// native/core/src/controller/transcription_catalog.rs), and the answers to its changes: the speech
// recognition APIs the user added.
const asrApiItem = object({
    id: string, origin: oneOf(["user"], "an entry the user added"), name: string, protocol: string, url: string, model: string,
    status: optional(oneOf(["ok", "unsupported"], "an entry's state")),
});
export const transcriptionCatalog = codec<TranscriptionCatalog>(object({
    api: listOf(asrApiItem), protocols: listOf(string), error_code: optional(string), warning: optional(string),
}));
