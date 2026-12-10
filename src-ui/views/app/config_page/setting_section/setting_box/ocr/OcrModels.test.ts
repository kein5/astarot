import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { componentName, drawWith, find, findIn, hooks, nodesIn, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import { loadCatalogPage } from "../../../../../../logics/test/catalogPages.ts";
import * as modelRestrictions from "../../../../../../logics/voice/modelRestrictions.ts";
import * as languageNames from "../../../../../../logics/common/languageNames.ts";

// Chat reading's models as a part of a catalog (#831): a bar with their readout, cards in the
// layout chosen for every catalog, each with its name and state, its size, its terms and its
// download. The part starts closed as every catalog's part; its readout says what is missing.
const MODEL = { id: "ppocr", target: "ocr", name: "PP-OCR small", provider: "PaddlePaddle", license: "Apache-2.0", licenses: [],
    notice: "ppocr", artifacts: [], total_bytes: 31_457_280, destination: "/models/ocr", source: "https://example.invalid/ppocr" };
const t = (key: string, options?: object) => options ? `${key}:${JSON.stringify(options)}` : key;

async function ocrModels(layout: "grid" | "list", jobs: Record<string, object> = {}, pending: object | null = null, model: object = MODEL, fails = false) {
    const runtime = hooks();
    const sent: unknown[] = [];
    // With the cards and the review the catalogs share (catalogCard.tsx), on the same stand-ins.
    const { OcrModels } = await loadCatalogPage<typeof import("./OcrModels.tsx")>(new URL("./OcrModels.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t }) },
        "@tauri-apps/api/core": { isTauri: () => false },
        "@tauri-apps/plugin-opener": {},
        "../../../../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ catalog: { catalog_version: "1", models: [model] },
            // The hook's send answers with a promise, as the app's does (useModelDownloads.ts).
            state: { jobs }, error: null, pending, send: async (...request: unknown[]) => {
                sent.push(request);
                // The start alone fails to be sent: the page's reads go on as usual.
                if (fails && request[0] === "/run/start_model_download") throw new Error("no bridge");
                return { ok: true, endpoint: request[0], status: 200, result: "answer" };
            } }) },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/fold/Fold": { Fold: "fold" },
        "../advanced_settings/catalogLayout": { useCatalogLayout: () => layout, CatalogList: "ul", CatalogFacts: "catalog-facts",
            CatalogLayoutSwitch: "catalog-layout-switch", CatalogSection: "catalog-section", CatalogState: "catalog-state" },
        "../../../../../../logics/common/useConsentDialog": { useConsentDialog: () => ({ dialog: { current: null }, close() {} }) },
        "../../../../../../logics/voice/modelRestrictions": modelRestrictions,
        "../../../../../../logics/common/languageNames": languageNames,
        "../_components/hint/Hint": { Hint: "hint" },
    });
    const draw = (props: { missing: string[]; checking?: boolean; ids?: string[]; required?: boolean; inFix?: boolean;
        onStart?: (id: string, started: Promise<unknown>) => void }) => runtime.render(OcrModels,
        { ids: ["ppocr"], onChanged: () => {}, title: "Recognition models", desc: "What they are", note: "Needed", ...props });
    return { draw, sent, runtime };
}

const part = (tree: TreeNode) => findIn(tree, node => node.type === "catalog-section").props;
const card = (tree: TreeNode) => findIn(tree, node => node.props?.["data-model-download"] !== undefined);
// A card's parts by name: the kit's Card parts, the catalog's fold, or the classes of a part of its own.
const KIT_PARTS = new Map<unknown, string>([[kitStandIns.CardHeader, "CardHeader"], [kitStandIns.CardContent, "CardContent"],
    [kitStandIns.CardFooter, "CardFooter"]]);
const parts = (node: TreeNode) => [node.props.children].flat(2).filter(Boolean)
    .map(child => child.type === "catalog-facts" ? "catalog-facts" : KIT_PARTS.get(child.type) ?? String(child.props.className));
// The card's state: the catalogs' state badge (catalogCard.tsx's StatusBadge, which draws catalogLayout.tsx's
// CatalogState with each state's look), drawn.
const state = (runtime: ReturnType<typeof hooks>, node: TreeNode) =>
    findIn(drawWith(runtime, findIn(node, child => componentName(child) === "StatusBadge")), child => child.type === "catalog-state").props;
