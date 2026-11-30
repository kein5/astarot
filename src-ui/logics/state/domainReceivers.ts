// The functions that take the core's 200 answers, by endpoint, as each domain registers them where
// it is made (createDomainStore.ts, #1326). The receive routes hand an answer to its receiver
// (useReceiveRoutes.ts); TypeScript follows each receiver to its function, where the route table
// named a hook and a function by strings.
//
// The receivers are kept per store, as domainLifecycle.ts keeps the domains: each window has its
// own store, and so does each test.

// A receiver, with the type of the value it takes as the domain declares it: the value is what the
// core sent, checked only by the endpoint's codec when it has one (logics/ipc/codecs), as the
// routes always handed it on (docs/spec/ipc-protocol.md).
export type ReceiveHandler = (value: never, endpoint: string) => void;

export interface Receiver {
    // The domain that registered it.
    readonly owner: string;
    // The domain's function, and the same function as the routes call it, with any value.
    readonly handler: ReceiveHandler;
    readonly receive: (value: unknown, endpoint: string) => void;
}

// The routes hand on the value the core sent; the function takes it as its domain declares it.
// This overload is the one place that says so.
function asReceive(handler: ReceiveHandler): (value: unknown, endpoint: string) => void;
function asReceive(handler: ReceiveHandler): unknown {
    return handler;
}

const receivers = new WeakMap<object, Map<string, Receiver>>();

const receiversOf = (store: object): Map<string, Receiver> => {
    let byEndpoint = receivers.get(store);
    if (!byEndpoint) {
        byEndpoint = new Map();
        receivers.set(store, byEndpoint);
    }
    return byEndpoint;
};

// An endpoint has one receiver: a domain made again (its module loaded again) takes its endpoints
// back. Another domain's endpoint stops with a TypeError, as two routes for one endpoint would
// leave one of them unreached.
export const registerReceivers = (store: object, owner: string, handlers: Readonly<Record<string, ReceiveHandler>>): void => {
    const byEndpoint = receiversOf(store);
    for (const [endpoint, handler] of Object.entries(handlers)) {
        const known = byEndpoint.get(endpoint);
        if (known && known.owner !== owner) throw new TypeError(`${endpoint} is received by ${known.owner} already`);
        byEndpoint.set(endpoint, { owner, handler, receive: asReceive(handler) });
    }
};

export const receiverOf = (store: object, endpoint: string): Receiver | undefined => receiversOf(store).get(endpoint);

// Every receiver of a store, in the order they were registered.
export const allReceivers = (store: object): ReadonlyMap<string, Receiver> => receiversOf(store);

// A domain's functions as the IPC reference names them (docs/spec/reference/ipc-endpoints.md): the
// hook that gives the domain, use followed by the domain's name, and the function's own name
// ("useVoiceAudition.updateState").
export const receiverName = (owner: string, handler: { readonly name: string }): string =>
    `use${owner.charAt(0).toUpperCase()}${owner.slice(1)}.${handler.name}`;
