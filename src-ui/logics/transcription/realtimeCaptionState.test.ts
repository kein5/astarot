import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { hooks, loadModule, unchecked } from "../test/hookHarness.ts";
import * as captions from "./realtimeCaptionState.ts";
import type { CaptionMessage, CaptionSource, MessageLogRow, RealtimeCaptionLog, RealtimeCaptionPayload, RealtimeSession, RealtimeSessions } from "./realtimeCaptionState.ts";
import { keepRecentLogs } from "../common/messageLogLimit.ts";
import { receiverOf } from "../state/domainReceivers.ts";
import type { RealtimeAsrSettings } from "./useRealtimeASR.ts";
import { replyOf } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";

const owner: RealtimeSession = { generation: 4, requested: true, state: "ready", namespace: "session" };
// The message log, as the store holds it.
type MessageLogs = { state: string; data: MessageLogRow[] };

const payload = { source: "mic", namespace: "session", generation: 4, item_id: "one", revision: 1, state: "partial", text: "hello" } satisfies RealtimeCaptionPayload;

for (const source of ["mic", "speaker"] as const) {
    for (const [outcome, status, reason] of [["delivered", "ok", null], ["not_delivered", "not_sent", "expired"],
        ["not_delivered", "not_sent", "revoked"], ["not_delivered", "not_sent", "superseded"],
        ["not_delivered", "not_sent", "filtered"], ["failed", "failed", "processing_failed"]] satisfies [string, string, string | null][]) {
        test(`${source} recognized row stays pending until ${outcome}/${reason}`, () => {
            const event = { ...payload, source, state: "final" as const };
            const active = { [source]: owner };
            const final = captions.applyRealtimeCaption({ rows: [], retired: [] }, event, active);
            assert.equal(final.rows[0].status, "pending");
            const translated = captions.applyRealtimeCaption(final, { ...event, state: "translated", revision: 2,
                translations: [{ message: "訳", transliteration: [] }] }, active);
            assert.equal(translated.rows[0].status, "pending");
            // Terminal notifications remain useful after a stop or a new session.
            const result = { ...event, state: "outcome" as const, text: undefined, revision: 3, outcome, reason };
            const settled = captions.applyRealtimeCaption(translated, result, {});
            assert.equal(settled.rows[0].status, status);
            assert.equal(settled.rows[0].category, source === "mic" ? "sent" : "received");
            assert.equal(settled.rows[0].created_at, final.rows[0].created_at);
            assert.equal(settled.rows[0].messages, translated.rows[0].messages);
            for (const later of [result, { ...result, revision: 100, outcome: "delivered" },
                { ...result, revision: 100, outcome: "failed" }, { ...event, revision: 100 },
                { ...event, revision: 100, state: "partial" }, { ...event, revision: 100, state: "translated" }] satisfies RealtimeCaptionPayload[]) {
                assert.equal(captions.applyRealtimeCaption(settled, later, active), settled);
            }
        });
    }
}

test("a speaker caption keeps the speakers its final names, through translation and the outcome", () => {
    const active = { speaker: owner }, event = { ...payload, source: "speaker" as const };
    const partial = captions.applyRealtimeCaption({ rows: [], retired: [] }, { ...event, speakers: [] }, active);
    assert.equal("speakers" in partial.rows[0], false);
    const final = captions.applyRealtimeCaption(partial, { ...event, revision: 2, state: "final", speakers: ["C", "B"] }, active);
    assert.deepEqual(final.rows[0].speakers, ["C", "B"]);
    // The translated row is built again from its payload; one without the list keeps what the final said.
    for (const speakers of [["C", "B"], undefined]) {
        const translated = captions.applyRealtimeCaption(final, { ...event, revision: 3, state: "translated", speakers,
            translations: [{ message: "訳", transliteration: [] }] }, active);
        assert.deepEqual(translated.rows[0].speakers, ["C", "B"]);
        // On purpose: the caption's own fields with an outcome, which carries no text; the text the
        // caption had is cleared.
        const settled = captions.applyRealtimeCaption(translated, unchecked<RealtimeCaptionPayload>({ ...event, text: undefined, revision: 4, state: "outcome", outcome: "delivered" }), {});
        assert.deepEqual(settled.rows[0].speakers, ["C", "B"]);
    }
});