// The words of a card's facts (catalogCard.tsx's ModelFacts, as the model downloads' cards), drawn.
const factWords = (runtime: ReturnType<typeof hooks>, node: TreeNode) => nodesIn(node).filter(child => componentName(child) === "ModelFacts")
    .flatMap(facts => nodesIn(drawWith(runtime, facts))).filter(child => child.type === "dd").map(child => [child.props.children].flat().join(""));

test("the models are a part of a catalog, folded as every catalog's part, with their readout", async () => {
    const s = await ocrModels("list");
    let tree = s.draw({ missing: ["ppocr"] });
    assert.deepEqual([part(tree).title, part(tree).level, part(tree).help], ["Recognition models", 3, ["What they are"]]);
    // Folded like the catalogs' parts (CatalogSection starts them closed), even with a model missing.
    assert.equal(part(tree).fold, true);
    assert.equal(part(tree).readout, 'model_catalog.group_readout:{"count":1,"obtained":0}');
    assert.ok(find(tree, node => node.type === "catalog-layout-switch"), "the layout buttons at the head of the part");
    tree = s.draw({ missing: [] });
    assert.equal(part(tree).readout, 'model_catalog.group_readout:{"count":1,"obtained":1}');
});

// #1230: the language's models, which chat reading cannot start without, start open while one is
// missing. The optional detector's models do not, nor does the part while the page is checking.
test("the language's models start open while one is missing; optional models and the check do not", async () => {
    const s = await ocrModels("list");
    assert.equal(part(s.draw({ missing: ["ppocr"], required: true })).needed, true);
    assert.equal(part(s.draw({ missing: [], required: true })).needed, false, "all on the PC");
    assert.equal(part(s.draw({ missing: [], checking: true, ids: [], required: true })).needed, false, "not known yet");
    assert.equal(part(s.draw({ missing: ["ppocr"] })).needed, false, "optional models stay folded");
});

test("until the page hears which models it needs, the part's bar keeps its place and says it is checking (#912)", async () => {
    const s = await ocrModels("list");
    // While checking the page knows no model yet (Ocr.tsx passes the empty list).
    const tree = s.draw({ missing: [], checking: true, ids: [] });
    assert.equal(part(tree).readout, "config_page.ocr.readiness.checking");
    assert.equal(part(tree).title, "Recognition models");
    assert.equal(find(tree, node => node.props?.["data-model-download"] !== undefined), null, "no card until the answer");
});

test("a model's card says its state by the catalogs' badges, why it is listed, its size and terms, and its download", async () => {
    for (const layout of ["list", "grid"] as const) {
        const s = await ocrModels(layout);
        const missing = card(s.draw({ missing: ["ppocr"] }));
        // The kit's Card, an item of the catalog's list.
        assert.deepEqual([missing.type, missing.props.as, missing.props["data-status"], missing.props.tabIndex, missing.props.role, missing.props["aria-label"]],
            [kitStandIns.Card, "li", "not_downloaded", -1, "group", "PP-OCR small"]);
        assert.deepEqual([state(s.runtime, missing).state, state(s.runtime, missing).children], ["not_downloaded", "model_catalog.status.not_downloaded"]);
        assert.ok(find(missing, node => node.type === kitStandIns.Badge && node.props.tone === undefined && node.props.children === "Needed"),
            "why the page lists it, in a plain badge");
        // In the list the size and the terms are one table beside what the model is; in the grid
        // the size is on the card and the terms are in its fold, as the model downloads' cards.
        assert.deepEqual(parts(missing), layout === "list" ? ["CardHeader", "CardContent", "CardFooter"]
            : ["CardHeader", "card_key", "catalog-facts", "CardFooter"]);
        if (layout === "grid") assert.deepEqual(nodesIn(missing).filter(node => componentName(node) === "ModelFacts").map(node => [node.props.part, node.props.className]),
            [["key", "card_key"], ["rest", undefined]]);
        const words = factWords(s.runtime, missing);
        // Its size in MiB, as the model downloads' small files (catalogCard.tsx).
        assert.ok(words.includes("30.0 MiB"), layout);
        assert.ok(words.some(word => word.includes("PaddlePaddle")), layout);
        // Not on the PC: its review is pressed anywhere on the card, named with the model (#1254).
        const review = findIn(missing, node => node.type === kitStandIns.Button && node.props.children === "model_downloads.review");
        assert.deepEqual([missing.props.className, review.props.className, review.props["aria-label"]],
            ["pressable", "press", 'model_catalog.review_named:{"name":"PP-OCR small"}']);
        review.props.onClick();
        // Downloaded: the filled badge, and nothing left to do or to press.
        const there = card(s.draw({ missing: [] }));
        assert.equal(state(s.runtime, there).state, "downloaded");
        assert.equal(find(there, node => node.type === kitStandIns.Button), null);
        assert.equal(there.props.className, undefined);
    }
});

