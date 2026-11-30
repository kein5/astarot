import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { componentName, drawWith, find, findIn, hooks, loadModule, nodesIn, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import * as talkAi from "../../../../../../logics/talk_ai/talkAi.ts";
import { INITIAL_VIEW } from "../../../../../../logics/talk_ai/talkView.ts";
import type { TalkView } from "../../../../../../logics/talk_ai/talkView.ts";
import type { TalkProvider } from "../../../../../../logics/talk_ai/talkAi.ts";

// The Talk AI page (#388), drawn with stand-ins for what it reads: the session's view, the saved
// settings and the shared rows, which keep their props.

const t = (key: string) => key;
const provider = (id: string, cloud: boolean, vision = true, model: string | null = null): TalkProvider => ({ id, name: id, vision, cloud,
    destination: cloud ? "wss://api" : "ws://127.0.0.1:8091", recommended_model: null, minimum_gpu_memory_gib: null, recommended_gpu_memory_gib: null,
    model, direct_client: id === "gemini" });
const CATALOG = [provider("openai", true), provider("omni", false)];

async function talkPage(context: TestContext, view: Partial<TalkView> = {}, chosen = "openai", saved: Record<string, unknown> = {}) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const keys: (string | null)[] = [];
    const checks: string[] = [];
    const shown: TalkView = { ...INITIAL_VIEW, catalog: CATALOG, key: { configured: false, stored: false }, ...view };
    const setting = (data: unknown) => ({ state: "ok", data });
    const module = await loadModule<typeof import("./TalkAi.tsx")>(new URL("./TalkAi.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { isTauri: () => false },
        "@tauri-apps/plugin-opener": { openUrl: async () => {} },
        "@useI18n": { useI18n: () => ({ t }) },
        "@useStdoutToPython": { useStdoutToPython: () => ({ asyncStdoutToPython: async () => true }) },
        "@logics_configs": {
            useExperimentalFeature: (id: string) => saved.proxy === true && id === "talk_ai_proxy",
            useTalkAi: () => ({ currentTalkAiProvider: setting(chosen), setTalkAiProvider: async () => {}, currentTalkAiLocalUrl: setting("ws://127.0.0.1:8091/v1/realtime"),
                setTalkAiLocalUrl: async () => {}, currentTalkAiScreenIntervalMs: setting(1000), setTalkAiScreenIntervalMs: async () => {},
                currentTalkAiScreenLongEdge: setting(1024), setTalkAiScreenLongEdge: async () => {}, currentTalkAiScreenDetail: setting("auto"), setTalkAiScreenDetail: async () => {},
                currentTalkAiGeminiModel: setting(saved.gemini_model ?? ""), setTalkAiGeminiModel: async () => {},
                currentTalkAiVoice: setting(saved.voice ?? ""), setTalkAiVoice: async () => {},
                currentTalkAiInstructions: setting(saved.instructions ?? ""), setTalkAiInstructions: async () => {} }),
            useSaveButtonLogic: (request: { variable: unknown }) => ({ variable: request.variable, onChangeFunction: "change", saveFunction: "save", leaveFunction: "leave", revert: "revert", error: null }),
        },
        "@ui_configs": { openai_auth_key_url: "https://platform.openai.com/api-keys" },
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ settings: { routing: "managed" } }) },
        "../../../../../../logics/talk_ai/useTalkAiSession.ts": { useTalkAiSession: () => ({ view: shown, setKey: async (key: string | null) => { keys.push(key); },
            checkLocal: async (destination: string) => { checks.push(destination); },
            stop: async () => {}, interrupt: async () => {}, endTurn: async () => {}, setOutput: () => {}, stopScreen: async () => {}, setSource: () => {} }) },
        "../../../../../../logics/talk_ai/talkAi.ts": talkAi,
        "../_components": { SectionLabelComponent: "section-label" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_components/form_row/FormRow": { FormRow: "row" },
        "../_components/page_pointer/PagePointer": { PageLinkButton: "page-link" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/setup_section/SetupSection": { SetupSection: "setup" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_templates/Templates": { EntryWithSaveButtonContainer: "entry" },
        "../advanced_settings/catalogLayout": { CatalogFacts: "catalog-facts", CatalogList: "ul", CatalogState: "catalog-state",
            useCatalogLayout: () => "list" },
        "./TalkAiDialogs": { TalkAiConsentDialog: "consent-dialog", TalkAiScreenDialog: "screen-dialog" },
        "./TalkAiProxy": { TalkAiProxy: "proxy-section" },
    });
    // The page's own parts, drawn as React would, level by level.
    const drawAll = (node: unknown): TreeNode[] => nodesIn(node).flatMap(part => typeof part.type === "function" ? [part, ...drawAll(drawWith(runtime, part))] : [part]);
    const tree = () => drawAll(runtime.render(module.TalkAi));
    return { tree, keys, checks, runtime };
}

