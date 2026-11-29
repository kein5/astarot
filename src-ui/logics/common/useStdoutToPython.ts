import { store } from "@store";
import { requestCommand, sendCommand } from "./ipcClient.ts";
import type { IpcReply, RequestOptions } from "./ipcClient.ts";
import type { BackendResponse } from "./pendingRequestRecovery.ts";
import { isAwaitedSettingsWrite } from "./settingsWriteResponses.ts";
import type { LanguageMutationRequest } from "../main/languageMutationCoordinator.ts";

// The way the callers that have not moved to ipcClient.ts send (#1327). It is kept until they have
// all moved: sendCommand for every endpoint, except the settings writes that answer with their own
// response (settingsWriteResponses.ts) and the requests that say who says their refusal
// (`write.errorPolicy`, #1328), which go through requestCommand and give that response.

// false when the request could not be sent. A settings write answers with its own response, or
// false when that never came.
export type StdoutResult = boolean | BackendResponse;

// What a write that waits for its answer says of itself.
export type WriteOptions = Pick<RequestOptions, "errorPolicy">;

export type AsyncStdoutToPython = (path: string, value?: unknown,
    languageRequest?: Partial<LanguageMutationRequest>, origin?: string, write?: WriteOptions) => Promise<StdoutResult>;

// The answer as these callers read it: the core's line, or false without one.
export const lineOf = (reply: IpcReply): BackendResponse | false =>
    reply.ok || reply.reason === "refused" ? { endpoint: reply.endpoint, status: reply.status, result: reply.result } : false;

// origin: "vr_panel" when the main window relays a request of the VR panel. The core then checks
// the path against its own list (native/core/src/dispatch.rs).
export const asyncStdoutToPython: AsyncStdoutToPython = async (path, value = undefined, languageRequest = undefined, origin = undefined, write = undefined) => {
    const options = { origin, language: languageRequest };
    // The VR panel hands every request to the main window, which reads the answer.
    if (!store.is_vr_panel && (write?.errorPolicy !== undefined || isAwaitedSettingsWrite(path)))
        return lineOf(await requestCommand(path, value, { ...options, ...write }));
    return sendCommand(path, value, options);
};

export const useStdoutToPython = (): { asyncStdoutToPython: AsyncStdoutToPython } => ({ asyncStdoutToPython });
