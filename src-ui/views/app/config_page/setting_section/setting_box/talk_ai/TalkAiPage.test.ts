import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { componentName, componentOf, find, findIn, hooks, loadModule, nodesIn, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import type { HookRuntime, TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import * as talkAi from "../../../../../../logics/talk_ai/talkAi.ts";
import { AUDIO, GEMINI_KEY, INITIAL_VIEW, KEY, SCREEN, START } from "../../../../../../logics/talk_ai/talkView.ts";
import type { TalkView } from "../../../../../../logics/talk_ai/talkView.ts";
import type { TalkProvider } from "../../../../../../logics/talk_ai/talkAi.ts";

// The Talk AI page (#388), drawn with stand-ins for what it reads: the session's view, the saved
// settings and the shared rows, which keep their props.

const provider = (id: string, cloud: boolean, vision = true, model: string | null = null): TalkProvider => ({ id, name: id, vision, cloud,
    destination: cloud ? "wss://api" : "ws://127.0.0.1:8091", recommended_model: null, minimum_gpu_memory_gib: null, recommended_gpu_memory_gib: null,
    model, direct_client: id === "gemini" });
const CATALOG = [provider("openai", true), provider("omni", false)];

// What a text field asks of useSaveButtonLogic (useSettingsLogics.ts SaveButtonLogicOptions).
interface SaveRequest {
    variable: unknown;
    validate?: (value: string) => string | null;
    refusals?: readonly string[];
}

// Where the page runs: in the app (Tauri) or not, how the system's opener answers, the layout the
// other catalogs use, and the voice settings the virtual microphone is read from.
interface PageOptions {
    tauri?: boolean;
    openUrl?: (url: string) => Promise<void>;
    layout?: "list" | "grid";
    settings?: Record<string, unknown>;
}

async function talkPage(context: TestContext, view: Partial<TalkView> = {}, chosen = "openai", saved: Record<string, unknown> = {}, options: PageOptions = {}) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const keys: (string | null)[] = [], reads: unknown[][] = [];
    // What reached the session, the saved settings and the opener, in order.
    const calls: unknown[][] = [];
    const record = (name: string) => async (...args: unknown[]) => { calls.push([name, ...args]); };
    // Every sentence the page asked for, with the values it gave it; the page is shown the key.
    const said: { key: unknown; values: unknown }[] = [];
    const t = (key: unknown, values?: unknown) => { said.push({ key, values }); return key; };
    const checks: string[] = [];
    // What each text field asked of useSaveButtonLogic: its check and its words for the core's refusals.
    const fields: SaveRequest[] = [];
    const shown: TalkView = { ...INITIAL_VIEW, catalog: CATALOG, key: { configured: false, stored: false }, ...view };
    const setting = (data: unknown) => ({ state: "ok", data });
    // The page's reads go through the session, which says a refusal on the page (#1328): the same
    // function on every render, as the module's.
    const read = async (...args: unknown[]) => { reads.push(args); return true; };
    // Each part keeps its own hooks, as React keeps each component's state: the module's React hands
    // a hook to the runtime of the part being drawn, kept by the part's name, key and slot.
    let drawing = runtime;
    const react = new Proxy(runtime.api, { get: (_target, name) => Reflect.get(drawing.api, name) });
    const module = await loadModule<typeof import("./TalkAi.tsx")>(new URL("./TalkAi.tsx", import.meta.url), runtime, {
        react,
        "@tauri-apps/api/core": { isTauri: () => options.tauri ?? false },
        "@tauri-apps/plugin-opener": { openUrl: options.openUrl ?? record("openUrl") },
        "@useI18n": { useI18n: () => ({ t }) },
        "@logics_configs": {
            useExperimentalFeature: (id: string) => saved.proxy === true && id === "talk_ai_proxy",
            useTalkAi: () => ({ currentTalkAiProvider: setting(chosen), setTalkAiProvider: record("setTalkAiProvider"),
                currentTalkAiLocalUrl: setting("ws://127.0.0.1:8091/v1/realtime"), setTalkAiLocalUrl: record("setTalkAiLocalUrl"),
                currentTalkAiLocalVision: setting(saved.local_vision ?? false), toggleTalkAiLocalVision: record("toggleTalkAiLocalVision"),
                currentTalkAiScreenIntervalMs: setting(saved.interval_ms ?? 1000), setTalkAiScreenIntervalMs: record("setTalkAiScreenIntervalMs"),
                currentTalkAiScreenLongEdge: setting(saved.long_edge ?? 1024), setTalkAiScreenLongEdge: record("setTalkAiScreenLongEdge"),
                currentTalkAiScreenDetail: setting(saved.detail ?? "auto"), setTalkAiScreenDetail: record("setTalkAiScreenDetail"),
                currentTalkAiGeminiModel: setting(saved.gemini_model ?? ""), setTalkAiGeminiModel: record("setTalkAiGeminiModel"),
                currentTalkAiVoice: setting(saved.voice ?? ""), setTalkAiVoice: record("setTalkAiVoice"),
                currentTalkAiInstructions: setting(saved.instructions ?? ""), setTalkAiInstructions: record("setTalkAiInstructions") }),
            // A field with words of its own for the core's refusals says, under it, what its save logic says.
            useSaveButtonLogic: (request: SaveRequest) => {
                fields.push(request);
                return { variable: request.variable, onChangeFunction: "change", saveFunction: "save", leaveFunction: "leave", revert: "revert",
                    error: request.refusals ? `refused in ${request.refusals[0]}` : null };
            },
        },
        "@ui_configs": { openai_auth_key_url: "https://platform.openai.com/api-keys" },
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ settings: options.settings ?? { routing: "managed" } }) },
        "../../../../../../logics/talk_ai/useTalkAiSession.ts": { useTalkAiSession: () => ({ view: shown, read,
            setKey: async (key: string | null, slot?: string) => { keys.push(key); calls.push(["setKey", key, slot]); },
            checkLocal: async (destination: string) => { checks.push(destination); },
            stop: record("stop"), interrupt: record("interrupt"), endTurn: record("endTurn"), stopScreen: record("stopScreen"),
            setOutput: (output: string) => { calls.push(["setOutput", output]); }, setSource: (source: string) => { calls.push(["setSource", source]); } }) },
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
            useCatalogLayout: () => options.layout ?? "list" },
        "./TalkAiDialogs": { TalkAiConsentDialog: "consent-dialog", TalkAiScreenDialog: "screen-dialog" },
        "./TalkAiProxy": { TalkAiProxy: "proxy-section" },
        "./TalkAiAvatar": { TalkAiAvatar: "avatar-section" },
    });
    const runtimes = new Map<string, HookRuntime>();
    const runtimeOf = (part: TreeNode): HookRuntime => {
        const id = [componentName(part), part.key, part.props.slot].join("/");
        const own = runtimes.get(id) ?? hooks();
        if (!runtimes.has(id)) {
            runtimes.set(id, own);
            context.onTestFinished(() => own.unmount());
        }
        return own;
    };
    // One of the page's own parts, drawn as React would, with its own hooks.
    const draw = (part: TreeNode): TreeNode => {
        drawing = runtimeOf(part);
        return drawing.render(componentOf(part), part.props);
    };
    // The page's own parts, drawn level by level.
    const drawAll = (node: unknown): TreeNode[] => nodesIn(node).flatMap(part => typeof part.type === "function" ? [part, ...drawAll(draw(part))] : [part]);
    const tree = () => {
        drawing = runtime;
        return drawAll(runtime.render(module.TalkAi));
    };
    return { tree, draw, keys, reads, checks, calls, said, fields, runtime };
}

