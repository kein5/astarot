import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, nodesIn } from "../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../logics/test/hookHarness.ts";
import { readLocale, textAt } from "../../logics/test/locales.ts";
import { NO_TALK_AI } from "../../logics/companion/status.ts";
import type { TalkAiState } from "../../logics/companion/status.ts";

// What an open Talk AI conversation says it sends (#1501), in the words of the English locale. The
// strip's controls are in CompanionPanel.test.ts, the pill in TalkAiPill.test.ts.

const english = readLocale("en");
const t = (key: string, options: Record<string, unknown> = {}) => textAt(english, key).replace(/\{\{(\w+)\}\}/g, (_, name: string) => String(options[name]));

async function sending(talk: TalkAiState) {
    const runtime = hooks();
    const mark = await loadModule(new URL("./ProxyStateMark.tsx", import.meta.url), runtime, {});
    const { TalkAiSending } = await loadModule<typeof import("./TalkAiStrip.tsx")>(new URL("./TalkAiStrip.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t }) },
        "./ProxyStateMark.tsx": mark,
    });
    const words: TreeNode = TalkAiSending({ talk });
    const parts = nodesIn(words).filter(node => node.type === "span");
    return { partner: parts[0].props.children, sent: parts.slice(1).map(node => [node.props["data-sent"], node.props.children]) };
}

const open = { ...NO_TALK_AI, active: true, provider_name: "OpenAI Realtime" };

test("an open conversation names its service and each thing that leaves the PC: the voice, the screen and the virtual mic", async () => {
    assert.deepEqual(await sending({ ...open, ready: true, sending_audio: true, sending_screen: true, share_output: true }), {
        partner: "Talking with OpenAI Realtime",
        sent: [["voice", "Sending voice"], ["screen", "Sending screen"], ["virtual_mic", "Playing to the virtual mic"]],
    });
    assert.deepEqual(await sending({ ...open, ready: true, sending_screen: true }), {
        partner: "Talking with OpenAI Realtime", sent: [["screen", "Sending screen"]],
    });
});

test("while the conversation connects, it says so and sends neither the voice nor the screen yet", async () => {
    assert.deepEqual(await sending({ ...open, sending_audio: true, sending_screen: true }), {
        partner: "Connecting to OpenAI Realtime…", sent: [],
    });
    // Playing the answers to the virtual mic is said while connecting too.
    assert.deepEqual((await sending({ ...open, sending_screen: true, share_output: true })).sent, [["virtual_mic", "Playing to the virtual mic"]]);
});