test("a download in progress says so on its card, with its progress and a way to cancel it", async () => {
    const s = await ocrModels("grid", { ppocr: { job_id: "job", phase: "downloading", received_bytes: 10_485_760, total_bytes: 31_457_280 } });
    const running = card(s.draw({ missing: ["ppocr"] }));
    assert.equal(state(s.runtime, running).state, "working");
    assert.equal(running.props.className, undefined, "its Cancel is pressed on its own, not the card");
    const bar = findIn(running, node => node.type === kitStandIns.Progress).props;
    assert.deepEqual([bar["aria-label"], bar.value, bar.max], ["model_downloads.progress", 10_485_760, 31_457_280]);
    assert.ok(find(running, node => node.type === "readout"), "what runs, on the card");
    findIn(running, node => node.type === kitStandIns.Button && node.props.children === "model_downloads.cancel").props.onClick();
    assert.deepEqual(s.sent.at(-1), ["/run/cancel_model_download", { id: "ppocr", job_id: "job" }]);
    assert.equal(find(running, node => node.type === kitStandIns.Button && node.props.children === "model_downloads.review"), null);
});

test("the cancel waits while a request is out or the download is being cancelled, and a finished job has none", async () => {
    const cancel = (tree: TreeNode) => find(card(tree), node => node.type === kitStandIns.Button && node.props.children === "model_downloads.cancel");
    const downloading = { job_id: "job", phase: "downloading", received_bytes: 1, total_bytes: 2 };
    assert.equal(cancel((await ocrModels("list", { ppocr: downloading })).draw({ missing: ["ppocr"] }))?.props.disabled, false);
    assert.equal(cancel((await ocrModels("list", { ppocr: downloading }, { endpoint: "/run/start_model_download" })).draw({ missing: ["ppocr"] }))?.props.disabled, true);
    assert.equal(cancel((await ocrModels("list", { ppocr: { ...downloading, phase: "cancelling" } })).draw({ missing: ["ppocr"] }))?.props.disabled, true);
    // A failed job is not running: nothing to cancel, and the review is offered again.
    const failed = (await ocrModels("list", { ppocr: { job_id: "job", phase: "failed", error_code: "download_failed" } })).draw({ missing: ["ppocr"] });
    assert.equal(cancel(failed), null);
    assert.equal(find(card(failed), node => node.type === kitStandIns.Progress), null, "a job that does not run has no bar");
    assert.ok(find(card(failed), node => node.type === kitStandIns.Button && node.props.children === "model_downloads.review"));
});

