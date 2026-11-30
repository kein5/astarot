import assert from "node:assert/strict";
import { test } from "vitest";
import { IDLE_STATUS, readStatus } from "./talkAi.ts";
import {
    DEFAULT_OPTIONS, EMPTY_TRANSCRIPT, MAX_NAMES, canResume, canStopAnswer, choicesOf, namesFromText, namesText, proxyReadout, proxyStartRequest,
    readOptions, readReadiness, readTranscript, transcriptText,
} from "./talkAiProxy.ts";

// The proxy conversation's answers and requests (#1564), as the page reads and builds them.

test("the readiness says where the answers are decided and what a start still needs", () => {
    const readiness = readReadiness({ backend: "local", provider_name: "Local server", destination: "http://127.0.0.1:11434/v1", cloud: false,
        missing: ["talk_proxy_names_required", 3, "talk_proxy_listening_required"], notice_version: 1, notice_acknowledged: true });
    assert.deepEqual(readiness, { backend: "local", providerName: "Local server", destination: "http://127.0.0.1:11434/v1", cloud: false,
        missing: ["talk_proxy_names_required", "talk_proxy_listening_required"], noticeAcknowledged: true });
    for (const odd of [null, "ready", { backend: "gemini", destination: "x" }, { backend: "openai" }]) assert.equal(readReadiness(odd), null);
    // The start asks with the destination the page showed, and the consents.
    assert.deepEqual(proxyStartRequest({ backend: "openai", destination: "https://api.openai.com/v1" }), {
        backend: "openai", destination: "https://api.openai.com/v1", consent: { proxy: true }, virtual_mic_ack: true, indicator_visible: true,
    });
});

test("the transcript keeps only lines in the core's shape", () => {
    const transcript = readTranscript({ session_id: 2, silent: 4, entries: [
        { id: 1, at_ms: 1_700_000_000_000, role: "heard", speaker: "A", text: "けい、いる？", outcome: null },
        { id: 2, at_ms: 1_700_000_001_000, role: "proxy", speaker: null, text: "席を外しています。", outcome: "spoken" },
        { id: 3, at_ms: 1_700_000_002_000, role: "bystander", text: "?" },
        { id: -1, at_ms: 0, role: "heard", text: "x" },
        { id: 4, at_ms: 1_700_000_003_000, role: "proxy", text: "…", outcome: "shouted", speaker: "" },
    ] });
    assert.deepEqual([transcript.sessionId, transcript.silent], [2, 4]);
    assert.deepEqual(transcript.entries.map(entry => [entry.id, entry.role, entry.speaker, entry.outcome]),
        [[1, "heard", "A", null], [2, "proxy", null, "spoken"], [4, "proxy", null, null]]);
    assert.deepEqual(readTranscript("nothing"), EMPTY_TRANSCRIPT);
    const lines = transcriptText(transcript, entry => entry.role).split("\n");
    assert.equal(lines.length, 3);
    assert.match(lines[0], /heard: けい、いる？$/);
});

test("the readout follows the session's status, and only a proxy session's", () => {
    const status = (fields: Record<string, unknown>) => readStatus({ session_id: 5, mode: "proxy", ...fields });
    assert.equal(proxyReadout(IDLE_STATUS), "idle");
    assert.equal(proxyReadout(readStatus({ session_id: 5, mode: "direct", phase: "ready" })), "idle", "a conversation is not the proxy");
    assert.equal(proxyReadout(status({ phase: "connecting" })), "connecting");
    assert.equal(proxyReadout(status({ phase: "ready" })), "listening");
    assert.equal(proxyReadout(status({ phase: "ready", proxy_state: "answering" })), "answering");
    assert.equal(proxyReadout(status({ phase: "failed", error: "talk_proxy_feedback" })), "failed");
    assert.equal(proxyReadout(status({ phase: "idle" })), "idle");
    assert.deepEqual(["thinking", "answering", "yielded"].map(state => canStopAnswer(proxyReadout(status({ phase: "ready", proxy_state: state })))),
        [true, true, false]);
    assert.deepEqual(["yielded", "rate_limited", "listening"].map(state => canResume(proxyReadout(status({ phase: "ready", proxy_state: state })))),
        [true, true, false]);
});

test("call names are typed with commas and kept to five without repeats", () => {
    assert.deepEqual(namesFromText(" けい、Kei,, kei-chan\nけい "), { names: ["けい", "Kei", "kei-chan"], more: false });
    const many = namesFromText("a, b, c, d, e, f, g");
    assert.deepEqual([many.names.length, many.more], [MAX_NAMES, true]);
    assert.deepEqual(namesFromText("   "), { names: [], more: false });
    assert.equal(namesText(["けい", "Kei", 3]), "けい, Kei");
    assert.equal(namesText(null), "");
});

test("the options keep the core's defaults for anything missing, and a saved value is offered", () => {
    assert.deepEqual(readOptions(null), DEFAULT_OPTIONS);
    assert.deepEqual(readOptions({ per_minute: 4, chatbox: true, quiet_greeting: "yes", auto_stop_minutes: 1.5 }),
        { ...DEFAULT_OPTIONS, per_minute: 4, chatbox: true });
    assert.equal(readOptions({ avatar_parameter: false }).avatar_parameter, false);
    assert.equal(DEFAULT_OPTIONS.avatar_parameter, true);
    assert.deepEqual(choicesOf("auto_stop_minutes", 60), [0, 15, 30, 60, 120, 240]);
    assert.deepEqual(choicesOf("resume_seconds", 45), [10, 20, 30, 45, 60, 120]);
});