test("speakers that are not short capital labels, or that come for the microphone, are left out", () => {
    const row = (source: CaptionSource, speakers: unknown) => captions.applyRealtimeCaption({ rows: [], retired: [] },
        { ...payload, source, state: "final", speakers }, { [source]: owner }).rows[0];
    for (const speakers of ["A", [1], ["a"], [""], ["ABCD"], ["A", "B", "C", "D", "E"], [["A"]], null, {}]) {
        assert.equal("speakers" in row("speaker", speakers), false, JSON.stringify(speakers));
    }
    assert.equal("speakers" in row("mic", ["A"]), false);
    assert.deepEqual(row("speaker", ["A", "AB", "ABC"]).speakers, ["A", "AB", "ABC"]);
});

test("outcomes cannot create rows or settle another caption identity or a partial", () => {
    const empty = { rows: [], retired: [] };
    const event = { ...payload, state: "outcome" as const, revision: 3, outcome: "delivered" };
    assert.equal(captions.applyRealtimeCaption(empty, event, { mic: owner }), empty);
    const partial = captions.applyRealtimeCaption(empty, payload, { mic: owner });
    assert.equal(captions.applyRealtimeCaption(partial, event, { mic: owner }), partial);
    const final = captions.applyRealtimeCaption(partial, { ...payload, revision: 2, state: "final" }, { mic: owner });
    for (const changes of [{ source: "speaker" }, { generation: 5 }, { namespace: "new" }, { item_id: "new" },
        { outcome: "unknown" }, { outcome: "toString" }, { revision: 2 }] satisfies Partial<RealtimeCaptionPayload>[]) {
        assert.equal(captions.applyRealtimeCaption(final, { ...event, ...changes }, { mic: owner }), final);
    }
    const pruned = { rows: [], retired: [final.rows[0].id] };
    assert.equal(captions.applyRealtimeCaption(pruned, event, { mic: owner }), pruned);
});

test("a late poll cannot restore a previous connection in the same generation", () => {
    const previous = { mic: { ...owner, connection_revision: 1 } };
    const mic = { ...owner, namespace: "replacement", connection_revision: 2 };
    const current = captions.mergeRealtimeState(previous, { mic });
    assert.equal(current.mic?.namespace, mic.namespace);
    assert.equal(captions.mergeRealtimeState(current, previous), current);
    assert.equal(captions.mergeRealtimeState(current, { mic: owner }), current);
    const next = captions.mergeRealtimeState(current, { mic: { ...owner, generation: 5 } });
    assert.equal(next.mic?.generation, 5);
});

test("release after reconnect ends polling without admitting an old idle poll while running", () => {
    const running = { mic: { ...owner, connection_revision: 2 } };
    const idle = { mic: { generation: owner.generation, requested: false, state: "idle", namespace: null } };
    assert.equal(captions.mergeRealtimeState(running, idle), running);
    const stopping = captions.mergeRealtimeState(running, { mic: { ...running.mic, state: "stopping", requested: false } });
    const released = captions.mergeRealtimeState(stopping, idle);
    assert.deepEqual(released, idle);
    assert.equal(captions.mergeRealtimeState(released, stopping), released);
    assert.equal(captions.mergeRealtimeState(released, running), released);
});

test("equal realtime rows retain state; generations and namespaces still publish", () => {
    const state = { mic: owner, speaker: { ...owner, namespace: "speaker" } };
    assert.equal(captions.mergeRealtimeState(state, { mic: { ...owner } }), state);
    assert.equal(captions.mergeRealtimeState(state, { mic: { ...owner, namespace: null } }), state);
    const next = captions.mergeRealtimeState(state, { mic: { ...owner, generation: 5 } });
    assert.notEqual(next, state);
    assert.equal(next.speaker, state.speaker);
    assert.equal(captions.mergeRealtimeState(next, state), next);
    assert.notEqual(captions.mergeRealtimeState(state, { mic: { ...owner, namespace: "new" } }), state);
    assert.equal(captions.mergeRealtimeState(state, { mic: { ...owner, state: "starting" } }), state);
    for (const phase of ["stopping", "closed", "failed"]) {
        const stopped = captions.mergeRealtimeState(state, { mic: { ...owner, state: phase, requested: false } });
        assert.equal(captions.mergeRealtimeState(stopped, state), stopped);
    }
});

test("caption pruning retains unchanged lists and retires only stale partial captions", () => {
    const partial = captions.applyRealtimeCaption({ rows: [], retired: [] }, payload, { mic: owner });
    assert.equal(captions.pruneRealtimeCaptions(partial, { mic: owner }), partial);
    const final = captions.applyRealtimeCaption(partial, { ...payload, item_id: "final", state: "final" }, { mic: owner });
    const pruned = captions.pruneRealtimeCaptions(final, { mic: { ...owner, requested: false } });
    assert.equal(pruned.rows.length, 1);
    assert.equal(pruned.rows[0].realtime?.state, "final");
    assert.deepEqual(pruned.retired, [partial.rows[0].id]);
    assert.equal(captions.pruneRealtimeCaptions(pruned, {}), pruned);
    assert.equal(captions.applyRealtimeCaption(pruned, { ...payload, revision: 2 }, { mic: owner }), pruned);
});

