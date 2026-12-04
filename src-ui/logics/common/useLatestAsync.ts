import { useEffect, useRef } from "react";

// Reads that answer later, of which only the newest counts (#1337). A window reads the app's state
// again each time it is told it changed, and the answers can come out of order: an older answer
// that came last put an older state back. Each read here takes the next number; an answer, or a
// failure, of a read that a newer one has since followed, or whose owner went, is dropped.

export interface LatestAsync {
    // Starts the next read: the check says, while its steps run, whether it is still the newest
    // and its owner is still there.
    next(): () => boolean;
    // Whether the owner is still there.
    live(): boolean;
    // Reads, then hands the answer to apply while the read is the newest. A read or an apply that
    // fails goes to fail, under the same rule. Answers when the read is done or dropped.
    run<T>(read: () => Promise<T>, apply: (value: T, current: () => boolean) => unknown,
        fail?: (error: unknown, current: () => boolean) => unknown): Promise<void>;
}

// A run of reads outside React; end() drops every answer still to come.
export function latestAsync(): LatestAsync & { end(): void; resume(): void } {
    let generation = 0, live = true;
    const next = () => {
        const mine = ++generation;
        return () => live && mine === generation;
    };
    return {
        next,
        live: () => live,
        run: async (read, apply, fail) => {
            const current = next();
            try {
                const value = await read();
                if (current()) await apply(value, current);
            } catch (error) {
                if (current()) await fail?.(error, current);
            }
        },
        end: () => {
            live = false;
            generation++;
        },
        // Owned again (React's StrictMode sets a component's effects up again after ending them).
        resume: () => { live = true; },
    };
}

// A run of reads that ends with the component.
export function useLatestAsync(): LatestAsync {
    const reads = useRef<ReturnType<typeof latestAsync> | null>(null);
    reads.current ??= latestAsync();
    const owned = reads.current;
    useEffect(() => {
        owned.resume();
        return () => owned.end();
    }, [owned]);
    return owned;
}
