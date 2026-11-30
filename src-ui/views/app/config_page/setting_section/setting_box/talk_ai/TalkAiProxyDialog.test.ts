import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { find, hooks, kitStandIns, loadModule, nodesIn } from "../../../../../../logics/test/hookHarness.ts";
import * as talkAiProxy from "../../../../../../logics/talk_ai/talkAiProxy.ts";
import type { ProxyReadiness } from "../../../../../../logics/talk_ai/talkAiProxy.ts";

// The proxy conversation's consent (#1564): what goes where and how to stop, at every start; the
// three checks of the first-run notice before the first one, recorded before the start.

const readiness = (acknowledged: boolean, cloud = false): ProxyReadiness => ({ backend: cloud ? "openai" : "local", providerName: "Local server",
    destination: cloud ? "https://api.openai.com/v1" : "http://127.0.0.1:11434/v1", cloud, missing: [], noticeAcknowledged: acknowledged });

async function dialog(context: TestContext, shown: ProxyReadiness, chatbox = false, avatar = true) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const asked: unknown[] = [];
    const module = await loadModule<typeof import("./TalkAiProxyDialog.tsx")>(new URL("./TalkAiProxyDialog.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
        "@logics_configs": { useTalkAi: () => ({ currentTalkAiProxyOptions: { state: "ok", data: { chatbox, avatar_parameter: avatar } },
            setTalkAiProxyNoticeAck: async (version: number) => { asked.push(["ack", version]); return { status: 200, result: version }; } }) },
        "../../../../../../logics/common/useConsentDialog": { useConsentDialog: () => ({ dialog: { current: null }, close: () => {} }) },
        "../../../../../../logics/talk_ai/useTalkAiProxy.ts": { useTalkAiProxy: () => ({ start: async (given: ProxyReadiness) => { asked.push(["start", given.destination]); return true; } }) },
        "../../../../../../logics/talk_ai/talkAiProxy.ts": talkAiProxy,
    });
    const draw = () => runtime.render(module.TalkAiProxyDialog, { readiness: shown, onClose: () => {} });
    const agree = () => nodesIn(draw()).find(node => node.type === kitStandIns.Button && node.props.children === "talk_ai.proxy.consent.agree");
    return { draw, agree, asked };
}

const settle = () => new Promise(resolve => setTimeout(resolve, 0));

test("the first start needs the three checks, and records them before it starts", async context => {
    const s = await dialog(context, readiness(false));
    assert.ok(find(s.draw(), node => node.props?.["data-consent"] === "first_run"));
    assert.equal(s.agree()?.props.disabled, true);
    const boxes = () => nodesIn(s.draw()).filter(node => node.type === "input" && node.props.type === "checkbox");
    assert.equal(boxes().length, 3);
    for (let i = 0; i < 3; i += 1) {
        boxes()[i].props.onChange({ target: { checked: true } });
        assert.equal(s.agree()?.props.disabled, i < 2, `after ${i + 1} checks`);
    }
    s.agree()?.props.onClick();
    await settle();
    assert.deepEqual(s.asked, [["ack", talkAiProxy.NOTICE_VERSION], ["start", "http://127.0.0.1:11434/v1"]]);
});

test("a later start asks only for the consent, and says what the destination costs and how people are told", async context => {
    const s = await dialog(context, readiness(true, true), true);
    assert.equal(find(s.draw(), node => node.props?.["data-consent"] === "first_run"), null);
    assert.ok(find(s.draw(), node => node.props?.["data-consent"] === "cloud"));
    const disclosure = find(s.draw(), node => node.props?.["data-fact"] === "disclosure");
    assert.ok(disclosure && find(disclosure, node => node.props?.children === "talk_ai.proxy.consent.disclosure_avatar"), "with the avatar's badge");
    const without = await dialog(context, readiness(true, true), true, false);
    const told = find(without.draw(), node => node.props?.["data-fact"] === "disclosure");
    assert.ok(told && find(told, node => node.props?.children === "talk_ai.proxy.consent.disclosure_chatbox"), "without it");
    // Cancel is where the focus starts.
    const cancel = nodesIn(s.draw()).find(node => node.type === kitStandIns.Button && node.props.children === "talk_ai.proxy.consent.cancel");
    assert.equal(cancel?.props.autoFocus, true);
    assert.equal(s.agree()?.props.disabled, false);
    s.agree()?.props.onClick();
    await settle();
    assert.deepEqual(s.asked, [["start", "https://api.openai.com/v1"]]);
});
