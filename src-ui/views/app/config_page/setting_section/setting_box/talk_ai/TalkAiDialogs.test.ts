import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { find, hooks, loadModule } from "../../../../../../logics/test/hookHarness.ts";
import * as talkAi from "../../../../../../logics/talk_ai/talkAi.ts";
import type { TalkProvider } from "../../../../../../logics/talk_ai/talkAi.ts";

// The screen's consent (#1499): what is sent is said before the consent, with how closely a cloud
// service reads each picture, which its cost and what it can read depend on.

const provider = (cloud: boolean, direct = false): TalkProvider => ({ id: cloud ? "openai" : "omni", name: "partner", vision: true, cloud,
    destination: cloud ? "wss://api" : "ws://127.0.0.1:8091", recommended_model: null, minimum_gpu_memory_gib: null, recommended_gpu_memory_gib: null,
    model: null, direct_client: direct });

async function dialogs(context: TestContext) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const module = await loadModule<typeof import("./TalkAiDialogs.tsx")>(new URL("./TalkAiDialogs.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
        "../../../../../../logics/common/useConsentDialog": { useConsentDialog: () => ({ dialog: { current: null }, close: () => {} }) },
        "../../../../../../logics/talk_ai/useTalkAiSession.ts": { useTalkAiSession: () => ({ start: async () => true, share: () => {} }) },
        "../../../../../../logics/talk_ai/talkAi.ts": talkAi,
    });
    const draw = (cloud: boolean) => runtime.render(module.TalkAiScreenDialog,
        { provider: provider(cloud), source: "window", interval: 1000, edge: 1024, detail: "low", onClose: () => {} });
    const consent = (direct: boolean) => runtime.render(module.TalkAiConsentDialog,
        { provider: provider(true, direct), output: "headphones", device: null, onClose: () => {} });
    return Object.assign(draw, { consent });
}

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
