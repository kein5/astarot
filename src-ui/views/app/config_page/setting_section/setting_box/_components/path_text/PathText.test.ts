import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { findIn, hooks, loadModule, treeNode } from "../../../../../../../logics/test/hookHarness.ts";
import { styleOf } from "../../../../../../../logics/test/styleSource.ts";
import { pathParts } from "./pathParts.ts";

// #1535: on Windows in English, the config file's place read 「C:¥Users¥…¥AppData¥Local¥ASTAR」 /
// 「OT¥config.json」: the UI face drew the backslashes as yen signs, and the line broke inside a name.
const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("a path is cut after its separators, and its parts joined are the path", () => {
    const windows = "C:\\Users\\user\\AppData\\Local\\ASTAROT\\config.json";
    assert.deepEqual(pathParts(windows), ["C:\\", "Users\\", "user\\", "AppData\\", "Local\\", "ASTAROT\\", "config.json"]);
    assert.deepEqual(pathParts("/home/user/.config/astarot/config.json"), ["/", "home/", "user/", ".config/", "astarot/", "config.json"]);
    // A network path's two backslashes stay together, as do a folder's trailing ones.
    assert.deepEqual(pathParts("\\\\server\\share\\logs\\"), ["\\\\", "server\\", "share\\", "logs\\"]);
    // Both separators in one path, a name alone, a name with spaces, and nothing.
    assert.deepEqual(pathParts("C:/rvc\\models"), ["C:/", "rvc\\", "models"]);
    assert.deepEqual(pathParts("config.json"), ["config.json"]);
    assert.deepEqual(pathParts("C:\\Program Files\\ASTAROT"), ["C:\\", "Program Files\\", "ASTAROT"]);
    assert.deepEqual(pathParts(""), []);
    for (const path of [windows, "\\\\server\\share\\logs\\", "C:/rvc\\models", "ユーザー/設定/config.json"]) {
        assert.equal(pathParts(path).join(""), path, path);
    }
});

test("the path is a code element whose line may break only after a separator", async () => {
    const runtime = hooks();
    const { PathText } = await loadModule<typeof import("./PathText.tsx")>(new URL("./PathText.tsx", import.meta.url), runtime, {
        "./pathParts.ts": { pathParts }, "./PathText.css.ts": { path: "path" },
    });
    const drawn = runtime.render(PathText, { path: "C:\\Users\\user\\config.json", id: "where", className: "own" });
    assert.deepEqual([drawn.type, drawn.props.id, drawn.props.className, drawn.props["data-path-text"]], ["code", "where", "path own", true]);
    // The parts in order, each but the first after a break opportunity, and nothing else: the text
    // is the path as it is, for copying and for screen readers.
    const words = (value: unknown): unknown[] => {
        if (Array.isArray(value)) return value.flatMap(words);
        const node = treeNode(value);
        if (node) return node.type === "wbr" ? ["<wbr>"] : words(node.props.children);
        return value === false || value === undefined ? [] : [value];
    };
    assert.deepEqual(words(drawn.props.children), ["C:\\", "<wbr>", "Users\\", "<wbr>", "user\\", "<wbr>", "config.json"]);
    assert.deepEqual(words(runtime.render(PathText, { path: "" }).props.children), [], "no path, no parts");
});

test("the path is in the monospace face, kept whole inside each word", () => {
    const style = styleOf(read("./PathText.css.ts"), "path");
    // The monospace stack starts with Latin faces, whose backslash is a backslash (#476).
    assert.match(style, /fontFamily: "var\(--vox_font_mono, monospace\)",/);
    assert.match(read("../../../../../_index_css/variables.css"), /--vox_font_mono: "Cascadia Mono", Consolas,/);
    // No break inside a word, also one in Japanese; only a word wider than the line is broken.
    assert.match(style, /wordBreak: "keep-all",\s*overflowWrap: "anywhere",/);
});

// The log folder is typed in a field: the field takes the same face, as the kit's TextField does
// with `mono` (the path fields of #1231).
test("a field for a path can be in the monospace face", async () => {
    const runtime = hooks();
    runtime.api.useImperativeHandle = () => {};
    const { _Entry } = await loadModule<typeof import("../_atoms/_entry/_Entry.tsx")>(new URL("../_atoms/_entry/_Entry.tsx", import.meta.url), runtime, {
        "./_Entry.css.ts": { entry_input_area: "area", is_disabled: "disabled", mono: "mono", entry_container: "container", entry_wrapper: "wrapper", is_activated: "activated" },
    });
    const input = (props: { mono?: boolean }) => findIn(runtime.render(_Entry, { ui_variable: "C:\\logs", ...props }), node => node.type === "input");
    assert.equal(input({ mono: true }).props.className, "area mono");
    assert.equal(input({}).props.className, "area");
    assert.match(styleOf(read("../_atoms/_entry/_Entry.css.ts"), "entry_input_area"), /\[`&\.\$\{mono\}`\]: \{ fontFamily: "var\(--vox_font_mono\)" \},/);
});