test("production realtime and message hooks preserve logs on polls and handle captions, stop and settings invalidation", async () => {
    const runtime = hooks(), Atom_MessageLogs = runtime.jotai.atom<MessageLogs>({ state: "ok", data: [] });
    const storeImports = {
        Atom_MessageLogs, store: {},
        useStore_MessageLogs: () => ({ currentMessageLogs: runtime.store.get(Atom_MessageLogs),
            updateMessageLogs(update: (value: MessageLogs) => MessageLogRow[]) { runtime.store.set(Atom_MessageLogs, value => ({ ...value, data: update(value) })); } }),
        useStore_MessageInputValue: () => ({ currentMessageInputValue: { data: "" }, updateMessageInputValue() {} }),
        // The log's answers update it outside React (#1326).
        updateStore_MessageLogs(update: (value: MessageLogs) => MessageLogRow[]) { runtime.store.set(Atom_MessageLogs, value => ({ ...value, data: update(value) })); },
    };
    const realtime = await loadModule<typeof import("./useRealtimeASR.ts")>(new URL("./useRealtimeASR.ts", import.meta.url), runtime, {
        "@store": storeImports, "./realtimeCaptionState": captions, "../common/ipcClient.ts": { sendCommand: async () => true },
    });
    const { useMessage } = await loadModule<typeof import("../common/useMessage.ts")>(new URL("../common/useMessage.ts", import.meta.url), runtime, {
        "@store": storeImports, "../transcription/useRealtimeASR": realtime,
        "../transcription/realtimeCaptionState": captions, "./messageLogLimit": { keepRecentLogs }, i18next: {},
    });
    const render = () => runtime.render(() => ({ asr: realtime.useRealtimeASR(), messages: useMessage() }));
    const logs = () => runtime.store.get(Atom_MessageLogs);
    let logChanges = 0;
    const unsubscribe = runtime.store.sub(Atom_MessageLogs, () => logChanges++);
    render().asr.updateState({ mic: { ...owner, state: "starting", namespace: null } });
    assert.equal(logChanges, 0);
    const starting = render().asr.state;
    render().messages.updateRealtimeCaption({ ...payload, namespace: "unknown", state: "outcome", outcome: "delivered" });
    assert.equal(render().asr.state, starting);
    assert.equal(logChanges, 0);
    // A caption can bind the namespace before the first ready poll arrives.
    render().messages.updateRealtimeCaption(payload);
    assert.equal(render().asr.state.mic?.namespace, "session");
    assert.equal(logs().data.length, 1);
    const before = logs(), state = render().asr.state;
    render().asr.updateState({ mic: { ...owner, state: "starting", namespace: null } });
    assert.equal(render().asr.state, state);
    assert.equal(logs(), before);
    assert.equal(logChanges, 1);
    render().messages.updateRealtimeCaption({ ...payload, revision: 2, state: "final", text: "complete" });
    render().messages.failSentMessageLog({});
    assert.equal(logs().data[0].status, "pending");
    render().messages.updateRealtimeCaption({ ...payload, revision: 3, state: "translated", text: "complete",
        // Test data: a translation without its readings, which the log does not read here.
        translations: unchecked<CaptionMessage[]>([{ message: "translation" }]) });
    assert.equal(logs().data[0].realtime?.state, "translated");
    assert.equal(logs().data[0].status, "pending");
    render().messages.updateRealtimeCaption({ ...payload, item_id: "partial" });
    render().asr.updateState({ mic: { ...owner, state: "closed", requested: false } });
    assert.equal(logs().data.length, 1);
    render().messages.updateRealtimeCaption({ ...payload, revision: 4, state: "outcome", outcome: "not_delivered", reason: "revoked" });
    assert.equal(logs().data[0].status, "not_sent");
    const stoppedLogs = logs(), stopped = render().asr.state;
    render().asr.updateState({ mic: { ...owner } });
    render().messages.updateRealtimeCaption({ ...payload, item_id: "late" });
    assert.equal(render().asr.state, stopped);
    assert.equal(logs(), stoppedLogs);
    render().asr.updateState({ mic: { ...owner, generation: 5, namespace: "new" } });
    const newCaption = { ...payload, generation: 5, namespace: "new", item_id: "new" };
    render().messages.updateRealtimeCaption(newCaption);
    // Test data: settings with only what the hook compares; the sources' fields are left out.
    const settings = unchecked<RealtimeAsrSettings>({ server: "bundled", model: "first", mic: {}, speaker: {} });
    render().asr.updateSettings(settings);
    render().asr.updateSettings({ ...settings, model: "changed" });
    assert.equal(render().asr.state.mic?.state, "stopping");
    assert.equal(logs().data.length, 1);
    // Even an equal poll must prune a partial added since the last state update.
    // Test data: a row with only what pruning reads of it.
    const stale = unchecked<MessageLogRow>({ id: "stale", realtime: { ...newCaption } });
    runtime.store.set(Atom_MessageLogs, { ...logs(), data: [...logs().data, stale] });
    const invalidated = render().asr.state;
    assert.ok(invalidated.mic);
    render().asr.updateState({ mic: { ...invalidated.mic } });
    assert.equal(render().asr.state, invalidated);
    assert.equal(logs().data.length, 1);
    assert.ok(runtime.store.get(realtime.realtimeRetiredAtom).includes("stale"));
    render().asr.updateState({ mic: { ...owner, generation: 6, namespace: "restart" } });
    render().messages.updateRealtimeCaption({ ...payload, generation: 6, namespace: "restart", state: "final" });
    render().messages.updateRealtimeCaption({ ...payload, generation: 6, namespace: "restart", item_id: "partial" });
    render().asr.backendStopped();
    assert.deepEqual(logs().data.map(row => row.status), ["not_sent", "failed"]);
    assert.equal(logs().data[1].realtime?.reason, "backend_unavailable");
    const lostLogs = logs();
    render().messages.updateRealtimeCaption({ ...payload, generation: 6, namespace: "restart", revision: 3, state: "outcome", outcome: "delivered" });
    assert.equal(logs(), lostLogs);
    unsubscribe();
});