const partNamed = (nodes: TreeNode[], name: string) => {
    const part = nodes.find(node => componentName(node) === name);
    assert.ok(part, name);
    return part;
};

// #1266 ★17: whom to talk with, in the speech recognition page's order: the local group and its
// server's address, then the API group and its key, each under its cards whichever is chosen.
test("the local group comes first with its address, then the API group with its key, each on the settings group's ground", async context => {
    for (const chosen of ["openai", "omni"]) {
        const page = await talkPage(context, {}, chosen);
        const nodes = page.tree();
        const groups = nodes.filter(node => node.props?.["data-catalog-group"]);
        assert.deepEqual(groups.map(group => group.props["data-catalog-group"]), ["local", "api"], chosen);
        const setting = (group: TreeNode) => {
            const ground = findIn(group, node => node.props?.["data-settings-group"] === true, "the setting's ground");
            return nodesIn(ground).filter(node => ["KeyRow", "LocalUrlRow"].includes(componentName(node) ?? "")).map(componentName);
        };
        assert.deepEqual(groups.map(setting), [["LocalUrlRow"], ["KeyRow"]], chosen);
    }
});

// #1266 K-1: the key saves by itself, on Enter or when focus leaves the field; no Save button.
test("the key has no Save button and is kept on Enter or when the field is left", async context => {
    const page = await talkPage(context);
    // The row as the key's component draws it now, with what was typed so far.
    const keyRow = () => findIn(drawWith(page.runtime, partNamed(page.tree(), "KeyRow")), node => node.type === "row");
    const row = keyRow();
    const buttons = nodesIn(row.props.actions).filter(node => node.type === kitStandIns.Button).map(node => node.props.children);
    assert.ok(!buttons.includes("talk_ai.key.save"), "no Save");
    const field = findIn(row, node => node.type === kitStandIns.TextField);
    field.props.onChange({ target: { value: " sk-typed " } });
    findIn(keyRow(), node => node.type === kitStandIns.TextField).props.onBlur();
    assert.deepEqual(page.keys, ["sk-typed"]);
    // An empty field keeps nothing when it is left.
    findIn(keyRow(), node => node.type === kitStandIns.TextField).props.onBlur();
    assert.deepEqual(page.keys, ["sk-typed"]);
});

// #1266 K-5: a missing key is said by the card's state and by why Start waits, once each.
test("a missing key is said by the card's state and under Start, and nowhere else", async context => {
    const page = await talkPage(context);
    const nodes = page.tree();
    const words = (key: string) => nodes.filter(node => node.props?.children === key || node.props?.status === key);
    assert.equal(words("talk_ai.state_help.not_set").length, 0);
    assert.equal(words("talk_ai.key.none").length, 0, "the key row says nothing while there is no key");
    const card = nodes.find(node => node.props?.["data-catalog-item"] === "openai");
    assert.ok(card);
    assert.equal(find(card, node => node.type === "dt" && node.props.children === "talk_ai.fact.key"), null, "no key fact without a key");
    assert.equal(findIn(card, node => node.type === "catalog-state").props.children, "talk_ai.state.not_set");
    const reason = nodes.find(node => node.props?.children === "talk_ai.start_needs_key");
    assert.ok(reason);
    assert.match(String(reason.props.className), /\breason\b/);
    assert.match(String(reason.props.className), /\bcontrol_column\b/);
    // With a key kept: where it is kept, on the card and on the row.
    const kept = await talkPage(context, { key: { configured: true, stored: true } });
    const keptNodes = kept.tree();
    const keptCard = keptNodes.find(node => node.props?.["data-catalog-item"] === "openai");
    assert.ok(keptCard);
    assert.ok(find(keptCard, node => node.type === "dd" && node.props.children === "talk_ai.key.stored"));
    const keyRow = drawWith(kept.runtime, partNamed(keptNodes, "KeyRow"));
    assert.equal(findIn(keyRow, node => node.type === "row").props.status, "talk_ai.key.stored");
});

