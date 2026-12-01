import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, unchecked } from "../test/hookHarness.ts";
import * as shapes from "./virtualMic.ts";
import type { VirtualMicCable, VirtualMicStatus, VirtualMicStatusReply } from "./virtualMic.ts";
import { replyOf } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import { SAYS_REFUSAL } from "../errors/featureRefusal.ts";

const id = (name: string) => JSON.stringify(["Windows WASAPI", name]);
const CABLE: VirtualMicCable = { playback: id("CABLE Input (VB-Audio Virtual Cable)"), recording: id("CABLE Output (VB-Audio Virtual Cable)"),
    playback_label: "CABLE Input (VB-Audio Virtual Cable)", recording_label: "CABLE Output (VB-Audio Virtual Cable)" };
const status = (extra: Partial<VirtualMicStatus> = {}): VirtualMicStatus => ({ supported: true, cables: [CABLE], error: null, tts_output: null, tts_output_is_cable: false, ...extra });

test("only a well-formed status is used", () => {
    assert.deepEqual(shapes.normalizeVirtualMicStatus(status()), status());
    for (const bad of [null, "x", {}, { supported: true }, { supported: "yes", cables: [] },
        { supported: true, cables: [{ playback: "a" }] }]) {
        // On purpose: replies of the wrong shape.
        assert.equal(shapes.normalizeVirtualMicStatus(unchecked<VirtualMicStatusReply>(bad)), null, JSON.stringify(bad));
    }
    // A label that is missing falls back to the device identity.
    // On purpose: a cable without its labels.
    const fallback = shapes.normalizeVirtualMicStatus(status({ cables: [unchecked<VirtualMicCable>({ playback: "p", recording: "r" })] }));
    assert.ok(fallback);
    assert.equal(fallback.cables[0].recording_label, "r");
    // The core's error and the saved TTS output are kept as it sent them.
    const named = shapes.normalizeVirtualMicStatus(status({ cables: [], error: "audio_devices_unavailable", tts_output: CABLE.playback }));
    assert.deepEqual([named?.error, named?.tts_output], ["audio_devices_unavailable", CABLE.playback]);
});

test("levels are kept between 0 and 1, and results need their flags", () => {
    assert.deepEqual(shapes.normalizeVirtualMicLevel({ playback: "p", level: 1.4 }), { playback: "p", level: 1 });
    assert.deepEqual(shapes.normalizeVirtualMicLevel({ playback: "p", level: -1 }), { playback: "p", level: 0 });
    assert.equal(shapes.normalizeVirtualMicLevel({ playback: "p", level: Number.NaN }), null);
    assert.equal(shapes.normalizeVirtualMicLevel({ level: 0.5 }), null);
    assert.deepEqual(shapes.normalizeVirtualMicResult({ heard: true, stopped: false, peak_dbfs: -12, recording: "r" }),
        { heard: true, stopped: false, peak_dbfs: -12, recording: "r" });
    assert.equal(shapes.normalizeVirtualMicResult({ heard: true }), null);
});

test("the cable TTS already plays into is checked first, under any host", () => {
    const other = { ...CABLE, playback: id("VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)"), playback_label: "VoiceMeeter Input" };
    assert.equal(shapes.preferredCable(status({ cables: [other, CABLE] })), other);
    assert.equal(shapes.preferredCable(status({ cables: [other, CABLE], tts_output: CABLE.playback, tts_output_is_cable: true })), CABLE);
    // The same device saved under another host.
    assert.equal(shapes.preferredCable(status({ cables: [other, CABLE], tts_output: JSON.stringify(["MME", "CABLE Input (VB-Audio Virtual Cable)"]),
        tts_output_is_cable: true })), CABLE);
    assert.equal(shapes.preferredCable(status({ cables: [] })), null);
    assert.equal(shapes.deviceName(CABLE.playback), "CABLE Input (VB-Audio Virtual Cable)");
    assert.equal(shapes.deviceName("plain"), "plain");
    // Said to be a cable, but named as none of the cables found: the first one.
    assert.equal(shapes.preferredCable(status({ cables: [other, CABLE], tts_output: id("CABLE In 16ch (VB-Audio Virtual Cable)"),
        tts_output_is_cable: true })), other);
    // Text that reads as JSON but is not a host and a name is the name itself.
    for (const text of ['["MME"]', '["MME", 3]', '"CABLE Input"', "42"]) assert.equal(shapes.deviceName(text), text);
});

