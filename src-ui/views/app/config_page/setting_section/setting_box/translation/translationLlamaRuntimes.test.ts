import { CORE_RUNTIME_ROLES } from "../../../../../../logics/test/coreAnswers.ts";
import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, find, findIn, nodesIn } from "../../../../../../logics/test/hookHarness.ts";
import type { HookRuntime } from "../../../../../../logics/test/hookHarness.ts";

// What the runtime setup's hook gives the section, as far as it reads it.
interface VcRuntimes {
    catalog: { runtimes: { id: string }[] } | null;
    state: { jobs: Record<string, unknown>; installed: Record<string, string> };
    send: (endpoint: string, data?: unknown) => unknown;
}

// llama.cpp's server for the translation LLMs (ADR-015): offered only where the backend offers
// it, set up through the runtime setup after the user's consent, never fetched unasked.
const load = async (runtime: HookRuntime, hints = false) => {
    const heading = await loadModule<typeof import("../advanced_settings/catalogHeading.tsx")>(
        new URL("../advanced_settings/catalogHeading.tsx", import.meta.url), runtime, { "../_components/hint/Hint": { Hint: "hint" } });
    return (await loadModule<typeof import("./TranslationLlamaRuntimes.tsx")>(new URL("./TranslationLlamaRuntimes.tsx", import.meta.url), runtime, {
        "../../../../../../logics/voice/useVcRuntimes": { useVcRuntimes: () => ({ ...vc, catalog: vc.catalog && { ...vc.catalog, roles: CORE_RUNTIME_ROLES } }) },
        "../advanced_settings/VcRuntimeSetup": { VcRuntimeSetup: "runtime-setup" },
        "../advanced_settings/catalogHeading": heading,
        "../_components/hint/Hint": { useHintDescriptions: () => hints },
    })).TranslationLlamaRuntimes;
};

let vc: VcRuntimes;

test("the Vulkan build is offered where the backend offers it, and nothing starts unasked", async () => {
    const runtime = hooks(), sent: [string, unknown][] = [];
    vc = { catalog: null, state: { jobs: {}, installed: {} }, send: (endpoint, data) => sent.push([endpoint, data]) };
    const TranslationLlamaRuntimes = await load(runtime);
    assert.equal(runtime.render(TranslationLlamaRuntimes), null);
    assert.deepEqual(sent.map(([endpoint]) => endpoint), ["/get/data/vc_runtime_catalog", "/get/data/vc_runtime_state"]);
    vc.catalog = { runtimes: [{ id: "rvc" }, { id: "onnxruntime-directml" }] };
    assert.equal(runtime.render(TranslationLlamaRuntimes), null);
    // A CPU build an older backend might list is not shown: only the Vulkan build is offered.
    vc.catalog = { runtimes: [{ id: "rvc" }, { id: "llamacpp-vulkan" }, { id: "llamacpp-cpu" }] };
    const tree = runtime.render(TranslationLlamaRuntimes);
    const setups: unknown[] = [];
    find(tree, node => { if (node.type === "runtime-setup") setups.push(node.props); return false; });
    assert.deepEqual(setups, [{ engine: "llamacpp-vulkan" }]);
    assert.ok(tree);
    assert.equal(tree.props["aria-label"], "translation_catalog.llamacpp.label");
    assert.equal(sent.length, 2, "showing it starts no setup");
});

test("the build set up or removed makes the catalog ask again", async () => {
    const runtime = hooks(), asked: string[] = [];
    vc = { catalog: { runtimes: [{ id: "llamacpp-vulkan" }] }, state: { jobs: {}, installed: {} }, send: () => {} };
    const TranslationLlamaRuntimes = await load(runtime);
    const onInstalled = () => asked.push("catalog");
    runtime.render(TranslationLlamaRuntimes, { onInstalled });
    runtime.render(TranslationLlamaRuntimes, { onInstalled });
    assert.deepEqual(asked, []);
    vc.state = { jobs: {}, installed: { "llamacpp-vulkan": "C:/state/vc_runtimes/llamacpp-vulkan" } };
    runtime.render(TranslationLlamaRuntimes, { onInstalled });
    assert.deepEqual(asked, ["catalog"]);
    runtime.render(TranslationLlamaRuntimes, { onInstalled });
    assert.deepEqual(asked, ["catalog"]);
});

test("under HintDescriptions the llama.cpp explanation moves into the heading's hint (#1112)", async () => {
    vc = { catalog: { runtimes: [{ id: "llamacpp-vulkan" }] }, state: { jobs: {}, installed: {} }, send: () => {} };
    const hintedRuntime = hooks();
    const Hinted = await load(hintedRuntime, true);
    const hintedTree = hintedRuntime.render(Hinted);
    assert.ok(hintedTree);
    const hint = findIn(hintedTree, node => node.type === "hint");
    assert.equal(hint.props.text, "translation_catalog.llamacpp.desc");
    assert.equal(hint.props.focusable, true);
    assert.equal(nodesIn(hintedTree).filter(node => node.type === "p").length, 0);

    const plainRuntime = hooks();
    const Plain = await load(plainRuntime, false);
    const plainTree = plainRuntime.render(Plain);
    assert.ok(plainTree);
    assert.equal(find(plainTree, node => node.type === "hint"), null);
    assert.equal(findIn(plainTree, node => node.type === "p").props.children, "translation_catalog.llamacpp.desc");
});
