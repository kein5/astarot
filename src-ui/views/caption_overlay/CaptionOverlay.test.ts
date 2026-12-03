import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, stubGlobals, unchecked, findIn, treeNode, draw } from "../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../logics/test/hookHarness.ts";
import { flush } from "../../logics/test/bridgeHarness.ts";
import * as lines from "../../logics/captionOverlay/lines.ts";
import * as speakerLabels from "../../logics/common/speakerLabels.ts";
import type { CaptionOverlayBridge } from "../../logics/captionOverlay/bridge.ts";
import { styleOf } from "../../logics/test/styleSource.ts";

// Every node the match picks, with the keys the overlay gave them: nodesIn walks the children
// through React.Children.toArray, which keys every child, and the line test reads the keys.
const findAll = (tree: unknown, match: (node: TreeNode) => boolean, found: TreeNode[] = []) => {
    const node = treeNode(tree);
    if (Array.isArray(tree)) tree.forEach(item => { findAll(item, match, found); });
    else if (node) {
        if (match(node)) found.push(node);
        findAll(node.props?.children, match, found);
    }
    return found;
};

// listen: the error the shell refuses the overlay's listener with.
async function setup(context: TestContext, snapshot: unknown, { listen }: { listen?: Error } = {}) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), properties = new Map<string, string>(), removed: string[] = [];
    // The overlay's own callback once it listens; calling it before that stops with a TypeError.
    const callbacks = { changed: (_event?: unknown): void => { throw new TypeError("callbacks.changed is not a function"); } };
    let clock = 1000, current = snapshot, reads = 0;
    stubGlobals(context, { document: { documentElement: { style: { setProperty: (key: string, value: string) => properties.set(key, value) } } } });
    // On purpose: the notice carries nothing, so the test calls the overlay's callback with or
    // without an event; the bridge's declared callback always takes one.
    const bridge = unchecked<CaptionOverlayBridge>({
        // A read that fails (the command refused it) is set as an Error.
        snapshot: async () => { reads++; if (current instanceof Error) throw current; return current; },
        onChanged: async (callback: (event?: unknown) => void) => {
            if (listen) throw listen;
            callbacks.changed = callback; return () => removed.push("changed");
        },
    });
    const { CaptionOverlay } = await loadModule<typeof import("./CaptionOverlay.tsx")>(new URL("./CaptionOverlay.tsx", import.meta.url), runtime, {
        "../../logics/captionOverlay/bridge": { captionOverlayBridge: bridge },
        "../../logics/captionOverlay/lines": lines,
        "../../logics/common/speakerLabels": speakerLabels,
    });
    const render = () => runtime.render(CaptionOverlay, { bridge, now: () => clock });
    render(); await flush(); render();
    context.onTestFinished(() => runtime.unmount());
    return { runtime, render, properties, callbacks, removed,
        texts: () => findAll(render(), node => node.type === "p").map(node => node.props.children),
        lineClasses: () => findAll(render(), node => node.type === "div" && node.key !== null && node.key !== undefined).map(node => node.props.className),
        container: () => findIn(render(), node => node.type === "div"),
        advance: (ms: number) => { clock += ms; vi.advanceTimersByTime(ms); },
        set: (next: unknown) => { current = next; },
        get reads() { return reads; },
    };
}

const base = { position: "bottom", font_size: 32, opacity: 0.5, font_family: "Noto Sans JP" };

test("the overlay reads its captions through the command, draws them and applies the look", async context => {
    const s = await setup(context, { ...base, lines: [
        { id: "a", kind: "sent", text: "こんにちは", translations: ["Hello"], pending: false, until: 7000 },
        { id: "b", kind: "received", text: "", translations: ["やあ"], pending: true, until: 9000 },
    ] });
    assert.deepEqual(s.texts(), ["こんにちは", "Hello", "やあ"]);
    assert.equal(s.properties.get("--caption_font_size"), "32px");
    assert.equal(s.properties.get("--caption_plate"), "0.5");
    assert.equal(s.properties.get("--caption_font_family"), '"Noto Sans JP"');
    assert.doesNotMatch(s.container().props.className, /is_top/);
    const [sent, received] = s.lineClasses();
    assert.match(sent, /sent/); assert.doesNotMatch(sent, /is_pending|is_fading/);
    assert.match(received, /received/); assert.match(received, /is_pending/);
});