// #1262: an output saved under MME by an earlier version is cut at 31 characters. The core says it
// is a cable (same_output in native/audio-routing/src/naming.rs); the guide found no exact name
// and checked the first cable, "CABLE In 16ch", telling the user that was the output.
test("an output saved under a name MME cut short is matched to its cable, as the core matches it", () => {
    const sixteen: VirtualMicCable = { playback: id("CABLE In 16ch (VB-Audio Virtual Cable)"), recording: id("CABLE Out 16ch (VB-Audio Virtual Cable)"),
        playback_label: "CABLE In 16ch (VB-Audio Virtual Cable)", recording_label: "CABLE Out 16ch (VB-Audio Virtual Cable)" };
    const saved = JSON.stringify(["MME", "CABLE Input (VB-Audio Virtual C"]);
    assert.equal([..."CABLE Input (VB-Audio Virtual C"].length, shapes.MME_NAME_LIMIT);
    assert.equal(shapes.preferredCable(status({ cables: [sixteen, CABLE], tts_output: saved, tts_output_is_cable: true })), CABLE);
    // Only when the core says the output is a cable.
    assert.equal(shapes.preferredCable(status({ cables: [sixteen, CABLE], tts_output: saved, tts_output_is_cable: false })), sixteen);
});

// The cases of the core's same_output test (native/audio-routing/src/naming.rs), which the guide
// follows.
test("two outputs are one device when their names are the same, or one is cut at MME's limit and the other begins with it", () => {
    const long = "CABLE Input (VB-Audio Virtual Cable)";
    const cut = [...long].slice(0, shapes.MME_NAME_LIMIT).join("");
    assert.ok(shapes.sameOutput(id(long), JSON.stringify(["MME", cut])));
    assert.ok(shapes.sameOutput(JSON.stringify(["MME", cut]), id(long)), "either way round");
    assert.ok(shapes.sameOutput(long, long));
    assert.ok(!shapes.sameOutput(long, "CABLE Input (VB-Audio"), "a shorter cut is not MME's");
    assert.ok(!shapes.sameOutput("Speakers (Realtek)", "Headphones (Realtek)"));
    assert.ok(!shapes.sameOutput(id("CABLE In 16ch (VB-Audio Virtual Cable)"), JSON.stringify(["MME", cut])));
    // Counted by character, not by UTF-16 unit, as the core counts them.
    const wide = "😀".repeat(40), wideCut = "😀".repeat(shapes.MME_NAME_LIMIT);
    assert.ok(shapes.sameOutput(wide, wideCut));
    assert.ok(!shapes.sameOutput(wide, "😀".repeat(16)), "16 emoji are 32 UTF-16 units but 16 characters");
});

// answer: how the core answers a request (taken, unless a test says it could not be sent or was
// refused); the check waits for its answer (errors/featureRefusal.ts). options: what each said of itself.
async function hook(context: TestContext, sent: [string, unknown][] = [], answer: FeatureAnswer = true, options: unknown[] = []) {
    const runtime = hooks();
    const { useVirtualMic } = await loadModule<typeof import("./useVirtualMic.ts")>(new URL("./useVirtualMic.ts", import.meta.url), runtime, {
        "../common/ipcClient.ts": {
            sendCommand: async (endpoint: string, data?: unknown) => { sent.push([endpoint, data]); return answer !== false; },
            requestCommand: async (endpoint: string, data: unknown, given: unknown) => {
                sent.push([endpoint, data]);
                options.push(given);
                return replyOf(endpoint, answer);
            },
        },
        "./virtualMic.ts": shapes,
    });
    context.onTestFinished(() => runtime.unmount());
    return () => runtime.render(useVirtualMic);
}

test("a check moves the meter only for its own cable and ends with its outcome", async context => {
    const sent: [string, unknown][] = [];
    const use = await hook(context, sent);
    await use().startCheck(CABLE.playback);
    assert.deepEqual(sent, [["/run/virtual_mic_test", { playback: CABLE.playback }]]);
    // A second press while it runs sends nothing.
    await use().startCheck(CABLE.playback);
    assert.equal(sent.length, 1);
    use().updateLevel({ playback: "other", level: 0.9 });
    assert.equal(use().check.level, 0);
    use().updateLevel({ playback: CABLE.playback, level: 0.8 });
    assert.equal(use().check.level, 0.8);
    use().updateResult({ heard: true, stopped: false, peak_dbfs: -12.1 });
    assert.equal(use().check.phase, "done");
    assert.equal(use().check.level, 0);
    assert.equal(use().check.result?.heard, true);
    // A late level after the end does not move the meter again.
    use().updateLevel({ playback: CABLE.playback, level: 0.5 });
    assert.equal(use().check.level, 0);
});

