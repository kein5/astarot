import { useEffect, useLayoutEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";
import type { Event, UnlistenFn } from "@tauri-apps/api/event";

// Every window's listeners to the app go through here (#1337). Tauri answers a subscription later,
// with the function that ends it, so each window used to keep the same guards by hand, and some
// missed one: a window that went before the answer came kept its handler, a handler ran after its
// window was gone, or a subscription that failed was an unhandled rejection. Here a listener
// - runs its handler only while its owner is there, and the handler of the owner's latest render;
// - ends at once when the subscription is answered after its owner went;
// - says when it could not be set up (onError, else the console), whether the subscription threw
//   or was refused;
// - says when it is in place (onReady): the moment to read the state it reports changes of, so no
//   change is missed between the read and the listener.

// A subscription: given the handler, it answers with the function that ends it. Tauri's listen,
// a window's onResized, or a bridge's onChanged. What it hands the handler is A; what the handler
// answers goes back to the caller of the handler (a test awaits it; Tauri drops it).
export type TauriSubscribe<A extends unknown[]> = (handler: (...args: A) => unknown) => Promise<UnlistenFn>;

// A listener as on() makes it: what it listens to, and its handler. The types of what the source
// hands the handler stay with on(): see handlerOf.
export interface TauriListener {
    // What it listens to: an event's name or a subscription. The listener is set up again when it changes.
    readonly source: string | TauriSubscribe<never>;
    readonly subscribe: (relay: (...args: unknown[]) => unknown) => Promise<UnlistenFn>;
    readonly handler: (...args: unknown[]) => unknown;
}

export interface TauriListenerOptions {
    // Once every listener is in place.
    onReady?: () => void;
    // A listener that could not be set up. Without it, the console says so.
    onError?: (error: unknown) => void;
}

export interface TauriListenerHookOptions extends TauriListenerOptions {
    // false: nothing is listened to (the feature is off, or the window has no such events).
    enabled?: boolean;
}

const logFailure = (error: unknown) => console.error("A listener to the app could not be set up", error);

// A handler is only ever called with what its own source hands it: the hook calls the handler of
// the latest listener at the same place only while that listener has the same source, which the
// same call of on() made with the same types. This overload is the one place that says so.
function handlerOf<A extends unknown[]>(handler: (...args: A) => unknown): (...args: unknown[]) => unknown;
function handlerOf(handler: unknown): unknown {
    return handler;
}

const listenerOf = (source: string | TauriSubscribe<never>, handler: (...args: never) => unknown): TauriListener => {
    const run = handlerOf(handler);
    if (typeof source === "string") return { source, handler: run, subscribe: relay => listen(source, event => relay(event)) };
    return { source, handler: run, subscribe: relay => source(relay) };
};

// A listener to an event by its name, or to a subscription.
export function on<T>(name: string, handler: (event: Event<T>) => unknown): TauriListener;
export function on<A extends unknown[]>(subscribe: TauriSubscribe<A>, handler: (...args: A) => unknown): TauriListener;
export function on(source: string | TauriSubscribe<never>, handler: (...args: never) => unknown): TauriListener {
    return listenerOf(source, handler);
}

// Ends a listener. Tauri's own end is asynchronous and tells the app after the handler is already
// gone from the page; when that cannot reach the app (the window is closing), nothing is left to do.
const end = (stop: UnlistenFn) => {
    try {
        Promise.resolve(stop()).catch(() => {});
    } catch {
        // As above: the handler is gone from the page either way.
    }
};

// Sets up listeners outside React and answers the function that ends them all (for a listener that
// something other than a component ends, such as the close request the shutdown lets go of).
// Each one's handler gets what its source hands it until then; relay picks the handler to run.
export function listenTauri(listeners: readonly TauriListener[], options: TauriListenerOptions = {},
    relay: (listener: TauriListener, index: number) => ((...args: unknown[]) => unknown) | null = listener => listener.handler): () => void {
    let disposed = false;
    const stops: UnlistenFn[] = [];
    const answers = listeners.map((listener, index) => {
        try {
            return listener.subscribe((...args) => (disposed ? undefined : relay(listener, index)?.(...args)));
        } catch (error) {
            return Promise.reject(error);
        }
    });
    for (const answer of answers) {
        answer.then(stop => {
            if (disposed) end(stop);
            else stops.push(stop);
        }, () => {});
    }
    Promise.all(answers).then(() => {
        if (!disposed) options.onReady?.();
    }, error => {
        if (!disposed) (options.onError ?? logFailure)(error);
    });
    return () => {
        disposed = true;
        for (const stop of stops.splice(0)) end(stop);
    };
}

// Listens while the component is there (and enabled). The handlers, onReady and onError are those
// of the latest render; the listeners are set up again only when a source changes or enabled does.
// Make each source a stable value: a name, a bridge's function, or a function made once.
export function useTauriListeners(listeners: readonly TauriListener[], { enabled = true, ...options }: TauriListenerHookOptions = {}) {
    const latest = useRef({ listeners, options });
    // Before the passive effects, so a listener set up in this render already calls this render's handler.
    useLayoutEffect(() => {
        latest.current = { listeners, options };
    });
    const sources = listeners.map(listener => listener.source);
    const seen = useRef({ sources, generation: 0 });
    if (sources.length !== seen.current.sources.length || sources.some((source, index) => !Object.is(source, seen.current.sources[index]))) {
        seen.current = { sources, generation: seen.current.generation + 1 };
    }
    const generation = seen.current.generation;
    // biome-ignore lint/correctness/useExhaustiveDependencies: generation is what says the sources changed; the listeners are read from latest.
    useEffect(() => {
        if (!enabled) return undefined;
        return listenTauri(latest.current.listeners, {
            onReady: () => latest.current.options.onReady?.(),
            onError: error => (latest.current.options.onError ?? logFailure)(error),
        }, (listener, index) => {
            // Between a new render and the end of its old listeners, the place may hold another source.
            const now = latest.current.listeners[index];
            return now && Object.is(now.source, listener.source) ? now.handler : null;
        });
    }, [enabled, generation]);
}

// One listener, to an event by its name or to a subscription.
export function useTauriListener<T>(name: string, handler: (event: Event<T>) => unknown, options?: TauriListenerHookOptions): void;
export function useTauriListener<A extends unknown[]>(subscribe: TauriSubscribe<A>, handler: (...args: A) => unknown, options?: TauriListenerHookOptions): void;
export function useTauriListener(source: string | TauriSubscribe<never>, handler: (...args: never) => unknown, options?: TauriListenerHookOptions): void {
    useTauriListeners([listenerOf(source, handler)], options);
}
