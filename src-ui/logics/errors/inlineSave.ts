import type { WriteOptions } from "../common/ipcClient.ts";
import { errorCodeOf, errorTextKeys } from "./errorText.ts";

// A write whose refusal its field says under it (#1111): the receive routes then raise no notice
// for that refusal as well (#1328). Only the field's own write is quiet; a refusal that comes
// otherwise on the same endpoint, such as a saved address the core repaired at start-up, has no
// request_id of this write and still raises its notice.
export const INLINE: WriteOptions = { errorPolicy: "inline" };

// The answer as these writes give it: the core's line, or false without one.
const statusOf = (response: unknown): number | undefined => {
    const status = typeof response === "object" && response !== null && "status" in response ? response.status : undefined;
    return typeof status === "number" ? status : undefined;
};
const resultOf = (response: unknown): unknown => typeof response === "object" && response !== null && "result" in response ? response.result : undefined;

// A form's save that says its own refusal under the form: `send` sends it with the options it is
// given (`given`, the form's, made inline), and `say` gets the keys of the words to say
// (errorTextKeys, "setting"), or null once it is saved. The answer comes back as it is.
export const saveInline = async <R>(send: (write: WriteOptions) => Promise<R> | R, say: (keys: string[] | null) => void,
    given: WriteOptions = {}): Promise<R> => {
    try {
        const response = await send({ ...given, ...INLINE });
        say(statusOf(response) === 200 ? null : errorTextKeys(errorCodeOf(resultOf(response)), "setting"));
        return response;
    } catch (error) {
        say(errorTextKeys(undefined, "setting"));
        throw error;
    }
};