// #1622: a microphone final the core left for the user to send goes into the message box once, when
// its outcome settles the row; another outcome, or the same one again, adds nothing.
test("a held microphone final goes into the message box once, after what the box holds", async () => {
    const runtime = hooks(), Atom_MessageLogs = runtime.jotai.atom<MessageLogs>({ state: "ok", data: [] });
    const Atom_MessageInputValue = runtime.jotai.atom({ state: "ok", data: "Typed" });
    const storeImports = {
        Atom_MessageLogs, store: {},
        useStore_MessageLogs: () => ({ currentMessageLogs: runtime.store.get(Atom_MessageLogs), updateMessageLogs() {} }),
        useStore_MessageInputValue: () => ({ currentMessageInputValue: runtime.store.get(Atom_MessageInputValue), updateMessageInputValue() {} }),
        updateStore_MessageLogs() {},
        updateStore_MessageInputValue(update: (value: { data: string }) => string) {
            runtime.store.set(Atom_MessageInputValue, value => ({ ...value, data: update(value) }));
        },
    };
    const realtime = await loadModule<typeof import("./useRealtimeASR.ts")>(new URL("./useRealtimeASR.ts", import.meta.url), runtime, {
        "@store": storeImports, "./realtimeCaptionState": captions, "../common/ipcClient.ts": { sendCommand: async () => true },
    });
    const { useMessage } = await loadModule<typeof import("../common/useMessage.ts")>(new URL("../common/useMessage.ts", import.meta.url), runtime, {
        "@store": storeImports, "../transcription/useRealtimeASR": realtime,
        "../transcription/realtimeCaptionState": captions, "./messageLogLimit": { keepRecentLogs }, i18next: {},
    });
    const render = () => runtime.render(() => ({ asr: realtime.useRealtimeASR(), messages: useMessage() }));
    const box = () => runtime.store.get(Atom_MessageInputValue).data;
    render().asr.updateState({ mic: { ...owner }, speaker: { ...owner } });
    render().messages.updateRealtimeCaption({ ...payload, revision: 2, state: "final", text: "こんにちは" });
    render().messages.updateRealtimeCaption({ ...payload, revision: 4, state: "outcome", outcome: "not_delivered", reason: "held" });
    assert.equal(box(), "Typed こんにちは");
    assert.equal(runtime.store.get(Atom_MessageLogs).data[0].status, "not_sent");
    render().messages.updateRealtimeCaption({ ...payload, revision: 5, state: "outcome", outcome: "not_delivered", reason: "held" });
    assert.equal(box(), "Typed こんにちは", "an outcome settles a row once");
    render().messages.updateRealtimeCaption({ ...payload, item_id: "two", revision: 2, state: "final", text: "noise" });
    render().messages.updateRealtimeCaption({ ...payload, item_id: "two", revision: 4, state: "outcome", outcome: "not_delivered", reason: "quiet" });
    assert.equal(box(), "Typed こんにちは", "noise is not put in the box");
    assert.equal(captions.heldCaptionText(
        { rows: runtime.store.get(Atom_MessageLogs).data, retired: [] },
        { ...payload, source: "speaker", state: "outcome", outcome: "not_delivered", reason: "held" }), null, "only the microphone's");
});