// #1266 K-3: Start and the screen's start sit in the control column, at the rows' right end.
test("the conversation's and the screen's buttons sit in the control column", async context => {
    const page = await talkPage(context);
    const nodes = page.tree();
    for (const words of ["talk_ai.start", "talk_ai.screen.start"]) {
        const holder = nodes.find(node => String(node.props?.className ?? "").includes("actions")
            && find(node, item => item.type === kitStandIns.Button && item.props.children === words) !== null);
        assert.ok(holder, words);
        assert.match(String(holder.props.className), /\bcontrol_column\b/, words);
    }
});

// #1499, PR #1497 ★3: a returning user comes to talk. The conversation and the screen come first, in
// sight; whom to talk with and how to reach it are in a setup fold under them, open while the chosen
// partner is not set up, whose line names the partner and what is set.
test("the conversation and the screen come first, and the partners' fold opens while the chosen one is not set up", async context => {
    const order = (nodes: TreeNode[]) => nodes.map(node => node.props?.["data-setting-id"]).filter(id => typeof id === "string" && id.startsWith("talk_ai"));
    const page = await talkPage(context);
    const nodes = page.tree();
    assert.deepEqual(order(nodes), ["talk_ai", "talk_ai_conversation", "talk_ai_screen", "talk_ai_providers", "talk_ai_key", "talk_ai_behavior"]);
    const fold = nodes.find(node => node.type === "setup");
    assert.ok(fold);
    assert.deepEqual([fold.props.title, fold.props.needed, fold.props.status], ["talk_ai.providers.title", true, "talk_ai.providers.status"]);
    assert.equal(nodes.find(node => node.type === "catalog-layout-switch"), undefined, "no layout switch for a few cards (#1540)");
    // Set up (a key kept): the fold may stay closed.
    const kept = await talkPage(context, { key: { configured: true, stored: true } });
    assert.equal(kept.tree().find(node => node.type === "setup")?.props.needed, false);
    // A server of one's own needs nothing more than its address.
    const local = await talkPage(context, {}, "omni");
    assert.equal(local.tree().find(node => node.type === "setup")?.props.needed, false);
});

// #1524: nothing is checked before a start, so no card says "Ready". An API with its key says the key
// is set; a server of one's own says its address is set and not checked. #1540: a card is chosen with
// "Choose this partner", and the chosen card offers Start, which asks for the same consent.
test("cards say what is set, not that it is ready, and the chosen card starts the conversation", async context => {
    const page = await talkPage(context, { key: { configured: true, stored: true } });
    const nodes = page.tree();
    const card = (id: string) => {
        const found = nodes.find(node => node.props?.["data-catalog-item"] === id);
        assert.ok(found, id);
        return found;
    };
    const state = (id: string) => findIn(card(id), node => node.type === "catalog-state").props.children;
    assert.equal(state("openai"), "talk_ai.state.in_use");
    assert.equal(state("omni"), "talk_ai.state.address_set");
    assert.ok(!nodes.some(node => node.props?.children === "talk_ai.state.ready"));
    const buttonOf = (id: string) => findIn(card(id), node => node.type === kitStandIns.Button);
    assert.equal(buttonOf("omni").props.children, "talk_ai.use");
    const start = buttonOf("openai");
    assert.equal(start.props.children, "talk_ai.start");
    assert.equal(start.props.disabled, false);
    start.props.onClick();
    assert.ok(page.tree().some(node => node.type === "consent-dialog"), "the start asks for consent");
    // Not the chosen one: an API with its key says the key is set.
    const other = await talkPage(context, { key: { configured: true, stored: true } }, "omni");
    const openai = other.tree().find(node => node.props?.["data-catalog-item"] === "openai");
    assert.ok(openai);
    assert.equal(findIn(openai, node => node.type === "catalog-state").props.children, "talk_ai.state.key_set");
});

