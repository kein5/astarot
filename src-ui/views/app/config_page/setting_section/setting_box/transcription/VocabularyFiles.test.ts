import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, find, findIn, nodesIn, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import * as vocabularyTerms from "../../../../../../logics/transcription/vocabularyTerms.ts";
import type { Vocabulary } from "../../../../../../logics/transcription/vocabularyTerms.ts";

// #792: the dictionary in and out of a file. It is written out by the core, which names the file,
// and read back from a file the user picks into the draft.
const BUILTIN = ["VRChat=ブイアールチャット,ブイチャ", "Quest=クエスト"];

async function setup(reply: unknown = { status: 200, result: { file: "vocabulary-20261120-153000.txt" } }, builtin: readonly string[] | null = BUILTIN,
    answer: (endpoint: string) => Promise<unknown> | unknown = () => reply) {
    const runtime = hooks(), given: Vocabulary[] = [], sent: [string, unknown][] = [];
    const { VocabularyFiles } = await loadModule<typeof import("./VocabularyFiles.tsx")>(new URL("./VocabularyFiles.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, options?: object) => options ? `${key}:${JSON.stringify(options)}` : key }) },
        "../../../../../../logics/transcription/vocabularyTerms.ts": vocabularyTerms,
    });
    const vocabulary: Vocabulary = { builtin: true, terms: ["猫丸=ねこまる"] };
    const props = { builtin, vocabulary, disabled: false,
        onVocabulary: (next: Vocabulary) => { given.push(next); props.vocabulary = { builtin: true, ...next }; },
        send: async (endpoint: string, data?: unknown) => { sent.push([endpoint, data]); return answer(endpoint); } };
    const render = () => runtime.render(VocabularyFiles, props);
    const button = (label: string) => findIn(render(), node => node.type === kitStandIns.Button && node.props.children === label).props;
    const lines = () => nodesIn(findIn(render(), node => node.props?.role === "status")).filter(node => node.type === "p").map(node => node.props.children);
    // Settles the promises a click or a pick started.
    const settle = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };
    const pick = async (text: string, size = text.length) => {
        const target = { files: [{ size, text: async () => text }], value: "C:\\fakepath\\vocabulary.txt" };
        findIn(render(), node => node.type === "input").props.onChange({ target });
        await settle();
        assert.equal(target.value, "", "the same file can be picked again");
    };
    const field = () => findIn(render(), node => node.type === kitStandIns.TextField).props;
    const type = (url: string) => field().onChange({ target: { value: url } });
    return { render, button, lines, pick, settle, props, given, sent, field, type };
}

// #2049: a dictionary file shared by its URL. The core fetches it (the page reaches only the core)
// and the text goes the way of a file the user picked.
const fetched = (text: string) => ({ status: 200, result: { text } });

test("a file at a URL becomes the draft's dictionary as a picked file does", async () => {
    const s = await setup(fetched("猫丸=ねこ\nMidnight Rooftop\nVRChat=ブイアールチャット,ブイチャ\nx,y\n"));
    assert.equal(s.button("realtime.vocabulary_url_import").disabled, true, "nothing to fetch before a URL is typed");
    assert.deepEqual([s.field().type, s.field().spellCheck], ["url", false]);
    s.type("  https://example.com/vocabulary.txt ");
    s.button("realtime.vocabulary_url_import").onClick();
    // While it is fetched, the page says so and the button waits.
    assert.deepEqual(s.lines(), ["realtime.vocabulary_url_fetching"]);
    assert.equal(s.button("realtime.vocabulary_url_import").disabled, true);
    await s.settle();
    assert.deepEqual(s.sent, [["/run/fetch_vocabulary", { url: "https://example.com/vocabulary.txt" }]]);
    assert.deepEqual(s.given, [{ builtin: true, terms: ["猫丸=ねこ", "Midnight Rooftop"], removed: ["Quest"] }]);
    assert.deepEqual(s.lines(), ["realtime.vocabulary_url_done", "realtime.vocabulary_import_counts:{\"own\":2,\"changed\":0,\"removed\":1}",
        "realtime.vocabulary_import_skipped:{\"parts\":\"realtime.vocabulary_import_invalid:{\\\"count\\\":1}\"}"]);
    assert.equal(s.button("realtime.vocabulary_url_import").disabled, false);
    // The same file again leaves the draft as it is.
    s.field().onKeyDown({ key: "Enter", nativeEvent: { isComposing: false }, preventDefault() {} });
    await s.settle();
    assert.equal(s.given.length, 1);
    assert.equal(s.lines()[0], "realtime.vocabulary_url_nothing");
});