// The realtime recognition's store alone: what it sent, and whether the next command is sent.
async function loadRealtime() {
    const runtime = hooks(), Atom_MessageLogs = runtime.jotai.atom<MessageLogs>({ state: "ok", data: [] });
    const sent: string[] = [];
    // How the core answers each request, which waits for it and says its own refusal (#1328).
    let answer: FeatureAnswer = true;
    const realtime = await loadModule<typeof import("./useRealtimeASR.ts")>(new URL("./useRealtimeASR.ts", import.meta.url), runtime, {
        "@store": { Atom_MessageLogs }, "./realtimeCaptionState": captions,
        "../common/ipcClient.ts": {
            sendCommand: async (endpoint: string) => { sent.push(endpoint); return answer !== false; },
            requestCommand: async (endpoint: string) => { sent.push(endpoint); return replyOf(endpoint, answer); },
        },
    });
    // An answer as the receive routes hand it over.
    const receive = (endpoint: string, value: unknown) => receiverOf(runtime.store, endpoint)?.receive(value, endpoint);
    return { asr: () => runtime.render(realtime.useRealtimeASR), sent, receive, answer: (value: FeatureAnswer) => { answer = value; },
        logs: () => runtime.store.get(Atom_MessageLogs).data,
        setLogs: (data: MessageLogRow[]) => { runtime.store.set(Atom_MessageLogs, { state: "ok", data }); } };
}

test("the built-in terms, each source's devices and the models are kept as the core answers them; another shape is left out", async () => {
    const s = await loadRealtime();
    assert.equal(s.asr().builtinVocabulary, null, "unknown until the core answers");
    s.receive("/get/data/builtin_vocabulary", { terms: ["VRChat", "Quest"] });
    assert.deepEqual(s.asr().builtinVocabulary, ["VRChat", "Quest"]);
    for (const odd of [{ terms: ["Booth", 3] }, { terms: "VRChat" }, null, "VRChat"]) {
        s.receive("/get/data/builtin_vocabulary", odd);
        assert.deepEqual(s.asr().builtinVocabulary, ["VRChat", "Quest"], JSON.stringify(odd));
    }
    const speaker = { source: "speaker", endpoints: [{ name: "Speakers" }], error_code: null };
    s.receive("/get/data/realtime_asr_endpoints", speaker);
    const mic = { source: "mic", endpoints: [], error_code: "capture_unavailable" };
    s.receive("/get/data/realtime_asr_endpoints", mic);
    for (const odd of [{ source: "camera", endpoints: [] }, { endpoints: [] }, null]) s.receive("/get/data/realtime_asr_endpoints", odd);
    assert.deepEqual(s.asr().endpoints, { speaker, mic });
    const models = { models: [{ id: "reazonspeech-v2", languages: ["ja"] }], server: "bundled" };
    s.receive("/get/data/realtime_asr_models", models);
    assert.deepEqual(s.asr().models, models);
});

test("a change to one source's own settings stops only that source's captions", async () => {
    const s = await loadRealtime();
    // Test data: settings with only what the hook compares.
    const settings = unchecked<RealtimeAsrSettings>({ server: "bundled", model: "first", mic: { language: "ja" }, speaker: { language: "en" } });
    s.receive("/get/data/realtime_asr_settings", settings);
    s.asr().updateState({ mic: { ...owner }, speaker: { ...owner, generation: 2 } });
    s.receive("/set/data/realtime_asr_settings", { ...settings, speaker: { language: "ko" } });
    assert.deepEqual([s.asr().state.mic?.state, s.asr().state.speaker?.state, s.asr().state.speaker?.requested], ["ready", "stopping", false]);
    assert.equal(s.asr().settings?.speaker.language, "ko");
    // The same settings again stop nothing more.
    s.receive("/get/data/realtime_asr_settings", { ...settings, speaker: { language: "ko" } });
    assert.equal(s.asr().state.mic?.state, "ready");
});