test("the user's own words and the other side are drawn in different colours and on different sides", async () => {
    const css = await readFile(new URL("./CaptionOverlay.css.ts", import.meta.url), "utf8");
    const rule = (name: string) => styleOf(css, name);
    const ink = (name: string) => rule(name).match(/"--caption_ink": "(#[0-9a-f]{6})"/)?.[1];
    const soft = (name: string) => rule(name).match(/"--caption_ink_soft": "(#[0-9a-f]{6})"/)?.[1];
    assert.ok(ink("sent") && ink("received") && soft("sent") && soft("received"));
    assert.notEqual(ink("sent"), ink("received"));
    assert.notEqual(soft("sent"), soft("received"));
    // Both the original and its translation take the colour of their side.
    assert.match(rule("text"), /\n\s*color: "var\(--caption_ink\)",/);
    assert.match(rule("translation"), /\n\s*color: "var\(--caption_ink_soft\)",/);
    assert.match(rule("translation"), /"&:first-child": \{ color: "var\(--caption_ink\)" \}/);
    // Not by colour alone: the bar sits on the side the message log uses.
    assert.match(rule("sent"), /borderRight:/); assert.doesNotMatch(rule("sent"), /borderLeft:/);
    assert.match(rule("received"), /borderLeft:/); assert.doesNotMatch(rule("received"), /borderRight:/);
});

test("a heard line leads with who spoke and takes that voice's colour", async context => {
    const heard = (id: string, speakers: string[] | undefined, text = "こんばんは", translations: string[] = []) =>
        ({ id, kind: "received", text, translations, pending: false, until: 9000, ...(speakers ? { speakers } : {}) });
    const s = await setup(context, { ...base, lines: [
        heard("a", ["A"]), heard("b", ["B", "A"], "", ["Good evening"]), heard("c", ["E"]), heard("d", undefined),
        heard("e", ["a"]), { ...heard("f", ["A"]), kind: "sent" },
    ] });
    const label = (child: unknown) => Array.isArray(child) ? [child[0].props.className, child[0].props.children, child[1]] : child;
    assert.deepEqual(s.texts().map(label), [
        ["who", "A", "こんばんは"],
        // Two voices in one line; with only the translation shown, the label leads it.
        ["who", "B·A", "Good evening"],
        ["who", "E", "こんばんは"],
        "こんばんは", "こんばんは", "こんばんは",
    ]);
    const classes = s.lineClasses();
    // The first voice keeps the colour of every received line; the fifth starts over.
    assert.match(classes[0], /voice_0/); assert.match(classes[1], /voice_1/); assert.match(classes[2], /voice_0/);
    // No speakers, labels that are not the server's, and the user's own line: no label and no voice colour.
    for (const index of [3, 4, 5]) assert.doesNotMatch(classes[index], /voice_/);
});

test("a voice with a name is written by its name and keeps its label's colour", async context => {
    // #447: the names given to the voices of the session.
    const heard = (id: string, speakers: string[], speaker_names: string[]) =>
        ({ id, kind: "received", text: "やあ", translations: [], pending: false, until: 9000, speakers, speaker_names });
    const s = await setup(context, { ...base, lines: [
        heard("a", ["A", "B"], ["ミカ", ""]), heard("b", ["B"], ["ユウ"]), heard("c", ["A"], ["ミカ", "x"]),
    ] });
    assert.deepEqual(s.texts().map(child => child[0].props.children), ["ミカ·B", "ユウ", "A"]);
    const classes = s.lineClasses();
    assert.match(classes[0], /voice_0/); assert.match(classes[1], /voice_1/);
});

test("each voice has a colour of its own, none of them the user's blue", async () => {
    const css = await readFile(new URL("./CaptionOverlay.css.ts", import.meta.url), "utf8");
    const ink = (name: string) => styleOf(css, name).match(/"--caption_ink": "(#[0-9a-f]{6})"/)?.[1];
    const inks = [ink("received"), ink("voice_1"), ink("voice_2"), ink("voice_3")];
    assert.ok(inks.every(Boolean));
    assert.equal(new Set([...inks, ink("sent")]).size, 5);
    // The label is dark on the voice's colour, so it reads without the plate.
    assert.match(styleOf(css, "who"), /background: "var\(--caption_bar\)",/);
});

test("a line fades and then goes when its time has passed, without a new notice", async context => {
    const s = await setup(context, { ...base, lines: [
        { id: "a", kind: "sent", text: "一つ目", translations: [], pending: false, until: 3000 },
        { id: "b", kind: "sent", text: "二つ目", translations: [], pending: false, until: 6000 },
    ] });
    assert.deepEqual(s.texts(), ["一つ目", "二つ目"]);
    s.advance(2000 - lines.FADE_MS);
    assert.match(s.lineClasses()[0], /is_fading/);
    s.advance(lines.FADE_MS);
    assert.deepEqual(s.texts(), ["二つ目"]);
    s.advance(3000);
    assert.deepEqual(s.texts(), []);
});

