import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { find, findIn, hooks, loadModule } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import * as talkAi from "../../../../../../logics/talk_ai/talkAi.ts";
import type { AnswerOutput, ScreenSource, TalkProvider } from "../../../../../../logics/talk_ai/talkAi.ts";

// The screen's consent (#1499): what is sent is said before the consent, with how closely a cloud
// service reads each picture, which its cost and what it can read depend on.

const provider = (cloud: boolean, direct = false, destination = cloud ? "wss://api" : "ws://127.0.0.1:8091"): TalkProvider => ({ id: cloud ? "openai" : "omni",
    name: "partner", vision: true, cloud, destination, recommended_model: null, minimum_gpu_memory_gib: null, recommended_gpu_memory_gib: null,
    model: null, direct_client: direct });

async function dialogs(context: TestContext) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    // What the dialogs did, in order: closed the dialog, told their owner, started or shared.
    const events: unknown[] = [];
    const module = await loadModule<typeof import("./TalkAiDialogs.tsx")>(new URL("./TalkAiDialogs.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
        "../../../../../../logics/common/useConsentDialog": { useConsentDialog: () => ({ dialog: { current: null }, close: () => events.push("close") }) },
        "../../../../../../logics/talk_ai/useTalkAiSession.ts": { useTalkAiSession: () => ({
            start: async (...args: unknown[]) => { events.push(["start", ...args]); return true; },
            share: (...args: unknown[]) => events.push(["share", ...args]),
        }) },
        "../../../../../../logics/talk_ai/talkAi.ts": talkAi,
    });
    const onClose = () => events.push("onClose");
    const draw = (cloud: boolean, source: ScreenSource = "window", destination?: string) => runtime.render(module.TalkAiScreenDialog,
        { provider: provider(cloud, false, destination), source, interval: 1000, edge: 1024, detail: "low", onClose });
    const consent = (direct: boolean, output: AnswerOutput = "headphones", device: string | null = null) =>
        runtime.render(module.TalkAiConsentDialog, { provider: provider(true, direct), output, device, onClose });
    return Object.assign(draw, { consent, events });
}

const button = (tree: unknown, label: string) => findIn(tree, node => node.props?.children === label, `the ${label} button`);
const press = (node: TreeNode) => node.props.onClick();
const answerFact = (tree: unknown) => find(tree, node => node.type === "dd" && String(node.props.children).startsWith("talk_ai.consent.answer_"))?.props.children;
const checkbox = (tree: unknown) => find(tree, node => node.type === "input" && node.props.type === "checkbox");

test("the screen's consent says how closely a cloud service reads each picture", async context => {
    const draw = await dialogs(context);
    const detail = find(draw(true), node => node.props?.["data-fact"] === "detail");
    assert.ok(detail, "a cloud service");
    assert.ok(find(detail, node => node.type === "dd" && node.props.children === "talk_ai.screen.detail.low"));
    assert.equal(find(draw(false), node => node.props?.["data-fact"] === "detail"), null, "a server of one's own reads no detail setting");
});

// #1504, ADR-018 4: a service Google intends for a server's connections says, before the consent,
// that the app connects from the user's PC with the user's key.
test("the consent says that Gemini Live is reached from the PC with the user's key", async context => {
    const draw = await dialogs(context);
    assert.ok(find(draw.consent(true), node => node.props?.["data-consent"] === "direct_client"));
    assert.equal(find(draw.consent(false), node => node.props?.["data-consent"] === "direct_client"), null);
});

// AGENTS.md, the user's actions and consent: nothing leaves the PC unless the user agrees.
test("the voice's consent starts nothing when the user cancels or closes it", async context => {
    const draw = await dialogs(context);
    const tree = draw.consent(false);
    press(button(tree, "talk_ai.consent.cancel"));
    assert.deepEqual(draw.events, ["close", "onClose"]);
    draw.events.length = 0;
    // Escape or a press outside closes the dialog the same way.
    findIn(tree, node => typeof node.props?.onOpenChange === "function", "the dialog").props.onOpenChange(false);
    assert.deepEqual(draw.events, ["close", "onClose"]);
});

