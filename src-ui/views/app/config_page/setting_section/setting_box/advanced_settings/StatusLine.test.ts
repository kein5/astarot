import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../../../../logics/test/hookHarness.ts";

// The line at the top of a feature page (text to speech, the voice changer) that says what it is
// doing now, drawn as an environment readout in that state's tone.
const EnvReadout = () => null;
const load = () => loadModule<typeof import("./StatusLine.tsx")>(new URL("./StatusLine.tsx", import.meta.url), hooks(), {
    "../_components/env_readout/EnvReadout": { EnvReadout },
});

test("each state of the page is drawn in its readout tone, and a page that says nothing is idle", async () => {
    const { StatusLine } = await load();
    const tones = (["active", "pending", "failed", "idle"] as const).map(tone => StatusLine({ tone, children: tone }).props.tone);
    assert.deepEqual(tones, ["active", "warning", "failed", "neutral"]);
    assert.equal(StatusLine({}).props.tone, "neutral");
});

test("the words go in one paragraph inside the readout, and the actions beside them", async () => {
    const { StatusLine } = await load();
    const actions = "retry";
    const line = StatusLine({ tone: "failed", children: "The server stopped", actions });
    assert.equal(line.type, EnvReadout);
    assert.equal(line.props.actions, actions);
    assert.equal(line.props.children.type, "p");
    assert.equal(line.props.children.props.children, "The server stopped");
    // No actions: none are drawn.
    assert.equal(StatusLine({ children: "Ready" }).props.actions, null);
});