test("a notice makes the overlay read again; the notice itself carries nothing", async context => {
    const s = await setup(context, { ...base, lines: [] });
    assert.deepEqual(s.texts(), []);
    s.set({ ...base, position: "top", lines: [{ id: "c", kind: "received", text: "Hello", translations: [], pending: false, until: 9000 }] });
    s.callbacks.changed({ payload: { lines: [{ id: "x", kind: "sent", text: "spoofed", translations: [], until: 9e12 }] } });
    await flush();
    assert.deepEqual(s.texts(), ["Hello"]);
    assert.match(s.container().props.className, /is_top/);
    assert.equal(s.reads, 2);
    s.runtime.unmount();
    await flush();
    assert.deepEqual(s.removed, ["changed"]);
});


test("while Ctrl is held over it the overlay outlines itself and shows the text size, and not otherwise", async context => {
    const line = { id: "a", kind: "sent", text: "こんにちは", translations: [], pending: false, until: 9000 };
    const s = await setup(context, { ...base, lines: [line] });
    const frame = () => findAll(s.render(), node => node.type === "div" && /adjust/.test(node.props?.className ?? ""));
    assert.deepEqual(frame(), []);
    s.set({ ...base, lines: [line], adjusting: true });
    s.callbacks.changed();
    await flush();
    const [outline] = frame();
    assert.equal(outline.props["aria-hidden"], "true");
    assert.deepEqual(findIn(outline, node => node.type === "span").props.children, [32, " px"]);
    // The captions stay as they were under the outline.
    assert.deepEqual(s.texts(), ["こんにちは"]);
    s.set({ ...base, lines: [line] });
    s.callbacks.changed();
    await flush();
    assert.deepEqual(frame(), []);
});

test("the outline never takes the mouse: the native side does the drag", async () => {
    const css = await readFile(new URL("./CaptionOverlay.css.ts", import.meta.url), "utf8");
    assert.match(styleOf(css, "adjust"), /pointerEvents: "none",/);
});

test("captions of another shape, or a read that fails, draw nothing new and only warn, without the words", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const line = { id: "a", kind: "received", text: "秘密の話", translations: ["a secret"], pending: false, until: 9000 };
    // From the start: nothing is drawn.
    const odd = await setup(context, { ...base, lines: "秘密の話" });
    assert.deepEqual(odd.texts(), []);
    assert.deepEqual(warn.mock.calls, [["Caption overlay got captions it cannot read"]]);
    // Once drawn, the captions stay as they were.
    const s = await setup(context, { ...base, lines: [line] });
    assert.deepEqual(s.texts(), ["秘密の話", "a secret"]);
    s.set({ ...base, position: "top", lines: [{ ...line, text: 42 }] });
    await s.callbacks.changed();
    await flush();
    assert.deepEqual(s.texts(), ["秘密の話", "a secret"]);
    assert.doesNotMatch(s.container().props.className, /is_top/);
    const refused = new Error("the main window is gone");
    s.set(refused);
    await s.callbacks.changed();
    await flush();
    assert.deepEqual(s.texts(), ["秘密の話", "a secret"]);
    assert.deepEqual(warn.mock.calls.slice(1), [["Caption overlay got captions it cannot read"], ["Caption overlay could not read its captions", refused]]);
    assert.ok(!JSON.stringify(warn.mock.calls.flat().map(String)).includes("秘密"), "the words are never logged");
});

// The latest inputs as the main window hands them over (?flow=1 in docsScreenshots.spec.ts): a
// spoken line that reached every output, the voice changer after the speech; a typed line whose
// outputs were off; a spoken line still on its way.
const flow = [
    { id: "v1", input: "voice", label: "Mic", text: "こんにちは", rows: [
        { kind: "stage", label: "Recognition", value: "120 ms" }, { kind: "stage", label: "Translation", value: "80 ms" },
        { kind: "chatbox", label: "Chatbox", value: "5 ms" }, { kind: "speech", label: "Speech", value: "300 ms" },
        { kind: "conversion", label: "Voice changer", value: "40 ms" }] },
    { id: "c1", input: "chat", label: "Chat", text: "hi", rows: [
        { kind: "stage", label: "Translation", value: "90 ms" }, { kind: "chatbox", label: "Chatbox", value: "-", off: true },
        { kind: "speech", label: "Speech", value: "-", off: true }, { kind: "conversion", label: "Voice changer", value: "40 ms" }] },
    { id: "v2", input: "voice", label: "Mic", text: "...", rows: [{ kind: "stage", label: "Recognition", value: "100 ms" }] },
];

