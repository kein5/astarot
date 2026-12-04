// What each domain of the UI state (createDomainStore.ts) does when the core stops and when it has
// started, kept where the domain is made, so a domain cannot be left out of either (#1331, #1326).
// The receive routes run them (useReceiveRoutes.ts): stopDomains when the core's run ends, and
// readyDomains when the core says it has started (/run/initialization_complete) or the settings
// window has its snapshot.
//
// The domains are kept per store, as polledState.ts keeps its observations: each window has its
// own store, and so does each test.

export interface DomainLifecycle {
    // The core stopped: what waits for its answer is let go, and what was running is marked as failed.
    backendStopped?: () => void;
    // The core has started: the domain goes back to how it was before any answer, and asks again
    // for what it shows.
    backendReady?: () => void;
}

const lifecycles = new WeakMap<object, Map<string, DomainLifecycle>>();

const domainsOf = (store: object): Map<string, DomainLifecycle> => {
    let domains = lifecycles.get(store);
    if (!domains) {
        domains = new Map();
        lifecycles.set(store, domains);
    }
    return domains;
};

// A domain made again under the same name (its module loaded again) keeps its place and takes the
// new handlers.
export const registerDomainLifecycle = (store: object, name: string, lifecycle: DomainLifecycle): void => {
    domainsOf(store).set(name, lifecycle);
};

// The names of the domains of a store, in the order they were made.
export const domainNames = (store: object): string[] => [...domainsOf(store).keys()];
// Each domain's handlers, by its name, in the order the domains were made.
export const allDomainLifecycles = (store: object): ReadonlyMap<string, DomainLifecycle> => domainsOf(store);

// Each domain's handler, in the order the domains were made, as the routes called them one after
// another before.
export const stopDomains = (store: object): void => {
    for (const lifecycle of domainsOf(store).values()) lifecycle.backendStopped?.();
};
export const readyDomains = (store: object): void => {
    for (const lifecycle of domainsOf(store).values()) lifecycle.backendReady?.();
};