test("a request that cannot be sent says the core is not there; the next request clears it, the poll does not", async () => {
    const s = await loadRealtime();
    s.answer(false);
    assert.equal(await s.asr().send("/run/start_realtime_asr", { source: "mic" }), false);
    assert.equal(s.asr().error, "backend_unavailable");
    s.answer(true);
    await s.asr().send("/get/data/realtime_asr_state");
    assert.equal(s.asr().error, "backend_unavailable");
    await s.asr().send("/run/start_realtime_asr", { source: "mic" });
    assert.equal(s.asr().error, null);
    assert.deepEqual(s.sent, ["/run/start_realtime_asr", "/get/data/realtime_asr_state", "/run/start_realtime_asr"]);
});

// #1328: realtime recognition reads a refusal from its request's own answer and says it on its page.
// A save the core failed (500), which may have been made in part, reads the settings again.
test("a refused request is said on the page, and a failed save reads the settings again", async () => {
    const s = await loadRealtime();
    s.answer({ status: 409, result: { error_code: "realtime_model_missing" } });
    assert.equal(await s.asr().send("/run/start_realtime_asr", { source: "mic" }), true, "it was sent");
    assert.equal(s.asr().error, "realtime_model_missing");
    s.answer({ status: 500, result: "Internal error" });
    await s.asr().send("/set/data/realtime_asr_settings", {});
    assert.equal(s.asr().error, "realtime_request_failed");
    assert.deepEqual(s.sent.slice(1), ["/set/data/realtime_asr_settings", "/get/data/realtime_asr_settings"]);
});

test("a reset forgets the sessions and settings and drops the captions still being heard", async () => {
    const s = await loadRealtime();
    const active = { mic: owner };
    const heard = captions.applyRealtimeCaption({ rows: [], retired: [] }, { ...payload, item_id: "done", state: "final" }, active);
    const hearing = captions.applyRealtimeCaption(heard, { ...payload, item_id: "partial" }, active);
    s.setLogs(hearing.rows);
    s.asr().updateState({ mic: { ...owner } });
    s.receive("/get/data/realtime_asr_settings", unchecked<RealtimeAsrSettings>({ server: "bundled", mic: {}, speaker: {} }));
    s.asr().updateError("capture_unavailable");
    s.asr().reset();
    assert.deepEqual([s.asr().state, s.asr().settings, s.asr().error], [{}, null, null]);
    assert.deepEqual(s.logs().map(row => row.realtime?.item_id), ["done"]);
});

const empty = (): RealtimeCaptionLog => ({ rows: [], retired: [] });

test("a caption with a malformed identity is ignored; the limits themselves are accepted", () => {
    const start = empty();
    // On purpose: captions with a malformed identity, and the session each would belong to.
    const ok = (changes: Record<string, unknown>) => captions.applyRealtimeCaption(start, unchecked<RealtimeCaptionPayload>({ ...payload, ...changes }),
        unchecked<RealtimeSessions>({ mic: { ...owner, namespace: changes.namespace ?? owner.namespace, generation: changes.generation ?? owner.generation } }));
    for (const changes of [{ namespace: "n".repeat(129) }, { item_id: "i".repeat(257) }, { namespace: 5 }, { item_id: 5 },
        { namespace: "" }, { item_id: "" }, { revision: 0 }, { revision: 1.5 }, { revision: Number.NaN }, { generation: -1 },
        { source: "game" }, { state: "done" }]) {
        assert.equal(ok(changes), start, JSON.stringify(changes));
    }
    for (const changes of [{ namespace: "n".repeat(128) }, { item_id: "i".repeat(256) }, { generation: 0 }]) {
        assert.equal(ok(changes).rows.length, 1, JSON.stringify(changes));
    }
});

test("a caption shows only while its own session runs", () => {
    for (const active of [{ mic: { ...owner, generation: 5 } }, { mic: { ...owner, namespace: "other" } },
        { mic: { ...owner, requested: false } }, { speaker: owner }]) {
        const start = empty();
        assert.equal(captions.applyRealtimeCaption(start, payload, active), start, JSON.stringify(active));
    }
});

test("a new caption row reads its time as 24-hour hours and minutes, and its text as the original", () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 10, 18, 15, 4));
    const row = captions.applyRealtimeCaption(empty(), payload, { mic: owner }).rows[0];
    assert.equal(row.created_at, "15:04");
    assert.deepEqual(row.messages, { original: { message: "hello", transliteration: [] }, translations: [] });
    assert.deepEqual([row.category, row.source, row.status], ["sent", "realtime_mic", "pending"]);
});

