import { useEffect, useRef, useState } from "react";
import { createSaveTracker, IDLE_SAVE, SAVE_ANSWER_MS } from "./saveMachine.ts";
import type { SaveEvent, SaveMachine, SaveTracker } from "./saveMachine.ts";

// A form's save machine (saveMachine.ts) in a component or a hook: `machine` as it was at this
// render, and `tracker`, the same object for the form's life, which reads and steps the machine
// between renders too. `onStep` hears every step (a form that says a save's outcome elsewhere, such
// as in its page's error); the latest one given is called. When the form goes, no late answer is
// taken, and a save's wait that runs out later (its request's clock, saveMachine.ts) changes nothing.
export const useSaveMachine = <V>(onStep?: (machine: SaveMachine<V>, event: SaveEvent<V>) => void,
    timeoutMs: number = SAVE_ANSWER_MS): { machine: SaveMachine<V>; tracker: SaveTracker<V> } => {
    const [machine, setMachine] = useState<SaveMachine<V>>(IDLE_SAVE);
    const listener = useRef(onStep);
    listener.current = onStep;
    const [tracker] = useState(() => createSaveTracker<V>((next, event) => { setMachine(next); listener.current?.(next, event); }, timeoutMs));
    useEffect(() => () => tracker.dispose(), [tracker]);
    return { machine, tracker };
};