// The review is the kit's Dialog (D-23): its title and facts in the header, the consent under them,
// Back and Start in the footer in that order, Back with the first focus and Start the primary
// Button (#462). It is named by its title alone, as before (D-43).
// CT-10 (docs/spec/contracts.md): chat reading's review shows the model's license and size above
// the consent.
test("the review is the kit's Dialog, with Back and the primary Start in its footer", async () => {
    const files = [{ filename: "det.onnx", size: 9_880_512 }, { filename: "rec.yml", size: 150_579 }];
    const s = await ocrModels("list", {}, null, { ...MODEL, artifacts: files });
    const review = findIn(card(s.draw({ missing: ["ppocr"] })), node => node.type === kitStandIns.Button && node.props.children === "model_downloads.review");
    review.props.onClick();
    const dialog = findIn(s.draw({ missing: ["ppocr"] }), node => node.type === kitStandIns.Dialog);
    assert.deepEqual([dialog.props.open, "aria-describedby" in dialog.props, dialog.props["aria-describedby"]], [true, true, undefined]);
    const header = findIn(dialog, node => node.type === kitStandIns.DialogHeader);
    assert.equal(findIn(header, node => node.type === kitStandIns.DialogTitle).props.children, "model_downloads.warning_title");
    // One line: the model, its license and its size (#1266), in MiB as the model downloads' small files.
    assert.equal(findIn(header, node => node.type === "p").props.children, "PP-OCR small · Apache-2.0 · 30.0 MiB");
    // The provider, the pages, where it goes and each file's size are in the breakdown (#1266).
    const fold = findIn(header, node => node.type === "fold");
    assert.equal(fold.props.summary, "model_downloads.breakdown");
    assert.equal(findIn(fold, node => node.type === "p").props.children, 'model_downloads.provider:{"provider":"PaddlePaddle"}');
    // Where it goes, as a path that breaks only after a separator (#1535), and each file with its
    // exact size, keyed by its name (the harness reads the keys as React.Children gives them).
    const destination = findIn(fold, node => node.type === "path-text");
    assert.equal(destination.props.path, "/models/ocr");
    assert.equal(findIn(fold, node => node.type === "p" && [node.props.children].flat().some(child => child?.type === "path-text")).props.children[0], "model_downloads.destination");
    const list = findIn(fold, node => node.type === "ul");
    assert.equal(list.props.className, "dialog_files");
    // Each with its size beside the exact count, as in the model downloads' review (catalogCard.tsx).
    assert.deepEqual(nodesIn(list).filter(node => node.type === "li").map(item => [item.key, [item.props.children].flat().join("")]), [
        [".$det.onnx", 'det.onnx · model_downloads.exact_bytes:{"bytes":"9,880,512"} (9.4 MiB)'],
        [".$rec.yml", 'rec.yml · model_downloads.exact_bytes:{"bytes":"150,579"} (147.0 KiB)']]);
    const consent = findIn(dialog, node => node.type === "label");
    assert.deepEqual([consent.props.className, [consent.props.children].flat().at(-1)], ["checkLabel", "model_downloads.consent"]);
    const footer = findIn(dialog, node => node.type === kitStandIns.DialogFooter);
    const buttons = nodesIn(footer).filter(node => node.type === kitStandIns.Button).map(node => [node.props.children, node.props.tone, node.props.autoFocus]);
    assert.deepEqual(buttons, [["model_downloads.back", undefined, true], ["model_downloads.start", "primary", undefined]]);
    // The consent stays a native checkbox (D-16), between the facts and the buttons.
    const parts = [dialog.props.children].flat(2).filter(Boolean).map((child: TreeNode) => child.type);
    assert.deepEqual(parts, [kitStandIns.DialogHeader, "label", kitStandIns.DialogFooter]);
    // Escape: the kit's Dialog asks its owner to close it.
    dialog.props.onOpenChange(false);
    assert.equal(find(s.draw({ missing: ["ppocr"] }), node => node.type === kitStandIns.Dialog), null);
});

// In the chat reading fix (#1241): the models in a list under their heading, without the part's fold
// or the layout buttons, whatever layout the catalogs have; a download started after its review is
// reported to the dialog, which waits for it.
test("in the fix the models are a plain list, and a download started there is told to the dialog", async () => {
    const s = await ocrModels("grid");
    const started: [string, Promise<unknown>][] = [];
    const draw = () => s.draw({ missing: ["ppocr"], inFix: true, onStart: (id, answer) => started.push([id, answer]) });
    let tree = draw();
    assert.equal(part(tree).fold, false);
    assert.equal(find(tree, node => node.type === "catalog-layout-switch"), null);
    assert.equal(findIn(tree, node => node.type === "ul").props.layout, "list");
    findIn(card(tree), node => node.type === kitStandIns.Button && node.props.children === "model_downloads.review").props.onClick();
    tree = draw();
    const dialog = findIn(tree, node => node.type === kitStandIns.Dialog);
    // The start waits for the consent, as everywhere.
    findIn(dialog, node => node.type === "input").props.onChange({ target: { checked: true } });
    const start = findIn(draw(), node => node.type === kitStandIns.Button && node.props.children === "model_downloads.start");
    start.props.onClick();
    assert.deepEqual(s.sent.at(-1), ["/run/start_model_download", { id: "ppocr", consent: true, catalog_version: "1" }]);
    assert.deepEqual(started.map(([id]) => id), ["ppocr"]);
    // With the start's answer, which names the job the core accepted (#1820).
    assert.deepEqual(await started[0][1], { ok: true, endpoint: "/run/start_model_download", status: 200, result: "answer" });
});

