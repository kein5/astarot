import type { SettingDefinition } from "./initializationFields.ts";
import { TOGGLED_SWITCHES, toggleEndpoints } from "../catalog/index.ts";
import { isAnswer, isThisWindowsRequest } from "./inFlightRequests.ts";

// An atom value of the store: "pending" while a request it waits for is unanswered.
export interface PendingValue<T = unknown> {
    state: string;
    data: T;
}

// Recovery never invokes a success handler: pending atoms already retain the
// last confirmed data. Only a terminal failure or process exit releases them.
export const restorePendingValue = <V extends PendingValue>(value: V): V => value.state === "pending" ? { ...value, state: "ok" } : value;

// Which requests release which atom, and the GET that reads it again.
export interface PendingControlSpec {
    endpoints: readonly string[];
    read?: string;
}

// Releases the pending atom: (request, all, publish). Returns whether the atom changed or was published.
export type PendingRestore = (request?: unknown, all?: boolean, publish?: boolean) => boolean;

// The main switches the core turns, by their atoms (the catalog, #1580): either direction releases
// one, and no read is asked for it.
const switchControls: Readonly<Record<string, PendingControlSpec>> = Object.fromEntries(TOGGLED_SWITCHES.map(feature =>
    [feature.toggle.state, { endpoints: toggleEndpoints(feature.toggle) }]));

// By the atom's name: the main switches, then the controls of their own.
export const staticPendingControls: Readonly<Record<string, PendingControlSpec>> = {
    ...switchControls,
    MicThresholdCheckStatus: { endpoints: ["/set/enable/check_mic_threshold", "/set/disable/check_mic_threshold"] },
    SpeakerThresholdCheckStatus: { endpoints: ["/set/enable/check_speaker_threshold", "/set/disable/check_speaker_threshold"] },
    IsLMStudioConnected: { endpoints: ["/run/lmstudio_connection", "/get/data/connected_lmstudio"], read: "/get/data/connected_lmstudio" },
    IsOllamaConnected: { endpoints: ["/run/ollama_connection", "/get/data/connected_ollama"], read: "/get/data/connected_ollama" },
    Hotkeys: { endpoints: ["/get/data/hotkeys", "/set/data/hotkeys"], read: "/get/data/hotkeys" },
    SoftwareVersion: { endpoints: ["/get/data/version"] },
};

export function settingPendingControl(setting: SettingDefinition): PendingControlSpec {
    const name = setting.base_endpoint_name;
    // A weight list is only read: which weights are on the PC.
    if (setting.logics_template_id === "weight_download_status") {
        const read = `/get/data/selectable_${name}_type_dict`;
        return { endpoints: [read], read };
    }
    const read = `/get/data/${name}`;
    const endpoints = [read];
    if (setting.logics_template_id === "toggle_enable_disable") {
        endpoints.push(`/set/enable/${name}`, `/set/disable/${name}`);
    } else if (!["get_only", "get_list"].includes(setting.logics_template_id)) {
        endpoints.push(`/set/data/${name}`);
        if (setting.logics_template_id === "get_set_delete") endpoints.push(`/delete/data/${name}`);
    }
    return { endpoints, read };
}

// An atom with requests to release, or only something to do when the session stops.
type PendingControlRegistration = (Partial<PendingControlSpec> & { restore: PendingRestore; stop?: () => unknown }) | { stop: () => unknown };

export type RegisterPendingControl = {
    (registration: Partial<PendingControlSpec> & { restore: PendingRestore; stop?: () => unknown }): void;
    (registration: { stop: () => unknown }): void;
};

// A backend reply as the recovery reads it (docs/spec/ipc-protocol.md). request_id is the one the
// request carried, which the core repeats (#1327).
export interface BackendResponse {
    endpoint: string;
    status: number;
    result?: unknown;
    request_id?: unknown;
}

