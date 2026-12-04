import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";

async function setup(context: TestContext) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const sent: unknown[][] = [];
    const { useFirstRunSetup } = await loadModule<typeof import("./useFirstRunSetup.ts")>(new URL("./useFirstRunSetup.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": { sendCommand: async (...args: unknown[]) => { sent.push(args); return true; } },
    });
    return { runtime, sent, render: () => runtime.render(useFirstRunSetup) };
}

// #563: changing the UI language drew the main page again (until #904), and a guide that kept "put
// away" in its own state opened again at once. The page is still drawn again when the engine starts
// again: the start-up lock takes the dialogs away. The first-run setup keeps it in atoms of its
// module, which outlive the page.
test("the setup put away with Later stays put away when the main page is drawn again", async context => {
    const s = await setup(context);
    s.render().updateNotice(true);
    s.render().openSetup();
    const open = s.render();
    assert.deepEqual([open.notice, open.opened, open.settled], [true, true, false]);
    open.closeSetup();
    s.runtime.remount();
    const after = s.render();
    // Still pending for a later start, closed and settled for this run.
    assert.deepEqual([after.notice, after.opened, after.settled], [true, false, true]);
    assert.deepEqual(s.sent, [], "Later is not Don't show again");
});

test("Don't show again ends the notice and tells the backend; reset forgets this run", async context => {
    const s = await setup(context);
    s.render().updateNotice(true);
    await s.render().dismissNotice();
    assert.equal(s.render().notice, false);
    assert.deepEqual(s.sent, [["/set/disable/first_run_setup"]]);
    s.render().markSettled();
    s.render().reset();
    const reset = s.render();
    assert.deepEqual([reset.notice, reset.opened, reset.settled], [null, false, false]);
});

// #1572 (★6 (a)): on a new install it opens by itself once, on its first step; it does not open by
// itself again, also when it is put away with Later, and the suggestion is not ended by that.
test("opening by itself tells the backend once, opens on the uses, and keeps the suggestion", async context => {
    const s = await setup(context);
    s.render().updateNotice(true);
    s.render().updateAutoOpen(true);
    await s.render().openByItself();
    let state = s.render();
    assert.deepEqual([state.autoOpen, state.opened, state.step, state.notice], [false, true, "uses", true]);
    assert.deepEqual(s.sent, [["/set/disable/first_run_setup_auto_open"]]);
    state.showStep("prepare");
    assert.equal(s.render().step, "prepare");
    s.render().closeSetup();
    // Opened again from the first screen: on its first step again.
    s.render().openSetup();
    state = s.render();
    assert.deepEqual([state.opened, state.step, state.autoOpen], [true, "uses", false]);
    assert.deepEqual(s.sent, [["/set/disable/first_run_setup_auto_open"]], "nothing else is sent");
});