test("agreeing starts the conversation with the answer in the headphones", async context => {
    const draw = await dialogs(context);
    const tree = draw.consent(false);
    assert.equal(answerFact(tree), "talk_ai.consent.answer_headphones");
    assert.equal(checkbox(tree), null, "nothing is shared, so there is no second consent");
    const agree = button(tree, "talk_ai.consent.agree");
    assert.equal(agree.props.disabled, false);
    press(agree);
    assert.deepEqual(draw.events, ["close", "onClose", ["start", provider(true), { device: null, share: false }]]);
});

test("sending the answer into the virtual microphone cannot be agreed to until its sharing is confirmed", async context => {
    const draw = await dialogs(context);
    let tree = draw.consent(false, "virtual_mic", "CABLE Input");
    assert.equal(answerFact(tree), "talk_ai.consent.answer_virtual_mic");
    assert.equal(checkbox(tree)?.props.checked, false);
    assert.equal(button(tree, "talk_ai.consent.agree").props.disabled, true, "the others would hear it: a consent of its own");

    checkbox(tree)?.props.onChange({ target: { checked: true } });
    tree = draw.consent(false, "virtual_mic", "CABLE Input");
    assert.equal(checkbox(tree)?.props.checked, true);
    assert.equal(button(tree, "talk_ai.consent.agree").props.disabled, false);

    checkbox(tree)?.props.onChange({ target: { checked: false } });
    tree = draw.consent(false, "virtual_mic", "CABLE Input");
    assert.equal(button(tree, "talk_ai.consent.agree").props.disabled, true, "taking the tick back takes the consent back");
    assert.deepEqual(draw.events, [], "nothing starts while the user decides");

    checkbox(tree)?.props.onChange({ target: { checked: true } });
    press(button(draw.consent(false, "virtual_mic", "CABLE Input"), "talk_ai.consent.agree"));
    assert.deepEqual(draw.events, ["close", "onClose", ["start", provider(true), { device: "CABLE Input", share: true }]]);
});

test("a virtual microphone chosen but not set up leaves the answer in the headphones", async context => {
    const draw = await dialogs(context);
    const tree = draw.consent(false, "virtual_mic", null);
    assert.equal(answerFact(tree), "talk_ai.consent.answer_headphones");
    assert.equal(checkbox(tree), null);
    press(button(tree, "talk_ai.consent.agree"));
    assert.deepEqual(draw.events, ["close", "onClose", ["start", provider(true), { device: null, share: false }]]);
});

test("the screen is shared only when the user agrees, to the partner's destination", async context => {
    const draw = await dialogs(context);
    press(button(draw(true, "vr"), "talk_ai.consent.cancel"));
    assert.deepEqual(draw.events, ["close", "onClose"]);
    draw.events.length = 0;
    findIn(draw(true, "vr"), node => typeof node.props?.onOpenChange === "function", "the dialog").props.onOpenChange(false);
    assert.deepEqual(draw.events, ["close", "onClose"]);
    draw.events.length = 0;
    press(button(draw(false, "vr"), "talk_ai.screen_consent.agree"));
    assert.deepEqual(draw.events, ["close", "onClose", ["share", "vr", "ws://127.0.0.1:8091"]]);
});

// #388: a server of one's own on another machine of the LAN, reached with ws://, gets the pictures
// unencrypted; the consent says so. This PC's own address and wss:// do not need it.
test("sharing with a server on the LAN over ws:// warns that the pictures cross the network unencrypted", async context => {
    const draw = await dialogs(context);
    const warned = (cloud: boolean, destination?: string) => find(draw(cloud, "window", destination), node => node.props?.["data-warning"] === "unencrypted") !== null;
    assert.equal(warned(false, "ws://192.168.1.20:8000/v1/realtime"), true);
    for (const destination of ["ws://127.0.0.1:8000/v1/realtime", "ws://localhost:8000/v1/realtime", "ws://[::1]:8000/v1/realtime", "wss://192.168.1.20/v1/realtime"]) {
        assert.equal(warned(false, destination), false, destination);
    }
    assert.equal(warned(true), false, "a cloud service is reached with wss://");
});

test("sharing a whole monitor warns that everything on it is sent", async context => {
    const draw = await dialogs(context);
    const monitor = "talk_ai.screen_consent.monitor";
    assert.ok(find(draw(true, "monitor"), node => node.type === "p" && node.props.children === monitor));
    assert.equal(find(draw(true, "window"), node => node.type === "p" && node.props.children === monitor), null);
    assert.ok(find(draw(true, "monitor"), node => node.type === "dd" && node.props.children === "talk_ai.screen.source.monitor"));
});
