import { lineOf, sendOrRequest } from "./ipcClient.ts";
import type { SentLine, WriteOptions } from "./ipcClient.ts";
import type { LanguageMutationRequest } from "../main/languageMutationCoordinator.ts";

// The way the callers that have not moved to ipcClient.ts send (#1327): sendCommand, or, for a
// request that says it waits for its answer (`write`, given as AWAIT_ANSWER or with an error
// policy, #1328), requestCommand, whose answer it gives (ipcClient.sendOrRequest). Which requests
// wait is said where they are sent; there is no list of them.

// false when the request could not be sent. A settings write answers with its own response, or
// false when that never came.
export type StdoutResult = SentLine;

export type { WriteOptions };
export { lineOf };

// A request whose caller reads its answer, and whose refusal the receive routes say as a notice.
export const AWAIT_ANSWER: WriteOptions = {};

export type AsyncStdoutToPython = (path: string, value?: unknown,
    languageRequest?: Partial<LanguageMutationRequest>, origin?: string, write?: WriteOptions) => Promise<StdoutResult>;

// origin: "vr_panel" when the main window relays a request of the VR panel. The core then checks
// the path against its own list (native/core/src/dispatch.rs).
export const asyncStdoutToPython: AsyncStdoutToPython = (path, value = undefined, languageRequest = undefined, origin = undefined, write = undefined) =>
    sendOrRequest(path, value, write, { origin, language: languageRequest });

export const useStdoutToPython = (): { asyncStdoutToPython: AsyncStdoutToPython } => ({ asyncStdoutToPython });