const partNamed = (nodes: TreeNode[], name: string) => {
    const part = nodes.find(node => componentName(node) === name);
    assert.ok(part, name);
    return part;
};

// The page asks again for what it shows when it opens, and only then: the key may have been set and
// the local address changed meanwhile.
test("opening the page asks for the catalog, the key, the screen sources and the status once", async context => {
    const page = await talkPage(context);
    page.tree();
    page.tree();
    assert.deepEqual(page.reads, [["/get/data/talk_ai_catalog"], ["/get/data/talk_ai_auth_key"], ["/get/data/talk_ai_screen_sources"], ["/get/data/talk_ai_status"]]);
});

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
            return nodesIn(ground).filter(node => ["KeyRow", "LocalUrlRow", "LocalVisionRow"].includes(componentName(node) ?? "")).map(componentName);
        };
        assert.deepEqual(groups.map(setting), [["LocalUrlRow", "LocalVisionRow"], ["KeyRow"]], chosen);
    }
});

// #1266 K-1: the key saves by itself, on Enter or when focus leaves the field; no Save button.
test("the key has no Save button and is kept on Enter or when the field is left", async context => {
    const page = await talkPage(context);
    // The row as the key's component draws it now, with what was typed so far.
    const keyRow = () => findIn(page.draw(partNamed(page.tree(), "KeyRow")), node => node.type === "row");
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
    const keyRow = kept.draw(partNamed(keptNodes, "KeyRow"));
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
    assert.deepEqual(order(nodes), ["talk_ai", "talk_ai_conversation", "talk_ai_screen", "talk_ai_providers", "talk_ai_local_vision", "talk_ai_key", "talk_ai_behavior"]);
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

// #1328: the page's reads say their own refusal. A refused read of the catalog leaves no card to
// show: the partners' fold says why in place of "loading", and opens for it.
test("a refused read of the catalog is said where the cards would be", async context => {
    // Another read refused after it (the status, read when the page opens too) does not hide it.
    const refused = (await talkPage(context, { catalog: null, catalogError: "talk_request_failed",
        error: { code: "talk_unreachable", endpoint: "/get/data/talk_ai_status" } })).tree();
    const providers = sectionOf(refused, "talk_ai_providers");
    assert.deepEqual(alertIn(providers), talkAi.errorKeys("talk_request_failed"));
    assert.equal(says(providers, "talk_ai.providers.loading"), false);
    assert.equal(refused.find(node => node.type === "setup")?.props.needed, true);
    // While the read waits, the fold says it is loading and says no refusal.
    const loading = (await talkPage(context, { catalog: null })).tree();
    assert.deepEqual([says(sectionOf(loading, "talk_ai_providers"), "talk_ai.providers.loading"), alertIn(sectionOf(loading, "talk_ai_providers"))], [true, null]);
    // Another request's refusal is said where that request is, not here.
    const other = (await talkPage(context, { catalog: null, error: { code: "talk_request_failed", endpoint: "/get/data/talk_ai_status" } })).tree();
    assert.equal(alertIn(sectionOf(other, "talk_ai_providers")), null);
    assert.equal(says(sectionOf(other, "talk_ai_providers"), "talk_ai.providers.loading"), true);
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

const KEPT = { configured: true, stored: true };
// A conversation the core says is open: connected and ready with OpenAI, unless told otherwise.
const open = (fields: Record<string, unknown> = {}) =>
    talkAi.readStatus({ session_id: 3, provider_id: "openai", provider_name: "OpenAI Realtime", phase: "ready", ...fields });
const WITH_GEMINI = [...CATALOG, provider("gemini", true, true, "live-model")];
const sectionOf = (nodes: TreeNode[], id: string) => {
    const found = nodes.find(node => node.props?.["data-setting-id"] === id);
    assert.ok(found, id);
    return found;
};
const cardIn = (nodes: TreeNode[], id: string) => {
    const found = nodes.find(node => node.props?.["data-catalog-item"] === id);
    assert.ok(found, id);
    return found;
};
const isButton = (node: TreeNode, words: string) => node.type === kitStandIns.Button && node.props.children === words;
const buttonIn = (node: unknown, words: string) => findIn(node, item => isButton(item, words), words);
const hasButton = (node: unknown, words: string) => find(node, item => isButton(item, words)) !== null;
const says = (node: unknown, words: string) => find(node, item => item.props?.children === words) !== null;
const alertIn = (node: unknown) => find(node, item => item.props?.role === "alert")?.props.children ?? null;
const rowIn = (node: unknown, label: string) => findIn(node, item => item.type === "row" && item.props.label === label, label);
const selectIn = (node: unknown, label: string) => findIn(rowIn(node, label), item => item.type === kitStandIns.Select, `${label}'s choice`);
const optionsOf = (select: TreeNode) => nodesIn(select).filter(node => node.type === kitStandIns.SelectOption);
// The values the page gave a sentence, the last time it asked for it.
const valuesOf = (said: { key: unknown; values: unknown }[], key: unknown) => said.filter(entry => entry.key === key).at(-1)?.values;
// The key's row of a service, as the page draws it now.
const keyRowIn = (nodes: TreeNode[], slot: "openai" | "gemini") => {
    const found = nodes.find(node => node.type === "row" && node.props.label === (slot === "gemini" ? "talk_ai.key_gemini.label" : "talk_ai.key.label"));
    assert.ok(found, slot);
    return found;
};

// ADR-018: nothing is sent until the user consents. The conversation's Start opens the consent, and
// only the conversation's; it plays the answer where the page says, into the virtual microphone
// only when that was chosen (#969, decision 3).
test("the conversation's Start asks for consent, which plays the answer into the virtual microphone only when it was chosen", async context => {
    const page = await talkPage(context, { key: KEPT });
    const start = buttonIn(sectionOf(page.tree(), "talk_ai_conversation"), "talk_ai.start");
    assert.equal(start.props.disabled, false);
    start.props.onClick();
    const nodes = page.tree();
    const consent = nodes.find(node => node.type === "consent-dialog");
    assert.ok(consent, "the start asks for consent");
    assert.deepEqual([consent.props.provider.id, consent.props.output, consent.props.device], ["openai", "headphones", null]);
    assert.equal(nodes.find(node => node.type === "screen-dialog"), undefined, "the screen's consent stays closed");
    assert.deepEqual(page.calls, [], "the page itself sends nothing");
    consent.props.onClose();
    assert.equal(page.tree().find(node => node.type === "consent-dialog"), undefined);
    // The virtual microphone chosen: the consent names the device the answer goes into.
    for (const [settings, device] of [[{ routing: "managed" }, talkAi.MANAGED_TTS], [{ routing: "device", output_device: "CABLE Input" }, "CABLE Input"]] as const) {
        const shared = await talkPage(context, { key: KEPT, output: "virtual_mic" }, "openai", {}, { settings });
        buttonIn(sectionOf(shared.tree(), "talk_ai_conversation"), "talk_ai.start").props.onClick();
        assert.equal(shared.tree().find(node => node.type === "consent-dialog")?.props.device, device);
    }
});

// #969, decision 3: the answer plays on the user's own output unless the virtual microphone is
// chosen beside Start; without one (no TTS output set up) it cannot be, and the page says where to
// set one up.
test("the answer's output is chosen beside Start, and without a virtual microphone the page points to the TTS settings", async context => {
    const page = await talkPage(context);
    const output = () => selectIn(sectionOf(page.tree(), "talk_ai_conversation"), "talk_ai.output.label");
    const virtualMic = (select: TreeNode) => optionsOf(select).find(option => option.props.value === "virtual_mic")?.props.disabled;
    assert.equal(virtualMic(output()), false);
    output().props.onChange({ target: { value: "virtual_mic" } });
    output().props.onChange({ target: { value: "headphones" } });
    assert.deepEqual(page.calls, [["setOutput", "virtual_mic"], ["setOutput", "headphones"]]);
    assert.equal(says(sectionOf(page.tree(), "talk_ai_conversation"), "talk_ai.output.virtual_mic_missing"), false);
    // A device route with no TTS output chosen (Windows without a cable set up).
    const missing = sectionOf((await talkPage(context, {}, "openai", {}, { settings: { routing: "device", output_device: "" } })).tree(), "talk_ai_conversation");
    assert.equal(virtualMic(selectIn(missing, "talk_ai.output.label")), true);
    assert.ok(says(missing, "talk_ai.output.virtual_mic_missing"));
    assert.equal(findIn(missing, node => node.type === "page-link").props.tab, "tts");
});

// The core ends a conversation when what it started with changes, so those controls wait while it
// runs; Stop, Interrupt and, when the user ends the turns (a local server), End turn reach the session.
test("while a conversation is ready, Stop, Interrupt and End turn reach the session, and what it started with waits", async context => {
    const page = await talkPage(context, { key: KEPT, status: open({ manual_turns: true }) });
    const nodes = page.tree();
    const conversation = sectionOf(nodes, "talk_ai_conversation");
    assert.ok(says(conversation, "talk_ai.locked"));
    assert.equal(buttonIn(conversation, "talk_ai.start").props.disabled, true);
    assert.equal(selectIn(conversation, "talk_ai.output.label").props.disabled, true);
    assert.equal(buttonIn(cardIn(nodes, "omni"), "talk_ai.use").props.disabled, true, "another partner waits too");
    for (const words of ["talk_ai.stop", "talk_ai.interrupt", "talk_ai.end_turn"]) buttonIn(conversation, words).props.onClick();
    assert.deepEqual(page.calls, [["stop"], ["interrupt"], ["endTurn"]]);
    // The server ends the turns itself: no End turn.
    const automatic = sectionOf((await talkPage(context, { key: KEPT, status: open() })).tree(), "talk_ai_conversation");
    assert.deepEqual([hasButton(automatic, "talk_ai.interrupt"), hasButton(automatic, "talk_ai.end_turn")], [true, false]);
    // Still connecting: it can be stopped, but there is nothing to interrupt yet.
    const connecting = sectionOf((await talkPage(context, { key: KEPT, status: open({ phase: "connecting", manual_turns: true }) })).tree(), "talk_ai_conversation");
    assert.equal(buttonIn(connecting, "talk_ai.stop").props.disabled, false);
    assert.deepEqual([hasButton(connecting, "talk_ai.interrupt"), hasButton(connecting, "talk_ai.end_turn")], [false, false]);
    // Stopping: Stop waits for its answer.
    const stopping = sectionOf((await talkPage(context, { key: KEPT, status: open(), pending: "stop" })).tree(), "talk_ai_conversation");
    assert.equal(buttonIn(stopping, "talk_ai.stop").props.disabled, true);
});

// #1499: the phase in words, with whom the conversation is: the core's name for it once it runs,
// the chosen partner's while the start waits. A failure gives its reason, or the general one.
test("the phase says what the conversation is doing and with whom, and a failure without a code still gives a reason", async context => {
    const readoutOf = async (view: Partial<TalkView>) => {
        const page = await talkPage(context, { key: KEPT, ...view });
        const conversation = sectionOf(page.tree(), "talk_ai_conversation");
        const readout = findIn(conversation, node => node.type === "readout");
        const words = findIn(readout, node => node.type === "p").props.children;
        return { page, conversation, words, look: [readout.props.tone, readout.props.progress], values: valuesOf(page.said, words) };
    };
    const starting = await readoutOf({ pending: "start" });
    assert.deepEqual([starting.words, starting.look, starting.values], ["talk_ai.status.starting", ["warning", "working"], { name: "openai" }]);
    assert.equal(buttonIn(starting.conversation, "talk_ai.start").props.disabled, true, "one start at a time");
    const stopping = await readoutOf({ status: open(), pending: "stop" });
    assert.deepEqual([stopping.words, stopping.look], ["talk_ai.status.stopping", ["warning", "working"]]);
    const sharing = await readoutOf({ status: open({ screen_source: "window" }) });
    assert.deepEqual([sharing.words, sharing.look, sharing.values], ["talk_ai.status.ready_screen", ["active", undefined], { name: "OpenAI Realtime" }]);
    const ready = await readoutOf({ status: open() });
    assert.deepEqual([ready.words, ready.look], ["talk_ai.status.ready", ["active", undefined]]);
    const failed = await readoutOf({ status: talkAi.readStatus({ session_id: 3, phase: "failed" }) });
    assert.deepEqual([failed.words, failed.look, failed.values], ["talk_ai.status.failed", ["failed", undefined], { reason: "talk_ai.errors.other" }]);
    assert.deepEqual(valuesOf(failed.page.said, "talk_ai.errors.other"), { code: "-" });
    const idle = await readoutOf({});
    assert.deepEqual([idle.words, idle.look], ["talk_ai.status.idle", ["neutral", undefined]]);
});

// A refusal of the start or of the voice is said under the conversation, in a local server's own
// words when the partner is one (#1524); a refused key is said at its row, not here.
test("a refused start is said under the conversation, in a local server's own words", async context => {
    const said = async (chosen: string, endpoint: string) =>
        alertIn(sectionOf((await talkPage(context, { key: KEPT, error: { code: "talk_unreachable", endpoint } }, chosen)).tree(), "talk_ai_conversation"));
    assert.deepEqual(await said("omni", START), talkAi.errorKeys("talk_unreachable", true));
    assert.deepEqual(await said("openai", AUDIO), talkAi.errorKeys("talk_unreachable"));
    assert.equal(await said("openai", KEY), null);
});

// Until the catalog comes no partner is known: the partners' fold says it is loading and need not
// open, the conversation names none and cannot start, and the screen cannot be chosen.
test("before the catalog comes, the page says it is loading and nothing can start", async context => {
    const nodes = (await talkPage(context, { catalog: null, key: KEPT })).tree();
    const fold = nodes.find(node => node.type === "setup" && node.props.title === "talk_ai.providers.title");
    assert.ok(fold);
    assert.deepEqual([fold.props.needed, fold.props.status], [false, undefined]);
    assert.ok(says(fold, "talk_ai.providers.loading"));
    const conversation = sectionOf(nodes, "talk_ai_conversation");
    const partner = rowIn(conversation, "talk_ai.partner.label");
    const named = findIn(partner, node => node.type === "p");
    assert.deepEqual([partner.props.status, named.props["data-partner"], named.props.children], [undefined, "", "talk_ai.partner.none"]);
    assert.equal(buttonIn(conversation, "talk_ai.start").props.disabled, true);
    assert.equal(find(conversation, node => String(node.props?.children).startsWith("talk_ai.start_needs")), null, "no reason before a partner is known");
    const screen = sectionOf(nodes, "talk_ai_screen");
    assert.equal(selectIn(screen, "talk_ai.screen.source.label").props.disabled, true);
    assert.deepEqual([says(screen, "talk_ai.screen.no_vision"), says(screen, "talk_ai.screen.needs_conversation")], [false, false]);
});

// The catalog is the core's: a group without an entry is not drawn, with its setting.
test("a catalog without a server of one's own shows only the API group", async context => {
    const nodes = (await talkPage(context, { catalog: [provider("openai", true)] })).tree();
    assert.deepEqual(nodes.filter(node => node.props?.["data-catalog-group"]).map(node => node.props["data-catalog-group"]), ["api"]);
    assert.equal(nodes.some(node => componentName(node) === "LocalUrlRow"), false);
});

// A card lists what is known of its entry: whether it sees the screen, and for a server of one's own
// the model to run and the GPU memory it needs (the recommended amount is the minimum when none is
// given). Its badges sit beside the name in a list and under it in a grid, the layout of the other
// catalogs.
test("a card says what it takes in, the model and GPU memory a server needs, and puts its badges where the layout does", async context => {
    const omni = { ...provider("omni", false, false), recommended_model: "Qwen2.5-Omni-7B", minimum_gpu_memory_gib: 16, recommended_gpu_memory_gib: 24 };
    const small = { ...provider("small", false, false), minimum_gpu_memory_gib: 8 };
    const catalog = [provider("openai", true), omni, small];
    const page = await talkPage(context, { catalog });
    const nodes = page.tree();
    const badges = (node: TreeNode) => nodesIn(node).filter(item => item.type === kitStandIns.Badge).map(item => [item.props.children, item.props.tone]);
    assert.deepEqual(badges(cardIn(nodes, "omni")), [["talk_ai.badge.local", undefined], ["talk_ai.badge.voice_only", undefined]]);
    assert.deepEqual(badges(cardIn(nodes, "openai")), [["talk_ai.badge.cloud", undefined], ["talk_ai.badge.vision", "active"]]);
    const terms = (id: string) => nodesIn(cardIn(nodes, id)).filter(node => node.type === "dt").map(node => node.props.children);
    assert.deepEqual(terms("omni"), ["talk_ai.fact.destination", "talk_ai.fact.input", "talk_ai.fact.model", "talk_ai.fact.gpu"]);
    assert.deepEqual(terms("small"), ["talk_ai.fact.destination", "talk_ai.fact.input", "talk_ai.fact.gpu"]);
    const described = (id: string, words: string) => find(cardIn(nodes, id), node => node.type === "dd" && node.props.children === words) !== null;
    assert.deepEqual([described("omni", "talk_ai.fact.input_voice"), described("omni", "Qwen2.5-Omni-7B"), described("openai", "talk_ai.fact.input_vision")], [true, true, true]);
    assert.deepEqual(page.said.filter(entry => entry.key === "talk_ai.fact.gpu_value").map(entry => entry.values),
        [{ minimum: 16, recommended: 24 }, { minimum: 8, recommended: 8 }]);
    // Where the badges are: in the card's head in a list, in a row of their own in a grid.
    const placed = (card: TreeNode) => ["card_head", "card_badges"].map(name => {
        const holder = find(card, node => node.type === "div" && node.props.className === name);
        return holder ? badges(holder).length : null;
    });
    assert.deepEqual(placed(cardIn(nodes, "omni")), [2, null]);
    const grid = (await talkPage(context, { catalog }, "openai", {}, { layout: "grid" })).tree();
    assert.deepEqual(placed(cardIn(grid, "omni")), [0, 2]);
});

// #1540: choosing another partner is one press, which saves it.
test("Use on another card saves that partner", async context => {
    const page = await talkPage(context, { key: KEPT });
    const use = buttonIn(cardIn(page.tree(), "omni"), "talk_ai.use");
    assert.equal(use.props.disabled, false);
    use.props.onClick();
    assert.deepEqual(page.calls, [["setTalkAiProvider", "omni"]]);
});

// #1504: Gemini Live has a key of its own, so OpenAI's does not let it start.
test("Gemini Live chosen without its own key waits for Gemini's key, though OpenAI's is kept", async context => {
    const conversation = sectionOf((await talkPage(context, { catalog: WITH_GEMINI, key: KEPT }, "gemini")).tree(), "talk_ai_conversation");
    assert.ok(says(conversation, "talk_ai.start_needs_gemini_key"));
    assert.equal(buttonIn(conversation, "talk_ai.start").props.disabled, true);
});

// #1111, #1266 K-1: Enter keeps what was typed and Escape drops it; Remove forgets the kept key of
// its own service. While the key is being saved the field and Remove wait.
test("the key is kept on Enter, Escape drops what was typed, and Remove forgets the kept key of its service", async context => {
    const page = await talkPage(context, { catalog: WITH_GEMINI, key: KEPT, geminiKey: KEPT });
    const field = (slot: "openai" | "gemini") => findIn(keyRowIn(page.tree(), slot), node => node.type === kitStandIns.TextField);
    let prevented = 0;
    const press = (slot: "openai" | "gemini", key: string) => field(slot).props.onKeyDown({ key, preventDefault: () => { prevented += 1; } });
    field("openai").props.onChange({ target: { value: " sk-new " } });
    press("openai", "Enter");
    assert.equal(prevented, 1, "Enter submits nothing else");
    assert.equal(field("openai").props.value, "");
    field("gemini").props.onChange({ target: { value: "typo" } });
    press("gemini", "Escape");
    assert.equal(field("gemini").props.value, "");
    field("gemini").props.onBlur();
    for (const slot of ["openai", "gemini"] as const) buttonIn(keyRowIn(page.tree(), slot).props.actions, "talk_ai.key.remove").props.onClick();
    assert.deepEqual(page.calls, [["setKey", "sk-new", "openai"], ["setKey", null, "openai"], ["setKey", null, "gemini"]]);
    // A key being saved: the field is read-only, Remove waits, and Enter sends nothing more.
    const saving = await talkPage(context, { key: KEPT, pending: "key" });
    const row = () => keyRowIn(saving.tree(), "openai");
    assert.equal(findIn(row(), node => node.type === kitStandIns.TextField).props.readOnly, true);
    assert.equal(buttonIn(row().props.actions, "talk_ai.key.remove").props.disabled, true);
    findIn(row(), node => node.type === kitStandIns.TextField).props.onChange({ target: { value: "sk-more" } });
    findIn(row(), node => node.type === kitStandIns.TextField).props.onKeyDown({ key: "Enter", preventDefault: () => {} });
    assert.deepEqual(saving.calls, []);
});

// Only OpenAI's key page is known to the app (PR #1504): it opens in the system's browser, in the app
// only. A browser that does not open is let go: the button can be pressed again.
test("the key page opens in the system's browser in the app only, and a failure to open it is let go", async context => {
    const press = async (options: PageOptions) => {
        const page = await talkPage(context, { catalog: WITH_GEMINI }, "openai", {}, options);
        const nodes = page.tree();
        assert.equal(hasButton(keyRowIn(nodes, "gemini").props.actions, "config_page.common.open_auth_key_webpage"), false, "Gemini's page is not linked");
        buttonIn(keyRowIn(nodes, "openai").props.actions, "config_page.common.open_auth_key_webpage").props.onClick();
        return page.calls;
    };
    assert.deepEqual(await press({}), [], "outside the app nothing opens");
    assert.deepEqual(await press({ tauri: true }), [["openUrl", "https://platform.openai.com/api-keys"]]);
    const tried: string[] = [];
    await press({ tauri: true, openUrl: async url => { tried.push(url); throw new Error("no browser"); } });
    // A rejection left unhandled would fail the run once it settles.
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(tried, ["https://platform.openai.com/api-keys"]);
});

// A refused key is said at the row it was typed in: Gemini Live's at Gemini Live's (#1504).
test("a refused key is said at its own row: Gemini's at Gemini's", async context => {
    const nodes = (await talkPage(context, { catalog: WITH_GEMINI, error: { code: "talk_key_rejected", endpoint: GEMINI_KEY } })).tree();
    assert.deepEqual(alertIn(keyRowIn(nodes, "gemini").props.actions), talkAi.errorKeys("talk_key_rejected"));
    assert.equal(alertIn(keyRowIn(nodes, "openai").props.actions), null);
    assert.equal(alertIn(sectionOf(nodes, "talk_ai_conversation")), null);
});

// ADR-013: a key the system's store did not keep is held until the app closes; the card and the row say so.
test("a key held only until the app closes is said so on the card and the row", async context => {
    const nodes = (await talkPage(context, { key: { configured: true, stored: false } })).tree();
    assert.ok(find(cardIn(nodes, "openai"), node => node.type === "dd" && node.props.children === "talk_ai.key.memory"));
    assert.equal(keyRowIn(nodes, "openai").props.status, "talk_ai.key.memory");
});

// PR #1497 ★4: the line of the folded voice and instructions says what is in use. Every saved
// setting a conversation started with waits while it runs.
test("the voice and instructions line says what is in use, and every saved setting waits while a conversation runs", async context => {
    const states = (nodes: TreeNode[]) => Object.fromEntries(nodes.filter(node => node.type === "entry").map(node => [node.props.setting_id, node.props.state]));
    const plain = await talkPage(context, { catalog: WITH_GEMINI });
    const idle = states(plain.tree());
    assert.deepEqual(valuesOf(plain.said, "talk_ai.behavior.status"), { voice: "talk_ai.voice.default", instructions: "talk_ai.instructions.none" });
    const running = await talkPage(context, { catalog: WITH_GEMINI, key: KEPT, status: open() }, "openai", { voice: "marin", instructions: "Keep it short." });
    const locked = states(running.tree());
    assert.deepEqual(valuesOf(running.said, "talk_ai.behavior.status"), { voice: "marin", instructions: "talk_ai.instructions.given" });
    const ids = ["talk_ai.local_url", "talk_ai.gemini_model", "talk_ai.voice", "talk_ai.instructions"];
    assert.deepEqual([Object.keys(idle).sort(), Object.keys(locked).sort()], [[...ids].sort(), [...ids].sort()]);
    assert.deepEqual(ids.map(id => [idle[id], locked[id]]), ids.map(() => ["ok", "pending"]));
});

// #1504: the instructions are checked by the core's rule before they are sent. A refusal, the
// field's or the core's, is said under the field in the field's own words, not in backend_errors'
// sentence about the server's ws:// address.
test("the instructions are checked before they are sent, and a refusal is said under them in their own words", async context => {
    const page = await talkPage(context, { catalog: WITH_GEMINI });
    const nodes = page.tree();
    const field = page.fields.find(request => request.refusals?.includes("talk_ai.instructions.errors"));
    assert.ok(field?.validate, "the instructions' field checks what it sends");
    assert.equal(field.validate("Answer briefly in Japanese.\nUse polite words."), null);
    assert.equal(field.validate("あ".repeat(talkAi.INSTRUCTIONS_MAX_CHARS + 1)), "talk_ai.instructions.errors.too_long");
    assert.deepEqual(valuesOf(page.said, "talk_ai.instructions.errors.too_long"), { count: talkAi.INSTRUCTIONS_MAX_CHARS + 1 }, "the length is said");
    assert.equal(field.validate("Answer\tbriefly"), "talk_ai.instructions.errors.talk_settings_invalid");
    // Under the fold, the field says what its save logic says.
    const entry = nodes.find(node => node.type === "entry" && node.props.setting_id === "talk_ai.instructions");
    assert.equal(entry?.props.error, "refused in talk_ai.instructions.errors");
});

// #1504 (decided on 2026-12-03 in PR #1785): the voice and Gemini Live's model are checked by the
// core's rules before they are sent, and a refusal is said under each in its own words. The
// server's address keeps backend_errors' words, which are about it.
test("the voice and Gemini Live's model are checked before they are sent, and a refusal is said under each in its own words", async context => {
    const page = await talkPage(context, { catalog: WITH_GEMINI });
    const nodes = page.tree();
    const fieldOf = (list: string) => {
        const field = page.fields.find(request => request.refusals?.includes(list));
        assert.ok(field?.validate, list);
        return field.validate;
    };
    const voice = fieldOf("talk_ai.voice.errors");
    assert.deepEqual([voice(""), voice("marin")], [null, null]);
    assert.equal(voice("mar in"), "talk_ai.voice.errors.talk_settings_invalid");
    const model = fieldOf("talk_ai.gemini_model.errors");
    assert.deepEqual([model(""), model("models/test-live-model")], [null, null]);
    assert.equal(model("models/"), "talk_ai.gemini_model.errors.talk_settings_invalid");
    // Each says, under it, what its save logic says.
    const errorOf = (id: string) => nodes.find(node => node.type === "entry" && node.props.setting_id === id)?.props.error;
    assert.deepEqual(["talk_ai.voice", "talk_ai.gemini_model"].map(errorOf), ["refused in talk_ai.voice.errors", "refused in talk_ai.gemini_model.errors"]);
    assert.equal(page.fields.find(request => request.variable === "ws://127.0.0.1:8091/v1/realtime")?.refusals, undefined, "the address's own words");
});

// #388: only the user knows whether the model on their own server takes images, so the switch that
// shows it the screen is theirs, in a form row under the server's address. Pressing it asks the
// core; while a conversation runs, or while its change waits for the core, it waits, as the address does.
test("a server of one's own is shown the screen only once the user turns it on under its address, and the switch waits while a conversation runs", async context => {
    const switchIn = (nodes: TreeNode[]) => {
        const found = nodes.filter(node => node.type === kitStandIns.Switch);
        assert.equal(found.length, 1, "one switch on the page");
        return found[0];
    };
    const page = await talkPage(context, {}, "omni", { local_vision: true });
    const nodes = page.tree();
    const row = partNamed(nodes, "LocalVisionRow");
    const form = findIn(page.draw(row), node => node.type === "row", "the form row");
    assert.deepEqual([form.props.label, form.props.description], ["talk_ai.local_vision.label", "talk_ai.local_vision.desc"]);
    const vision = switchIn(nodes);
    assert.deepEqual([vision.props.checked, vision.props.disabled, vision.props["aria-label"]], [true, false, "talk_ai.local_vision.label"]);
    vision.props.onCheckedChange(false);
    assert.deepEqual(page.calls, [["toggleTalkAiLocalVision"]]);
    const off = await talkPage(context, {}, "omni");
    assert.equal(switchIn(off.tree()).props.checked, false, "off until the user says so");
    const running = await talkPage(context, { key: KEPT, status: open() });
    assert.equal(switchIn(running.tree()).props.disabled, true);
});

// The screen has a consent of its own (talkAi.ts): offered once a conversation with a partner that
// sees is ready and nothing waits, with the source and the screen settings in use.
test("the screen is shared after its own consent, with the settings in use, once a conversation that can see is ready", async context => {
    const page = await talkPage(context, { key: KEPT, status: open(), source: "vr" }, "openai", { interval_ms: 2000, long_edge: 1536, detail: "high" });
    const start = buttonIn(sectionOf(page.tree(), "talk_ai_screen"), "talk_ai.screen.start");
    assert.equal(start.props.disabled, false);
    assert.deepEqual(valuesOf(page.said, "talk_ai.screen.summary"), { seconds: "2", px: 1536, detail: "talk_ai.screen.detail_short.high" });
    start.props.onClick();
    const nodes = page.tree();
    const dialog = nodes.find(node => node.type === "screen-dialog");
    assert.ok(dialog);
    assert.deepEqual([dialog.props.provider.id, dialog.props.source, dialog.props.interval, dialog.props.edge, dialog.props.detail], ["openai", "vr", 2000, 1536, "high"]);
    assert.equal(nodes.find(node => node.type === "consent-dialog"), undefined, "the conversation's consent stays closed");
    assert.equal(says(sectionOf(nodes, "talk_ai_screen"), "talk_ai.screen.needs_conversation"), false);
    dialog.props.onClose();
    assert.equal(page.tree().find(node => node.type === "screen-dialog"), undefined);
    // No conversation yet: the screen waits and says for what. One whose request waits: it waits too.
    const idle = sectionOf((await talkPage(context, { key: KEPT })).tree(), "talk_ai_screen");
    assert.equal(buttonIn(idle, "talk_ai.screen.start").props.disabled, true);
    assert.ok(says(idle, "talk_ai.screen.needs_conversation"));
    const waiting = sectionOf((await talkPage(context, { key: KEPT, status: open(), pending: "audio" })).tree(), "talk_ai_screen");
    assert.equal(buttonIn(waiting, "talk_ai.screen.start").props.disabled, true);
});

// While the screen is shared, or waits to be sent, where it comes from stays; Stop sharing reaches
// the session and waits while the conversation stops.
test("while the screen is shared its source stays, and Stop sharing reaches the session", async context => {
    const views: Partial<TalkView>[] = [{ status: open({ screen_source: "window", sending_screen: true }) },
        { status: open(), screen: { source: "window", destination: "wss://api", sent: false } }];
    for (const view of views) {
        const page = await talkPage(context, { key: KEPT, ...view });
        const screen = sectionOf(page.tree(), "talk_ai_screen");
        assert.equal(selectIn(screen, "talk_ai.screen.source.label").props.disabled, true);
        assert.equal(buttonIn(screen, "talk_ai.screen.start").props.disabled, true);
        buttonIn(screen, "talk_ai.screen.stop").props.onClick();
        assert.deepEqual(page.calls, [["stopScreen"]]);
    }
    const stopping = sectionOf((await talkPage(context, { key: KEPT, status: open({ screen_source: "window" }), pending: "stop" })).tree(), "talk_ai_screen");
    assert.equal(buttonIn(stopping, "talk_ai.screen.stop").props.disabled, true);
    assert.equal(hasButton(sectionOf((await talkPage(context, { key: KEPT, status: open() })).tree(), "talk_ai_screen"), "talk_ai.screen.stop"), false);
});

// #969, decision 4: the sources are the ones the core offers (all of them until it says), and the
// one chosen is kept for the next share.
test("the screen's sources are the ones the core offers, and the one chosen is kept for the next share", async context => {
    const page = await talkPage(context, { key: KEPT, sources: ["window", "monitor"] });
    const source = () => selectIn(sectionOf(page.tree(), "talk_ai_screen"), "talk_ai.screen.source.label");
    assert.deepEqual(optionsOf(source()).map(option => option.props.value), ["window", "monitor"]);
    assert.equal(source().props.disabled, false);
    source().props.onChange({ target: { value: "monitor" } });
    assert.deepEqual(page.calls, [["setSource", "monitor"]]);
    const all = selectIn(sectionOf((await talkPage(context)).tree(), "talk_ai_screen"), "talk_ai.screen.source.label");
    assert.deepEqual(optionsOf(all).map(option => option.props.value), [...talkAi.SCREEN_SOURCES]);
});

// A partner that does not see the screen is named, and the screen cannot be shared with it.
test("a partner that does not see the screen is named, and the screen cannot be shared with it", async context => {
    const page = await talkPage(context, { catalog: [provider("openai", true), provider("omni", false, false)],
        status: open({ provider_id: "omni", provider_name: "omni" }) }, "omni");
    const screen = sectionOf(page.tree(), "talk_ai_screen");
    assert.ok(says(screen, "talk_ai.screen.no_vision"));
    assert.deepEqual(valuesOf(page.said, "talk_ai.screen.no_vision"), { name: "omni" });
    assert.equal(selectIn(screen, "talk_ai.screen.source.label").props.disabled, true);
    assert.equal(buttonIn(screen, "talk_ai.screen.start").props.disabled, true, "even while the conversation is ready");
    assert.equal(says(screen, "talk_ai.screen.needs_conversation"), false);
});

// A refusal of the screen is said in the screen's section, not under the conversation.
test("a refused screen is said in the screen's section, not under the conversation", async context => {
    const nodes = (await talkPage(context, { key: KEPT, status: open(), error: { code: "talk_screen_failed", endpoint: SCREEN } })).tree();
    assert.deepEqual(alertIn(sectionOf(nodes, "talk_ai_screen")), talkAi.errorKeys("talk_screen_failed"));
    assert.equal(alertIn(sectionOf(nodes, "talk_ai_conversation")), null);
});

// #969, decision 5: how often, how large and how closely the screen is read are saved as chosen,
// the interval and the size as numbers; they wait while a conversation runs.
test("the screen's interval, size and detail save the value chosen, and wait while a conversation runs", async context => {
    const labels = ["talk_ai.screen.interval.label", "talk_ai.screen.long_edge.label", "talk_ai.screen.detail.label"];
    const choices = (nodes: TreeNode[]) => {
        const fold = findIn(sectionOf(nodes, "talk_ai_screen"), node => node.type === "advanced");
        return labels.map(label => selectIn(fold, label));
    };
    const page = await talkPage(context, { key: KEPT });
    assert.deepEqual(choices(page.tree()).map(select => select.props.disabled), [false, false, false]);
    for (const [i, value] of ["2000", "1536", "high"].entries()) choices(page.tree())[i]?.props.onChange({ target: { value } });
    assert.deepEqual(page.calls, [["setTalkAiScreenIntervalMs", 2000], ["setTalkAiScreenLongEdge", 1536], ["setTalkAiScreenDetail", "high"]]);
    const running = await talkPage(context, { key: KEPT, status: open() });
    assert.deepEqual(choices(running.tree()).map(select => select.props.disabled), [true, true, true]);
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