test("a blank or discarded caption removes its row, and that caption never comes back", () => {
    const active = { mic: owner };
    const shown = captions.applyRealtimeCaption(empty(), payload, active);
    const other = captions.applyRealtimeCaption(shown, { ...payload, item_id: "two" }, active);
    const blank = captions.applyRealtimeCaption(other, { ...payload, revision: 2, text: "  " }, active);
    assert.deepEqual(blank.rows.map(row => row.realtime?.item_id), ["two"]);
    const discarded = captions.applyRealtimeCaption(blank, { ...payload, item_id: "two", revision: 2, state: "discarded" }, active);
    assert.deepEqual(discarded.rows, []);
    assert.deepEqual(discarded.retired, [shown.rows[0].id, other.rows[1].id]);
    for (const item_id of ["one", "two"]) {
        assert.equal(captions.applyRealtimeCaption(discarded, { ...payload, item_id, revision: 9 }, active), discarded, item_id);
    }
});

test("only the latest 256 retired captions are remembered", () => {
    let log = empty();
    for (let i = 0; i < 257; i++) {
        log = captions.applyRealtimeCaption(log, { ...payload, item_id: `item${i}`, state: "discarded" }, { mic: owner });
    }
    assert.equal(log.retired.length, 256);
    assert.equal(log.retired[0], "realtime:mic:4:session:item1");
    assert.equal(log.retired.at(-1), "realtime:mic:4:session:item256");
});

test("a caption only moves forward: newer revisions, then final, then translated", () => {
    const active = { mic: owner };
    const partial = captions.applyRealtimeCaption(empty(), { ...payload, revision: 2 }, active);
    for (const revision of [1, 2]) {
        assert.equal(captions.applyRealtimeCaption(partial, { ...payload, revision, text: "late" }, active), partial, `revision ${revision}`);
    }
    const final = captions.applyRealtimeCaption(partial, { ...payload, revision: 3, state: "final", text: "hello there" }, active);
    assert.equal(final.rows[0].messages.original.message, "hello there");
    for (const state of ["partial", "final"] as const) {
        assert.equal(captions.applyRealtimeCaption(final, { ...payload, revision: 4, state }, active), final, state);
    }
    const translated = captions.applyRealtimeCaption(final, { ...payload, revision: 4, state: "translated", text: "hello there" }, active);
    assert.equal(translated.rows[0].realtime?.state, "translated");
    assert.equal(captions.applyRealtimeCaption(translated, { ...payload, revision: 5, state: "translated" }, active), translated);
    // A recognized row that was settled before its translation stays settled.
    const settled = captions.applyRealtimeCaption(final, { ...payload, state: "outcome", revision: 4, outcome: "delivered" }, {});
    assert.equal(captions.applyRealtimeCaption(settled, { ...payload, revision: 5, state: "translated" }, active), settled);
});

test("a row that is not a caption stays where it is through captions and pruning", () => {
    const typed: MessageLogRow = { id: "typed", category: "sent", messages: { original: { message: "typed", transliteration: [] }, translations: [] } };
    const active = { mic: owner };
    const shown = captions.applyRealtimeCaption({ rows: [typed], retired: [] }, payload, active);
    assert.deepEqual(shown.rows.map(row => row.id), ["typed", "realtime:mic:4:session:one"]);
    const pruned = captions.pruneRealtimeCaptions(shown, { mic: { ...owner, requested: false } });
    assert.deepEqual(pruned.rows, [typed]);
    assert.equal(pruned.rows[0], typed);
});

test("settling one caption keeps the other rows", () => {
    const active = { mic: owner };
    const first = captions.applyRealtimeCaption(empty(), { ...payload, state: "final" }, active);
    const both = captions.applyRealtimeCaption(first, { ...payload, item_id: "two" }, active);
    const settled = captions.applyRealtimeCaption(both, { ...payload, state: "outcome", revision: 2, outcome: "failed" }, active);
    assert.deepEqual(settled.rows.map(row => [row.realtime?.item_id, row.status]), [["one", "failed"], ["two", "pending"]]);
});

test("session states: both sources update together, negative generations are refused, and starting replaces any state but ready", () => {
    const state = { mic: owner, speaker: { ...owner, namespace: "speaker" } };
    const both = captions.mergeRealtimeState(state, { mic: { ...owner, generation: 5 }, speaker: { ...owner, generation: 6 } });
    assert.deepEqual([both.mic?.generation, both.speaker?.generation], [5, 6]);
    assert.equal(captions.mergeRealtimeState(state, { mic: { ...owner, generation: -1 } }), state);
    const none = {};
    assert.equal(captions.mergeRealtimeState(none, { mic: { ...owner, generation: -1 } }), none, "even with no session yet");
    assert.equal(captions.mergeRealtimeState({}, { mic: { ...owner, generation: 0 } }).mic?.generation, 0);
    const connecting = { mic: { ...owner, state: "connecting" } };
    assert.equal(captions.mergeRealtimeState(connecting, { mic: { ...owner, state: "starting" } }).mic?.state, "starting");
});