test("a refused check shows its code, and a stopped backend ends a check under way", async context => {
    const use = await hook(context);
    await use().startCheck(CABLE.playback);
    use().failCheck("virtual_mic_voice_muted");
    assert.deepEqual([use().check.phase, use().check.error], ["failed", "virtual_mic_voice_muted"]);
    use().resetCheck();
    await use().startCheck(CABLE.playback);
    use().backendStopped();
    assert.deepEqual([use().check.phase, use().check.error], ["failed", "backend_unavailable"]);
});

test("an outcome or a level of another shape, or an outcome with no check under way, does not end a check as heard", async context => {
    const use = await hook(context);
    use().updateResult({ heard: true, stopped: false, peak_dbfs: -12 });
    assert.equal(use().check.phase, "idle", "no check under way");
    await use().startCheck(CABLE.playback);
    // On purpose: a level and an outcome of the wrong shape.
    use().updateLevel(unchecked<Parameters<ReturnType<typeof use>["updateLevel"]>[0]>({ level: 0.6 }));
    assert.deepEqual([use().check.phase, use().check.level], ["running", 0]);
    use().updateResult(unchecked<Parameters<ReturnType<typeof use>["updateResult"]>[0]>({ heard: "yes" }));
    assert.deepEqual([use().check.phase, use().check.error, use().check.result], ["failed", "invalid", null]);
    // A refusal without a code of its own gets the general one.
    for (const code of [500, "", null]) {
        use().resetCheck();
        await use().startCheck(CABLE.playback);
        use().failCheck(code);
        assert.deepEqual([use().check.phase, use().check.error], ["failed", "failed"], String(code));
    }
});

// #1328: the check reads its refusal from its own answer and shows it in the guide.
test("a check the core refused shows its code, or the general one", async context => {
    const options: unknown[] = [];
    const use = await hook(context, [], { status: 409, result: { error_code: "virtual_mic_voice_muted" } }, options);
    assert.equal(await use().startCheck(CABLE.playback), true, "it was sent");
    assert.deepEqual([use().check.phase, use().check.error, options], ["failed", "virtual_mic_voice_muted", [SAYS_REFUSAL]]);
    const general = await hook(context, [], { status: 500, result: "Internal error" });
    await general().startCheck(CABLE.playback);
    assert.deepEqual([general().check.phase, general().check.error], ["failed", "failed"]);
});

test("a check that cannot be sent fails at once, and the status is asked for when the guide wants it", async context => {
    const sent: [string, unknown][] = [];
    const use = await hook(context, sent, false);
    assert.equal(await use().startCheck(CABLE.playback), false);
    assert.deepEqual([use().check.phase, use().check.error], ["failed", "backend_unavailable"]);
    await use().refreshStatus();
    assert.deepEqual(sent.map(([endpoint]) => endpoint), ["/run/virtual_mic_test", "/get/data/virtual_mic_status"]);
});

// #943: the guide opens only when asked; the notice the engine keeps opens nothing and is not changed.
test("the guide opens and closes when asked, and nothing is sent about the notice", async context => {
    const sent: [string, unknown][] = [];
    const use = await hook(context, sent);
    use().updateNotice(true);
    assert.equal(use().notice, true);
    assert.equal(use().opened, false);
    use().openGuide();
    assert.equal(use().opened, true);
    use().closeGuide();
    assert.equal(use().opened, false);
    assert.deepEqual(sent.filter(([endpoint]) => endpoint.includes("virtual_mic_notice")), []);
});

test("the status, the level, the outcome and a refusal arrive through their own routes", async () => {
    const { loadBridgeRoutes } = await import("../test/bridgeHarness.ts");
    const subject = await loadBridgeRoutes();
    const state = () => subject.virtualMic();
    subject.receiveRoutes({ status: 200, endpoint: "/get/data/virtual_mic_notice", result: true });
    subject.receiveRoutes({ status: 200, endpoint: "/get/data/virtual_mic_status", result: status() });
    assert.equal(state().notice, true);
    assert.deepEqual(state().status, status());
    const checked = state().startCheck(CABLE.playback);
    subject.receiveRoutes({ status: 200, endpoint: "/run/virtual_mic_level", result: { playback: CABLE.playback, level: 0.7 } });
    assert.equal(state().check.level, 0.7);
    subject.answer("/run/virtual_mic_test", 200, { heard: false, stopped: false, peak_dbfs: null });
    await checked;
    assert.deepEqual([state().check.phase, state().check.result?.heard], ["done", false]);
    // A refusal is the guide's own message, not a general error notice.
    state().resetCheck();
    const refused = state().startCheck(CABLE.playback);
    subject.answer("/run/virtual_mic_test", 409, { error_code: "virtual_mic_voice_muted" });
    await refused;
    assert.deepEqual([state().check.phase, state().check.error], ["failed", "virtual_mic_voice_muted"]);
    assert.deepEqual(subject.notices, []);
});
