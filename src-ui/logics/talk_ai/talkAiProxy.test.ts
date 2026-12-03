import assert from "node:assert/strict";
import { test } from "vitest";
import { IDLE_STATUS, readStatus } from "./talkAi.ts";
import {
    DEFAULT_OPTIONS, EMPTY_TRANSCRIPT, MAX_NAMES, MAX_NAME_CHARS, MODEL_MAX_CHARS, NOTE_MAX_CHARS, PROXY_REFUSALS, canResume, canStopAnswer, choicesOf,
    localUrlProblem, modelProblem, namesFromText, namesProblem, namesText, noteProblem, proxyReadout, proxyStartRequest, readOptions, readReadiness,
    readTranscript, someoneSpeaking, transcriptText, typingBubbles,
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
        { id: 1, at_ms: 1_700_000_000_000, role: "heard", speaker: "A", text: "みお、いる？", outcome: null },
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
    assert.match(lines[0], /heard: みお、いる？$/);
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

test("call names are typed with commas, without blanks and repeats", () => {
    assert.deepEqual(namesFromText(" みお、Mio,, mio-chan\nみお，ミオ "), ["みお", "Mio", "mio-chan", "ミオ"]);
    assert.deepEqual(namesFromText("   "), []);
    assert.equal(namesText(["みお", "Mio", 3]), "みお, Mio");
    assert.equal(namesText(null), "");
});

// The fields' checks are the core's rules (proxy.rs): what passes is taken, and what does not is
// said under the field and never sent.
test("the call names are refused past five, or for a name the core would not take", () => {
    assert.equal(namesProblem("みお, Mio, mio-chan"), null);
    assert.equal(namesProblem(""), null, "no names saves an empty list; Start then says one is needed");
    assert.equal(namesProblem(Array.from({ length: MAX_NAMES }, (_, i) => `n${i}`).join(",")), null);
    assert.equal(namesProblem(Array.from({ length: MAX_NAMES + 1 }, (_, i) => `n${i}`).join(",")), "talk_ai.proxy.names.errors.over_limit");
    assert.equal(namesProblem("a, a, b, c, d, e"), null, "a repeat is not counted");
    assert.equal(namesProblem("あ".repeat(MAX_NAME_CHARS)), null);
    for (const name of ["あ".repeat(MAX_NAME_CHARS + 1), "!!!", "・！？", "mi\to"])
        assert.equal(namesProblem(`みお, ${name}`), "talk_ai.proxy.names.errors.talk_settings_invalid", JSON.stringify(name));
    assert.equal(namesProblem("7"), null, "a digit can be heard");
});

test("the note takes 1,000 characters on lines, and no other control character", () => {
    assert.equal(noteProblem(""), null);
    assert.equal(noteProblem(`${"あ".repeat(NOTE_MAX_CHARS - 1)}\n`), null);
    assert.equal(noteProblem("😀".repeat(NOTE_MAX_CHARS)), null, "characters, not UTF-16 units");
    assert.equal(noteProblem("あ".repeat(NOTE_MAX_CHARS + 1)), "talk_ai.proxy.instructions.errors.too_long");
    assert.equal(noteProblem("away\tfor now"), "talk_ai.proxy.instructions.errors.talk_settings_invalid");
});

test("the model is the service's name for it, and the address an http or https one", () => {
    for (const model of ["", "gpt-4.1-mini", "qwen3:8b", "lmstudio-community/gemma-3", "a".repeat(MODEL_MAX_CHARS)]) assert.equal(modelProblem(model), null, model);
    for (const model of ["qwen3 8b", "qwen3:8b ", "モデル", "a".repeat(MODEL_MAX_CHARS + 1)])
        assert.equal(modelProblem(model), "talk_ai.proxy.model.errors.talk_settings_invalid", model);
    for (const url of ["http://127.0.0.1:11434/v1", "https://studio.local:1234/v1", "HTTP://192.168.1.20:1234", "http://[::1]:11434/v1", "http://localhost:65535/v1"])
        assert.equal(localUrlProblem(url), null, url);
    for (const url of ["", "127.0.0.1:11434/v1", "ws://127.0.0.1:11434", "http://", "http:///v1", "http://127.0.0.1:11434/v1?key=1", "http://a@127.0.0.1/v1",
        "http://127.0.0.1/v1#top", "http://127.0.0.1 /v1", "http://127.0.0.1:abc/v1", "http://127.0.0.1:0/v1", "http://127.0.0.1:00/v1",
        "http://127.0.0.1:65536/v1"])
        assert.equal(localUrlProblem(url), "talk_ai.proxy.local_url.errors.talk_settings_invalid", url);
    // Each field's words are also where a refusal by the core is said.
    assert.deepEqual(PROXY_REFUSALS, { names: ["talk_ai.proxy.names.errors"], instructions: ["talk_ai.proxy.instructions.errors"],
        model: ["talk_ai.proxy.model.errors"], local_url: ["talk_ai.proxy.local_url.errors"] });
});

test("the options keep the core's defaults for anything missing, and a saved value is offered", () => {
    assert.deepEqual(readOptions(null), DEFAULT_OPTIONS);
    assert.deepEqual(readOptions({ per_minute: 4, chatbox: true, quiet_greeting: "yes", auto_stop_minutes: 1.5 }),
        { ...DEFAULT_OPTIONS, per_minute: 4, chatbox: true });
    assert.deepEqual(choicesOf("auto_stop_minutes", 60), [0, 15, 30, 60, 120, 240]);
    assert.deepEqual(choicesOf("resume_seconds", 45), [10, 20, 30, 45, 60, 120]);
});

// The transcript's bubbles of three dots (decided on 2026-12-03): someone around speaking while a
// session is open, and the proxy deciding its answer.
test("the dots show what is under way: someone speaking during a session, and the proxy deciding", () => {
    assert.deepEqual(typingBubbles("thinking", true), ["heard", "proxy"]);
    assert.deepEqual(typingBubbles("thinking", false), ["proxy"]);
    for (const state of ["listening", "answering", "yielded", "muted", "rate_limited"] as const) assert.deepEqual(typingBubbles(state, true), ["heard"], state);
    for (const state of ["idle", "connecting", "failed"] as const) assert.deepEqual(typingBubbles(state, true), [], state);
    assert.equal(someoneSpeaking([{ realtime: { source: "mic", state: "partial" } }, { realtime: { source: "speaker", state: "final" } }, {}]), false);
    assert.equal(someoneSpeaking([{}, { realtime: { source: "speaker", state: "partial" } }]), true);
});
