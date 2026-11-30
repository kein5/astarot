import assert from "node:assert/strict";
import { test } from "vitest";
import { find, findIn, hooks, kitStandIns, loadModule, nodesIn } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";

const ENGINES = {
    voicevox: { name: "VOICEVOX", url: "voicevox_url", example: "http://127.0.0.1:50021", site: "https://voicevox.invalid" },
    coeiroink: { name: "COEIROINK", url: "coeiroink_url", example: "http://127.0.0.1:50032", site: "https://coeiroink.invalid" },
};
const STATES = ["unchecked", "checking", "connected", "url_invalid", "not_connected"];
// The badge keeps the space of the states a check goes through, not the far longer invalid address.
const BADGES = ["unchecked", "checking", "connected", "not_connected"];
const READOUTS = ["model_catalog.engine.state.unchecked", "voice_ui.engine.checking", "voice_ui.engine.connected",
    "voice_ui.errors.tts_engine_url_invalid", "voice_ui.engine.not_connected"];

// #912: checking an engine again moves nothing on its card. Its state and its readout take the
// space of their longest state, and the readout keeps the mark's place while there is no mark.
test("an engine card's state and readout keep the space of their longest state", async () => {
    const runtime = hooks();
    const { EngineCatalog } = await loadModule<typeof import("./EngineCatalog.tsx")>(new URL("./EngineCatalog.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { isTauri: () => false },
        "@tauri-apps/plugin-opener": { openUrl: async () => undefined },
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ settings: { japanese_engine: "voicevox" }, send: () => undefined,
            engineChecks: { voicevox: { request_id: "a", pending: true }, coeiroink: { request_id: "b", pending: false, connected: false, error_code: "tts_engine_unreachable" } } }) },
        "../tts/TtsEngine": { TTS_ENGINES: ENGINES },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
        "./catalogLayout": { CatalogFacts: "facts", CatalogList: "list", CatalogSection: "section", CatalogState: "catalog-state" },
    });
    const tree = runtime.render(EngineCatalog, { layout: "grid" });
    const card = (id: string) => findIn(tree, node => node.props?.["data-engine-card"] === id, id);
    const words = (node: TreeNode, align?: string) => findIn(node, each => each.type === "stable-words" && each.props.align === align).props;
    for (const [id, state, progress] of [["voicevox", "checking", "working"], ["coeiroink", "not_connected", undefined]] as const) {
        const badge = words(card(id));
        assert.deepEqual([badge.current, badge.words], [`model_catalog.engine.state.${state}`, BADGES.map(each => `model_catalog.engine.state.${each}`)], id);
        const readout = findIn(card(id), node => node.type === "readout").props;
        assert.deepEqual([readout.progress, readout.reserveMark], [progress, true], id);
        const sentence = words(card(id), "start");
        assert.deepEqual([sentence.current, sentence.words], [READOUTS[STATES.indexOf(state)], READOUTS], id);
    }
    assert.equal(find(card("coeiroink"), node => node.type === "stable-words" && node.props.align === "center"), null);
    runtime.unmount();
});