// #1516: Mic input says that its captions listen, and how loud the microphone is on the threshold
// meter's scale; Listening, named for what it does, says neither.
test("Mic input says that its captions listen, with how loud the microphone is", () => {
    const ready: RealtimeSession = { generation: 1, state: "ready", level: 500 };
    assert.equal(captions.captionSwitchStatus(ready, "mic"), "realtime.state_hearing");
    assert.equal(captions.captionSwitchStatus(ready, "speaker"), null);
    assert.equal(captions.captionSwitchStatus(ready), null);
    assert.equal(captions.captionSwitchStatus({ generation: 1, state: "starting" }, "mic"), "realtime.state_starting");
    assert.equal(captions.captionSwitchStatus({ generation: 1, state: "failed" }, "mic"), "realtime.switch_failed");
    assert.equal(captions.captionSwitchStatus(undefined, "mic"), null);
    assert.deepEqual(captions.MIC_SWITCH_STATUSES, [...captions.CAPTION_SWITCH_STATUSES, "realtime.state_hearing"]);
    assert.equal(captions.listeningLevel(ready), 0.25, "on the 2000 of the threshold meter");
    assert.equal(captions.listeningLevel(ready, 1000), 0.5);
    assert.equal(captions.listeningLevel({ ...ready, level: 9000 }), 1);
    assert.equal(captions.listeningLevel({ ...ready, level: -3 }), 0);
    assert.equal(captions.listeningLevel({ ...ready, level: 0 }), 0);
    for (const session of [undefined, { ...ready, state: "starting" }, { ...ready, level: null }, { ...ready, level: Number.NaN },
        { ...ready, level: "500" }] as (RealtimeSession | undefined)[]) {
        assert.equal(captions.listeningLevel(session), null, JSON.stringify(session));
    }
    assert.equal(captions.listeningLevel(ready, 0), null);
});

// #1622: Mic input on the recorder, in place of realtime captions, says the same words and shows the
// same meter, from the level the recorder reports; realtime captions that run say how they listen.
test("Mic input says that the recorder hears the microphone, with how loud it is", () => {
    const ready: RealtimeSession = { generation: 1, state: "ready", level: 500 };
    assert.deepEqual(captions.recorderLevelsOf({ mic: 1000, speaker: null }), { mic: 1000 });
    for (const value of [null, undefined, "x", { mic: "1000" }, { mic: -1 }, { mic: Number.NaN }, { speaker: Number.POSITIVE_INFINITY }]) {
        assert.deepEqual(captions.recorderLevelsOf(value), {}, JSON.stringify(value));
    }
    assert.equal(captions.micInputStatus(undefined, 1000), "realtime.state_hearing");
    assert.equal(captions.micInputStatus(undefined, 0), "realtime.state_hearing");
    assert.equal(captions.micInputStatus(undefined, null), null);
    assert.equal(captions.micInputStatus(undefined, undefined), null);
    assert.equal(captions.micInputStatus({ generation: 1, state: "idle" }, 1000), "realtime.state_hearing");
    assert.equal(captions.micInputStatus({ generation: 1, state: "starting" }, 1000), "realtime.state_starting");
    assert.equal(captions.micInputStatus({ generation: 1, state: "failed" }, 1000), "realtime.switch_failed");
    assert.equal(captions.micInputStatus(ready, null), "realtime.state_hearing");
    assert.equal(captions.micInputLevel(undefined, 1000), 0.5, "on the 2000 of the threshold meter");
    assert.equal(captions.micInputLevel(undefined, 9000), 1);
    assert.equal(captions.micInputLevel(undefined, 0), 0);
    assert.equal(captions.micInputLevel(undefined, 1000, 4000), 0.25);
    assert.equal(captions.micInputLevel(undefined, 1000, 0), null);
    assert.equal(captions.micInputLevel(undefined, null), null);
    assert.equal(captions.micInputLevel({ generation: 1, state: "starting" }, 1000), null, "the captions say how they start");
    assert.equal(captions.micInputLevel(ready, 2000), 0.25, "the captions' own level while they listen");
});