// A read the recovery sends to learn a held control's value again (sendRead in ipcClient.ts): the
// request_id its answer will repeat, by which alone that answer is known, and whether it was sent
// (false, or a rejection, when it was not). null: this window sends no read, as the settings window,
// for which the main window reads again (#1325).
export interface SentRead {
    requestId: string;
    sent: PromiseLike<unknown>;
}

export type ReadAgain = (endpoint: string) => SentRead | null;

// A line this window sent to an endpoint that holds a control (beginSend), under the request_id it
// carries on the wire when it has one. What the line's end does to the control depends on whether
// the line is still the control's newest: a write sent after it is newer, a read is not.
export interface HeldLine {
    readonly endpoint: string;
    readonly version: number;
    readonly requestId: string | undefined;
}

export interface PendingRequestRecovery {
    register: RegisterPendingControl;
    // Whether a control is held pending by a line to the endpoint: the line is then a request in
    // flight (inFlightRequests.ts), whatever its caller reads.
    holds(endpoint: string): boolean;
    // A line to the endpoint is about to be sent: the control it holds takes it, under its
    // request_id, as its newest line when it writes. Undefined when the endpoint holds no control.
    beginSend(endpoint: string, requestId?: string): HeldLine | undefined;
    // The line was not sent, or its write failed: its control goes back, unless a newer line was sent
    // since. `written`: the write started, so the line may have reached the core and its answer may
    // still come. Whether the control changed or was published.
    failSend(line: HeldLine, value: unknown, written: boolean): boolean;
    // A write got no answer within its wait: its control is read again, when it has a read and no
    // newer write was sent since. Whether a read was sent.
    unanswered(line: HeldLine, send: ReadAgain): boolean;
    // Every line from the core, before the receive routes take it: what it ends of the lines this
    // window sent, and of the reads sent again. Whether the routes go on with it: not with the answer
    // of a read sent again that a newer write has overtaken, or that a newer failure asks again.
    receive(response: BackendResponse, send: ReadAgain): boolean;
    stop(): void;
}

interface PendingControl {
    read: string | undefined;
    restore: PendingRestore;
    version: number;
    // A read a failure before the newest write asked for (a read held back for that write, or an older
    // write's 500): sent when that write ends without telling the value (its send fails, or it is
    // refused without a read).
    owed?: ReadAgain;
    // How the newest write that ended went: its version, and whether its end told the value (its
    // answer, or a read that follows it).
    ended?: { version: number; told: boolean };
}

interface PendingRead {
    control: PendingControl;
    // The endpoint read, and the read's request_id: only the answer that repeats it is the read's.
    read: string;
    requestId: string;
    version: number;
    again?: () => void;
}

// The failed answers that put a control back (docs/spec/ipc-protocol.md). 403: the core refused a
// request relayed for the VR panel.
const RELEASING_STATUSES: readonly number[] = [403, 404, 423, 500];

