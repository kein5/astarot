// The questions a domain asks the core again and again while it is busy (createDomainStore.ts,
// #1326): a GPU check that runs, an audition that plays. Each domain says where it is made how
// often it asks, what it asks, and when it is busy; the receive routes start them all for their
// window (startDomainPolls, useReceiveRoutes.ts) and stop them when they are gone, as each poll's
// own effect in the routes did before.
//
// The polls are kept per store, as domainLifecycle.ts keeps the domains.

// `every`: the time between two questions, in ms; the first is asked that long after the domain
// became busy (at once as well with `now`), and none while the core is stopped. A wait for a
// request's answer is not a poll: the request's own clock in the tracker says when its answer is
// late (ipcClient.ts, RequestOptions.late, #1327).
export interface DomainPoll {
    // Whether the domain is busy now. Read when the polls start and whenever its state changes.
    readonly busy: () => boolean;
    readonly ask: () => unknown;
    // Calls back on every change of the state busy reads; gives the way to stop.
    readonly subscribe: (changed: () => void) => () => void;
    readonly every: number;
    readonly now?: boolean;
}

const polls = new WeakMap<object, Map<string, DomainPoll>>();

const pollsOf = (store: object): Map<string, DomainPoll> => {
    let byName = polls.get(store);
    if (!byName) {
        byName = new Map();
        polls.set(store, byName);
    }
    return byName;
};

// One poll per name: a domain made again (its module loaded again) takes its place back.
export const registerDomainPoll = (store: object, name: string, poll: DomainPoll): void => {
    pollsOf(store).set(name, poll);
};

export const domainPollNames = (store: object): string[] => [...pollsOf(store).keys()];

// A question asked every so often while the domain is busy, and not while the core is stopped.
const repeat = (poll: DomainPoll, stopped: () => boolean) => {
    let timer: ReturnType<typeof setInterval> | null = null;
    const ask = () => { if (!stopped()) poll.ask(); };
    const changed = () => {
        if (poll.busy()) {
            if (timer !== null) return;
            if (poll.now) ask();
            timer = setInterval(ask, poll.every);
        } else if (timer !== null) {
            clearInterval(timer);
            timer = null;
        }
    };
    const unsubscribe = poll.subscribe(changed);
    changed();
    return () => {
        unsubscribe();
        if (timer !== null) clearInterval(timer);
        timer = null;
    };
};

// Starts every poll of the store. The returned function stops them all.
export const startDomainPolls = (store: object, stopped: () => boolean): (() => void) => {
    const ends = [...pollsOf(store).values()].map(poll => repeat(poll, stopped));
    return () => { for (const end of ends) end(); };
};
