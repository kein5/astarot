import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, kitStandIns, loadModule, findIn, nodesIn, stubGlobals, unchecked } from "../../logics/test/hookHarness.ts";
import { deferred, flush } from "../../logics/test/bridgeHarness.ts";
import * as status from "../../logics/companion/status.ts";
import type { CompanionStatus, TalkAiState } from "../../logics/companion/status.ts";
import type { CompanionBridge } from "../../logics/companion/bridge.ts";
import * as themes from "../../logics/theme/themes.ts";

// The Talk AI sending pill (#1501): shown by the shell while no ASTAROT window is on screen, it says
// what leaves the PC and ends the conversation in one press. It reads what the main window reported.

// How the test answers the pill's language changes, reads and requests, when it answers them itself;
// listen is the error the shell refuses the pill's listener with.
type Held = { changeLanguage?: (language: string) => Promise<void>; status?: () => Promise<unknown>; request?: () => Promise<void>;
    listen?: Error };

async function setup(context: TestContext, held: Held = {}) {
    const runtime = hooks(), requests: string[] = [], languages: string[] = [];
    // The main window's language.
    let language = "en";
    const callbacks: { changed?: () => void } = {};
    let talk: TalkAiState | undefined;
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { document: { documentElement: { style: { setProperty: () => {}, removeProperty: () => {} } } } });
    const i18n = { language: "en", changeLanguage: async (next: string) => {
        languages.push(next);
        await held.changeLanguage?.(next);
        i18n.language = next;
    } };
    // Test data: only what the pill reads of the status, and of the bridge what it calls.
    const bridge = unchecked<CompanionBridge>({
        status: async () => unchecked<CompanionStatus>(held.status ? await held.status() : { language, theme: null, talk_ai: talk }),
        request: async (action: string) => { requests.push(action); await held.request?.(); },
        onChanged: async (callback: () => void) => {
            if (held.listen) throw held.listen;
            callbacks.changed = callback; return () => {};
        },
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
    return { render, tell, requests, languages, speak: (next: string) => { language = next; } };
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

const open = { ...status.NO_TALK_AI, active: true, ready: true, sending_audio: true, sending_screen: false, provider_name: "OpenAI Realtime" };

test("the pill speaks the main window's language, and says the conversation is connecting until it is ready", async context => {
    const s = await setup(context);
    s.speak("ja");
    await s.tell({ ...open, ready: false });
    assert.deepEqual(s.languages, ["ja"]);
    assert.equal(s.render()?.props["data-talk-ai-pill"], "connecting");
    await s.tell(open);
    assert.equal(s.render()?.props["data-talk-ai-pill"], "sending");
});

test("a state that comes while the language changes is dropped once a newer one has come", async context => {
    const language = deferred<void>();
    let holding = false;
    const s = await setup(context, { changeLanguage: () => holding ? language.promise : Promise.resolve() });
    holding = true;
    // The conversation opens in Japanese, then ends back in English before the language has changed.
    s.speak("ja");
    await s.tell(open);
    assert.deepEqual(s.languages, ["ja"]);
    s.speak("en");
    await s.tell(undefined);
    language.resolve();
    await flush();
    assert.equal(s.render(), null, "the ended conversation stays ended");
});

test("a read or an end the main window does not take is only warned about", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const refused = new Error("the main window is gone");
    let failing = false;
    const s = await setup(context, { request: async () => { throw refused; },
        status: async () => { if (failing) throw refused; return { language: "en", theme: null, talk_ai: open }; } });
    await s.tell(open);
    findIn(s.render(), node => node.type === kitStandIns.Button).props.onClick();
    await flush();
    failing = true;
    await s.tell(open);
    assert.deepEqual(warn.mock.calls, [["Talk AI could not be ended", refused], ["Talk AI pill could not read the state", refused]]);
    assert.equal(s.render()?.props["data-talk-ai-pill"], "sending", "it keeps showing the conversation");
});

// #1645 ★2: a pill the shell gives no listener never reads the state. It says so in the console and
// stays hidden, as it is before its first read.
test("a listener the shell does not set up is warned about; the pill reads nothing and stays hidden", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const refused = new Error("the shell refused the subscription");
    let reads = 0;
    const s = await setup(context, { listen: refused, status: async () => { reads++; return { language: "en", theme: null, talk_ai: open }; } });
    assert.deepEqual(warn.mock.calls, [["Talk AI pill could not listen for changes to the state", refused]]);
    assert.equal(reads, 0, "the state is not read");
    assert.equal(s.render(), null);
});