export function createPendingRequestRecovery(): PendingRequestRecovery {
    const controls = new Map<string, PendingControl>(), restorers = new Set<() => unknown>();
    // The reads sent again, by request_id: each until its answer comes or the session stops, so that a
    // late answer is still known as the read's, also of a read whose write failed after it started.
    // And the one under way for each read endpoint, until its answer, its failed send or the end of
    // its wait: a newer failure waits on it.
    const readsAgain = new Map<string, PendingRead>(), underWay = new Map<string, PendingRead>();
    // The read sent again last for each read endpoint: an older one's late answer does not overwrite
    // what a later one tells.
    const latest = new Map<string, PendingRead>();
    // The lines this window sent to the controls, by request_id: each until its answer comes, it could
    // not be sent or the session stops. A line whose wait ran out, or whose write failed after it
    // started, is kept, so its late answer is still known as its own.
    const lines = new Map<string, HeldLine>();
    const register: RegisterPendingControl = (registration: PendingControlRegistration) => {
        // Only a registration with restore has endpoints, so a control without it is never stored.
        if (!("restore" in registration)) { restorers.add(registration.stop); return; }
        // stop falls back to restore.
        const { endpoints = [], read, restore, stop = restore } = registration;
        restorers.add(stop);
        const control: PendingControl = { read, restore, version: 0 };
        for (const endpoint of endpoints) controls.set(endpoint, control);
    };
    const beginSend = (endpoint: string, requestId?: string) => {
        const control = controls.get(endpoint);
        if (!control) return undefined;
        if (endpoint !== control.read) control.version++;
        const line: HeldLine = { endpoint, version: control.version, requestId };
        if (requestId !== undefined) lines.set(requestId, line);
        return line;
    };
    // Whether the line is still its control's newest: no write was sent after it.
    const newest = (control: PendingControl, line: HeldLine) => control.version === line.version;
    const failSend = (line: HeldLine, value: unknown, written: boolean) => {
        // A line that never left this window gets no answer.
        if (!written && line.requestId !== undefined) lines.delete(line.requestId);
        const control = controls.get(line.endpoint);
        if (!control || !newest(control, line)) return false;
        const restored = control.restore(value, false, !line.endpoint.startsWith("/get/"));
        // A write that could not be sent told nothing of the value: a read it held back is sent now.
        if (line.endpoint !== control.read) {
            control.ended = { version: line.version, told: false };
            if (control.owed && control.read) resync(control, control.read, control.owed);
        }
        return restored;
    };
    // A read the control needs once its newest write has ended: sent now if that write ended without
    // telling the value, nothing more if it told it, and owed until it ends otherwise.
    const owe = (control: PendingControl, read: string, send: ReadAgain) => {
        const { ended } = control;
        if (ended?.version !== control.version) control.owed = send;
        else if (!ended.told) resync(control, read, send);
    };
    // The control's read, sent again after a failure. Its answer is known by its request_id alone:
    // another read of the same setting that answers first is not taken for it (#1327).
    const resync = (control: PendingControl, read: string, send: ReadAgain) => {
        // This read, or the one it waits on, reads what a read held back was owed.
        control.owed = undefined;
        const previous = underWay.get(read);
        if (previous) {
            // Sent once the read under way ends, unless a newer write was sent meanwhile: a read sent
            // after it could still give the value from before it (the core reads and writes a setting
            // under different locks). That write's own end then settles the control, and the read is
            // owed until it does.
            const version = control.version;
            previous.again = () => {
                if (control.version === version) resync(control, read, send);
                else owe(control, read, send);
            };
            return;
        }
        let asked: SentRead | null;
        try { asked = send(read); } catch { return; }
        // This window sends no read: what the main window reads comes as any line.
        if (asked === null) return;
        const reading: PendingRead = { control, read, requestId: asked.requestId, version: control.version };
        readsAgain.set(reading.requestId, reading);
        underWay.set(read, reading);
        latest.set(read, reading);
        // The read may still have reached the core, so its answer stays known; a newer failure
        // waiting on it reads now, and only now.
        const failed = () => {
            if (underWay.get(read) !== reading) return;
            underWay.delete(read);
            const { again } = reading;
            reading.again = undefined;
            again?.();
        };
        Promise.resolve(asked.sent).then(sent => { if (sent === false) failed(); }, failed);
    };
    // The value the write left is not known: the core is asked for it, and the read's answer releases
    // the control, as after a failure (500). Nothing is put back on a guess, and a read that got no
    // answer, or a control without a read (a main switch), stays held until an answer comes or the
    // session stops. A read sent again that got no answer is no longer under way: a newer failure
    // waiting on it reads now, and its late answer is still known as the read's.
    const unanswered = (line: HeldLine, send: ReadAgain) => {
        const reading = line.requestId === undefined ? undefined : readsAgain.get(line.requestId);
        if (reading && underWay.get(line.endpoint) === reading) {
            underWay.delete(line.endpoint);
            const { again } = reading;
            reading.again = undefined;
            again?.();
            return again !== undefined;
        }
        const control = controls.get(line.endpoint);
        if (!control?.read || line.endpoint === control.read || !newest(control, line)) return false;
        resync(control, control.read, send);
        return true;
    };
    // What the response answers of this window's lines to the controls: one of them, which ends with
    // it, or one answered already: a request_id of this window's that names no line any more comes
    // again (the transport may deliver a line twice). The core repeats the endpoint with the
    // request_id: a response that names another endpoint answers something else.
    const answered = ({ endpoint, status, request_id }: BackendResponse): HeldLine | "again" | undefined => {
        if (typeof request_id !== "string" || !isAnswer(status) || !controls.has(endpoint)) return undefined;
        const line = lines.get(request_id);
        if (!line) return isThisWindowsRequest(request_id) ? "again" : undefined;
        if (line.endpoint !== endpoint) return undefined;
        lines.delete(request_id);
        return line;
    };
    const receive = (response: BackendResponse, send: ReadAgain) => {
        const { endpoint, status, result, request_id } = response;
        const own = answered(response);
        // An answer this window took already, delivered again: nothing more comes of it, and it is not
        // taken for the other window's.
        if (own === "again") return false;
        const reading = typeof request_id === "string" && isAnswer(status) ? readsAgain.get(request_id) : undefined;
        if (reading?.read === endpoint) {
            readsAgain.delete(reading.requestId);
            if (underWay.get(endpoint) === reading) underWay.delete(endpoint);
            if (reading.again) { reading.again(); return false; }
            // A read sent again may be overtaken by a later write, also after its wait ran out, or by
            // a later read sent again. Do not clear that write's pending state or replace its value,
            // or the later read's, with the older read's result.
            if (latest.get(endpoint) !== reading || reading.version !== reading.control.version) return false;
        }
        const control = controls.get(endpoint);
        // A read of this window's that a newer write overtook: its answer is older than that write, and
        // neither settles its wait nor replaces its value.
        if (status === 200 && control && own && own.endpoint === control.read && !newest(control, own)) return false;
        // How the newest write ended: only its success tells the value. A refusal of any status does
        // not, and sends a read held back for it (a 500 reads the control again below in its place). A
        // read's answer tells nothing of a write: a read it held back stays owed.
        const newestWrite = control && own && own.endpoint !== control.read && newest(control, own) ? control : undefined;
        const told = status === 200;
        if (newestWrite) {
            newestWrite.ended = { version: newestWrite.version, told };
            if (told) newestWrite.owed = undefined;
        }
        const owedRead = newestWrite && !told && status !== 500 ? newestWrite.owed : undefined;
        // The refusal of a line this window sent puts its control back only while the line is the
        // control's newest: a write sent after it waits for its own answer. A refusal of a line this
        // window does not know (the other window's, or one without a request_id) is matched by its
        // endpoint.
        if (control && RELEASING_STATUSES.includes(status) && !(own && !newest(control, own))) {
            control.restore((result as { data?: unknown } | null | undefined)?.data, false, true);
            // Never retry a write, nor recursively retry a failed recovery GET.
            if (status === 500 && control.read && control.read !== endpoint) resync(control, control.read, send);
        }
        // An older write of this window's failed (500): it may have changed the core in part. The newer
        // write keeps its wait, and a read is owed until that write tells the value.
        else if (control?.read && own && status === 500 && own.endpoint !== control.read) owe(control, control.read, send);
        if (owedRead && control?.read) resync(control, control.read, owedRead);
        return true;
    };
    return { register, holds: endpoint => controls.has(endpoint), beginSend, failSend, unanswered, receive, stop: () => {
        readsAgain.clear();
        underWay.clear();
        latest.clear();
        lines.clear();
        for (const control of controls.values()) control.owed = undefined;
        restorers.forEach(restore => { restore(); });
    } };
}

export const pendingRequestRecovery = createPendingRequestRecovery();

// Both sync throws and rejected writes have the same failure path. This wrapper
// also covers encoding/VR relay failures, before a child.write promise exists.
export async function sendWithRecovery<T>(send: () => T | Promise<T>, failed: () => void): Promise<T | false> {
    try {
        const sent = await send();
        if (sent !== false) return sent;
    } catch (error) {
        console.error("Sidecar send failed", error);
    }
    failed();
    return false;
}
