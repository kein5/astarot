import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, find, stubGlobals } from "../../../../logics/test/hookHarness.ts";
import { branchAt, readLocale } from "../../../../logics/test/locales.ts";

const EnvReadout = () => null;
interface PresenceState {
    presence: unknown;
    sends: boolean;
    check: boolean;
    osc_query: boolean;
}
async function setup(context: TestContext, { presence = null, sends = true, check = true, osc_query = true }: Partial<PresenceState> = {}) {
    const runtime = hooks(), asked: boolean[] = [], timers: { fn: () => void; ms: number; cleared: boolean }[] = [];
    const state: PresenceState = { presence, sends, check, osc_query };
    stubGlobals(context, { setInterval: (fn: () => void, ms: number) => { timers.push({ fn, ms, cleared: false }); return timers.length - 1; },
        clearInterval: (id: number) => { timers[id].cleared = true; } });
    const { VrchatPresence } = await loadModule<typeof import("./VrchatPresence.tsx")>(new URL("./VrchatPresence.tsx", import.meta.url), runtime, {
        "@logics_configs": { useOthers: () => ({ currentVrchatOscPresence: { data: state.presence },
            currentEnableSendMessageToVrc: { data: state.sends }, currentEnableVrchatPresenceCheck: { data: state.check },
            getVrchatOscPresence: () => asked.push(true) }),
        useAdvancedSettings: () => ({ currentEnableOscQuery: { data: state.osc_query } }) },
        "../../config_page/setting_section/setting_box/_components/env_readout/EnvReadout": { EnvReadout },
    });
    const draw = () => {
        const readout = runtime.render(VrchatPresence, { className: "placed" });
        const lines: unknown[] = []; find(readout, node => { if (node.type === "p") lines.push(node.props.children); return false; });
        return { tone: readout.props.tone ?? "neutral", lines, className: readout.props.className };
    };
    return { draw, asked, timers, state, unmount: () => runtime.unmount() };
}

test("it says in words whether a VRChat with OSC enabled is on this PC, and how to turn OSC on when it is not", async context => {
    const s = await setup(context);
    assert.deepEqual(s.draw(), { tone: "neutral", lines: ["vrchat_presence.checking"], className: "placed" });
    s.state.presence = "found";
    assert.deepEqual(s.draw(), { tone: "active", lines: ["vrchat_presence.found"], className: "placed" });
    s.state.presence = "not_found";
    assert.deepEqual(s.draw(), { tone: "warning", lines: ["vrchat_presence.not_found", "vrchat_presence.not_found_hint"], className: "placed" });
    s.state.presence = "unknown";
    assert.deepEqual(s.draw(), { tone: "neutral", lines: ["vrchat_presence.unknown"], className: "placed" });
    s.state.presence = { anything: "else" };
    assert.deepEqual(s.draw().lines, ["vrchat_presence.checking"]);
});

test("it asks when shown and every five seconds while on screen, and stops when it leaves", async context => {
    const s = await setup(context);
    s.draw();
    assert.equal(s.asked.length, 1);
    assert.equal(s.timers.length, 1);
    assert.equal(s.timers[0].ms, 5000);
    s.timers[0].fn(); s.timers[0].fn();
    assert.equal(s.asked.length, 3);
    s.draw(); s.draw();
    assert.equal(s.timers.length, 1, "redrawing does not start another timer");
    s.unmount();
    assert.equal(s.timers[0].cleared, true);
});

test("with sending to VRChat off it says so and does not look for VRChat", async context => {
    const s = await setup(context, { sends: false, presence: "not_found" });
    assert.deepEqual(s.draw(), { tone: "neutral", lines: ["vrchat_presence.sending_off"], className: "placed" });
    assert.equal(s.asked.length, 0);
    assert.equal(s.timers.length, 0);
    s.state.sends = true;
    s.draw();
    assert.equal(s.asked.length, 1, "turning sending on starts looking");
});

test("with OSCQuery turned off it says that is why VRChat cannot be checked, and does not ask", async context => {
    // #559: the backend can only answer "unknown" then.
    const s = await setup(context, { osc_query: false, presence: "unknown" });
    assert.deepEqual(s.draw(), { tone: "neutral", lines: ["vrchat_presence.osc_query_off"], className: "placed" });
    assert.equal(s.asked.length, 0);
    assert.equal(s.timers.length, 0);
    s.state.osc_query = true;
    s.draw();
    assert.equal(s.asked.length, 1, "turning OSCQuery on starts looking");
    // Sending off comes first: nothing is sent, whatever OSCQuery does.
    s.state.sends = false;
    s.state.osc_query = false;
    assert.deepEqual(s.draw().lines, ["vrchat_presence.sending_off"]);
});

test("with the check turned off it says so and does not look for VRChat", async context => {
    // #1662: for uses outside VRChat. The last answer may still be "not found"; it says nothing now.
    const s = await setup(context, { check: false, presence: "not_found" });
    assert.deepEqual(s.draw(), { tone: "neutral", lines: ["vrchat_presence.check_off"], className: "placed" });
    assert.equal(s.asked.length, 0);
    assert.equal(s.timers.length, 0);
    // The check off comes before OSCQuery off: it is why the app does not look.
    s.state.osc_query = false;
    assert.deepEqual(s.draw().lines, ["vrchat_presence.check_off"]);
    // Sending off comes first: nothing is sent, whatever the check does.
    s.state.sends = false;
    assert.deepEqual(s.draw().lines, ["vrchat_presence.sending_off"]);
    s.state.sends = true;
    s.state.osc_query = true;
    s.state.check = true;
    s.draw();
    assert.equal(s.asked.length, 1, "turning the check on starts looking");
    assert.equal(s.timers.length, 1);
    s.state.check = false;
    s.draw();
    assert.equal(s.timers[0].cleared, true, "turning the check off stops looking");
});

test("every state has words in English and Japanese", () => {
    for (const language of ["en", "ja"]) {
        const strings = branchAt(readLocale(language), "vrchat_presence");
        for (const key of ["checking", "found", "not_found", "not_found_hint", "unknown", "sending_off", "check_off", "osc_query_off"]) assert.equal(typeof strings[key], "string");
    }
});