// The engine chosen to read Japanese is the one in use: its card carries the active frame and says
// so in the active outline, at the end of the name's line in the list and under the name in the grid.
test("the engine in use carries the active frame and says so, on the name's line in the list and under the name in the grid", async () => {
    for (const layout of ["list", "grid"] as const) {
        const runtime = hooks();
        const { EngineCatalog } = await loadModule<typeof import("./EngineCatalog.tsx")>(new URL("./EngineCatalog.tsx", import.meta.url), runtime, {
            "@tauri-apps/api/core": { isTauri: () => false },
            "@tauri-apps/plugin-opener": { openUrl: async () => undefined },
            "../../../../../../logics/voice/useVoice": { useVoice: () => ({ settings: { japanese_engine: "voicevox" }, send: () => undefined, engineChecks: {} }) },
            "../tts/TtsEngine": { TTS_ENGINES: ENGINES },
            "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
            "../../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
            "./catalogLayout": { CatalogFacts: "facts", CatalogList: "list", CatalogSection: "section", CatalogState: "catalog-state" },
        });
        const tree = runtime.render(EngineCatalog, { layout });
        const card = (id: string) => findIn(tree, node => node.props?.["data-engine-card"] === id, id);
        // Each engine is the kit's Card, an item of the catalog's list.
        assert.deepEqual([card("voicevox").type, card("voicevox").props.as, card("voicevox").props.active, card("voicevox").props["data-status"]],
            [kitStandIns.Card, "li", true, "in_use"], layout);
        assert.deepEqual([card("coeiroink").props.active, card("coeiroink").props["data-status"]], [false, undefined], layout);
        const inUse = (node: TreeNode | null) => nodesIn(node).filter(each => each.type === kitStandIns.Badge && each.props.children === "model_catalog.status.in_use")
            .map(each => each.props.tone);
        const head = findIn(card("voicevox"), node => node.props?.className === "card_head");
        const marks = find(card("voicevox"), node => node.props?.className === "card_badges");
        assert.deepEqual([inUse(head), inUse(marks)], layout === "list" ? [["active"], []] : [[], ["active"]], layout);
        assert.deepEqual(inUse(card("coeiroink")), [], layout);
        // Its state before a check, and what the engine is, as the card's description.
        assert.equal(findIn(head, node => node.type === "catalog-state").props.state, "unchecked", layout);
        assert.deepEqual(nodesIn(card("voicevox")).filter(node => node.type === kitStandIns.CardDescription).map(node => node.props.children),
            ["model_catalog.engine.summary.voicevox"], layout);
        runtime.unmount();
    }
});

type Check = { request_id: string; pending?: boolean; connected?: boolean; version?: string; error_code?: string };
const loadCatalog = async (voice: { settings?: Record<string, string>; engineChecks: Record<string, Check> },
    platform: { tauri?: boolean; openUrl?: (link: string) => Promise<void> } = {}) => {
    const runtime = hooks(), sent: [string, unknown][] = [], opened: string[] = [];
    const engines = { ...ENGINES, coeiroink: { ...ENGINES.coeiroink, terms: "https://coeiroink.invalid/terms" } };
    const { EngineCatalog } = await loadModule<typeof import("./EngineCatalog.tsx")>(new URL("./EngineCatalog.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { isTauri: () => platform.tauri ?? false },
        "@tauri-apps/plugin-opener": { openUrl: async (link: string) => { opened.push(link); await platform.openUrl?.(link); } },
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ ...voice, send: (path: string, body: unknown) => { sent.push([path, body]); } }) },
        "../tts/TtsEngine": { TTS_ENGINES: engines },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
        "./catalogLayout": { CatalogFacts: "facts", CatalogList: "list", CatalogSection: "section", CatalogState: "catalog-state" },
    });
    const render = () => runtime.render(EngineCatalog, {});
    const card = (tree: TreeNode, id: string) => findIn(tree, node => node.props?.["data-engine-card"] === id, id);
    return { runtime, sent, opened, render, card };
};

// A check waits for the saved settings, so the first one asks at the saved address, not the
// example; an engine already checked is not asked again, and a typed address starts no new round.
test("the engines are checked once the saved settings arrive, at the saved address, except one already checked", async () => {
    const voice: { settings?: Record<string, string>; engineChecks: Record<string, Check> } = {
        engineChecks: { coeiroink: { request_id: "c", pending: false, connected: true, version: "2.0" } } };
    const { runtime, sent, render, card } = await loadCatalog(voice);
    const before = render();
    assert.deepEqual(sent, []);
    // With no saved engine for Japanese, the bundled engine reads it, so no card here is in use.
    assert.deepEqual([card(before, "voicevox").props.active, card(before, "coeiroink").props.active], [false, false]);
    voice.settings = { voicevox_url: "http://127.0.0.1:50099" };
    render();
    assert.deepEqual(sent, [["/get/data/tts_engine_voices", { engine: "voicevox", url: "http://127.0.0.1:50099", catalog: true }]]);
    voice.settings = { voicevox_url: "http://127.0.0.1:50100" };
    render();
    assert.equal(sent.length, 1);
    runtime.unmount();
});

