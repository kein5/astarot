import assert from "node:assert/strict";
import { test } from "vitest";
import { domainNames, readyDomains, registerDomainLifecycle, stopDomains } from "./domainLifecycle.ts";

// The receive routes stop and start every domain of the window's store, in the order they were made.
test("each domain's handler runs, in the order the domains were made", () => {
    const store = {}, ran: string[] = [];
    registerDomainLifecycle(store, "voice", { backendStopped: () => ran.push("voice stopped"), backendReady: () => ran.push("voice ready") });
    registerDomainLifecycle(store, "catalog", { backendReady: () => ran.push("catalog ready") });
    registerDomainLifecycle(store, "audition", { backendStopped: () => ran.push("audition stopped") });
    stopDomains(store);
    assert.deepEqual(ran, ["voice stopped", "audition stopped"]);
    ran.length = 0;
    readyDomains(store);
    assert.deepEqual(ran, ["voice ready", "catalog ready"]);
    assert.deepEqual(domainNames(store), ["voice", "catalog", "audition"]);
});

test("a domain made again keeps its place and runs only its new handlers", () => {
    const store = {}, ran: string[] = [];
    registerDomainLifecycle(store, "voice", { backendStopped: () => ran.push("old voice") });
    registerDomainLifecycle(store, "catalog", { backendStopped: () => ran.push("catalog") });
    registerDomainLifecycle(store, "voice", { backendStopped: () => ran.push("new voice") });
    stopDomains(store);
    assert.deepEqual(ran, ["new voice", "catalog"]);
    assert.deepEqual(domainNames(store), ["voice", "catalog"]);
});

// Each window, and each test, has its own store.
test("the domains of one store are not those of another", () => {
    const first = {}, second = {}, ran: string[] = [];
    registerDomainLifecycle(first, "voice", { backendStopped: () => ran.push("first") });
    registerDomainLifecycle(second, "voice", { backendStopped: () => ran.push("second") });
    stopDomains(first);
    assert.deepEqual(ran, ["first"]);
    assert.deepEqual(domainNames({}), []);
    stopDomains({});
    readyDomains({});
    assert.deepEqual(ran, ["first"]);
});

// The routes called the domains' handlers one after another: one that threw stopped the rest.
test("a handler that throws stops the domains after it, as the routes' own calls did", () => {
    const store = {}, ran: string[] = [];
    registerDomainLifecycle(store, "first", { backendReady: () => ran.push("first") });
    registerDomainLifecycle(store, "broken", { backendReady: () => { throw new TypeError("broken"); } });
    registerDomainLifecycle(store, "last", { backendReady: () => ran.push("last") });
    assert.throws(() => readyDomains(store), TypeError);
    assert.deepEqual(ran, ["first"]);
});
