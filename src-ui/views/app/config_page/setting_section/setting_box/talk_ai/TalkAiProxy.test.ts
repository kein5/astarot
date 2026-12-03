import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { drawWith, find, hooks, kitStandIns, loadModule, nodesIn } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import * as talkAi from "../../../../../../logics/talk_ai/talkAi.ts";
import * as talkAiProxy from "../../../../../../logics/talk_ai/talkAiProxy.ts";
import { INITIAL_VIEW } from "../../../../../../logics/talk_ai/talkView.ts";
import { INITIAL_PROXY_VIEW } from "../../../../../../logics/talk_ai/talkAiProxy.ts";
import type { ProxyView } from "../../../../../../logics/talk_ai/talkAiProxy.ts";

// The proxy conversation's section of the Talk AI page (#1564), drawn with stand-ins for what it
// reads: the session's status, the proxy's view and the saved settings.

const t = (key: string | string[]) => Array.isArray(key) ? key[0] : key;
const READY = { backend: "local" as const, providerName: "Local server", destination: "http://127.0.0.1:11434/v1", cloud: false, missing: [], noticeAcknowledged: true };

async function section(context: TestContext, status: Record<string, unknown>, proxy: Partial<ProxyView> = {}, someoneSpeaking = false) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const asked: string[] = [];
    // What each text field asked of useSaveButtonLogic: its check and its words for the core's refusals.
    const fields: Array<{ validate?: (value: string) => string | null; refusals?: readonly string[] }> = [];
    const setting = (data: unknown) => ({ state: "ok", data });
    const module = await loadModule<typeof import("./TalkAiProxy.tsx")>(new URL("./TalkAiProxy.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t }) },
        "@logics_configs": {
            useTalkAi: () => ({
                currentTalkAiProxyNames: setting(["みお"]), setTalkAiProxyNames: async () => {},
                currentTalkAiProxyInstructions: setting(""), setTalkAiProxyInstructions: async () => {},
                currentTalkAiProxyBackend: setting("local"), setTalkAiProxyBackend: async () => {},
                currentTalkAiProxyModel: setting("qwen3:8b"), setTalkAiProxyModel: async () => {},
                currentTalkAiProxyLocalUrl: setting("http://127.0.0.1:11434/v1"), setTalkAiProxyLocalUrl: async () => {},
                currentTalkAiProxyOptions: setting({ auto_stop_minutes: 0 }), setTalkAiProxyOptions: async (value: unknown) => { asked.push(JSON.stringify(value)); },
            }),
            useSaveButtonLogic: (request: { variable: unknown; validate?: (value: string) => string | null; refusals?: readonly string[] }) => {
                fields.push(request);
                return { variable: request.variable, onChangeFunction: "change", saveFunction: "save", leaveFunction: "leave", revert: "revert", error: null };
            },
        },
        "../../../../../../logics/talk_ai/useTalkAiSession.ts": { useTalkAiSession: () => ({ view: { ...INITIAL_VIEW, status: talkAi.readStatus(status) } }) },
        "../../../../../../logics/talk_ai/useTalkAiProxy.ts": { useTalkAiProxy: () => ({ view: { ...INITIAL_PROXY_VIEW, ...proxy },
            refresh: () => asked.push("refresh"), stop: async () => { asked.push("stop"); }, stopAnswer: async () => { asked.push("stop_answer"); },
            resume: async () => { asked.push("resume"); }, clearTranscript: async () => { asked.push("clear"); } }) },
        "../../../../../../logics/talk_ai/talkAi.ts": talkAi,
        "../../../../../../logics/talk_ai/talkAiProxy.ts": talkAiProxy,
        "../../../../../../logics/talk_ai/useSomeoneSpeaking.ts": { useSomeoneSpeaking: () => someoneSpeaking },
        "../_components": { SectionLabelComponent: "section-label" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_components/form_row/FormRow": { FormRow: "row" },
        "../_components/page_pointer/PagePointer": { PageLinkButton: "page-link" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/setup_section/SetupSection": { SetupSection: "setup" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_templates/Templates": { EntryWithSaveButtonContainer: "entry" },
        "./TalkAiProxyDialog": { TalkAiProxyDialog: "proxy-dialog" },
        "./TalkAiProxyListening": { TalkAiProxyListening: "proxy-listening" },
    });
    const drawAll = (node: unknown): TreeNode[] => nodesIn(node).flatMap(part => typeof part.type === "function" ? [part, ...drawAll(drawWith(runtime, part))] : [part]);
    const tree = () => drawAll(runtime.render(module.TalkAiProxy));
    const buttons = () => tree().filter(node => node.type === kitStandIns.Button).map(node => ({ words: node.props.children, disabled: node.props.disabled === true, press: node.props.onClick }));
    return { tree, buttons, asked, fields };
}

test("a start waits for what it needs, each reason with the page it is set on", async context => {
    const missing = ["talk_proxy_names_required", "talk_proxy_virtual_mic_required", "talk_proxy_listening_required"];
    const page = await section(context, {}, { readiness: { ...READY, missing } });
    const start = page.buttons().find(button => button.words === "talk_ai.proxy.start");
    assert.ok(start?.disabled, "Start waits");
    assert.ok(page.buttons().find(button => button.words === "talk_ai.proxy.stop")?.disabled, "End is in its place, and waits for a session");
    const list = page.tree().find(node => node.props?.["data-proxy-missing"]);
    assert.ok(list);
    const reasons = nodesIn(list).filter(node => node.type === "li");
    assert.equal(reasons.length, 3);
    const links = reasons.map(reason => find(reason, node => node.type === "page-link")?.props.tab ?? null);
    assert.deepEqual(links, [null, "tts", "transcription"]);
    assert.equal(page.tree().find(node => node.props?.["data-proxy-state"])?.props["data-proxy-state"], "idle");
    assert.ok(page.asked.includes("refresh"), "the page asks what a start needs as it opens");
});

test("with everything set, Start asks for the consent first", async context => {
    const page = await section(context, {}, { readiness: READY });
    const start = page.buttons().find(button => button.words === "talk_ai.proxy.start");
    assert.ok(start && !start.disabled);
    assert.equal(page.tree().some(node => node.type === "proxy-dialog"), false);
    start.press();
    assert.ok(page.tree().some(node => node.type === "proxy-dialog"), "the consent dialog, before anything starts");
    assert.equal(page.tree().some(node => node.props?.["data-proxy-missing"]), false);
});

test("an open session locks its settings, and offers Stop the answer or Resume as its state allows", async context => {
    const open = (proxy_state: string) => section(context, { session_id: 7, mode: "proxy", phase: "ready", proxy_state }, { readiness: READY });
    const answering = await open("answering");
    const words = answering.buttons().map(button => button.words);
    // Start and End keep their places: Start waits, End is the one to press.
    assert.deepEqual(words.slice(0, 2), ["talk_ai.proxy.start", "talk_ai.proxy.stop"]);
    assert.deepEqual(answering.buttons().slice(0, 2).map(button => button.disabled), [true, false]);
    assert.ok(words.includes("talk_ai.proxy.stop_answer") && !words.includes("talk_ai.proxy.resume"));
    answering.buttons().find(button => button.words === "talk_ai.proxy.stop_answer")?.press();
    assert.ok(answering.asked.includes("stop_answer"));
    const entries = answering.tree().filter(node => node.type === "entry");
    assert.ok(entries.length >= 3 && entries.every(entry => entry.props.state === "pending"), "the settings it started with stay as they are");
    const yielded = await open("yielded");
    const resume = yielded.buttons().find(button => button.words === "talk_ai.proxy.resume");
    assert.ok(resume);
    resume.press();
    assert.ok(yielded.asked.includes("resume"));
    assert.equal(yielded.tree().find(node => node.props?.["data-proxy-state"])?.props["data-proxy-state"], "yielded");
});

test("a conversation with the talk AI keeps the proxy from starting", async context => {
    const page = await section(context, { session_id: 3, mode: "direct", phase: "ready" }, { readiness: READY });
    assert.ok(page.buttons().find(button => button.words === "talk_ai.proxy.start")?.disabled);
    // The reason is under Start, as the conversation's own reasons are (#1096).
    const tree = page.tree();
    const reason = tree.findIndex(node => node.props?.children === "talk_ai.proxy.other_open");
    const start = tree.findIndex(node => node.type === kitStandIns.Button && node.props.children === "talk_ai.proxy.start");
    assert.ok(reason > start && start >= 0, "the reason follows Start");
});

test("each field checks its value before it is sent, and says a refusal by the core in its own words", async context => {
    const page = await section(context, {}, { readiness: READY });
    page.tree();
    const field = (list: string) => page.fields.find(request => request.refusals?.[0] === list);
    const names = field("talk_ai.proxy.names.errors");
    assert.equal(names?.validate?.("みお, Mio"), null);
    assert.equal(names?.validate?.("a, b, c, d, e, f"), "talk_ai.proxy.names.errors.over_limit");
    assert.equal(field("talk_ai.proxy.instructions.errors")?.validate?.("あ".repeat(1001)), "talk_ai.proxy.instructions.errors.too_long");
    assert.equal(field("talk_ai.proxy.model.errors")?.validate?.("qwen3 8b"), "talk_ai.proxy.model.errors.talk_settings_invalid");
    assert.equal(field("talk_ai.proxy.local_url.errors")?.validate?.("ws://127.0.0.1:11434"), "talk_ai.proxy.local_url.errors.talk_settings_invalid");
    assert.equal(field("talk_ai.proxy.local_url.errors")?.validate?.("http://127.0.0.1:11434/v1"), null);
});

test("the transcript is a conversation of bubbles: who said what, and what became of an answer, with Copy and Clear", async context => {
    const transcript = talkAiProxy.readTranscript({ session_id: 7, silent: 2, entries: [
        { id: 1, at_ms: 0, role: "heard", speaker: "A", text: "みお、いる？", outcome: null },
        { id: 2, at_ms: 1000, role: "proxy", text: "席を外しています。", outcome: "yielded" },
    ] });
    const page = await section(context, {}, { readiness: READY, transcript });
    const lines = page.tree().filter(node => node.type === "li" && node.props["data-role"]);
    // What was heard and what the proxy answered, each a bubble on its side (decided on 2026-12-03).
    assert.deepEqual(lines.map(line => line.props["data-role"]), ["heard", "proxy"]);
    // The words in the bubble, and under the proxy's what became of its answer.
    const said = (line: TreeNode) => nodesIn(line).filter(node => node.type === "p" && typeof node.props.children === "string").map(node => node.props.children);
    assert.deepEqual(lines.map(said), [["みお、いる？"], ["席を外しています。", "talk_ai.proxy.transcript.outcome.yielded"]]);
    assert.ok(find(lines[0], node => node.props?.children === "talk_ai.proxy.transcript.heard_speaker"));
    assert.equal(page.tree().some(node => node.props?.["data-typing"]), false, "nothing under way, no dots");
    // The proxy's answer carries its badge; what was heard does not.
    assert.deepEqual(lines.map(line => find(line, node => node.type === kitStandIns.Badge)?.props.children ?? null), [null, "talk_ai.proxy.transcript.proxy"]);
    assert.ok(page.tree().some(node => node.props?.children === "talk_ai.proxy.transcript.silent"));
    page.buttons().find(button => button.words === "talk_ai.proxy.transcript.clear")?.press();
    assert.ok(page.asked.includes("clear"));
    const empty = await section(context, {}, { readiness: READY });
    assert.ok(empty.buttons().find(button => button.words === "talk_ai.proxy.transcript.clear")?.disabled);
});

test("bubbles of three dots end the transcript while someone speaks and while the proxy decides, without the words", async context => {
    const open = (proxy_state: string, speaking: boolean) =>
        section(context, { session_id: 7, mode: "proxy", phase: "ready", proxy_state }, { readiness: READY }, speaking);
    const typing = (page: Awaited<ReturnType<typeof section>>) =>
        page.tree().filter(node => node.type === "li" && node.props["data-typing"]).map(node => node.props["data-role"]);
    assert.deepEqual(typing(await open("thinking", true)), ["heard", "proxy"]);
    assert.deepEqual(typing(await open("listening", true)), ["heard"]);
    assert.deepEqual(typing(await open("answering", false)), []);
    // Each is named for screen readers by what is under way.
    const deciding = (await open("thinking", false)).tree().find(node => node.props?.role === "img");
    assert.equal(deciding?.props["aria-label"], "talk_ai.proxy.transcript.typing.proxy");
    // No session: nobody's speech is shown as under way.
    assert.deepEqual(typing(await section(context, {}, { readiness: READY }, true)), []);
});

test("the limits are folded with the values in use, and a change sends only its field", async context => {
    const page = await section(context, {}, { readiness: READY });
    const fold = page.tree().find(node => node.type === "advanced");
    assert.equal(fold?.props.status, "talk_ai.proxy.summary");
    const rows = nodesIn(fold).filter(node => node.type === "row");
    // Each row by the label the settings search finds it by (catalog/settings.ts).
    assert.deepEqual(rows.map(row => row.props.label), ["resume_seconds", "per_minute", "per_ten_minutes", "auto_stop", "quiet_greeting", "chatbox"]
        .map(name => `talk_ai.proxy.${name}.label`));
    const chatbox = find(rows[5], node => node.type === kitStandIns.Switch);
    chatbox?.props.onCheckedChange(true);
    assert.ok(page.asked.includes(JSON.stringify({ chatbox: true })));
});