// #1820: a start that could not be sent at all made no job, so the dialog is handed no answer, and
// the error is logged as before.
test("a start that throws is logged, and the dialog is told it made no job", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    context.onTestFinished(() => logged.mockRestore());
    const s = await ocrModels("list", {}, null, MODEL, true);
    const started: Promise<unknown>[] = [];
    const draw = () => s.draw({ missing: ["ppocr"], inFix: true, onStart: (_id, answer) => started.push(answer) });
    findIn(card(draw()), node => node.type === kitStandIns.Button && node.props.children === "model_downloads.review").props.onClick();
    findIn(findIn(draw(), node => node.type === kitStandIns.Dialog), node => node.type === "input").props.onChange({ target: { checked: true } });
    findIn(draw(), node => node.type === kitStandIns.Button && node.props.children === "model_downloads.start").props.onClick();
    assert.equal(await started[0], null);
    assert.deepEqual(logged.mock.calls.map(([error]) => String(error)), ["Error: no bridge"]);
});

// The downloads as the page reads them, changed by the test between drawings, and the links the
// app opens; a list of words gives its first, as the locale has it.
interface Downloads { catalog: object | null; state: { jobs: Record<string, object> }; error: string | null; pending: object | null }
async function page(given: Partial<Downloads> = {}, platform: { tauri?: boolean; refuse?: boolean } = {}) {
    const runtime = hooks();
    const sent: unknown[] = [], opened: string[] = [], changed: number[] = [];
    const downloads: Downloads = { catalog: { catalog_version: "1", models: [MODEL] }, state: { jobs: {} }, error: null, pending: null, ...given };
    // With the cards and the review the catalogs share, as ocrModels above.
    const { OcrModels } = await loadCatalogPage<typeof import("./OcrModels.tsx")>(new URL("./OcrModels.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string | string[], options?: object) => t([key].flat()[0], options) }) },
        "@tauri-apps/api/core": { isTauri: () => platform.tauri ?? false },
        "@tauri-apps/plugin-opener": { openUrl: async (url: string) => { opened.push(url); if (platform.refuse) throw new Error("no browser"); } },
        "../../../../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ ...downloads, send: async (...request: unknown[]) => { sent.push(request); } }) },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/fold/Fold": { Fold: "fold" },
        "../advanced_settings/catalogLayout": { useCatalogLayout: () => "list", CatalogList: "ul", CatalogFacts: "catalog-facts",
            CatalogLayoutSwitch: "catalog-layout-switch", CatalogSection: "catalog-section", CatalogState: "catalog-state" },
        "../../../../../../logics/common/useConsentDialog": { useConsentDialog: () => ({ dialog: { current: null }, close() {} }) },
        "../../../../../../logics/voice/modelRestrictions": modelRestrictions,
        "../../../../../../logics/common/languageNames": languageNames,
        "../_components/hint/Hint": { Hint: "hint" },
    });
    const onChanged = () => { changed.push(1); };
    const draw = (missing: string[] = ["ppocr"]) => runtime.render(OcrModels, { ids: ["ppocr"], missing, onChanged, title: "Recognition models", note: "Needed" });
    return { draw, sent, opened, changed, downloads, runtime };
}

// Until the catalog arrives the part asks for it and says it is loading; once here it is not asked again.
test("without the catalog the part asks for it, says it is loading and shows no card; once it is here it is not asked for again", async () => {
    const s = await page({ catalog: null });
    let tree = s.draw();
    assert.deepEqual(s.sent, [["/get/data/model_download_catalog"], ["/get/data/model_download_state"]]);
    assert.equal(findIn(tree, node => node.type === "p" && node.props["aria-busy"] === "true").props.children, "model_downloads.loading");
    assert.equal(find(tree, node => node.props?.["data-model-download"] !== undefined), null);
    assert.deepEqual(part(tree).help, [], "no description given");
    s.downloads.catalog = { catalog_version: "1", models: [MODEL] };
    tree = s.draw();
    assert.equal(s.sent.filter(([endpoint]) => endpoint === "/get/data/model_download_catalog").length, 1);
    assert.equal(find(tree, node => node.props?.["aria-busy"] === "true"), null);
    assert.ok(find(tree, node => node.props?.["data-model-download"] !== undefined));
});