// A step of the path: its class and its words (the step's name and its time).
const chips = (tree: TreeNode) => findAll(tree, node => typeof node.props?.className === "string" && node.props.className.split(" ").includes("flow_chip"))
    .map(chip => {
        const words = chip.props.children;
        return Array.isArray(words) ? [chip.props.className, words[0], words[1].props.children] : [chip.props.className, words];
    });
const arrows = (tree: TreeNode) => findAll(tree, node => node.props?.className === "flow_arrow").length;

// #1645 ★2: an overlay the shell gives no listener never reads its captions. It says so in the
// console and draws nothing, as it does before its first read.
test("a listener the shell does not set up is warned about; the overlay reads nothing and draws no caption", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const refused = new Error("the shell refused the subscription");
    const s = await setup(context, { ...base, lines: [{ id: "a", kind: "sent", text: "こんにちは", translations: [], pending: false, until: 7000 }] },
        { listen: refused });
    assert.deepEqual(warn.mock.calls, [["Caption overlay could not listen for changes to its captions", refused]]);
    assert.equal(s.reads, 0, "the captions are not read");
    assert.deepEqual(s.texts(), []);
});

test("beside the captions, the flow strip draws each input's path: its steps, then the outputs it reached, the voice changer after speech", async context => {
    const s = await setup(context, { ...base, position: "top", lines: [], flow, flow_note: "Measured on this PC" });
    const tree = s.render();
    // The strip and the captions sit together, at the top of the monitor as the captions are.
    assert.equal(tree.props.className, "with_flow is_top");
    const [stripNode, captions] = tree.props.children;
    assert.equal(captions.props.className, "container is_top");
    const strip = draw(stripNode);
    assert.equal(strip.props.className, "flow");
    const [items, note] = strip.props.children;
    assert.deepEqual(items.map((item: TreeNode) => item.props.className), ["flow_item flow_voice", "flow_item flow_chat", "flow_item flow_voice"]);
    assert.deepEqual(items.map((item: TreeNode) => findIn(item, node => node.props?.className === "flow_text").props.children), ["こんにちは", "hi", "..."]);
    const [spoken, typed, waiting] = items;
    assert.deepEqual(chips(spoken), [["flow_chip flow_input", "Mic"], ["flow_chip", "Recognition", "120 ms"], ["flow_chip", "Translation", "80 ms"],
        ["flow_chip flow_out_chatbox", "Chatbox", "5 ms"], ["flow_chip flow_out_speech", "Speech", "300 ms"],
        ["flow_chip flow_out_conversion", "Voice changer", "40 ms"]]);
    // An arrow before each step, one before the outputs, one before the voice changer.
    assert.equal(arrows(spoken), 4);
    // Outputs that were off are drawn as such, and nothing is converted after speech that was off.
    assert.deepEqual(chips(typed), [["flow_chip flow_input", "Chat"], ["flow_chip", "Translation", "90 ms"],
        ["flow_chip flow_out_chatbox flow_off", "Chatbox", "-"], ["flow_chip flow_out_speech flow_off", "Speech", "-"]]);
    assert.equal(arrows(typed), 2);
    // An input that has reached no output yet ends at its last step.
    assert.deepEqual(chips(waiting), [["flow_chip flow_input", "Mic"], ["flow_chip", "Recognition", "100 ms"]]);
    assert.deepEqual([arrows(waiting), findAll(waiting, node => node.props?.className === "flow_outputs").length], [1, 0]);
    assert.deepEqual([note.type, note.props.className, note.props.children], ["p", "flow_note", "Measured on this PC"]);
    // Without a note the strip ends with the paths.
    assert.equal(findAll(draw(stripNode, { items: flow }), node => node.props?.className === "flow_note").length, 0);
});

test("the flow strip sits beside captions at the bottom too, and without inputs the captions are drawn alone", async context => {
    const s = await setup(context, { ...base, lines: [], flow });
    assert.equal(s.render().props.className, "with_flow");
    const alone = await setup(context, { ...base, lines: [], flow: [] });
    assert.equal(alone.render().props.className, "container");
});
