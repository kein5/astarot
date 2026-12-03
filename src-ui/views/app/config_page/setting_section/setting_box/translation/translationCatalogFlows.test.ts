// What a user does with the translation catalog (#413): the groups, adding an entry of each
// group, using one and removing one, and what a card says about an API key. Until 0.6.0 a
// Playwright test drew the page in a browser (tests/voice/test_translation_catalog_ui.py); no CI
// job ran it. The page is drawn here part by part, as TranslationCatalog.test.ts draws the cards.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { componentName, componentOf, drawWith, find, findIn, hooks, loadModule, nodesIn, treeNode, unchecked, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import type { HookRuntime, TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import { flush, loadBridgeRoutes } from "../../../../../../logics/test/bridgeHarness.ts";
import * as translationCatalog from "../../../../../../logics/translation/translationCatalog.ts";
import type { ApiItem, EngineItem, TranslationCatalog, TranslationProtocol, TranslationRuntime } from "../../../../../../logics/translation/translationCatalog.ts";
import type { PendingCatalogChange } from "../../../../../../logics/translation/useTranslationCatalog.ts";
import { replyOf } from "../../../../../../logics/test/featureAnswers.ts";
import type { FeatureAnswer } from "../../../../../../logics/test/featureAnswers.ts";

const REGISTER = "/run/register_translation_catalog_entry";

// What the section reads of useTranslationCatalog; each test sets it and reads what was sent.
interface CatalogHook {
    catalog: TranslationCatalog | null;
    error: string | null;
    // The group of the change a refusal answered (#1266): the group that says it.
    errorGroup?: unknown;
    pending: PendingCatalogChange | null;
    send: (endpoint: string, data?: unknown) => void;
}
let hook: CatalogHook;
let sent: [string, unknown][];

// Test data: the entries the app ships, with only the fields the cards read.
const shippedEngine: EngineItem[] = [
    { id: "m2m100_418M-ct2-int8", weight: "m2m100_418M-ct2-int8", origin: "builtin", name: "m2m100_418M-ct2-int8", runtime: "onnx",
        non_commercial: false, available: true, in_use: true },
    { id: "nllb-200-distilled-600M-ct2-int8", weight: "nllb-200-distilled-600M-ct2-int8", origin: "builtin",
        name: "nllb-200-distilled-600M-ct2-int8", runtime: "onnx", non_commercial: true, available: false, in_use: false },
];
const shippedApi: ApiItem[] = [
    { id: "DeepL_API", origin: "builtin", name: "DeepL_API", kind: "cloud", available: false },
    { id: "Ollama", origin: "builtin", name: "Ollama", kind: "local_server", available: true },
];
const catalogWith = (engine: EngineItem[] = [], api: ApiItem[] = [], runtimes: TranslationRuntime[] = ["onnx"]): TranslationCatalog =>
    ({ engine: [...shippedEngine, ...engine], api: [...shippedApi, ...api], runtimes, protocols: ["openai_compatible"] });

const reset = (catalog: TranslationCatalog) => {
    sent = [];
    hook = { catalog, error: null, pending: null, send: (endpoint, data) => { sent.push([endpoint, data]); } };
};
const sentTo = (endpoint: string) => sent.filter(([to]) => to === endpoint).map(([, data]) => data);
// A second protocol, given on purpose: the core has one (TRANSLATION_PROTOCOLS), and the API form's
// list of two is what it offers once the core has more.
const OTHER_PROTOCOL = unchecked<TranslationProtocol>("other_kind");