// A model whose download is ready is on the PC: the page asks for its readiness again, once.
test("a model that turns ready asks the page for its readiness again, once", async () => {
    const s = await page();
    s.draw();
    assert.equal(s.changed.length, 0);
    s.downloads.state = { jobs: { ppocr: { job_id: "j", phase: "ready", received_bytes: 2, total_bytes: 2 } } };
    const tree = s.draw();
    s.draw();
    assert.equal(s.changed.length, 1);
    assert.equal(state(s.runtime, card(tree)).state, "downloaded", "ready counts as on the PC");
    assert.equal(part(tree).readout, 'model_catalog.group_readout:{"count":1,"obtained":1}');
});

// The review names the source by its repository, the model card (which the catalog lists first) as
// such, the license's page by the license and a file of the repository by its name (catalogCard.tsx);
// in the app a link opens in the system browser, and one that cannot is shown to copy.
const LINKED = { ...MODEL, sources: ["https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec/tree/main"],
    licenses: ["https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec/blob/main/README.md", "https://www.apache.org/licenses/LICENSE-2.0",
        "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec/blob/main/LICENSE"] };
const review = (s: Awaited<ReturnType<typeof page>>) => {
    findIn(card(s.draw()), node => node.type === kitStandIns.Button && node.props.children === "model_downloads.review").props.onClick();
    return findIn(s.draw(), node => node.type === kitStandIns.Dialog);
};
const links = (dialog: TreeNode) => nodesIn(dialog).filter(node => node.type === "a");
const click = () => { const event = { prevented: false, preventDefault: () => { event.prevented = true; } }; return event; };

test("the review names its source by its repository, the model card as such, and the license by its name or its file", async () => {
    const s = await page({ catalog: { catalog_version: "1", models: [LINKED] } });
    assert.deepEqual(links(review(s)).map(node => [node.props.href, node.props.children]), [
        [LINKED.sources[0], "PaddlePaddle/PP-OCRv5_mobile_rec"],
        [LINKED.licenses[0], "model_downloads.model_card"], [LINKED.licenses[1], "Apache-2.0"], [LINKED.licenses[2], "LICENSE"],
    ]);
    // In a browser a link opens by itself.
    const event = click();
    await links(review(s))[0].props.onClick(event);
    assert.deepEqual([event.prevented, s.opened], [false, []]);
});

test("in the app a review's link opens in the system browser, and one that cannot is shown until the review closes", async () => {
    const app = await page({ catalog: { catalog_version: "1", models: [LINKED] } }, { tauri: true });
    const event = click();
    await links(review(app))[2].props.onClick(event);
    assert.deepEqual([event.prevented, app.opened], [true, [LINKED.licenses[1]]]);
    assert.equal(find(app.draw(), node => node.props?.role === "alert"), null);

    const refused = await page({ catalog: { catalog_version: "1", models: [LINKED] } }, { tauri: true, refuse: true });
    await links(review(refused))[0].props.onClick(click());
    let dialog = findIn(refused.draw(), node => node.type === kitStandIns.Dialog);
    const alert = findIn(dialog, node => node.props?.role === "alert", "alert");
    assert.deepEqual([findIn(alert, node => node.type === "p").props.children, findIn(alert, node => node.type === "code").props.children],
        ["model_downloads.link_error", LINKED.sources[0]]);
    // Closed and opened again, the review starts without it.
    findIn(dialog, node => node.type === kitStandIns.Button && node.props.children === "model_downloads.back").props.onClick();
    dialog = review(refused);
    assert.equal(find(dialog, node => node.props?.role === "alert"), null);
});

// The downloads' own error (the catalog or the state could not be read) is said under the part.
test("an error of the downloads is said under the part in its words", async () => {
    const tree = (await page({ error: "backend_unavailable" })).draw();
    const alerts = nodesIn(tree).filter(node => node.props?.role === "alert").map(node => node.props.children);
    assert.deepEqual(alerts, ["model_downloads.errors.backend_unavailable"]);
});
