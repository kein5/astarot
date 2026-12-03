import assert from "node:assert/strict";
import { test } from "vitest";
import { flush, loadBridgeRoutes } from "../test/bridgeHarness.ts";

// The top bar's stop and mute (and their hotkeys) are pressed away from the settings page that
// shows voice errors, so a refusal is said with a notice where the user is. The request that was
// refused says it (#1328): the routes say nothing of it.
for (const endpoint of ["/run/mute_voice", "/run/resume_voice"]) {
    test(`a refused ${endpoint} is told with a notice, and goes to the voice's page`, async () => {
        const s = await loadBridgeRoutes();
        const sent = s.voice().send(endpoint);
        s.answer(endpoint, 409, { error_code: "voice_route_closed" });
        assert.equal(await sent, true);
        assert.equal(s.notices.length, 1);
        assert.equal(s.notices[0].type, "error");
        assert.match(String(s.notices[0].key), /voice_route_closed/);
        assert.deepEqual(s.notices[0].options, { category_id: `voice_action:${endpoint}` });
        assert.equal(s.voice().error, "voice_route_closed");
    });
}

test("a failed voice status read stays on the settings page", async () => {
    const s = await loadBridgeRoutes();
    const sent = s.voice().send("/get/data/voice_status");
    s.answer("/get/data/voice_status", 500, { error_code: "voice_request_failed" });
    await sent;
    assert.deepEqual(s.notices, []);
    assert.equal(s.voice().error, "voice_request_failed");
});

// #937: the stop's press is answered on the button. The core's answer says it has stopped; a
// refusal ends the press at once, and the notice says why.
test("the stop's answer ends its press: stopped when the core has stopped, idle at once when refused", async () => {
    const s = await loadBridgeRoutes();
    const pressed = s.stopVoice().press();
    assert.equal(s.stopVoice().stop.phase, "stopping");
    s.answer("/run/stop_voice", 200, { active: false, queued: 0 });
    assert.equal(await pressed, true);
    assert.equal(s.stopVoice().stop.phase, "stopped");

    const refused = await loadBridgeRoutes();
    const refusedPress = refused.stopVoice().press();
    refused.answer("/run/stop_voice", 409, { error_code: "voice_route_closed" });
    await refusedPress;
    assert.equal(refused.stopVoice().stop.phase, "idle");
    assert.equal(refused.notices.length, 1);
    assert.match(String(refused.notices[0].key), /voice_route_closed/);
    assert.equal(refused.voice().error, "voice_route_closed");
});

// A refusal that answers no request of this window (the other window's, or one whose wait ended) is
// not the stop's: the press keeps waiting for its own answer, and nothing is said for a 409.
test("a refusal that answers no press of this window leaves the press waiting", async () => {
    const s = await loadBridgeRoutes();
    const pressed = s.stopVoice().press();
    s.receiveRoutes({ endpoint: "/run/stop_voice", status: 409, result: { error_code: "voice_route_closed" } });
    await flush();
    assert.equal(s.stopVoice().stop.phase, "stopping");
    assert.deepEqual(s.notices, []);
    s.answer("/run/stop_voice", 200, { active: false, queued: 0 });
    await pressed;
    assert.equal(s.stopVoice().stop.phase, "stopped");
});