// t: the words of the test's own, where a test reads what a key is given; the harness's otherwise.
type Translate = (key: string, options?: object) => string;
const loadSection = async (runtime: HookRuntime, t?: Translate) => {
    const heading = await loadModule<typeof import("../advanced_settings/catalogHeading.tsx")>(
        new URL("../advanced_settings/catalogHeading.tsx", import.meta.url), runtime, { "../_components/hint/Hint": { Hint: "hint" } });
    return loadModule<typeof import("./TranslationCatalog.tsx")>(new URL("./TranslationCatalog.tsx", import.meta.url), runtime, {
        "../../../../../../logics/translation/useTranslationCatalog": { useTranslationCatalog: () => hook },
        // Every shipped model is one the model list shows here (#565).
        "../../../../../../logics/translation/useListedLocalWeights": { useListedLocalWeights: () => new Set(shippedEngine.map(item => item.weight)) },
        "../../../../../../logics/translation/translationCatalog": translationCatalog,
        "../../../../../../logics/common/endpointPrivacy": { endpointNotices: () => ({ description: "", warning: null }) },
        "../_components": { SectionLabelComponent: "section-label" },
        "../_components/hint/Hint": { useHintDescriptions: () => false },
        "../_components/fold/Fold": { Fold: "fold" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_components/form_row/FormRow": { FormRow: "row" }, "../_components/path_field/PathField": { PathField: "path-field" },
        "../advanced_settings/catalogHeading": heading,
        "../advanced_settings/catalogLayout": { CatalogSection: "catalog-section", useCatalogLayout: () => "list", CatalogList: "ul", CatalogFacts: "catalog-facts", CatalogLayoutSwitch: "catalog-layout-switch" },
        "./TranslationLlamaRuntimes": { TranslationLlamaRuntimes: "llama-runtimes" },
        ...(t ? { "@useI18n": { useI18n: () => ({ t }) } } : {}),
    });
};

// The two groups as the page draws them, each in its system's part (#1266 ★17), and one of them.
async function section(context: TestContext, t?: Translate) {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const module = await loadSection(runtime, t);
    const trees = (["engine", "api"] as const).map(group => runtime.render(module.TranslationCatalogGroup, { group }));
    const tree = unchecked<TreeNode>({ type: "page", props: { children: trees } });
    const group = (id: "engine" | "api") => {
        const node = findIn(tree, node => componentName(node) === "CatalogGroup" && node.props.group === id, `the ${id} group`);
        runtime.remount();
        return drawWith(runtime, node);
    };
    return { runtime, tree, group };
}

// A component of a group, drawn in a runtime of its own so it keeps its state from one draw to
// the next, as a mounted component does. The hook's values are read again at every draw.
async function mounted(context: TestContext, group: "engine" | "api", pick: (node: TreeNode) => boolean, what: string, t?: Translate) {
    const { runtime, group: draw } = await section(context, t);
    const node = findIn(draw(group), pick, what);
    runtime.remount();
    const component = componentOf(node), props = node.props;
    return () => runtime.render(component, props);
}
const form = (context: TestContext, group: "engine" | "api", t?: Translate) =>
    mounted(context, group, node => componentName(node) === (group === "engine" ? "EngineForm" : "ApiForm"), `the ${group} form`, t);
const card = (context: TestContext, group: "engine" | "api", id: string, t?: Translate) =>
    mounted(context, group, node => componentName(node) === "EntryCard" && node.props.item.id === id, `the card of ${id}`, t);

// The words a tree shows (translation keys here), in order.
function textOf(value: unknown): string {
    if (typeof value === "string" || typeof value === "number") return String(value);
    if (Array.isArray(value)) return value.map(textOf).filter(Boolean).join(" ");
    const node = treeNode(value);
    return node ? textOf(node.props?.children) : "";
}
// The engine form's path is a row of its own with a path field (#1231).
const pathRow = (tree: TreeNode, key: string) =>
    find(tree, node => node.type === "row" && typeof node.props.label === "string" && node.props.label.startsWith(key));
const labelled = (tree: TreeNode, key: string) => {
    const row = pathRow(tree, key);
    if (row) return findIn(row, node => node.type === "path-field", `the path field ${key}`);
    const label = findIn(tree, node => node.type === "label" && textOf(node).startsWith(key), `the field ${key}`);
    // The fields are the kit's TextField; the selects are the kit's Select (D-14).
    return findIn(label, node => node.type === kitStandIns.TextField || node.type === kitStandIns.Select, `the control of ${key}`);
};
// A path field's change takes the value itself; a field's and a list's take an event.
const type = (tree: TreeNode, key: string, value: string) => {
    const control = labelled(tree, key);
    control.props.onChange(control.type === "path-field" ? value : { target: { value } });
};
// The catalog's buttons are the kit's Button.
// A button by its words: the kit's, or one of the kit's confirmation inside a card.
const BUTTONS: unknown[] = [kitStandIns.Button, kitStandIns.InlineConfirmTrigger, kitStandIns.InlineConfirmCancel, kitStandIns.InlineConfirmAction];
const button = (tree: TreeNode, key: string) => findIn(tree, node => BUTTONS.includes(node.type) && textOf(node) === key, `the button ${key}`);
const alerts = (tree: TreeNode) => nodesIn(tree).filter(node => node.props?.role === "alert").map(textOf);
// #912: a form's problem is said under its button, so the button stays under the pointer when the
// problem appears.
const underButton = (tree: TreeNode, words: string) => {
    const nodes = nodesIn(tree);
    const at = nodes.findIndex(node => node.type === kitStandIns.Button && textOf(node) === words);
    const alert = nodes.findIndex(node => node.props?.role === "alert");
    assert.ok(at >= 0 && alert > at, `the problem (${alert}) after the button (${at})`);
    // In the line kept for it, which the form has before any problem.
    const slot = find(tree, node => node.props?.className === "problem_slot");
    assert.ok(slot && find(slot, node => node.props?.role === "alert"), "the problem in the line kept for it");
};
// Enter in a field of the form, as a keyboard user adds an entry.
const pressEnter = (tree: TreeNode) => findIn(tree, node => node.props?.role === "group").props.onKeyDown(
    { key: "Enter", target: { tagName: "INPUT" }, preventDefault: () => {} });
// The backend answers the form's own request: without a refusal, or with one.
const answer = (draw: () => TreeNode, group: "engine" | "api", error: string | null = null) => {
    hook.pending = { endpoint: REGISTER, id: null, group };
    draw();
    hook.pending = null;
    hook.error = error;
    draw();
    return draw();
};

test("each group says when nothing was added, and keeps the entries the app ships folded with what they are", async context => {
    reset(catalogWith());
    const { runtime, group } = await section(context);
    // The page asks for the catalog once for both groups (Translation.tsx): a group asks nothing itself.
    assert.deepEqual(sent, []);
    for (const id of ["engine", "api"] as const) assert.ok(textOf(group(id)).includes("translation_catalog.none_added"), id);
    // The models the app ships: a bar of the app's one fold, named by its summary.
    const fold = findIn(group("engine"), node => node.type === "fold" && node.props.summary === "translation_catalog.shipped_title", "the models' fold");
    const cards = nodesIn(fold).filter(node => componentName(node) === "ShippedCard").map(node => { runtime.remount(); return drawWith(runtime, node); });
    assert.equal(cards.length, 2);
    // The fold's title says they are the app's; the cards carry no mark that repeats it (#1266 T-6).
    for (const shipped of cards) assert.ok(!textOf(shipped).includes("translation_catalog.badge.builtin"));
    // The APIs the app ships are the providers of the page's API part, with their keys: no fold of
    // them here (#1266 T-8).
    assert.equal(find(group("api"), node => node.type === "fold" && node.props.summary === "translation_catalog.shipped_title"), null);
    assert.equal(find(group("api"), node => componentName(node) === "ShippedCard"), null);
    const shipped = (id: string) => {
        const node = findIn(group("engine"), node => componentName(node) === "ShippedCard" && node.props.item.id === id, id);
        runtime.remount();
        return drawWith(runtime, node);
    };
    assert.ok(textOf(shipped("nllb-200-distilled-600M-ct2-int8")).includes("translation_catalog.badge.non_commercial"));
    assert.ok(!textOf(shipped("m2m100_418M-ct2-int8")).includes("translation_catalog.badge.non_commercial"));
});

test("an engine entry is not sent without a name; Enter sends it once, cleaned, and the form empties after the answer", async context => {
    reset(catalogWith());
    const draw = await form(context, "engine");
    assert.ok(find(draw(), node => node.props?.className === "problem_slot"), "a line kept for a problem before any (#912)");
    button(draw(), "translation_catalog.add_do").props.onClick();
    assert.deepEqual(alerts(draw()), ["translation_catalog.problem.name_missing"]);
    underButton(draw(), "translation_catalog.add_do");
    assert.deepEqual(sentTo(REGISTER), []);
    type(draw(), "translation_catalog.field.name", "My NLLB");
    type(draw(), "translation_catalog.field.folder", '"C:\\Models\\nllb 1.3B"');
    type(draw(), "translation_catalog.field.languages", "ja, en");
    pressEnter(draw());
    assert.deepEqual(sentTo(REGISTER), [{ group: "engine", name: "My NLLB", runtime: "onnx", folder: "C:\\Models\\nllb 1.3B", languages: ["ja", "en"] }]);
    assert.deepEqual(alerts(draw()), []);
    // While the answer is awaited, nothing in the form can be changed or sent again.
    hook.pending = { endpoint: REGISTER, id: null, group: "engine" };
    assert.equal(labelled(draw(), "translation_catalog.field.name").props.disabled, true);
    assert.equal(button(draw(), "translation_catalog.add_do").props.disabled, true);
    const done = answer(draw, "engine");
    for (const key of ["translation_catalog.field.name", "translation_catalog.field.folder", "translation_catalog.field.languages"])
        assert.equal(labelled(done, key).props.value, "", key);
});

test("an added engine entry is the user's, names its languages, is used with one press and cannot be removed while in use", async context => {
    const mine: EngineItem = { id: "tr-1", weight: "user:tr-1", origin: "user", name: "My NLLB", runtime: "onnx",
        folder: "C:\\Models\\nllb 1.3B", languages: ["ja", "en"], available: true, in_use: false };
    reset(catalogWith([mine]));
    const draw = await card(context, "engine", "tr-1");
    const ready = draw();
    assert.ok(textOf(ready).includes("translation_catalog.badge.user"));
    assert.ok(textOf(ready).includes("ja, en"));
    assert.equal(button(ready, "translation_catalog.remove").props.disabled, false);
    // Use covers the card, pressed anywhere on it, and names the entry (#1254).
    const use = button(ready, "translation_catalog.use.engine");
    assert.deepEqual([treeNode(ready)?.props.className, use.props.className], ["pressable", "press"]);
    assert.match(String(use.props["aria-label"]), /^translation_catalog\.use_named\.engine/);
    use.props.onClick();
    assert.deepEqual(sentTo("/run/use_translation_catalog_entry"), [{ id: "tr-1" }]);

    reset(catalogWith([{ ...mine, in_use: true }]));
    const inUse = (await card(context, "engine", "tr-1"))();
    assert.equal(find(inUse, node => node.type === kitStandIns.Button && textOf(node) === "translation_catalog.use.engine"), null);
    assert.equal(treeNode(inUse)?.props.className, undefined, "the card in use has nothing to press");
    assert.equal(button(inUse, "translation_catalog.remove").props.disabled, true);
    assert.ok(textOf(inUse).includes("translation_catalog.remove_in_use"));
});

test("a translation LLM asks for its .gguf file and device, and its card waits for llama.cpp's server (ADR-015)", async context => {
    reset(catalogWith([], [], ["onnx", "llamacpp"]));
    const draw = await form(context, "engine");
    assert.equal(find(draw(), node => node.type === "label" && textOf(node).startsWith("translation_catalog.field.device")), null);
    type(draw(), "translation_catalog.field.runtime", "llamacpp");
    const llm = draw();
    assert.ok(textOf(llm).includes("translation_catalog.add_help.engine_llamacpp"));
    assert.equal(pathRow(llm, "translation_catalog.field.folder"), null);
    // The model's GGUF file is picked as a GGUF file (#1231); an ONNX model's folder as a folder.
    assert.deepEqual(labelled(llm, "translation_catalog.field.file").props.pick, { kind: "file", extensions: ["gguf"] });
    assert.deepEqual(nodesIn(labelled(llm, "translation_catalog.field.device")).filter(node => node.type === kitStandIns.SelectOption)
        .map(node => [node.props.value, textOf(node)]), [["auto", "translation_catalog.device.auto"], ["cpu", "translation_catalog.device.cpu"]]);
    type(draw(), "translation_catalog.field.name", "TranslateGemma 4B");
    type(draw(), "translation_catalog.field.file", "C:\\Models\\translategemma");
    button(draw(), "translation_catalog.add_do").props.onClick();
    assert.deepEqual(alerts(draw()), ["translation_catalog.problem.file_missing"]);
    assert.deepEqual(sentTo(REGISTER), []);
    type(draw(), "translation_catalog.field.file", '"C:\\Models\\translategemma-4b-it.Q4_K_M.gguf"');
    type(draw(), "translation_catalog.field.device", "cpu");
    button(draw(), "translation_catalog.add_do").props.onClick();
    assert.deepEqual(sentTo(REGISTER), [{ group: "engine", name: "TranslateGemma 4B", runtime: "llamacpp",
        file: "C:\\Models\\translategemma-4b-it.Q4_K_M.gguf", languages: [], device: "cpu" }]);

    reset(catalogWith([{ id: "tr-1", weight: "user:tr-1", origin: "user", name: "TranslateGemma 4B", runtime: "llamacpp",
        file: "C:\\Models\\translategemma-4b-it.Q4_K_M.gguf", device: "cpu", languages: [], available: false, server_ready: false, in_use: false }],
    [], ["onnx", "llamacpp"]));
    const waiting = (await card(context, "engine", "tr-1"))();
    assert.equal(waiting.props["data-status"], "no_server");
    for (const key of ["translation_catalog.fact.file", "translation_catalog.device.cpu"]) assert.ok(textOf(waiting).includes(key), key);
    assert.deepEqual(alerts(waiting), ["translation_catalog.state_help.no_server"]);
    assert.equal(button(waiting, "translation_catalog.use.engine").props.disabled, true);
});

test("an API entry asks for its key, keeps what was typed when the backend refuses it, and empties the key once added", async context => {
    reset(catalogWith());
    const draw = await form(context, "api");
    type(draw(), "translation_catalog.field.name", "Home server");
    type(draw(), "translation_catalog.field.url", "http://192.168.1.5:8000/v1");
    button(draw(), "translation_catalog.add_do").props.onClick();
    assert.deepEqual(alerts(draw()), ["translation_catalog.problem.key_missing"]);
    underButton(draw(), "translation_catalog.add_do");
    type(draw(), "translation_catalog.field.key", " secret-key ");
    button(draw(), "translation_catalog.add_do").props.onClick();
    const request = { group: "api", name: "Home server", protocol: "openai_compatible", url: "http://192.168.1.5:8000/v1", model: "", auth_key: "secret-key" };
    assert.deepEqual(sentTo(REGISTER), [request]);
    // A refusal: what was typed stays, the key included, and the section says why.
    const refused = answer(draw, "api", "translation_catalog_url_invalid");
    assert.equal(labelled(refused, "translation_catalog.field.name").props.value, "Home server");
    assert.equal(labelled(refused, "translation_catalog.field.key").props.value, " secret-key ");
    const { tree } = await section(context);
    assert.ok(alerts(tree).some(text => text.startsWith("translation_catalog.errors.translation_catalog_url_invalid")));
    // Added: the key is gone from the form, and only the fact that it is kept is shown.
    button(draw(), "translation_catalog.add_do").props.onClick();
    assert.deepEqual(sentTo(REGISTER), [request, request]);
    const added = answer(draw, "api");
    assert.equal(labelled(added, "translation_catalog.field.key").props.value, "");
    assert.equal(labelled(added, "translation_catalog.field.key").props.type, "password");

    reset(catalogWith([], [{ id: "tr-1", origin: "user", name: "Home server", protocol: "openai_compatible",
        url: "http://192.168.1.5:8000/v1", model: "", has_key: true, key_in_memory: false, in_use: false }]));
    const kept = (await card(context, "api", "tr-1"))();
    for (const key of ["translation_catalog.key_kept", "translation_catalog.model_first"]) assert.ok(textOf(kept).includes(key), key);
});

test("removing an entry asks first; going back sends nothing", async context => {
    reset(catalogWith([], [{ id: "tr-1", origin: "user", name: "Home server", protocol: "openai_compatible",
        url: "http://192.168.1.5:8000/v1", model: "", has_key: true, key_in_memory: false, in_use: true }]));
    const draw = await card(context, "api", "tr-1");
    button(draw(), "translation_catalog.remove").props.onClick();
    const confirm = findIn(draw(), node => node.props?.["aria-label"] === "translation_catalog.remove_confirm_label", "the confirmation");
    assert.ok(textOf(confirm).includes("translation_catalog.remove_confirm.api"));
    button(confirm, "translation_catalog.back").props.onClick();
    assert.equal(find(draw(), node => node.props?.["aria-label"] === "translation_catalog.remove_confirm_label"), null);
    assert.deepEqual(sentTo("/run/remove_translation_catalog_entry"), []);
    button(draw(), "translation_catalog.remove").props.onClick();
    button(draw(), "translation_catalog.remove_do").props.onClick();
    assert.deepEqual(sentTo("/run/remove_translation_catalog_entry"), [{ id: "tr-1" }]);
    assert.equal(find(draw(), node => node.props?.["aria-label"] === "translation_catalog.remove_confirm_label"), null, "the removal closes it");
});

test("removing asks with the kit's confirmation in the card: the danger trigger, the way back, the removal", async context => {
    reset(catalogWith([], [{ id: "tr-1", origin: "user", name: "Home server", protocol: "openai_compatible",
        url: "http://192.168.1.5:8000/v1", model: "", has_key: true, key_in_memory: false, in_use: false }]));
    const draw = await card(context, "api", "tr-1", (key, options) => options ? `${key} ${JSON.stringify(options)}` : key);
    // The trigger is inside the confirmation's root, which returns the focus to it after the way back (H-07).
    const root = findIn(draw(), node => node.type === kitStandIns.InlineConfirm, "the root");
    const trigger = button(root, "translation_catalog.remove");
    assert.deepEqual([trigger.type, trigger.props.tone], [kitStandIns.InlineConfirmTrigger, "danger"]);
    trigger.props.onClick();
    const confirm = findIn(draw(), node => node.type === kitStandIns.InlineConfirmContent, "the confirmation");
    assert.deepEqual([confirm.props["aria-label"], findIn(confirm, node => node.type === kitStandIns.InlineConfirmDescription).props.children],
        ["translation_catalog.remove_confirm_label {\"name\":\"Home server\"}", "translation_catalog.remove_confirm.api"]);
    assert.deepEqual([button(confirm, "translation_catalog.back").type, button(confirm, "translation_catalog.remove_do").type],
        [kitStandIns.InlineConfirmCancel, kitStandIns.InlineConfirmAction]);
});

test("an API entry whose key the store did not take says how long the key lasts, and one whose key was lost says what to do", async context => {
    const home: ApiItem = { id: "tr-1", origin: "user", name: "Home server", protocol: "openai_compatible",
        url: "http://192.168.1.5:8000/v1", model: "", has_key: false, key_in_memory: true, in_use: false };
    reset(catalogWith([], [home]));
    const held = (await card(context, "api", "tr-1"))();
    for (const key of ["translation_catalog.key_memory", "translation_catalog.key_memory_help"]) assert.ok(textOf(held).includes(key), key);
    assert.ok(!textOf(held).includes("translation_catalog.key_kept"));
    assert.equal(button(held, "translation_catalog.use.api").props.disabled, false);

    // The app was closed before the store took the key: the entry stays, without a key.
    reset(catalogWith([], [{ ...home, key_in_memory: false }]));
    const lost = (await card(context, "api", "tr-1"))();
    assert.ok(textOf(lost).includes("translation_catalog.key_none"));
    assert.deepEqual(alerts(lost), ["translation_catalog.state_help.no_key"]);
    assert.equal(button(lost, "translation_catalog.use.api").props.disabled, true);
    assert.equal(button(lost, "translation_catalog.remove").props.disabled, false);
});

test("the catalog hook makes one change at a time, keeps the answer and the code of a refusal", async () => {
    const runtime = hooks(), transport: [string, unknown][] = [];
    const state = await loadModule<typeof import("../../../../../../logics/translation/translationCatalogState.ts")>(
        new URL("../../../../../../logics/translation/translationCatalogState.ts", import.meta.url), runtime, { "./translationCatalog.ts": translationCatalog });
    const module = await loadModule<typeof import("../../../../../../logics/translation/useTranslationCatalog.ts")>(
        new URL("../../../../../../logics/translation/useTranslationCatalog.ts", import.meta.url), runtime, {
            "./translationCatalogState.ts": state,
            // Each request waits for its answer (errors/featureRefusal.ts): here the core takes it.
            "../common/ipcClient.ts": { requestCommand: async (endpoint: string, data?: unknown) => { transport.push([endpoint, data]); return replyOf(endpoint, true); } },
        });
    const use = () => runtime.render(module.useTranslationCatalog);
    await use().send("/get/data/translation_catalog");
    assert.equal(use().pending, null, "a read waits for nothing");
    await use().send("/run/use_translation_catalog_entry", { id: "tr-1" });
    assert.deepEqual(use().pending, { endpoint: "/run/use_translation_catalog_entry", id: "tr-1", group: null });
    await use().send("/run/remove_translation_catalog_entry", { id: "tr-2" });
    assert.deepEqual(transport.map(([endpoint]) => endpoint), ["/get/data/translation_catalog", "/run/use_translation_catalog_entry"],
        "a second change waits for the first one's answer");
    const answered = catalogWith();
    use().acknowledge(answered);
    assert.deepEqual(use().catalog, answered);
    assert.deepEqual([use().pending, use().error], [null, null]);
    await use().send(REGISTER, { group: "api" });
    use().fail("translation_catalog_url_invalid");
    assert.deepEqual([use().pending, use().error], [null, "translation_catalog_url_invalid"]);
    use().updateCatalog({ engine: [], api: [] });
    const normalized = { engine: [], api: [], runtimes: [], protocols: [] };
    assert.deepEqual(use().catalog, normalized);
    // An answer without the two groups is not a catalog.
    use().updateCatalog(unchecked<TranslationCatalog>({ engine: [] }));
    assert.deepEqual(use().catalog, normalized);
});

test("a change or a read that cannot be sent says the core is not there; only a change's refusal is its group's", async () => {
    const runtime = hooks(), asked: string[] = [];
    let answer: FeatureAnswer = false;
    const state = await loadModule<typeof import("../../../../../../logics/translation/translationCatalogState.ts")>(
        new URL("../../../../../../logics/translation/translationCatalogState.ts", import.meta.url), runtime, { "./translationCatalog.ts": translationCatalog });
    const module = await loadModule<typeof import("../../../../../../logics/translation/useTranslationCatalog.ts")>(
        new URL("../../../../../../logics/translation/useTranslationCatalog.ts", import.meta.url), runtime, {
            "./translationCatalogState.ts": state,
            "../common/ipcClient.ts": { requestCommand: async (endpoint: string) => { asked.push(endpoint); return replyOf(endpoint, answer); } },
        });
    const use = () => runtime.render(module.useTranslationCatalog);
    await use().send(REGISTER, { group: "api" });
    assert.deepEqual([use().pending, use().error, use().errorGroup], [null, "backend_unavailable", "api"]);
    // The catalog's own reading is no group's: the page says it at the top.
    await use().send("/get/data/translation_catalog");
    assert.deepEqual([use().pending, use().error, use().errorGroup], [null, "backend_unavailable", null]);
    // A refusal the core gave no code for gets the general one.
    answer = true;
    for (const code of [null, ""]) {
        await use().send("/run/use_translation_catalog_entry", { id: "tr-1", group: "engine" });
        use().fail(code);
        assert.deepEqual([use().pending, use().error, use().errorGroup], [null, "translation_catalog_failed", "engine"], String(code));
    }
    // #1328: the change reads its refusal from its own answer, and one the core failed (500), which
    // may have been made in part, reads the catalog again.
    answer = { status: 400, result: { error_code: "translation_catalog_url_invalid" } };
    await use().send(REGISTER, { group: "api" });
    assert.deepEqual([use().pending, use().error, use().errorGroup], [null, "translation_catalog_url_invalid", "api"]);
    asked.length = 0;
    answer = { status: 500, result: "Internal error" };
    await use().send("/run/remove_translation_catalog_entry", { id: "tr-1", group: "engine" });
    assert.deepEqual(asked, ["/run/remove_translation_catalog_entry", "/get/data/translation_catalog"]);
    assert.deepEqual([use().pending, use().error], [null, "translation_catalog_failed"]);
});

// One change at a time: the reading after a change the core failed (500) may be refused while a
// newer change waits for its answer. The refusal is said, and the change waits on.
test("a refused or unsent reading of the catalog leaves a newer change waiting for its own answer", async () => {
    const runtime = hooks(), waiting = new Map<string, ((answer: FeatureAnswer) => void)[]>();
    const state = await loadModule<typeof import("../../../../../../logics/translation/translationCatalogState.ts")>(
        new URL("../../../../../../logics/translation/translationCatalogState.ts", import.meta.url), runtime, { "./translationCatalog.ts": translationCatalog });
    const module = await loadModule<typeof import("../../../../../../logics/translation/useTranslationCatalog.ts")>(
        new URL("../../../../../../logics/translation/useTranslationCatalog.ts", import.meta.url), runtime, {
            "./translationCatalogState.ts": state,
            "../common/ipcClient.ts": { requestCommand: (endpoint: string) => new Promise(resolve => {
                waiting.set(endpoint, [...waiting.get(endpoint) ?? [], answer => { resolve(replyOf(endpoint, answer)); }]);
            }) },
        });
    const use = () => runtime.render(module.useTranslationCatalog);
    // The core's answer to the oldest request of the endpoint still waiting.
    const answer = (endpoint: string, given: FeatureAnswer) => waiting.get(endpoint)?.shift()?.(given);
    const CATALOG = "/get/data/translation_catalog", pending = { endpoint: REGISTER, id: null, group: "api" };
    for (const read of [{ status: 423, result: { error_code: "translation_catalog_busy" } }, false] as const) {
        const failed = use().send("/run/use_translation_catalog_entry", { id: "tr-1", group: "engine" });
        answer("/run/use_translation_catalog_entry", { status: 500, result: "Internal error" });
        await failed;
        const registering = use().send(REGISTER, { group: "api" });
        answer(CATALOG, read);
        await flush();
        assert.deepEqual([use().pending, use().error, use().errorGroup],
            [pending, read === false ? "backend_unavailable" : "translation_catalog_busy", "api"], JSON.stringify(read));
        answer(REGISTER, { status: 400, result: { error_code: "translation_catalog_url_invalid" } });
        await registering;
        assert.deepEqual([use().pending, use().error, use().errorGroup], [null, "translation_catalog_url_invalid", "api"], "its own answer ends it");
    }
});

test("an entry added, used or removed makes the page read the translation settings it may have changed", async () => {
    const reads = ["/get/data/selectable_ctranslate2_weight_type_dict", "/get/data/selected_ctranslate2_weight_type",
        "/get/data/openai_compatible_url", "/get/data/openai_compatible_auth_key",
        "/get/data/selectable_openai_compatible_model_list", "/get/data/selected_openai_compatible_model"];
    for (const endpoint of [REGISTER, "/run/use_translation_catalog_entry", "/run/remove_translation_catalog_entry"]) {
        const routes = await loadBridgeRoutes();
        routes.receiveRoutes({ endpoint, status: 400, result: { error_code: "translation_catalog_failed" } });
        assert.deepEqual(routes.reads.filter(read => reads.includes(read)), [], `${endpoint}: a refusal changed nothing`);
        routes.receiveRoutes({ endpoint, status: 200, result: catalogWith() });
        assert.deepEqual(routes.reads.filter(read => reads.includes(read)), reads, endpoint);
    }
});

// #1228: the cards say which built-in model is in use, so a model chosen in the list or on a card
// is read back into them; a refused choice changes nothing.
test("choosing the translation model makes the catalog read again which model is in use", async () => {
    const routes = await loadBridgeRoutes();
    const asked = () => routes.reads.filter(read => read === "/get/data/translation_catalog").length;
    const before = asked();
    routes.receiveRoutes({ endpoint: "/set/data/selected_ctranslate2_weight_type", status: 400,
        result: { error_code: "TRANSLATION_WEIGHT_CONSENT_REQUIRED", data: "nllb" } });
    assert.equal(asked(), before, "a refusal changed nothing");
    routes.receiveRoutes({ endpoint: "/set/data/selected_ctranslate2_weight_type", status: 200, result: "m2m100_418M-ct2-int8" });
    assert.equal(asked(), before + 1);
});

// #1266 ★17: the catalog's groups are in their systems' parts, before 「詳細設定」, never inside it
// (#597): the models with the model on this PC, the APIs the user added after the providers.
test("on the translation page each group of the catalog is in its system's part, before More settings", () => {
    const page = readFileSync(new URL("./Translation.tsx", import.meta.url), "utf8");
    const at = (text: string) => { const index = page.indexOf(text); assert.ok(index > 0, text); return index; };
    // The catalog is drawn by its container, which gives its built-in cards the model list's choice (#1228).
    const order = ["<TranslationEngine_Container />", `<EngineGroup group="local">`, "<AITranslation_Container />", `<TranslationCatalog_Container group="engine" />`,
        `<EngineGroup group="api">`, "<ExternalTranslationAPI_Container />", "<LocalLLM_Container />", `<TranslationCatalog_Container group="api" />`,
        "<AdvancedSection", "<LLMTranslationOptions_Container />", "</AdvancedSection>"].map(at);
    assert.deepEqual(order, [...order].sort((a, b) => a - b));
    assert.equal((page.match(/<TranslationCatalogGroup /g) ?? []).length, 1, "the container draws its group once");
});

// The forms' fields are the kit's TextField, never spell-checked; a path, an address and a key are
// in the monospaced font. Add waits while there is no engine to run a model, and the card's actions
// are the kit's primary Use and danger Remove.
test("the forms' fields and the cards' actions are the kit's parts", async context => {
    reset(catalogWith());
    const engine = (await form(context, "engine"))();
    const fields = ["translation_catalog.field.name", "translation_catalog.field.languages"].map(key => labelled(engine, key));
    assert.deepEqual(fields.map(field => [field.type === kitStandIns.TextField, field.props.spellCheck, field.props.mono ?? false]),
        [[true, false, false], [true, false, false]]);
    // The model's folder is a path field: the kit's monospaced field beside the folder's picker (#1231).
    const folder = labelled(engine, "translation_catalog.field.folder");
    assert.deepEqual([folder.type, folder.props.pick, folder.props.label, folder.props.maxLength],
        ["path-field", { kind: "folder" }, "translation_catalog.field.folder", 4096]);
    // D-14 (decided on 2026-11-25): the lists are the kit's Select, with the kit's options.
    const native = (tree: unknown) => nodesIn(tree).filter(node => node.type === "select" || node.type === "option");
    assert.equal(labelled(engine, "translation_catalog.field.runtime").type, kitStandIns.Select);
    assert.deepEqual(native(engine), []);
    assert.equal(button(engine, "translation_catalog.add_do").props.disabled, false);
    reset(catalogWith([], [], []));
    assert.equal(button((await form(context, "engine"))(), "translation_catalog.add_do").props.disabled, true, "no engine to run a model");
    reset(catalogWith());
    const api = (await form(context, "api"))();
    const apiFields = ["translation_catalog.field.name", "translation_catalog.field.url", "translation_catalog.field.model", "translation_catalog.field.key"]
        .map(key => labelled(api, key));
    assert.deepEqual(apiFields.map(field => [field.props.type ?? "text", field.props.spellCheck, field.props.mono ?? false]),
        [["text", false, false], ["url", false, true], ["text", false, false], ["password", false, true]]);
    assert.equal(labelled(api, "translation_catalog.field.protocol").type, kitStandIns.Select);
    assert.deepEqual(native(api), []);
    const mine: EngineItem = { id: "tr-1", weight: "user:tr-1", origin: "user", name: "My NLLB", runtime: "onnx",
        folder: "C:\\Models", languages: ["ja"], available: true, in_use: false };
    reset(catalogWith([mine]));
    const ready = (await card(context, "engine", "tr-1"))();
    assert.deepEqual([button(ready, "translation_catalog.use.engine").props.tone, button(ready, "translation_catalog.remove").props.tone], ["primary", "danger"]);
});

test("an entry in use can be removed unless it is the translation engine in use, which says why", async context => {
    const engine: EngineItem = { id: "user-1", weight: "user-1", origin: "user", name: "My model", runtime: "onnx", folder: "C:/models/mine",
        non_commercial: false, available: true, in_use: true };
    reset(catalogWith([engine], [{ id: "tr-1", origin: "user", name: "Home server", protocol: "openai_compatible",
        url: "http://192.168.1.5:8000/v1", model: "", has_key: true, key_in_memory: false, in_use: true }]));
    const api = (await card(context, "api", "tr-1"))();
    assert.equal(button(api, "translation_catalog.remove").props.disabled, false, "an API in use can be removed");
    assert.ok(!textOf(api).includes("translation_catalog.remove_in_use"));
    assert.ok(!textOf(api).includes("translation_catalog.key_memory_help"), "its key is kept, so nothing says how long it lasts");
    const used = (await card(context, "engine", "user-1"))();
    assert.equal(button(used, "translation_catalog.remove").props.disabled, true, "the engine in use cannot be removed");
    assert.ok(textOf(used).includes("translation_catalog.remove_in_use"));
    reset(catalogWith([{ ...engine, in_use: false }]));
    const idle = (await card(context, "engine", "user-1"))();
    assert.equal(button(idle, "translation_catalog.remove").props.disabled, false);
    assert.ok(!textOf(idle).includes("translation_catalog.remove_in_use"));
    assert.ok(!textOf(idle).includes("translation_catalog.key_memory_help"), "an engine has no key");
});

// D-14 (decided on 2026-11-25): the add forms' lists are the kit's Select. A list with one choice
// cannot be changed, and none can while a change is being sent. Without the backend's list the form
// offers the default, and a choice without words in the language is named as the backend names it.
test("the add forms' lists offer what the backend has, and are fixed while one choice or a change is sent", async context => {
    // The words of a language that has these keys: a key it lacks gives the defaultValue the page passes, as i18next does.
    const known = new Set(["translation_catalog.runtime.onnx", "translation_catalog.protocol.openai_compatible", "translation_catalog.field.runtime",
        "translation_catalog.field.protocol"]);
    const words: Translate = (key, options) => known.has(key) ? key : (options as { defaultValue?: string } | undefined)?.defaultValue ?? key;
    const choices = (tree: TreeNode, key: string) => {
        const select = labelled(tree, key);
        return [select.type === kitStandIns.Select, select.props.value, select.props.disabled,
            nodesIn(select).filter(node => node.type === kitStandIns.SelectOption).map(node => [node.props.value, textOf(node)])];
    };
    const runtime = "translation_catalog.field.runtime", protocol = "translation_catalog.field.protocol";
    reset({ ...catalogWith([], [], ["onnx", "llamacpp"]), protocols: ["openai_compatible", OTHER_PROTOCOL] });
    assert.deepEqual(choices((await form(context, "engine", words))(), runtime), [true, "onnx", false, [["onnx", "translation_catalog.runtime.onnx"], ["llamacpp", "llamacpp"]]]);
    assert.deepEqual(choices((await form(context, "api", words))(), protocol),
        [true, "openai_compatible", false, [["openai_compatible", "translation_catalog.protocol.openai_compatible"], ["other_kind", "other_kind"]]]);
    hook.pending = { endpoint: REGISTER, id: null, group: "engine" };
    assert.equal(labelled((await form(context, "engine", words))(), runtime).props.disabled, true);
    assert.equal(labelled((await form(context, "api", words))(), protocol).props.disabled, true);
    reset({ ...catalogWith([], [], ["onnx"]), protocols: ["openai_compatible"] });
    assert.deepEqual(choices((await form(context, "engine", words))(), runtime), [true, "onnx", true, [["onnx", "translation_catalog.runtime.onnx"]]]);
    assert.deepEqual(choices((await form(context, "api", words))(), protocol), [true, "openai_compatible", true, [["openai_compatible", "translation_catalog.protocol.openai_compatible"]]]);
    reset({ ...catalogWith([], [], []), protocols: [] });
    assert.deepEqual(choices((await form(context, "engine", words))(), runtime), [true, "onnx", true, [["onnx", "translation_catalog.runtime.onnx"]]]);
    assert.deepEqual(choices((await form(context, "api", words))(), protocol), [true, "openai_compatible", true, [["openai_compatible", "translation_catalog.protocol.openai_compatible"]]]);
});

// D-14 and H-07 on one page: the API form's protocol is the kit's Select and a card asks before a
// removal with the kit's confirmation inside it. Asking in a card leaves the form's choice as it
// is, and while the removal is sent the form's list waits too, as every list of the catalog does.
test("the API form's protocol list and a card's confirmation work side by side", async context => {
    reset({ ...catalogWith([], [{ id: "tr-1", origin: "user", name: "Home server", protocol: "openai_compatible",
        url: "http://192.168.1.5:8000/v1", model: "", has_key: true, key_in_memory: false, in_use: false }]), protocols: ["openai_compatible", OTHER_PROTOCOL] });
    const drawForm = await form(context, "api"), drawCard = await card(context, "api", "tr-1");
    const protocol = () => labelled(drawForm(), "translation_catalog.field.protocol");
    protocol().props.onChange({ target: { value: "other_kind" } });
    assert.deepEqual([protocol().type, protocol().props.value, protocol().props.disabled], [kitStandIns.Select, "other_kind", false]);
    button(drawCard(), "translation_catalog.remove").props.onClick();
    assert.ok(find(drawCard(), node => node.type === kitStandIns.InlineConfirmContent), "the card asks first");
    assert.deepEqual([protocol().props.value, protocol().props.disabled], ["other_kind", false], "the form keeps its choice");
    button(drawCard(), "translation_catalog.remove_do").props.onClick();
    assert.deepEqual(sentTo("/run/remove_translation_catalog_entry").at(-1), { id: "tr-1" });
    hook.pending = { endpoint: "/run/remove_translation_catalog_entry", id: "tr-1", group: "api" };
    assert.deepEqual([protocol().props.value, protocol().props.disabled], ["other_kind", true], "the list waits while the removal is sent");
});

// The part of the page one group is drawn in, with what it says above its entries.
const part = (tree: TreeNode, id: "engine" | "api") =>
    findIn(tree, node => node.type === "section" && node.props["aria-label"] === `translation_catalog.group.${id}`, `the ${id} part`);

// A refusal is said in the group whose change was refused (#1266): the core answered the last change.
test("a refused change is said in the part of the group it was made in", async context => {
    reset(catalogWith());
    hook.error = "translation_catalog_url_invalid";
    hook.errorGroup = "api";
    let { tree } = await section(context);
    assert.deepEqual(alerts(part(tree, "engine")), []);
    const said = alerts(part(tree, "api"));
    assert.equal(said.length, 1);
    assert.ok(said[0].startsWith("translation_catalog.errors.translation_catalog_url_invalid"), said[0]);
    hook.errorGroup = "engine";
    ({ tree } = await section(context));
    assert.deepEqual([alerts(part(tree, "engine")), alerts(part(tree, "api"))], [said, []]);
});

test("until the catalog comes each group says it is loading and offers nothing to add", async context => {
    reset(catalogWith());
    hook.catalog = null;
    const { tree } = await section(context);
    for (const id of ["engine", "api"] as const) {
        const shown = part(tree, id);
        assert.ok(find(shown, node => node.type === "p" && node.props.children === "translation_catalog.loading"), id);
        assert.equal(find(shown, node => componentName(node) === "CatalogGroup"), null, id);
    }
    assert.deepEqual(sent, [], "the page asks for the catalog, not a group");
});

// Which translation LLMs can run follows the llama.cpp server builds set up on the PC (ADR-015).
test("setting up a llama.cpp server reads the catalog again", async context => {
    reset(catalogWith([], [], ["onnx", "llamacpp"]));
    const { group } = await section(context);
    const runtimes = findIn(group("engine"), node => node.type === "llama-runtimes", "the llama.cpp servers");
    assert.deepEqual(sent, []);
    runtimes.props.onInstalled();
    assert.deepEqual(sent, [["/get/data/translation_catalog", undefined]]);
});

test("an added model that cannot be used says why, worded for a translation LLM's file", async context => {
    const folder: EngineItem = { id: "tr-1", weight: "user:tr-1", origin: "user", name: "My NLLB", runtime: "onnx",
        folder: "C:\\Models\\nllb", languages: [], available: false, in_use: false };
    // llama.cpp's server is ready, but the file is not one it can translate with.
    const file: EngineItem = { id: "tr-2", weight: "user:tr-2", origin: "user", name: "TranslateGemma 4B", runtime: "llamacpp",
        file: "C:\\Models\\translategemma.gguf", device: "auto", languages: [], available: false, server_ready: true, in_use: false };
    reset(catalogWith([folder, file], [], ["onnx", "llamacpp"]));
    for (const [id, help] of [["tr-1", "translation_catalog.state_help.unavailable"], ["tr-2", "translation_catalog.state_help.unavailable_llamacpp"]]) {
        const drawn = (await card(context, "engine", id))();
        assert.equal(drawn.props["data-status"], "unavailable", id);
        assert.deepEqual(alerts(drawn), [help], id);
        assert.equal(button(drawn, "translation_catalog.use.engine").props.disabled, true, id);
    }
});

// Enter in a field adds, as a form would; elsewhere in the form it is the control's own key.
test("Enter adds only from a field of the form, and not while a change is on its way", async context => {
    reset(catalogWith());
    const draw = await form(context, "engine");
    type(draw(), "translation_catalog.field.name", "My NLLB");
    type(draw(), "translation_catalog.field.folder", "C:\\Models\\nllb");
    let prevented = 0;
    const key = (name: string, tagName: string) => findIn(draw(), node => node.props?.role === "group").props.onKeyDown(
        { key: name, target: { tagName }, preventDefault: () => { prevented += 1; } });
    key("Enter", "SELECT");
    key("Enter", "BUTTON");
    key("a", "INPUT");
    assert.deepEqual([sentTo(REGISTER), prevented], [[], 0]);
    hook.pending = { endpoint: "/run/use_translation_catalog_entry", id: "tr-1", group: "engine" };
    key("Enter", "INPUT");
    assert.deepEqual([sentTo(REGISTER), prevented], [[], 1], "the key is taken, and nothing is sent");
    hook.pending = null;
    key("Enter", "INPUT");
    assert.equal(sentTo(REGISTER).length, 1);
});
