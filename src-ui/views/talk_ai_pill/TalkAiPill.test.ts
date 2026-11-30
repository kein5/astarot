import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, kitStandIns, loadModule, findIn, nodesIn, stubGlobals, unchecked } from "../../logics/test/hookHarness.ts";
import { flush } from "../../logics/test/bridgeHarness.ts";
import * as status from "../../logics/companion/status.ts";
import type { CompanionStatus, TalkAiState } from "../../logics/companion/status.ts";
import type { CompanionBridge } from "../../logics/companion/bridge.ts";
import * as themes from "../../logics/theme/themes.ts";

// The Talk AI sending pill (#1501): shown by the shell while no ASTAROT window is on screen, it says
// what leaves the PC and ends the conversation in one press. It reads what the main window reported.

async function setup(context: TestContext) {
    const runtime = hooks(), requests: string[] = [];
    const callbacks: { changed?: () => void } = {};
    let talk: TalkAiState | undefined;
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { document: { documentElement: { style: { setProperty: () => {}, removeProperty: () => {} } } } });
    const i18n = { language: "en", changeLanguage: async (language: string) => { i18n.language = language; } };
    // Test data: only what the pill reads of the status, and of the bridge what it calls.
    const bridge = unchecked<CompanionBridge>({
        status: async () => unchecked<CompanionStatus>({ language: "en", theme: null, talk_ai: talk }),
        request: async (action: string) => { requests.push(action); },
        onChanged: async (callback: () => void) => { callbacks.changed = callback; return () => {}; },
    });
    const i18nStandIn = { "@useI18n": { useI18n: () => ({ t: (key: string, options?: Record<string, unknown>) => options?.name ? `${key}:${options.name}` : key, i18n }) } };
    const mark = await loadModule(new URL("../companion_panel/ProxyStateMark.tsx", import.meta.url), runtime, {});
    const strip = await loadModule(new URL("../companion_panel/TalkAiStrip.tsx", import.meta.url), runtime, { ...i18nStandIn, "./ProxyStateMark.tsx": mark });
    const { TalkAiPill } = await loadModule<typeof import("./TalkAiPill.tsx")>(new URL("./TalkAiPill.tsx", import.meta.url), runtime, {
        ...i18nStandIn,
        "../../logics/companion/bridge.ts": { companionBridge: bridge },
        "../../logics/companion/status.ts": status,
        "../../logics/theme/themes.ts": themes,
        "../../logics/theme/startupTheme.ts": { startupTheme: () => null },
        "../companion_panel/TalkAiStrip.tsx": strip,
    });
    const render = () => runtime.render(TalkAiPill, { bridge });
    const tell = async (next: TalkAiState | undefined) => {
        talk = next;
        callbacks.changed?.();
        await flush();
    };
    render(); await flush();
    return { render, tell, requests };
}

test("the pill shows only an open conversation, says what is sent and ends it", async context => {
    const s = await setup(context);
    assert.equal(s.render(), null, "nothing open");
    await s.tell({ ...status.NO_TALK_AI, active: true, ready: true, sending_audio: true, sending_screen: true, provider_name: "OpenAI Realtime" });
    const pill = s.render();
    assert.equal(pill?.props["data-talk-ai-pill"], "sending");
    assert.equal(pill?.props["aria-label"], "companion.talk_ai.pill:OpenAI Realtime");
    const end = findIn(pill, node => node.type === kitStandIns.Button);
    assert.equal(end.props.tone, "danger");
    assert.equal(nodesIn(pill).filter(node => node.type === kitStandIns.Button).length, 1, "it only ends the conversation");
    end.props.onClick();
    await flush();
    assert.deepEqual(s.requests, ["talk_ai_stop"]);
    await s.tell({ ...status.NO_TALK_AI });
    assert.equal(s.render(), null, "the conversation ended");
});