test("a file at a URL without a term changes nothing and says so", async () => {
    const s = await setup(fetched("# notes only\n"));
    s.type("https://example.com/vocabulary.txt");
    s.button("realtime.vocabulary_url_import").onClick();
    await s.settle();
    assert.deepEqual([s.given, s.lines()], [[], ["realtime.vocabulary_url_empty"]]);
    assert.equal(findIn(s.render(), node => node.props?.role === "status").props.className, "status problem");
});

test("each reason a URL could not be read is said as a problem", async () => {
    for (const [reply, line] of [
        [{ status: 400, result: { error_code: "realtime_vocabulary_url_invalid" } }, "realtime.vocabulary_url_invalid"],
        [{ status: 400, result: { error_code: "realtime_vocabulary_fetch_failed" } }, "realtime.vocabulary_url_failed"],
        [{ status: 400, result: { error_code: "realtime_vocabulary_too_large" } }, "realtime.vocabulary_url_too_large"],
        [{ status: 400, result: { error_code: "realtime_vocabulary_unreadable" } }, "realtime.vocabulary_url_unreadable"],
        // Not sent, an answer of another shape, or another refusal: it was not fetched.
        [false, "realtime.vocabulary_url_failed"],
        [{ status: 200, result: { text: 7 } }, "realtime.vocabulary_url_failed"],
        [{ status: 500, result: "Internal error" }, "realtime.vocabulary_url_failed"],
    ] as const) {
        const s = await setup(reply);
        s.type("https://example.com/vocabulary.txt");
        s.button("realtime.vocabulary_url_import").onClick();
        await s.settle();
        assert.deepEqual([s.given, s.lines()], [[], [line]], JSON.stringify(reply));
        assert.equal(findIn(s.render(), node => node.props?.role === "status").props.className, "status problem");
    }
});

test("a URL is not fetched before the built-in terms are known, nor while the page is disabled", async () => {
    const s = await setup(fetched("Quest"), null);
    s.type("https://example.com/vocabulary.txt");
    assert.equal(s.button("realtime.vocabulary_url_import").disabled, true);
    s.field().onKeyDown({ key: "Enter", nativeEvent: { isComposing: false }, preventDefault() {} });
    await s.settle();
    assert.deepEqual(s.sent, []);
    const d = await setup(fetched("Quest"));
    d.props.disabled = true;
    d.type("https://example.com/vocabulary.txt");
    assert.equal(d.button("realtime.vocabulary_url_import").disabled, true);
    assert.equal(d.field().readOnly, true);
});

test("the text applies to the draft as it is when the fetch ends", async () => {
    // The built-in terms turned off while the file is fetched stay off.
    let reply: (value: unknown) => void = () => {};
    const s = await setup(undefined, BUILTIN, () => new Promise(resolve => { reply = resolve; }));
    s.type("https://example.com/vocabulary.txt");
    s.button("realtime.vocabulary_url_import").onClick();
    await s.settle();
    s.props.vocabulary = { builtin: false, terms: ["猫丸=ねこまる"] };
    s.render();
    reply(fetched("Midnight Rooftop\n"));
    await s.settle();
    assert.deepEqual(s.given, [{ builtin: false, terms: ["Midnight Rooftop"], removed: ["VRChat", "Quest"] }]);
});

test("Enter while a word is being composed does not fetch", async () => {
    const s = await setup(fetched("Quest"));
    s.type("https://example.com/vocabulary.txt");
    s.field().onKeyDown({ key: "Enter", nativeEvent: { isComposing: true }, preventDefault() {} });
    await s.settle();
    assert.deepEqual(s.sent, []);
});

test("a file read in becomes the draft's dictionary and says what it holds", async () => {
    const s = await setup();
    const field = findIn(s.render(), node => node.type === "input").props;
    assert.deepEqual([field.type, field.accept, field.hidden], ["file", ".txt,text/plain", true]);
    await s.pick("# notes\n猫丸=ねこ\nMidnight Rooftop\nVRChat=ブイアールチャット,ブイチャ\nx,y\n");
    // Quest, which the file has no line for, is taken out; VRChat stays as it ships.
    assert.deepEqual(s.given, [{ builtin: true, terms: ["猫丸=ねこ", "Midnight Rooftop"], removed: ["Quest"] }]);
    assert.deepEqual(s.lines(), ["realtime.vocabulary_import_done", "realtime.vocabulary_import_counts:{\"own\":2,\"changed\":0,\"removed\":1}",
        "realtime.vocabulary_import_skipped:{\"parts\":\"realtime.vocabulary_import_invalid:{\\\"count\\\":1}\"}"]);
    // The same file again: the draft is left as it is.
    await s.pick("猫丸=ねこ\nMidnight Rooftop\nVRChat=ブイアールチャット,ブイチャ\n");
    assert.equal(s.given.length, 1);
    assert.deepEqual(s.lines(), ["realtime.vocabulary_import_nothing"]);
    // A file without a term changes nothing and says so as a problem.
    await s.pick("# notes only\n");
    assert.equal(s.given.length, 1);
    assert.deepEqual(s.lines(), ["realtime.vocabulary_import_empty"]);
    assert.equal(findIn(s.render(), node => node.props?.role === "status").props.className, "status problem");
});

