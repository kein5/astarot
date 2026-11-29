import type { BackendChannelConstructor, BackendChild, BackendInvoke } from "./backendCommand.ts";
import type { SidecarSession, SidecarSessionStore } from "./sidecarSession.ts";

// The settings window's view of the core (#1325, #1352).
//
// The main window owns the core's run: it starts it, feeds it, says why it stopped and starts it
// again, handles every line it sends, asks again what a line calls for, keeps the polls and does
// what a refusal calls for. The settings window shows what the core holds and what its own requests
// met. When it opens it reads the core's snapshot (settings_view_open): every read the start-up
// sends, read now, at a generation. From then on the shell sends it, numbered by the same
// generations, each line that changed what the windows show (an answer or a notification with
// status 200) and each that answers its own requests (src-tauri/src/ui_state.rs), and says when a
// run starts and when it ends. A line not newer than the snapshot is in it already, and is passed
// over. The window writes its requests to the run the shell named last; the shell names them as
// the settings window's (origin "settings").

export type ViewMessage =
    | { kind: "line"; generation: number; line: string }
    | { kind: "run"; session: string }
    | { kind: "ready"; generation: number; ready: boolean };

export interface ViewSnapshot {
    generation: number;
    status?: { ready?: boolean };
    // Only once the core is ready.
    settings?: Record<string, unknown>;
}

export interface ViewOpened {
    session: string | null;
    snapshot: ViewSnapshot | null;
}

export interface SettingsViewHandlers {
    // The settings as the start-up sends them, read when the window opened.
    applyStart(settings: Record<string, unknown>): void;
    // One line the core sent.
    receive(message: unknown): void;
    // The run ended: what waits for its answers is let go, and the page says the engine is not
    // connected until the next run has started.
    stopped(): void;
}

export interface SettingsViewOptions {
    invoke: BackendInvoke;
    Channel: BackendChannelConstructor;
    // The window's session registry: what the requests are written to.
    store: SidecarSessionStore;
    handlers: () => SettingsViewHandlers;
}

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null;

// The run of `session` as the requests of this window see it: written with backend_write, never
// started or stopped from here.
const sessionOf = (invoke: BackendInvoke, session: string): SidecarSession => {
    const child: BackendChild = {
        pid: 0,
        // The core takes one request per call; the newline a line ends with is not sent.
        write: async (line: string) => {
            await invoke("backend_write", { session, line: String(line).replace(/\r?\n$/, "") });
            return true;
        },
        kill: async () => undefined,
    };
    return { phase: "running", initialized: true, child, timer: null, expectedExits: new Map(), retrying: false };
};

// Opens the view: reads the snapshot and takes the changes after it. Answers how to close it.
export const openSettingsView = async ({ invoke, Channel, store, handlers }: SettingsViewOptions): Promise<() => void> => {
    // The generation of the last change taken: the snapshot's, once it has been read.
    let taken: number | null = null;
    let closed = false;
    const early: ViewMessage[] = [];

    const join = (session: string) => {
        const run = sessionOf(invoke, session);
        store.backend_session = run;
        store.backend_subprocess = run.child;
    };
    const end = () => {
        if (store.backend_stopped === true) return;
        store.backend_subprocess = null;
        if (store.backend_session) store.backend_session = { ...store.backend_session, phase: "stopped", child: null };
        store.backend_stopped = true;
        handlers().stopped();
    };
    const take = (message: ViewMessage) => {
        if (message.kind === "run") {
            join(message.session);
            return;
        }
        if (taken !== null && message.generation <= taken) return;
        taken = message.generation;
        if (message.kind === "ready") {
            // The start-up's own line, just before, has made the page ready.
            if (!message.ready) end();
            return;
        }
        let line: unknown;
        try {
            line = JSON.parse(message.line);
        } catch (error) {
            console.error("A line of the core could not be read", error);
            return;
        }
        if (!isRecord(line)) return;
        // A new run's start-up: requests may be written to it again.
        if (line.endpoint === "/run/initialization_complete") store.backend_stopped = false;
        handlers().receive(line);
    };

    const updates = new Channel<ViewMessage>();
    let opened: ViewOpened | null = null;
    updates.onmessage = message => {
        if (closed) return;
        if (opened === null) early.push(message);
        else take(message);
    };
    store.backend_stopped = true;
    opened = await invoke<ViewOpened>("settings_view_open", { updates });
    if (closed) return () => {};
    if (opened.session) join(opened.session);
    const snapshot = opened.snapshot;
    if (snapshot) {
        taken = snapshot.generation;
        if (snapshot.status?.ready === true && isRecord(snapshot.settings)) {
            store.backend_stopped = false;
            handlers().applyStart(snapshot.settings);
        }
    }
    for (const message of early.splice(0)) take(message);
    return () => {
        closed = true;
    };
};
