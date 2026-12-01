import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, stubGlobals } from "../../../../logics/test/hookHarness.ts";
import type { MessageLogRow } from "../../../../logics/transcription/realtimeCaptionState.ts";
import { sentWhileVrchatMissing } from "../../../../logics/common/vrchatDelivery.ts";

// #1515: once the log has rows, the empty conversation's line on turning OSC on in VRChat is gone.
// The same line stands above the log while no VRChat with OSC on is found, and each message of the
// user's own that left is noted with whether VRChat was found then, so the log can say "VRChat not
// found" instead of "Sent". The hook that asks is the readout's own, loaded as it is.

interface Situation {
    presence: unknown;
    check: boolean;
    rows: MessageLogRow[];
}

const sent = (id: string, status = "ok"): MessageLogRow => ({ id, category: "sent", status,
    messages: { original: { message: "Hello", transliteration: [] }, translations: [] } });

async function setup(context: TestContext, { presence = null, check = true, rows = [] }: Partial<Situation> = {}) {
    const runtime = hooks(), asked: boolean[] = [], timers: { ms: number; cleared: boolean }[] = [];
    const state: Situation = { presence, check, rows };
    stubGlobals(context, { setInterval: (_: () => void, ms: number) => { timers.push({ ms, cleared: false }); return timers.length - 1; },
        clearInterval: (id: number) => { timers[id].cleared = true; } });
    const presenceModule = await loadModule<typeof import("./VrchatPresence.tsx")>(new URL("./VrchatPresence.tsx", import.meta.url), runtime, {
        "@logics_configs": { useOthers: () => ({ currentVrchatOscPresence: { data: state.presence },
            currentEnableSendMessageToVrc: { data: true }, currentEnableVrchatPresenceCheck: { data: state.check },
            getVrchatOscPresence: () => asked.push(true) }),
        useAdvancedSettings: () => ({ currentEnableOscQuery: { data: true } }) },
        "../../config_page/setting_section/setting_box/_components/env_readout/EnvReadout": { EnvReadout: () => null },
    });
    const { VrchatLogLine } = await loadModule<typeof import("./VrchatLogLine.tsx")>(new URL("./VrchatLogLine.tsx", import.meta.url), runtime, {
        "./VrchatPresence": presenceModule,
        "@store": {
            useStore_MessageLogs: () => ({ currentMessageLogs: { data: state.rows } }),
            updateStore_MessageLogs: (next: (current: { data: MessageLogRow[] }) => MessageLogRow[]) => { state.rows = next({ data: state.rows }); },
        },
    });
    const draw = () => runtime.render(VrchatLogLine, { className: "placed" });
    return { draw, asked, timers, state, unmount: () => runtime.unmount() };
}

test("with an empty log it neither draws nor asks: the empty conversation's own line does", async context => {
    const s = await setup(context, { presence: "not_found" });
    assert.equal(s.draw(), null);
    assert.deepEqual([s.asked.length, s.timers.length], [0, 0]);
});

test("once the log has rows the line stands above it while VRChat is not found, and it asks every five seconds", async context => {
    const s = await setup(context, { presence: "not_found", rows: [sent("one", "pending")] });
    const line = s.draw();
    assert.ok(line);
    assert.deepEqual([line.type, line.props.className, line.props.children], ["p", "placed", "studio.empty_vrchat_hint"]);
    assert.equal(s.asked.length, 1);
    assert.deepEqual(s.timers.map(timer => [timer.ms, timer.cleared]), [[5000, false]]);
    for (const presence of ["found", "unknown", null]) {
        s.state.presence = presence;
        assert.equal(s.draw(), null, String(presence));
    }
    s.unmount();
    assert.deepEqual(s.timers.map(timer => timer.cleared), [true]);
});

test("a message of the user's own is noted with whether VRChat was found when it is first seen sent", async context => {
    const s = await setup(context, { presence: "not_found", rows: [sent("early"), sent("waiting", "pending")] });
    s.draw();
    assert.deepEqual(s.state.rows.map(row => row.vrchat_presence ?? null), ["not_found", null]);
    // VRChat is found; the waiting row is then sent. The row noted earlier keeps its note.
    s.state.presence = "found";
    s.state.rows = s.state.rows.map(row => row.id === "waiting" ? { ...row, status: "ok" } : row);
    s.draw();
    assert.deepEqual(s.state.rows.map(row => row.vrchat_presence ?? null), ["not_found", "found"]);
    // Nothing more to note: the log is left as it is.
    const before = s.state.rows;
    s.draw();
    assert.equal(s.state.rows, before);
});

test("with the check turned off no line stands, VRChat is not asked, and no message is marked as sent while VRChat was missing", async context => {
    // #1662: for uses outside VRChat. A row noted while the check was on keeps its note.
    const s = await setup(context, { presence: "not_found", rows: [sent("before")] });
    s.draw();
    s.state.check = false;
    s.state.rows = [...s.state.rows, sent("after")];
    assert.equal(s.draw(), null);
    assert.deepEqual(s.state.rows.map(row => row.vrchat_presence ?? null), ["not_found", "check_off"]);
    assert.deepEqual(s.state.rows.map(sentWhileVrchatMissing), [true, false]);
    assert.equal(s.asked.length, 1, "only while the check was on");
    assert.deepEqual(s.timers.map(timer => timer.cleared), [true]);
});