test("a file is not read before the built-in terms are known", async () => {
    const s = await setup(undefined, null);
    assert.equal(s.button("realtime.vocabulary_import").disabled, true);
    assert.equal(s.button("realtime.vocabulary_export").disabled, false);
    assert.equal(findIn(s.render(), node => node.type === "input").props.onChange, undefined, "the picker takes no file without them");
});

test("import opens the browser's file picker behind the button, which keyboard focus skips", async () => {
    const s = await setup();
    assert.equal(s.button("realtime.vocabulary_import").disabled, false);
    const field = findIn(s.render(), node => node.type === "input").props;
    assert.equal(field.tabIndex, -1);
    let opened = 0;
    field.ref.current = { click: () => { opened++; } };
    s.button("realtime.vocabulary_import").onClick();
    assert.equal(opened, 1);
});

test("export cannot be pressed again while the core writes the file", async () => {
    const s = await setup();
    s.button("realtime.vocabulary_export").onClick();
    assert.equal(s.button("realtime.vocabulary_export").disabled, true);
    await s.settle();
    assert.equal(s.button("realtime.vocabulary_export").disabled, false);
});

test("a file too large is not read", async () => {
    const s = await setup();
    await s.pick("猫丸=ねこ\n", vocabularyTerms.MAX_IMPORT_BYTES + 1);
    assert.deepEqual(s.given, []);
    assert.deepEqual(s.lines(), ["realtime.vocabulary_import_too_large"]);
});

test("the dictionary the page shows is written out, and its folder can be opened", async () => {
    const s = await setup();
    assert.equal(find(s.render(), node => node.type === kitStandIns.Button && node.props.children === "realtime.vocabulary_export_open"), null);
    s.button("realtime.vocabulary_export").onClick();
    await s.settle();
    assert.deepEqual(s.sent, [["/run/export_vocabulary", { builtin: true, terms: ["猫丸=ねこまる"] }]]);
    assert.deepEqual(s.lines(), ["realtime.vocabulary_export_done:{\"file\":\"vocabulary-20261120-153000.txt\"}"]);
    s.button("realtime.vocabulary_export_open").onClick();
    assert.deepEqual(s.sent.at(-1), ["/run/open_filepath_vocabulary_exports", undefined]);
    // The kit's buttons: reading and writing the file plain, opening the folder the quiet one paired
    // with them.
    assert.deepEqual(["realtime.vocabulary_import", "realtime.vocabulary_export", "realtime.vocabulary_export_open"].map(label => s.button(label).tone),
        [undefined, undefined, "quiet"]);
});

test("a failed write-out says so", async () => {
    for (const reply of [false, { status: 400, result: { error_code: "realtime_vocabulary_invalid" } }]) {
        const s = await setup(reply);
        s.button("realtime.vocabulary_export").onClick();
        await s.settle();
        assert.deepEqual(s.lines(), ["realtime.vocabulary_export_failed"]);
        assert.equal(find(s.render(), node => node.type === kitStandIns.Button && node.props.children === "realtime.vocabulary_export_open"), null);
    }
});

test("a write-out the core answers without naming the file says it failed", async () => {
    // The result is the file's name in an object (/run/export_vocabulary); a bare name, none, or a
    // name that is not text is not one.
    for (const result of [null, "vocabulary-20261120-153000.txt", { file: 7 }, {}]) {
        const s = await setup({ status: 200, result });
        s.button("realtime.vocabulary_export").onClick();
        await s.settle();
        assert.deepEqual(s.lines(), ["realtime.vocabulary_export_failed"], JSON.stringify(result));
        assert.equal(findIn(s.render(), node => node.props?.role === "status").props.className, "status problem");
        assert.equal(find(s.render(), node => node.type === kitStandIns.Button && node.props.children === "realtime.vocabulary_export_open"), null);
    }
});

test("a pick that hands no file reads nothing and says nothing", async () => {
    const s = await setup();
    const target = { files: [], value: "" };
    findIn(s.render(), node => node.type === "input").props.onChange({ target });
    await s.settle();
    assert.deepEqual([s.given, s.lines()], [[], []]);
    assert.equal(findIn(s.render(), node => node.props?.role === "status").props.className, "status");
});
