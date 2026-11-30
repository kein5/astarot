import { atom, getDefaultStore, useAtomValue } from "jotai";
import type { Atom, PrimitiveAtom, SetStateAction } from "jotai";
import { acceptObservation, resetObservations } from "../common/polledState.ts";
import type { ObservedSnapshot } from "../common/polledState.ts";
import { registerDomainLifecycle } from "./domainLifecycle.ts";
import type { DomainLifecycle } from "./domainLifecycle.ts";
import { registerReceivers } from "./domainReceivers.ts";
import type { ReceiveHandler } from "./domainReceivers.ts";
import { registerDomainPoll } from "./domainPolls.ts";

// One way to keep the state of a part of the UI (#1331): a domain (the voice settings, a model
// catalog, a dialog's request) names its fields and their first values once, and gets an atom per
// field, read and written on the window's store from React and from outside it (a receive handler,
// a timer), a way back to the first values, the check of a polled snapshot's observation_id, and the
// places to say what it does when the core stops or starts (domainLifecycle.ts), which of the core's
// answers it takes (domainReceivers.ts) and what it asks again while it is busy (domainPolls.ts). A
// field holds a value, never a function: jotai takes a function as the way to read a derived atom.
//
// A domain that takes answers is named after its hook without "use" (useVoiceAudition gives the
// domain voiceAudition), as the IPC reference names its functions (domainReceivers.receiverName).
//
// The settings and the main switches keep createAtomWithHook (store.ts), whose { state, data } and
// pending requests their pages read.

export type DomainAtoms<S> = { readonly [K in keyof S]: PrimitiveAtom<S[K]> };
export type DomainSetters<S> = { readonly [K in keyof S]: (value: SetStateAction<S[K]>) => void };

// The fields whose value can be a snapshot the UI polls for (polledState.ts).
export type ObservedField<S> = { [K in keyof S]-?: S[K] extends ObservedSnapshot ? K : never }[keyof S];

export interface DomainStoreOptions<O> {
    // The fields that hold a polled snapshot, which accept takes one only when its observation_id is
    // newer than the last one taken.
    observed?: readonly O[];
}

// A question asked every so often while busy (every), or once when a wait ends (after), as
// domainPolls.ts says.
export type DomainPollOptions<S> = {
    // The fields busy reads: a change of any of them reads it again (and starts a wait again).
    fields: readonly (keyof S)[];
    // Another domain's atoms busy reads as well.
    watch?: readonly Atom<unknown>[];
    busy: () => boolean;
    ask: () => unknown;
} & ({ every: number; now?: boolean } | { after: number });

export interface DomainStore<S extends object, O extends keyof S = never> {
    readonly name: string;
    readonly atoms: DomainAtoms<S>;
    // A field's value now, as a receive handler or a timer reads it.
    get<K extends keyof S>(field: K): S[K];
    set<K extends keyof S>(field: K, value: SetStateAction<S[K]>): void;
    // One setter per field, the same function every time, as useAtom gives its setter.
    readonly setters: DomainSetters<S>;
    // A field's value in a component or a hook, which draws again when the value changes.
    useValue<K extends keyof S>(field: K): S[K];
    // A polled snapshot for an observed field: true when its observation_id is newer than the last
    // one taken, which it then becomes (polledState.acceptObservation). The caller sets the field.
    accept(field: O, snapshot: unknown): boolean;
    // The fields given, or all of them, back to their first values. A field reset forgets the last
    // observation it took, so its next snapshot is taken whatever its number.
    reset(fields?: readonly (keyof S)[]): void;
    // What the domain does when the core stops and when it has started.
    lifecycle(handlers: DomainLifecycle): void;
    // The functions that take the core's 200 answers of these endpoints.
    receive(handlers: Readonly<Record<string, ReceiveHandler>>): void;
    // A question the domain asks every so often while it is busy and the core runs, or once when a
    // wait that each change starts again ends.
    poll(options: DomainPollOptions<S>): void;
}

// The atoms and the setters, made field by field from the first values: each field's atom holds
// that field's type, and each setter writes that atom. These overloads are the one place that says so.
function byField<S extends object>(initial: S, make: (field: string, value: unknown) => PrimitiveAtom<unknown>): DomainAtoms<S>;
function byField<S extends object>(initial: S, make: (field: string, value: unknown) => (value: never) => void): DomainSetters<S>;
function byField(initial: object, make: (field: string, value: unknown) => unknown): unknown {
    return Object.fromEntries(Object.entries(initial).map(([field, value]) => [field, make(field, value)]));
}

// The names of the fields: the first values' own keys. This overload is the one place that says so.
function fieldsOf<S extends object>(initial: S): (keyof S)[];
function fieldsOf(initial: object): unknown {
    return Object.keys(initial);
}

// The atom of a field a snapshot is checked for (polledState.ts reads its observation_id, which a
// field that holds no snapshot does not have). This overload is the one place that says so.
function snapshotAtom(target: Atom<unknown>): Atom<ObservedSnapshot>;
function snapshotAtom(target: Atom<unknown>): unknown {
    return target;
}

// The observed option says which fields accept takes; it is read only by the type checker.
export const createDomainStore = <S extends object, O extends ObservedField<S> = never>(
    name: string, initial: S, _options: DomainStoreOptions<O> = {},
): DomainStore<S, O> => {
    const atoms = byField(initial, (_field, value) => atom(value));
    // The window's store, read at each call: a test may give the window another one.
    const store = () => getDefaultStore();
    const get = <K extends keyof S>(field: K): S[K] => store().get(atoms[field]);
    const set = <K extends keyof S>(field: K, value: SetStateAction<S[K]>): void => store().set(atoms[field], value);
    const setters = byField(initial, field => (value: never) => store().set(Reflect.get(atoms, field), value));
    const fields = fieldsOf(initial);
    let polls = 0;
    return {
        name, atoms, get, set, setters,
        useValue: field => useAtomValue(atoms[field]),
        accept: (field, snapshot) => acceptObservation(store(), snapshotAtom(atoms[field]), snapshot),
        reset: (only = fields) => {
            resetObservations(store(), only.map(field => snapshotAtom(atoms[field])));
            for (const field of only) set(field, initial[field]);
        },
        lifecycle: handlers => registerDomainLifecycle(store(), name, handlers),
        receive: handlers => registerReceivers(store(), name, handlers),
        poll: ({ fields: read, watch = [], ...poll }) => {
            const target = store();
            registerDomainPoll(target, `${name}.${polls++}`, { ...poll,
                subscribe: changed => {
                    const unsubscribe = [...read.map(field => atoms[field]), ...watch].map(atom => target.sub(atom, changed));
                    return () => { for (const stop of unsubscribe) stop(); };
                } });
        },
    };
};