// #1524 (decided on 2026-11-30 in PR #1555, Decisions needed 1): a server of one's own is checked
// only when its card's "Check connection" is pressed. Until then it says its address is not
// checked; after, whether it answered at that address, and why not, leading with whether it runs.
test("a server of one's own says it answered only after the user checked it from its card", async context => {
    const LOCAL = "ws://127.0.0.1:8091";
    const KEPT = { key: { configured: true, stored: true } };
    const card = (nodes: TreeNode[], id: string) => {
        const found = nodes.find(node => node.props?.["data-catalog-item"] === id);
        assert.ok(found, id);
        return found;
    };
    const state = (nodes: TreeNode[]) => findIn(card(nodes, "omni"), node => node.type === "catalog-state").props.children;
    const checkButton = (nodes: TreeNode[], id = "omni") => nodesIn(card(nodes, id))
        .find(node => node.type === kitStandIns.Button && node.props.children === "config_page.common.connection_check.button_label");
    const line = (nodes: TreeNode[]) => find(card(nodes, "omni"), node => node.type === "p" && node.props?.["data-check"] !== undefined);

    const unchecked = await talkPage(context, KEPT);
    const nodes = unchecked.tree();
    assert.equal(state(nodes), "talk_ai.state.address_set");
    assert.equal(line(nodes), null, "nothing is said of a server nobody checked");
    assert.equal(checkButton(nodes, "openai"), undefined, "an API's card has no check");
    assert.deepEqual(unchecked.checks, [], "drawing the page checks nothing");
    const check = checkButton(nodes);
    assert.ok(check);
    assert.equal(check.props.disabled, false);
    check.props.onClick();
    assert.deepEqual(unchecked.checks, [LOCAL], "the check is for the address the card shows");

    const checking = (await talkPage(context, { ...KEPT, check: { destination: LOCAL, phase: "checking", error: null } })).tree();
    assert.equal(state(checking), "talk_ai.state.checking");
    assert.equal(checkButton(checking)?.props.disabled, true, "one check at a time");

    const answered = (await talkPage(context, { ...KEPT, check: { destination: LOCAL, phase: "answered", error: null } })).tree();
    assert.equal(state(answered), "talk_ai.state.answered");
    assert.deepEqual([line(answered)?.props.role, line(answered)?.props.children], ["status", "talk_ai.check_answered"]);

    const silent = (await talkPage(context, { ...KEPT, check: { destination: LOCAL, phase: "no_answer", error: "talk_unreachable" } })).tree();
    assert.equal(state(silent), "talk_ai.state.no_answer");
    assert.equal(line(silent)?.props.role, "alert");
    assert.deepEqual(line(silent)?.props.children, talkAi.errorKeys("talk_unreachable", true), "whether the server runs comes first");

    // A check of another address says nothing of this one.
    const moved = (await talkPage(context, { ...KEPT, check: { destination: "ws://127.0.0.1:9000", phase: "answered", error: null } })).tree();
    assert.equal(state(moved), "talk_ai.state.address_set");
    assert.equal(line(moved), null);

    // Chosen, the card says it is in use; the partner's line says what the check found.
    const chosen = (await talkPage(context, { check: { destination: LOCAL, phase: "answered", error: null } }, "omni")).tree();
    assert.equal(state(chosen), "talk_ai.state.in_use");
    const partner = chosen.find(node => node.type === "row" && node.props.label === "talk_ai.partner.label");
    assert.equal(partner?.props.status, "talk_ai.state.answered");

    // Nothing is checked beside an open conversation.
    const open = (await talkPage(context, { ...KEPT, status: talkAi.readStatus({ session_id: 3, provider_id: "openai", phase: "ready" }) })).tree();
    assert.equal(checkButton(open)?.props.disabled, true);
});

// #1499: the phase is an environment readout whose tone repeats the words; starting and connecting
// show the working mark. A server of one's own that does not answer leads with whether it runs (#1524).
test("the conversation's phase is a readout, and a local server's failure asks first whether it runs", async context => {
    const readout = (nodes: TreeNode[]) => {
        const found = nodes.find(node => node.type === "readout");
        assert.ok(found);
        return found;
    };
    const connecting = await talkPage(context, { status: talkAi.readStatus({ session_id: 2, provider_name: "omni", phase: "connecting" }) }, "omni");
    assert.deepEqual([readout(connecting.tree()).props.tone, readout(connecting.tree()).props.progress], ["warning", "working"]);
    const failed = await talkPage(context, { status: talkAi.readStatus({ session_id: 2, provider_id: "omni", phase: "failed", error: "talk_unreachable" }) }, "omni");
    const words = findIn(readout(failed.tree()), node => node.type === "p").props.children;
    assert.equal(readout(failed.tree()).props.tone, "failed");
    assert.equal(words, "talk_ai.status.failed");
    assert.deepEqual(talkAi.errorKeys("talk_unreachable", true),
        ["talk_ai.errors_local.talk_unreachable", "talk_ai.errors.talk_unreachable", "talk_ai.errors.other"]);
    assert.deepEqual(talkAi.errorKeys("talk_unreachable"), ["talk_ai.errors.talk_unreachable", "talk_ai.errors.other"]);
});