// Checking again asks the engine at its address; a card whose check is under way cannot start another.
test("checking an engine again asks it at its address, and the button waits while a check runs", async () => {
    const { runtime, sent, render, card } = await loadCatalog({ settings: { japanese_engine: "voicevox" },
        engineChecks: { voicevox: { request_id: "a", pending: true }, coeiroink: { request_id: "b", pending: false, connected: false } } });
    const tree = render();
    const recheck = (id: string) => findIn(card(tree, id), node => node.type === kitStandIns.Button && node.props["aria-label"] === "model_catalog.engine.recheck_of");
    assert.deepEqual([recheck("voicevox").props.disabled, recheck("coeiroink").props.disabled], [true, false]);
    recheck("coeiroink").props.onClick();
    assert.deepEqual(sent, [["/get/data/tts_engine_voices", { engine: "coeiroink", url: "http://127.0.0.1:50032", catalog: true }]]);
    runtime.unmount();
});

// An engine that answers shows its version as done; an address that is not one shows as failed.
test("a connected engine reads as done with its version, and an address that is not one as failed", async () => {
    const { runtime, render, card } = await loadCatalog({ settings: { japanese_engine: "voicevox" },
        engineChecks: { voicevox: { request_id: "a", connected: true, version: "0.21.1" },
            coeiroink: { request_id: "b", connected: false, error_code: "tts_engine_url_invalid" } } });
    const tree = render();
    for (const [id, state, tone, progress, sentence] of [
        ["voicevox", "connected", "active", "done", "voice_ui.engine.connected"],
        ["coeiroink", "url_invalid", "failed", undefined, "voice_ui.errors.tts_engine_url_invalid"],
    ] as const) {
        assert.equal(findIn(card(tree, id), node => node.type === "catalog-state").props.state, state, id);
        const readout = findIn(card(tree, id), node => node.type === "readout").props;
        assert.deepEqual([readout.tone, readout.progress], [tone, progress], id);
        assert.equal(findIn(card(tree, id), node => node.type === "stable-words" && node.props.align === "start").props.current, sentence, id);
    }
    runtime.unmount();
});

const anchor = (tree: TreeNode, href: string) => findIn(tree, node => node.type === "a" && node.props.href === href, href);
const click = () => { const event = { prevented: false, preventDefault: () => { event.prevented = true; } }; return event; };

// In a browser the link opens by itself; in the app the system's browser opens it instead.
test("an engine's site opens by its link in a browser, and through the system's browser in the app", async () => {
    const browser = await loadCatalog({ settings: {}, engineChecks: {} });
    const event = click();
    await anchor(browser.render(), "https://voicevox.invalid").props.onClick(event);
    assert.deepEqual([event.prevented, browser.opened], [false, []]);
    browser.runtime.unmount();
    const app = await loadCatalog({ settings: {}, engineChecks: {} }, { tauri: true });
    const inApp = click();
    await anchor(app.render(), "https://coeiroink.invalid/terms").props.onClick(inApp);
    assert.deepEqual([inApp.prevented, app.opened], [true, ["https://coeiroink.invalid/terms"]]);
    assert.equal(find(app.render(), node => node.props?.role === "alert"), null);
    app.runtime.unmount();
});

// A link the system cannot open is named under the list, and goes once a link opens.
test("a link the app cannot open is named in an alert, which goes once a link opens", async () => {
    let refuse = true;
    const { runtime, render } = await loadCatalog({ settings: {}, engineChecks: {} }, { tauri: true,
        openUrl: async () => { if (refuse) throw new Error("no browser"); } });
    await anchor(render(), "https://coeiroink.invalid").props.onClick(click());
    const alert = findIn(render(), node => node.props?.role === "alert", "alert");
    assert.equal(alert.props.children[0], "model_downloads.link_error");
    assert.equal(findIn(alert, node => node.type === "code").props.children, "https://coeiroink.invalid");
    refuse = false;
    await anchor(render(), "https://voicevox.invalid").props.onClick(click());
    assert.equal(find(render(), node => node.props?.role === "alert"), null);
    runtime.unmount();
});