// #1499: how often, how large and how closely the screen is read are set once: they are in 「詳細設定」,
// whose line shows the values in use; where the screen comes from and its start stay in sight.
test("the screen's interval, size and detail are folded under a line of the values in use", async context => {
    const nodes = (await talkPage(context)).tree();
    const screen = nodes.find(node => node.props?.["data-setting-id"] === "talk_ai_screen");
    assert.ok(screen);
    const fold = findIn(screen, node => node.type === "advanced");
    assert.equal(fold.props.status, "talk_ai.screen.summary");
    const labels = (node: TreeNode) => nodesIn(node).filter(row => row.type === "row").map(row => row.props.label);
    assert.deepEqual(labels(fold), ["talk_ai.screen.interval.label", "talk_ai.screen.long_edge.label", "talk_ai.screen.detail.label"]);
    const outside = labels(screen).filter(label => !labels(fold).includes(label));
    assert.deepEqual(outside, ["talk_ai.screen.source.label"]);
});

// #1504 (PR #1497 ★4): Gemini Live needs its own key and a model the user names; its card says how
// it is reached, and its key and model are set under the API group. The voice and the instructions
// are folded, with a line that says what is in use.
test("Gemini Live has its own key and a named model, and the voice and instructions are folded", async context => {
    const withGemini = (model: string) => [...CATALOG, provider("gemini", true, true, model)];
    const state = async (view: Partial<TalkView>, model: string) => {
        const nodes = (await talkPage(context, { catalog: withGemini(model), ...view }, "openai")).tree();
        const card = nodes.find(node => node.props?.["data-catalog-item"] === "gemini");
        assert.ok(card);
        return { nodes, card, state: findIn(card, node => node.type === "catalog-state").props.children };
    };
    assert.equal((await state({ key: { configured: true, stored: true } }, "")).state, "talk_ai.state.not_set", "the OpenAI key is not Gemini's");
    assert.equal((await state({ geminiKey: { configured: true, stored: true } }, "")).state, "talk_ai.state.no_model");
    const ready = await state({ geminiKey: { configured: true, stored: true } }, "live-model");
    assert.equal(ready.state, "talk_ai.state.key_set");
    assert.ok(find(ready.card, node => node.type === "dd" && node.props.children === "talk_ai.fact.direct_client"), "how it is reached");
    assert.ok(find(ready.card, node => node.type === "dd" && node.props.children === "live-model"));
    const api = ready.nodes.find(node => node.props?.["data-catalog-group"] === "api");
    assert.ok(api);
    const ground = findIn(api, node => node.props?.["data-settings-group"] === true);
    assert.deepEqual(nodesIn(ground).filter(node => ["KeyRow", "GeminiModelRow"].includes(componentName(node) ?? ""))
        .map(node => [componentName(node), node.props.slot ?? "openai"]), [["KeyRow", "openai"], ["KeyRow", "gemini"], ["GeminiModelRow", "openai"]]);
    // The voice and the instructions, folded under a line of what is in use.
    const behavior = ready.nodes.find(node => node.props?.["data-setting-id"] === "talk_ai_behavior");
    assert.ok(behavior);
    const fold = findIn(behavior, node => node.type === "setup");
    assert.deepEqual([fold.props.title, fold.props.status], ["talk_ai.behavior.title", "talk_ai.behavior.status"]);
    assert.deepEqual(nodesIn(fold).filter(node => node.type === "entry").map(node => node.props.setting_id), ["talk_ai.voice", "talk_ai.instructions"]);
    // Chosen without its model, Start says what it waits for.
    const waiting = (await talkPage(context, { catalog: withGemini(""), geminiKey: { configured: true, stored: true } }, "gemini")).tree();
    assert.ok(waiting.some(node => node.props?.children === "talk_ai.start_needs_model"));
});

// #1564: the proxy conversation's section is there only while its experimental feature is on.
test("the proxy conversation's section shows only while its experimental feature is on", async context => {
    const off = await talkPage(context);
    assert.equal(off.tree().some(node => node.type === "proxy-section"), false);
    const on = await talkPage(context, {}, "openai", { proxy: true });
    const nodes = on.tree();
    const sections = nodes.filter(node => node.props?.["data-setting-id"] === "talk_ai_conversation" || node.type === "proxy-section" || node.props?.["data-setting-id"] === "talk_ai_screen");
    assert.deepEqual(sections.map(node => node.type === "proxy-section" ? "proxy" : node.props["data-setting-id"]), ["talk_ai_conversation", "proxy", "talk_ai_screen"]);
});
