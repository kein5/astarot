import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, find, unchecked, findIn, setRef, nodesIn, stubGlobals } from "../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../logics/test/hookHarness.ts";
import { deferred, flush } from "../../logics/test/bridgeHarness.ts";
import * as status from "../../logics/companion/status.ts";
import * as hexagram from "../../logics/companion/hexagram.ts";
import * as motion from "../../../packages/segal/src/motion.ts";
import type { CompanionStatus } from "../../logics/companion/status.ts";
import type { CompanionBridge, CompanionResources, HandleLayout } from "../../logics/companion/bridge.ts";
import * as wholeRepaint from "../../logics/common/wholeRepaint.ts";

const off = { on: false, pending: false };
// Turned three points (TRAY_COMPANION_ROTATION, #1502): at the right edge the voice changer,
// listening and chat reading show, and mic input, translation and text to speech are turned away,
// as these tests were written before the first three faced the screen unturned.
const ready = { ready: true, language: "ja", edge: "right", turns: 3, mic: { on: true, pending: false }, translation: off, tts: off,
    rvc: { on: false, pending: true }, listening: off, ocr: off,
    menu: { start: "s", stop: "s", panel: "p", main: "m", quit: "q" } };

// A callback the handle registers; calling it before that stops with a TypeError.
const notYet = async (): Promise<void> => { throw new TypeError("the handle has not registered this callback"); };

// How the test answers the hexagram's reads, when it holds them back itself, and its requests
// and language changes, when it answers them itself.
type Reads = { status?: () => Promise<unknown>; layout?: () => Promise<HandleLayout>;
    request?: (action: string) => Promise<void>; changeLanguage?: (language: string) => Promise<void>;
    resources?: () => Promise<CompanionResources | null> };

// listen: the errors the shell refuses the hexagram's listeners with, each by what it follows.
type Listen = { changed?: Error; layout?: Error };

async function setup(context: TestContext, { layout = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: false }, current = ready, refuse = false, reads = {}, listen = {} }: { layout?: HandleLayout; current?: object; refuse?: boolean; reads?: Reads; listen?: Listen } = {}) {
    vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"], now: 1_000_000 });
    const runtime = hooks(), calls: string[][] = [];
    const callbacks: { changed: () => unknown; layout: () => unknown; resources: () => unknown } = { changed: notYet, layout: notYet, resources: notYet };
    context.onTestFinished(() => runtime.unmount());
    const languages: string[] = [];
    const i18n = { language: "ja", changeLanguage: async (language: string) => {
        languages.push(language);
        await reads.changeLanguage?.(language);
        i18n.language = language;
    } };
    const state = { layout };
    // Test data: the status carries only what the hexagram shows, and the bridge only what the
    // handle calls.
    const bridge = unchecked<CompanionBridge>({
        // A fresh state each time, as the app's command answers.
        status: async () => unchecked<CompanionStatus>(await (reads.status?.() ?? structuredClone(current))),
        layout: async () => reads.layout?.() ?? state.layout,
        request: async (action: string) => {
            calls.push(["request", action]);
            if (reads.request) return reads.request(action);
            if (refuse) throw new Error("the main window is gone");
        },
        togglePanel: async () => {
            calls.push(["panel"]);
            if (refuse) throw new Error("the main window is gone");
        },
        retracted: async () => {
            calls.push(["retracted"]);
            if (refuse) throw new Error("the main window is gone");
        },
        onChanged: async (callback: () => void) => {
            if (listen.changed) throw listen.changed;
            callbacks.changed = callback; return () => {};
        },
        onLayout: async (callback: () => void) => {
            if (listen.layout) throw listen.layout;
            callbacks.layout = callback; return () => {};
        },
        // None sent until a test says what the app uses (#1924).
        resources: async () => (reads.resources ? reads.resources() : null),
        onResources: async (callback: () => void) => { callbacks.resources = callback; return () => {}; },
    });
    const page = await loadModule<typeof import("./CompanionHandle.tsx")>(new URL("./CompanionHandle.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n }) },
        "../../logics/companion/bridge.ts": { companionBridge: bridge },
        "../../logics/companion/status.ts": status,
        "../../logics/companion/hexagram.ts": hexagram,
        "astarot-segal": motion,
        "../../logics/common/wholeRepaint.ts": wholeRepaint,
    });
    const { CompanionHandle } = page;
    const render = () => runtime.render(CompanionHandle, { bridge });
    render(); await flush(); render();
    const settle = async () => { await flush(); render(); await flush(); render(); };
    const point = (label: string) => findIn(render(), node => node.type === "polygon" && node.props["aria-label"] === label);
    // A switch's docked label (in the tests a .css.ts class is its own name).
    const dock = () => find(render(), node => node.type === "button" && node.props.className === "dock");
    const shown = () => [...FEATURE_LABELS].filter(label => point(label).props["data-shown"] === true);
    // The pointer rests on a triangle (or the middle) long enough for its dock to open.
    const rest = async (target: TreeNode) => { target.props.onPointerEnter(); vi.advanceTimersByTime(200); await settle(); };
    // The state the docked label says beside its name.
    const said = () => { const label = dock(); return label ? findIn(label, node => node.props?.className === "dockState").props.children : null; };
    const core = () => findIn(render(), node => node.type === "polygon" && node.props.role === "button");
    const menu = () => find(render(), node => node.type === "div" && node.props.role === "group");
    // The handle drawn while it is out: there is a tree to read.
    const tree = () => { const drawn = render(); assert.ok(drawn); return drawn; };
    return { render, tree, calls, state, callbacks, point, dock, said, shown, settle, rest, core, menu, context, languages, page };
}

const FEATURE_LABELS = ["main_page.transcription_send", "main_page.translation", "main_page.tts",
    "main_page.rvc", "main_page.transcription_receive", "main_page.ocr"];

test("hidden at its edge it draws nothing; out, it draws the hexagram with the switches that are on filled", async context => {
    const s = await setup(context, { layout: { out: false, edge: "right", x: 0, y: 0, width: 0, height: 0, leaving: false } });
    assert.equal(s.render(), null);
    s.state.layout = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: false };
    await s.callbacks.layout();
    await s.settle();
    const tree = s.tree();
    assert.equal(tree.props["data-edge"], "right");
    assert.equal(s.point("main_page.transcription_send").props["data-on"], true);
    assert.equal(s.point("main_page.rvc").props["data-pending"], true);
    // At the right edge the three points facing left show: the voice changer, listening and chat reading.
    assert.deepEqual(s.shown(), ["main_page.rvc", "main_page.transcription_receive", "main_page.ocr"]);
});

// WebKitGTK 2.54 without the GPU keeps only the last change of a transparent window
// (src-tauri/src/whole_repaint.rs): when the shell says so, the hexagram changes a layer as large as
// its window on every frame while it is out, so that every frame draws all of it, and stops once it
// is in.
test("when the shell says so, the hexagram draws itself whole on every frame while it is out", async context => {
    const layers: { removed: boolean; style: Record<string, string> }[] = [];
    const frames = new Map<number, () => void>();
    let next = 0;
    stubGlobals(context, {
        [wholeRepaint.WHOLE_REPAINT_GLOBAL]: true,
        document: {
            createElement: () => {
                const layer = { removed: false, style: {}, setAttribute: () => {}, remove: () => { layer.removed = true; } };
                return layer;
            },
            body: { prepend: (layer: (typeof layers)[number]) => { layers.push(layer); } },
        },
        requestAnimationFrame: (step: () => void) => { next += 1; frames.set(next, step); return next; },
        cancelAnimationFrame: (handle: number) => { frames.delete(handle); },
    });
    const away = { out: false, edge: "right", x: 0, y: 0, width: 0, height: 0, leaving: false };
    const s = await setup(context, { layout: away });
    assert.equal(layers.length, 0, "hidden at its edge, there is nothing to draw");
    s.state.layout = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: false };
    await s.callbacks.layout();
    await s.settle();
    assert.equal(layers.length, 1);
    assert.equal(frames.size, 1, "the next frame changes it again");
    const before = layers[0].style.backgroundColor;
    const due = [...frames.values()];
    frames.clear();
    for (const step of due) step();
    assert.notEqual(layers[0].style.backgroundColor, before);
    // Sliding back in still draws whole; gone in, it stops.
    s.state.layout = { ...s.state.layout, leaving: true };
    await s.callbacks.layout();
    await s.settle();
    assert.equal(layers.length, 1);
    assert.equal(layers[0].removed, false);
    s.state.layout = away;
    await s.callbacks.layout();
    await s.settle();
    assert.equal(layers[0].removed, true);
    assert.equal(frames.size, 0);
});

// #536: each triangle carries its feature's icon, Lilac while the switch is on, Off-White while it
// is off (the colours are the stylesheet's, keyed by data-on). The icons stay upright as it turns.
test("each triangle carries its feature's icon, lit while the switch is on and upright as the hexagram turns", async context => {
    const s = await setup(context);
    const icons = () => {
        const found: TreeNode[] = [];
        find(s.render(), node => { if (node.type === "g" && typeof node.props["data-feature"] === "string") found.push(node); return false; });
        return found;
    };
    assert.deepEqual(icons().map(node => node.props["data-feature"]), ["mic", "translation", "tts", "rvc", "listening", "ocr"]);
    const icon = (feature: string) => findIn(s.render(), node => node.type === "g" && node.props["data-feature"] === feature);
    assert.equal(icon("mic").props["data-on"], true);
    assert.equal(icon("translation").props["data-on"], false);
    assert.equal(icon("rvc").props["data-pending"], true);
    // Each its own icon, the main window's: six different pictures, left out of what is read.
    const pictures = icons().map(node => [node.props.children].flat().find(child => child && typeof child === "object"));
    assert.equal(new Set(pictures.map(picture => picture?.type)).size, 6);
    assert.ok(pictures.every(picture => picture?.props["aria-hidden"] === "true"));
    // Shown with its triangle; the ones turned beyond the edge are faint like their triangles.
    assert.equal(icon("ocr").props["data-shown"], s.point("main_page.ocr").props["data-shown"]);
    assert.equal(icon("mic").props["data-shown"], s.point("main_page.transcription_send").props["data-shown"]);
    // Turned back as far as the star turns, so it reads upright.
    const star = findIn(s.render(), node => node.type === "g" && node.props.className === "star");
    const turned = (style: { transform: string }) => Number(style.transform.match(/rotate\((-?[\d.]+)deg\)/)?.[1]);
    assert.equal(turned(icon("mic").props.style), -turned(star.props.style));
    s.tree().props.onWheel({ deltaY: 100 });
    await s.settle();
    assert.equal(turned(icon("mic").props.style), -turned(findIn(s.render(), node => node.type === "g" && node.props.className === "star").props.style));
});

// #536, as decided: a switch that is off has an Off-White triangle and icon; one that is on turns
// its triangle Lilac (every edge of it, and a faint tint inside, as the green of the first draft
// did) and its icon Lilac. Its outline is as wide as when it is off.
test("a switch that is on turns its triangle and its icon Lilac, its outline as wide as before", () => {
    const css = readFileSync(new URL("./CompanionHandle.css.ts", import.meta.url), "utf8");
    const rules = (name: string) => css.split(`export const ${name} = style(`)[1].split("\n});")[0];
    assert.match(css, /const ON = "#A47AF5";/);
    assert.match(css, /const OFF_WHITE = "#FAFAFC";/);
    assert.match(css, /const ON_TINT = "rgba\(164, 122, 245, 0\.16\)";/, "the tint is the Lilac of ON");
    assert.match(rules("point"), /fill: "transparent", stroke: OFF_WHITE, strokeWidth: 2\.4/);
    // The triangle keeps the tint and the width the pointer finds; its outline is drawn over the star,
    // as wide as an outline that is off.
    assert.match(rules("point"), /'&\[data-on="true"\]': \{ fill: ON_TINT, stroke: "transparent" \}/);
    assert.match(rules("outline"), /fill: "none", stroke: "transparent", strokeWidth: 2\.4, strokeLinejoin: "round", pointerEvents: "none"/);
    assert.doesNotMatch(rules("point") + rules("outline"), /'&\[data-on="true"\]': \{[^}]*strokeWidth/, "an outline that is on is not wider");
    // Docked out, it is as wide on as off, and Lilac when it is on.
    assert.match(rules("point"), /'&\[data-docked="true"\]': \{ strokeWidth: 3\.2 \}/);
    assert.match(rules("outline"), /'&\[data-on="true"\]\[data-docked="true"\]': \{ strokeWidth: 3\.2 \}/);
    assert.match(rules("outline"), /'&\[data-on="true"\]': \{ stroke: ON \}/);
    assert.match(rules("icon"), /fill: OFF_WHITE, color: OFF_WHITE/);
    assert.match(rules("icon"), /'&\[data-on="true"\]': \{ fill: ON, color: ON \}/);
});

// #536: no edge of a triangle that is on shows white. The hexagon in the middle and the next
// triangles draw their outlines on its lines, so its outline is drawn after them.
test("the outline of a switch that is on is drawn over the hexagon in the middle and the other triangles", async context => {
    const s = await setup(context);
    const star = findIn(s.render(), node => node.type === "g" && node.props.className === "star");
    const drawn = [star.props.children].flat(Infinity).filter((child): child is TreeNode => Boolean(child) && typeof child === "object");
    const core = drawn.findIndex(node => node.props.role === "button");
    const outlines = drawn.filter(node => typeof node.props["data-outline"] === "string");
    assert.ok(core >= 0, "the hexagon in the middle is drawn");
    assert.deepEqual(outlines.map(node => node.props["data-outline"]), ["mic", "translation", "tts", "rvc", "listening", "ocr"]);
    assert.ok(outlines.every(node => drawn.indexOf(node) > core), "an outline is drawn under the hexagon in the middle");
    const outline = (feature: string) => outlines.find(node => node.props["data-outline"] === feature) as TreeNode;
    // Each on its own triangle, lit by its switch, and nothing to point at or to read.
    assert.equal(outline("mic").props.points, s.point("main_page.transcription_send").props.points);
    assert.equal(outline("mic").props["data-on"], true);
    assert.equal(outline("translation").props["data-on"], false);
    assert.equal(outline("rvc").props["data-pending"], true);
    assert.equal(outline("ocr").props["data-shown"], s.point("main_page.ocr").props["data-shown"]);
    assert.ok(outlines.every(node => !node.props["aria-label"] && !node.props.role && !node.props.onPointerEnter));
});

// #536: the stylesheet answers the pointer: a triangle lights up under it and more when pressed, in
// its own colour; its icon grows; a switch that turns flashes; a pressed label gives.
test("a triangle and a label answer the pointer, and a switch that turns flashes", () => {
    const css = readFileSync(new URL("./CompanionHandle.css.ts", import.meta.url), "utf8");
    const rules = (name: string) => css.split(`export const ${name} = style(`)[1].split("\n});")[0];
    assert.match(rules("point"), /"&:hover": \{ fill: OFF_HOVER \}/);
    assert.match(rules("point"), /'&\[data-on="true"\]:hover': \{ fill: ON_HOVER \}/);
    assert.match(rules("point"), /'&:active:not\(\[data-on="true"\]\)': \{ fill: OFF_PRESSED \}/);
    assert.match(rules("point"), /'&\[data-on="true"\]:active': \{ fill: ON_PRESSED \}/);
    assert.match(rules("point"), /'&\[data-flash="on"\]': \{ animation: `\$\{flashOn\} /);
    assert.match(rules("point"), /'&\[data-flash="off"\]': \{ animation: `\$\{flashOff\} /);
    assert.match(rules("icon"), /\[`\$\{point\}:hover \+ g &`\]: \{ scale: "1\.2" \}/);
    assert.match(rules("dock"), /"&:active:not\(:disabled\)": \{ scale: "0\.95"/);
    // The flashes and the growing icon go with reduced motion; the colours stay.
    for (const name of ["point", "icon", "dock"]) assert.match(rules(name), /\.\.\.quick,/, name);
});

test("the wheel turns it a point at a time, bringing another switch into view", async context => {
    const s = await setup(context);
    const before = s.shown();
    s.tree().props.onWheel({ deltaY: 100 });
    s.tree().props.onWheel({ deltaY: 100 });
    await s.settle();
    const once = s.shown();
    assert.equal(once.filter(label => !before.includes(label)).length, 1, "a fast wheel still turns one point");
    vi.advanceTimersByTime(200);
    s.tree().props.onWheel({ deltaY: -100 });
    await s.settle();
    assert.deepEqual(s.shown(), before, "turned back");
});

test("hovering a point that shows docks its feature out towards the screen; only a press toggles it", async context => {
    const s = await setup(context);
    await s.rest(s.point("main_page.transcription_send"));
    assert.equal(s.dock(), null, "the mic's point is turned beyond the edge");
    await s.rest(s.point("main_page.transcription_receive"));
    const dock = s.dock();
    assert.ok(dock);
    assert.equal(dock.props["data-side"], "left", "at the right edge the label grows left, into the screen");
    assert.deepEqual(s.calls, [], "hovering changed nothing");
    dock.props.onClick();
    await flush();
    assert.deepEqual(s.calls, [["request", "toggle_listening"]]);
    await s.rest(s.point("main_page.rvc"));
    const waiting = s.dock();
    assert.ok(waiting);
    assert.equal(waiting.props.disabled, true, "a switch waiting for the backend cannot be pressed again");
});

// #536, as decided: pressing a triangle switches it, as its label does, and docks its label at
// once to say what happened. One turned beyond the edge, or one already waiting, is not pressed.
test("pressing a triangle that shows switches it and docks its label; one beyond the edge does nothing", async context => {
    const s = await setup(context);
    s.point("main_page.transcription_send").props.onClick();
    await s.settle();
    assert.equal(s.dock(), null, "the mic's point is turned beyond the edge");
    assert.deepEqual(s.calls, []);
    s.point("main_page.ocr").props.onClick();
    await s.settle();
    assert.deepEqual(s.calls, [["request", "toggle_ocr"]]);
    assert.ok(s.dock(), "no rest needed");
    assert.equal(s.point("main_page.ocr").props["data-docked"], true);
    assert.equal(s.said(), "companion.switching");
    s.point("main_page.ocr").props.onClick();
    await s.settle();
    assert.deepEqual(s.calls, [["request", "toggle_ocr"]], "pressed again while it waits: not asked twice");
    // The voice changer is waiting for the backend already.
    s.point("main_page.rvc").props.onClick();
    await s.settle();
    assert.deepEqual(s.calls, [["request", "toggle_ocr"]]);
});

// #536, as decided: the first time the pointer brings the hexagram out it says, for a moment, that the
// wheel turns it, and asks the main window to keep that it has. Not again, and not before the main
// window knows.
test("the first time it comes out it says that the wheel turns it, once", async context => {
    const hint = (s: { render: () => TreeNode | null }) => find(s.render(), node => node.type === "p" && node.props.className === "hint");
    const known = await setup(context, { current: { ...ready, hinted: true } });
    assert.equal(hint(known), null, "told before");
    const unknown = await setup(context, { current: { ...ready, hinted: null } });
    assert.equal(hint(unknown), null, "the main window does not know yet");
    assert.deepEqual(unknown.calls, []);

    const s = await setup(context, { current: { ...ready, hinted: false } });
    const said = hint(s);
    assert.ok(said);
    assert.equal(said.props.role, "status");
    assert.equal(said.props.children, "companion.wheel_hint");
    assert.equal(said.props["data-side"], "left", "at the right edge, into the screen");
    assert.deepEqual(s.calls, [["request", "wheel_hint_seen"]], "kept at once");
    vi.advanceTimersByTime(5100);
    await s.settle();
    assert.equal(hint(s), null, "for a moment");
    // Going in and out again in the same run does not say it again, though the state still says untold.
    s.state.layout = { out: false, edge: "right", x: 0, y: 0, width: 0, height: 0, leaving: false };
    await s.callbacks.layout();
    await s.settle();
    s.state.layout = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: false };
    await s.callbacks.layout();
    await s.settle();
    assert.equal(hint(s), null);
    assert.deepEqual(s.calls, [["request", "wheel_hint_seen"]]);

    // The wheel ends it sooner.
    const turned = await setup(context, { current: { ...ready, hinted: false } });
    assert.ok(hint(turned));
    turned.tree().props.onWheel({ deltaY: 100 });
    await turned.settle();
    assert.equal(hint(turned), null);
});

// #1522: turning the hexagram on brings it out for a moment on its own (#1502), while the user looks
// at the settings. The hint is said then too, but kept as told only once the pointer brings it out,
// or once the user turns it.
test("out for a moment on its own it says the wheel's hint without using it up", async context => {
    const hint = (s: { render: () => TreeNode | null }) => find(s.render(), node => node.type === "p" && node.props.className === "hint");
    const away = { out: false, edge: "right", x: 0, y: 0, width: 0, height: 0, leaving: false };
    const out = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: false };
    const s = await setup(context, { layout: { ...out, peek: true }, current: { ...ready, hinted: false } });
    assert.ok(hint(s), "said while out on its own");
    assert.deepEqual(s.calls, [], "not kept as told");
    // It goes back in after its moment, then the pointer brings it out.
    s.state.layout = away;
    await s.callbacks.layout();
    await s.settle();
    assert.equal(hint(s), null);
    vi.advanceTimersByTime(3000);
    s.state.layout = out;
    await s.callbacks.layout();
    await s.settle();
    assert.ok(hint(s), "said again, now that the pointer brought it out");
    assert.deepEqual(s.calls, [["request", "wheel_hint_seen"]]);
    // The earlier hint's moment ends without hiding this one before its own.
    vi.advanceTimersByTime(2500);
    await s.settle();
    assert.ok(hint(s), "still said: its own five seconds are not over");
    vi.advanceTimersByTime(2600);
    await s.settle();
    assert.equal(hint(s), null);

    // Turned while out on its own: the wheel has been found, and that is kept.
    const turned = await setup(context, { layout: { ...out, peek: true }, current: { ...ready, hinted: false } });
    turned.tree().props.onWheel({ deltaY: 100 });
    await turned.settle();
    assert.equal(hint(turned), null);
    assert.equal(turned.calls.filter(([, action]) => action === "wheel_hint_seen").length, 1);
});

// #536: after a press the label says that it is switching, and cannot be pressed again, until the
// main window answers; the switch that turned on flashes in its triangle.
test("a pressed label says it is switching until the switch turns, and the switch flashes as it turns", async context => {
    const current = { ...ready };
    const s = await setup(context, { current });
    assert.equal(s.point("main_page.ocr").props["data-flash"], undefined, "nothing flashes as it is first drawn");
    await s.rest(s.point("main_page.ocr"));
    assert.equal(s.said(), "companion.off");
    s.dock()?.props.onClick();
    await s.settle();
    assert.deepEqual(s.calls, [["request", "toggle_ocr"]]);
    assert.equal(s.said(), "companion.switching");
    assert.equal(s.dock()?.props.disabled, true, "pressed once, it waits");
    assert.equal(s.point("main_page.ocr").props["data-pending"], true, "its triangle waits too");
    // The main window turns it on.
    Object.assign(current, { ocr: { on: true, pending: false } });
    await s.callbacks.changed();
    await s.settle();
    assert.equal(s.said(), "companion.on");
    assert.equal(s.dock()?.props.disabled, false);
    assert.equal(s.point("main_page.ocr").props["data-flash"], "on");
    const icon = findIn(s.render(), node => node.type === "g" && node.props["data-feature"] === "ocr");
    assert.equal(icon.props["data-flash"], "on");
    assert.equal(s.point("main_page.rvc").props["data-flash"], undefined, "only the switch that turned");
    vi.advanceTimersByTime(900);
    await s.settle();
    assert.equal(s.point("main_page.ocr").props["data-flash"], undefined, "the flash ends");
    // Turned off from elsewhere (the main window, a hotkey): it flashes too.
    Object.assign(current, { ocr: { on: false, pending: false } });
    await s.callbacks.changed();
    await s.settle();
    assert.equal(s.point("main_page.ocr").props["data-flash"], "off");
});

// #1337: the hexagram reads the state and its place again each time the main window says they
// changed. Of reads that cross, the newest has the last word: an older state that answered last
// turned back a switch that had already turned (its triangle flashed back), and an older place
// hid the hexagram that had come out.
test("of reads that cross, the newest stays: an older answer that comes last turns nothing back", async context => {
    type Held<T> = ReturnType<typeof deferred<T>>;
    const statuses: Held<unknown>[] = [], places: Held<HandleLayout>[] = [];
    let holding = false;
    const hold = <T>(queue: Held<T>[]) => { const answer = deferred<T>(); queue.push(answer); return answer.promise; };
    const place: HandleLayout = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: false };
    const s = await setup(context, { reads: {
        status: () => holding ? hold(statuses) : Promise.resolve(structuredClone(ready)),
        layout: () => holding ? hold(places) : Promise.resolve(place),
    } });
    holding = true;
    // The main window turns chat reading on and off again; the two reads cross.
    const older = s.callbacks.changed(), newer = s.callbacks.changed();
    assert.equal(statuses.length, 2, "both reads are held");
    statuses[1].resolve(structuredClone(ready));
    await newer;
    statuses[0].resolve(structuredClone({ ...ready, ocr: { on: true, pending: false } }));
    await older;
    await s.settle();
    assert.equal(s.point("main_page.ocr").props["data-on"], false);
    assert.equal(s.point("main_page.ocr").props["data-flash"], undefined, "nothing flashed back");
    // Its place: hidden, then out again; the older answer comes last.
    const hidden = s.callbacks.layout(), out = s.callbacks.layout();
    places[1].resolve(place);
    await out;
    places[0].resolve({ out: false, edge: "right", x: 0, y: 0, width: 0, height: 0, leaving: false });
    await hidden;
    await s.settle();
    assert.ok(s.render(), "the hexagram stays out");
});

// A pressed label's answer is its own switch moving: turning, or waiting and then not turning (the
// main window could not start it). Another switch turning is not its answer.
test("a pressed label stops saying it is switching when its own switch waits and stops, not when another turns", async context => {
    const current = structuredClone(ready);
    const s = await setup(context, { current });
    await s.rest(s.point("main_page.ocr"));
    s.dock()?.props.onClick();
    await s.settle();
    assert.equal(s.said(), "companion.switching");
    Object.assign(current, { rvc: { on: true, pending: false } });
    await s.callbacks.changed();
    await s.settle();
    assert.equal(s.said(), "companion.switching", "the voice changer turning is not its answer");
    Object.assign(current, { ocr: { on: false, pending: true } });
    await s.callbacks.changed();
    Object.assign(current, { ocr: { on: false, pending: false } });
    await s.callbacks.changed();
    await s.settle();
    assert.equal(s.said(), "companion.off");
});

test("a label whose switch does not answer stops saying it is switching; one whose request fails says so", async context => {
    const s = await setup(context);
    await s.rest(s.point("main_page.ocr"));
    s.dock()?.props.onClick();
    await s.settle();
    assert.equal(s.said(), "companion.switching");
    vi.advanceTimersByTime(4100);
    await s.settle();
    assert.equal(s.said(), "companion.off", "no answer: it says the state it has");
    assert.equal(s.dock()?.props.disabled, false);

    const refused = await setup(context, { refuse: true });
    await refused.rest(refused.point("main_page.ocr"));
    refused.dock()?.props.onClick();
    await refused.settle();
    assert.equal(refused.said(), "companion.failed");
    assert.equal(refused.dock()?.props.disabled, false, "it can be pressed again");
    vi.advanceTimersByTime(3100);
    await refused.settle();
    assert.equal(refused.said(), "companion.off");
});

// #1529: Mic input that is on while Mute is on says on its label that it still recognizes, as the
// main page and the panel do; the other switches say on.
test("Mic input's label says that it still recognizes while Mute is on", async context => {
    const s = await setup(context, { current: { ...ready, turns: 0, mic: { on: true, pending: false, muted: true }, tts: { on: true, pending: false } } });
    await s.rest(s.point("main_page.transcription_send"));
    assert.equal(s.said(), "main_page.mic_input_muted");
    await s.rest(s.point("main_page.tts"));
    assert.equal(s.said(), "companion.on");
});

// #562; #1500: the label says that a press brings ASTAROT forward with the reason, so the main window
// coming up is expected.
test("a switch whose main switch is greyed out is drawn so and says it needs setup; a press still asks, to hear why (#562)", async context => {
    const s = await setup(context, { current: { ...ready, listening: { on: false, pending: false, blocked: true } } });
    assert.equal(s.point("main_page.transcription_receive").props["data-blocked"], true);
    assert.equal(s.point("main_page.rvc").props["data-blocked"], false);
    await s.rest(s.point("main_page.transcription_receive"));
    const dock = s.dock();
    assert.ok(dock);
    assert.deepEqual([dock.props["aria-disabled"], dock.props.disabled], [true, false]);
    assert.equal(findIn(dock, node => node.props?.className === "dockState").props.children, "companion.unavailable_press");
    dock.props.onClick();
    await flush();
    assert.deepEqual(s.calls, [["request", "toggle_listening"]], "the main window says why");
    await s.settle();
    assert.equal(s.said(), "companion.unavailable_press", "it does not wait for a switch that cannot turn");
});

test("a click on the hexagon in the middle opens the control panel, and going back in clears the docked label", async context => {
    const s = await setup(context);
    const core = s.core();
    assert.equal(core.props["aria-label"], "companion.handle");
    core.props.onClick();
    await flush();
    assert.deepEqual(s.calls, [["panel"]]);
    await s.rest(s.point("main_page.ocr"));
    assert.notEqual(s.dock(), null);
    s.state.layout = { out: false, edge: "right", x: 0, y: 0, width: 0, height: 0, leaving: false };
    await s.callbacks.layout();
    await s.settle();
    assert.equal(s.render(), null);
    s.state.layout = { out: true, edge: "bottom", x: 290, y: 290, width: 580, height: 290, leaving: false };
    await s.callbacks.layout();
    await s.settle();
    assert.equal(s.dock(), null);
    // At the bottom edge, turned three points, listening's point faces up into the screen.
    assert.ok(s.shown().includes("main_page.transcription_receive"));
});

test("passing over a triangle on the way does not dock it; only resting there does", async context => {
    const s = await setup(context);
    s.point("main_page.transcription_receive").props.onPointerEnter();
    vi.advanceTimersByTime(100);
    s.point("main_page.transcription_receive").props.onPointerLeave();
    vi.advanceTimersByTime(300);
    await s.settle();
    assert.equal(s.dock(), null);
});

test("resting on the hexagon in the middle docks out the common settings towards the screen", async context => {
    const s = await setup(context);
    await s.rest(s.core());
    assert.equal(s.dock(), null, "no switch's label");
    const menu = s.menu();
    assert.ok(menu);
    assert.equal(menu.props["data-side"], "left", "at the right edge it opens to the left, into the screen");
    assert.equal(menu.props["aria-label"], "companion.common.title");
    const edges: TreeNode[] = [];
    find(menu, node => { if (node.type === "button" && node.props["aria-pressed"] !== undefined) edges.push(node); return false; });
    assert.deepEqual(edges.map(node => node.props["aria-pressed"]), [true, false, false, false], "right is the current edge");
    // The edges' names are the appearance page's, where the edge is chosen too (#355).
    assert.deepEqual(edges.map(node => node.props.children), ["right", "left", "top", "bottom"].map(edge => `config_page.appearance.tray_companion_edge.${edge}`));
    // Pressing the current edge does nothing; another edge asks the main window to save it.
    edges[0].props.onClick();
    edges[3].props.onClick();
    await flush();
    assert.deepEqual(s.calls, [["request", "edge_bottom"]]);
    const items: TreeNode[] = [];
    find(menu, node => { if (node.type === "button" && node.props["aria-pressed"] === undefined) items.push(node); return false; });
    assert.deepEqual(items.map(node => node.props.children), ["companion.open_main", "companion.open_settings", "companion.menu_panel"]);
    items[0].props.onClick();
    items[1].props.onClick();
    items[2].props.onClick();
    await flush();
    assert.deepEqual(s.calls.slice(1), [["request", "open_main"], ["request", "open_settings"], ["panel"]]);
    // Resting on a triangle afterwards trades the settings for that switch's label.
    await s.rest(s.point("main_page.ocr"));
    assert.equal(s.menu(), null);
    assert.notEqual(s.dock(), null);
});

// #1924: the rings take the colour of how much the app uses of the PC, and the common settings
// name the figure with the level in words, read again each time the main window says it changed.
test("the rings take the level of what the app uses, and the common settings name its figure", async context => {
    const sent: { now: CompanionResources | null } = { now: null };
    const s = await setup(context, { reads: { resources: async () => sent.now } });
    const rings = () => {
        const found: TreeNode[] = [];
        find(s.render(), node => { if (node.type === "circle" && node.props.className === "ring") found.push(node); return false; });
        return found.map(node => node.props["data-usage-level"]);
    };
    const figure = () => {
        const card = s.menu();
        const row = card && find(card, node => node.type === "p" && node.props.className === "resources");
        return row ? { level: row.props["data-usage-level"], said: nodesIn(row).flatMap(node => [node.props.children].flat())
            .filter(child => typeof child === "string").join("") } : null;
    };
    // Nothing sent: the rings keep their colour and the card has no row for it.
    assert.deepEqual(rings(), [undefined, undefined]);
    await s.rest(s.core());
    assert.equal(figure(), null);
    sent.now = { value: "VRAM 5.1 GB", level: "over_line" };
    await s.callbacks.resources();
    await s.settle();
    assert.deepEqual(rings(), ["over_line", "over_line"]);
    assert.deepEqual(figure(), { level: "over_line",
        said: "resource_usage.titleVRAM 5.1 GB · resource_usage.level.over_line" });
    // While the first reading is under way there is no figure: no row, and the rings as they were.
    sent.now = { value: "", level: null };
    await s.callbacks.resources();
    await s.settle();
    assert.deepEqual(rings(), [undefined, undefined]);
    assert.equal(figure(), null);
});

// #1924: the main window tells the hexagram only when the figure or the level changes, which can be
// minutes, so a read that fails (the hexagram still starting, say) is tried again a few times.
test("a read of what the app uses that fails is tried again, a few times in a row", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const refused = new Error("the hexagram is not on yet");
    let failures = 2, reads = 0;
    const s = await setup(context, { reads: { resources: async () => {
        reads += 1;
        if (failures > 0) { failures -= 1; throw refused; }
        return { value: "VRAM 5.1 GB", level: "over_line" };
    } } });
    const { RESOURCES_RETRY_MS, RESOURCES_RETRIES } = s.page;
    const rings = () => {
        const found: TreeNode[] = [];
        find(s.render(), node => { if (node.type === "circle" && node.props.className === "ring") found.push(node); return false; });
        return found.map(node => node.props["data-usage-level"]);
    };
    // The first read, as the hexagram opens, fails; so does the next one.
    await s.settle();
    assert.equal(reads, 1);
    assert.deepEqual(rings(), [undefined, undefined]);
    vi.advanceTimersByTime(RESOURCES_RETRY_MS);
    await s.settle();
    assert.equal(reads, 2);
    // The third answers, and nothing more is read.
    vi.advanceTimersByTime(RESOURCES_RETRY_MS);
    await s.settle();
    assert.deepEqual(rings(), ["over_line", "over_line"]);
    vi.advanceTimersByTime(RESOURCES_RETRY_MS * 3);
    await s.settle();
    assert.equal(reads, 3);
    // A read that keeps failing is tried again RESOURCES_RETRIES times, then waits for the next
    // change; what was shown stays.
    failures = Number.POSITIVE_INFINITY;
    await s.callbacks.resources();
    for (let round = 0; round < RESOURCES_RETRIES + 2; round += 1) {
        vi.advanceTimersByTime(RESOURCES_RETRY_MS);
        await s.settle();
    }
    assert.equal(reads, 4 + RESOURCES_RETRIES);
    assert.deepEqual(rings(), ["over_line", "over_line"]);
    assert.ok(warn.mock.calls.every(([words, error]) => words === "Companion hexagram could not read what the app uses" && error === refused));
});

// #1500: it slides back behind its edge before its window hides, as it came out.
test("leaving, it slides back and then tells the app that its window may hide; coming back stops that", async context => {
    const s = await setup(context);
    await s.rest(s.point("main_page.ocr"));
    assert.notEqual(s.dock(), null);
    s.state.layout = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: true };
    await s.callbacks.layout();
    await s.settle();
    assert.equal(s.tree().props["data-leaving"], true, "drawn sliding back");
    assert.equal(s.dock(), null, "a docked label goes at once");
    assert.deepEqual(s.calls, []);
    // Back on the window before it has gone: it stays.
    s.state.layout = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: false };
    await s.callbacks.layout();
    await s.settle();
    vi.advanceTimersByTime(500);
    assert.deepEqual(s.calls, [], "coming back is not going in");
    assert.equal(s.tree().props["data-leaving"], false);
    // Away again: once it has slid back, the app is told.
    s.state.layout = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: true };
    await s.callbacks.layout();
    await s.settle();
    vi.advanceTimersByTime(motion.MOTION_FAST * 1000 - 1);
    assert.deepEqual(s.calls, []);
    vi.advanceTimersByTime(1);
    await flush();
    assert.deepEqual(s.calls, [["retracted"]]);
});

test("with reduced motion it does not slide back: it tells the app at once", async context => {
    vi.stubGlobal("matchMedia", (query: string) => ({ matches: query === "(prefers-reduced-motion: reduce)" }));
    context.onTestFinished(() => { vi.unstubAllGlobals(); });
    const s = await setup(context, { layout: { out: true, edge: "top", x: 290, y: 0, width: 580, height: 290, leaving: true } });
    await s.settle();
    assert.deepEqual(s.calls, [["retracted"]]);
});

test("it slides back in the kit's fast motion, and not at all with reduced motion", () => {
    const css = readFileSync(new URL("./CompanionHandle.css.ts", import.meta.url), "utf8");
    const rules = css.split("export const retract = style(")[1].split("\n});")[0];
    const curve = `cubic-bezier(${motion.EASE.join(", ")})`.replace(/0\./g, ".");
    assert.ok(rules.includes(`transform ${String(motion.MOTION_FAST).replace(/^0/, "")}s ${curve}`), rules);
    assert.match(rules, /\.\.\.quick/);
});

// #1500: on the way from the middle to the open common settings, the triangle that faces the screen
// does not take the dock after the usual rest; a triangle the pointer turns to aside still does.
test("with the common settings open, a pause on the way to them does not take the dock", async context => {
    const s = await setup(context, { layout: { out: true, edge: "top", x: 290, y: 0, width: 580, height: 290, leaving: false } });
    const core = s.core();
    core.props.onPointerEnter({ clientX: 290, clientY: 20 });
    core.props.onPointerMove({ clientX: 290, clientY: 25 });
    vi.advanceTimersByTime(200);
    await s.settle();
    const card = s.menu();
    assert.ok(card);
    setRef(card, { getBoundingClientRect: () => ({ left: 180, top: 81, right: 400, bottom: 277 }) });
    // At the top edge, turned three points, listening faces the screen; the voice changer is beside it.
    s.point("main_page.transcription_receive").props.onPointerEnter({ clientX: 290, clientY: 40 });
    // Longer than the usual rest (AIM_MS, 180 ms).
    vi.advanceTimersByTime(300);
    await s.settle();
    assert.equal(s.dock(), null, "the usual rest is a pause on the way");
    assert.ok(s.menu());
    vi.advanceTimersByTime(400);
    await s.settle();
    assert.notEqual(s.dock(), null, "a long rest is a choice");
    // Turned aside, the usual rest docks it.
    const aside = await setup(context, { layout: { out: true, edge: "top", x: 290, y: 0, width: 580, height: 290, leaving: false } });
    aside.core().props.onPointerEnter({ clientX: 290, clientY: 25 });
    vi.advanceTimersByTime(200);
    await aside.settle();
    const asideCard = aside.menu();
    assert.ok(asideCard);
    setRef(asideCard, { getBoundingClientRect: () => ({ left: 180, top: 81, right: 400, bottom: 277 }) });
    aside.point("main_page.rvc").props.onPointerEnter({ clientX: 325, clientY: 30 });
    vi.advanceTimersByTime(200);
    await aside.settle();
    assert.notEqual(aside.dock(), null);
});

// #1500: a label gets the room the window has; where one line does not fit, it wraps.
test("a docked label is given the room it has inside the window", async context => {
    const s = await setup(context, { layout: { out: true, edge: "top", x: 290, y: 0, width: 580, height: 290, leaving: false } });
    await s.rest(s.point("main_page.rvc"));
    const dock = s.dock();
    assert.ok(dock);
    assert.equal(dock.props["data-side"], "right", "beside the point facing the screen it grows sideways");
    const left = Number.parseFloat(dock.props.style.left), maxWidth = Number.parseFloat(dock.props.style.maxWidth);
    assert.ok(Math.abs(left + maxWidth - (580 - hexagram.WINDOW_PAD)) < 0.01, `${left} + ${maxWidth}`);
    await s.rest(s.core());
    const card = s.menu();
    assert.ok(card);
    assert.equal(card.props.style.maxWidth, "240px");
    assert.ok(Number.parseFloat(card.props.style.maxHeight) <= 290 - Number.parseFloat(card.props.style.top) - hexagram.WINDOW_PAD + 0.01);
});

// #1502, decision 7: unturned, mic input, translation and text to speech face the screen; the
// hexagram comes out turned as the settings keep it, and keeps a turn once the wheel has stopped.
test("unturned, the first three switches show, and a turn is kept once the wheel stops", async context => {
    const s = await setup(context, { current: { ...ready, turns: 0 } });
    assert.deepEqual(s.shown(), ["main_page.transcription_send", "main_page.translation", "main_page.tts"]);
    const kept = await setup(context, { current: { ...ready, turns: 2 } });
    const star = () => findIn(kept.render(), node => node.type === "g" && node.props.className === "star");
    const turned = () => Number(star().props.style.transform.match(/rotate\((-?[\d.]+)deg\)/)?.[1]);
    assert.equal(turned(), hexagram.baseRotation("right") + 2 * hexagram.TURN);
    // Three turns of the wheel in a row are kept once, where they stopped.
    for (const delta of [100, 100, -100]) {
        kept.tree().props.onWheel({ deltaY: delta });
        vi.advanceTimersByTime(200);
        await kept.settle();
    }
    assert.deepEqual(kept.calls, []);
    vi.advanceTimersByTime(500);
    await flush();
    assert.deepEqual(kept.calls, [["request", "turn_3"]]);
    assert.equal(turned(), hexagram.baseRotation("right") + 3 * hexagram.TURN);
});

// #1502, decisions 7 and 8: the two ends of the ring turn the hexagram a point towards the switches
// turned away on their side, and carry a Lilac dot while one of them is on.
test("an end of the ring turns the hexagram and shows when a switch turned away on its side is on", async context => {
    // Unturned at the right edge, the voice changer is turned away just past the + end, listening
    // opposite and chat reading past the - end; mic input (on) shows.
    const s = await setup(context, { current: { ...ready, turns: 0, rvc: { on: true, pending: false }, listening: off, ocr: off } });
    const end = (side: number) => findIn(s.render(), node => node.type === "g" && node.props["data-turn-end"] === side);
    const button = (side: number) => findIn(end(side), node => node.type === "circle" && node.props.role === "button");
    assert.equal(end(1).props["data-lit"], true, "the voice changer is on, past the + end");
    assert.equal(end(-1).props["data-lit"], false);
    assert.equal(button(1).props["aria-label"], "companion.turn_to_on");
    assert.equal(button(-1).props["aria-label"], "companion.turn_to");
    assert.equal(s.tree().props.children[0].props["aria-label"], "companion.hidden_on", "the hexagram's name says it too");
    // Pressed, the + end brings the voice changer into view.
    button(1).props.onClick();
    await s.settle();
    assert.ok(s.shown().includes("main_page.rvc"));
    assert.equal(end(1).props["data-lit"], false, "nothing on is turned away any more");
    vi.advanceTimersByTime(500);
    await flush();
    assert.deepEqual(s.calls, [["request", "turn_5"]]);
});

// #1502, decision 8: the middle carries a mark that brightens while the pointer is on it.
test("the middle carries a quiet mark that brightens under the pointer", async context => {
    const s = await setup(context);
    const glyph = () => findIn(s.render(), node => node.type === "g" && node.props.className === "glyph");
    assert.equal(glyph().props["aria-label"], undefined, "unnamed: the hexagon carries the name");
    assert.equal(glyph().props["data-lit"], false);
    s.core().props.onPointerEnter();
    await s.settle();
    assert.equal(glyph().props["data-lit"], true);
    s.core().props.onPointerLeave();
    await s.settle();
    assert.equal(glyph().props["data-lit"], false);
});

test("the hexagram speaks the main window's language", async context => {
    const s = await setup(context, { current: { ...ready, language: "en" } });
    assert.deepEqual(s.languages, ["en"]);
    assert.equal(s.point("main_page.transcription_send").props["data-on"], true, "and shows the state it read");
});

// #1337: a read of the state waits while the language changes; a newer read that answers in the
// meantime has the last word.
test("a state that comes while the language changes is dropped once a newer one has come", async context => {
    const language = deferred<void>();
    let holding = false;
    const current = structuredClone(ready);
    const s = await setup(context, { current, reads: { changeLanguage: () => holding ? language.promise : Promise.resolve() } });
    holding = true;
    // The main window turns chat reading on in English, then off again back in Japanese.
    Object.assign(current, { language: "en", ocr: { on: true, pending: false } });
    const older = s.callbacks.changed();
    await flush();
    assert.deepEqual(s.languages, ["en"], "the older state waits for its language");
    Object.assign(current, { language: "ja", ocr: { on: false, pending: false } });
    await s.callbacks.changed();
    language.resolve();
    await older;
    await s.settle();
    assert.equal(s.point("main_page.ocr").props["data-on"], false);
    assert.equal(s.point("main_page.ocr").props["data-flash"], undefined, "nothing flashed on and off");
});

test("a read of the state or of the place that fails only warns; the hexagram keeps what it shows", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const refused = new Error("the main window is gone");
    let failing = false;
    const s = await setup(context, { reads: {
        status: () => failing ? Promise.reject(refused) : Promise.resolve(structuredClone(ready)),
        layout: () => failing ? Promise.reject(refused) : Promise.resolve({ out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: false }),
    } });
    failing = true;
    await s.callbacks.changed();
    await s.callbacks.layout();
    await s.settle();
    assert.deepEqual(warn.mock.calls, [["Companion hexagram could not read the state", refused], ["Companion hexagram could not read its place", refused]]);
    assert.ok(s.render(), "still out");
    assert.equal(s.point("main_page.transcription_send").props["data-on"], true);
});

// #1645 ★2: a hexagram the shell gives no listeners never reads what they follow. It says so in the
// console for each, and stays hidden, as it is before its first reads.
test("listeners the shell does not set up are each warned about; the hexagram reads nothing and stays hidden", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const changed = new Error("the shell refused the state's subscription"), layout = new Error("the shell refused the place's subscription");
    let reads = 0;
    const counted = <T>(value: T) => async () => { reads++; return value; };
    const s = await setup(context, { listen: { changed, layout }, reads: { status: counted(structuredClone(ready)),
        layout: counted({ out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: false }) } });
    await s.settle();
    assert.deepEqual(warn.mock.calls, [["Companion hexagram could not listen for changes to the state", changed],
        ["Companion hexagram could not listen for changes to its place", layout]]);
    assert.equal(reads, 0, "neither the state nor the place is read");
    assert.equal(s.render(), null);
});

test("a label pressed again after it failed says it is switching; each failure says so for its own time", async context => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    let refusing = true;
    const s = await setup(context, { reads: { request: async () => { if (refusing) throw new Error("the main window is gone"); } } });
    await s.rest(s.point("main_page.ocr"));
    s.dock()?.props.onClick();
    await s.settle();
    assert.equal(s.said(), "companion.failed");
    // A second press a second later fails too: its own three seconds start.
    vi.advanceTimersByTime(1000);
    s.dock()?.props.onClick();
    await s.settle();
    assert.equal(s.said(), "companion.failed");
    vi.advanceTimersByTime(2000);
    await s.settle();
    assert.equal(s.said(), "companion.failed", "the first failure's time does not end the second's");
    vi.advanceTimersByTime(1000);
    await s.settle();
    assert.equal(s.said(), "companion.off");
    // Pressed again once the main window is back: it says it is switching, not that it failed.
    vi.advanceTimersByTime(1000);
    s.dock()?.props.onClick();
    await s.settle();
    assert.equal(s.said(), "companion.failed");
    refusing = false;
    s.dock()?.props.onClick();
    assert.equal(s.said(), "companion.switching");
});

test("a later press keeps saying it is switching when an earlier press's wait runs out", async context => {
    const current = structuredClone(ready);
    const s = await setup(context, { current });
    await s.rest(s.point("main_page.ocr"));
    s.dock()?.props.onClick();
    await s.settle();
    // The main window turns it on a second later, and the label is pressed again to turn it off.
    vi.advanceTimersByTime(1000);
    Object.assign(current, { ocr: { on: true, pending: false } });
    await s.callbacks.changed();
    await s.settle();
    assert.equal(s.said(), "companion.on");
    s.dock()?.props.onClick();
    await s.settle();
    assert.equal(s.said(), "companion.switching");
    vi.advanceTimersByTime(3000);
    await s.settle();
    assert.equal(s.said(), "companion.switching", "the first press's four seconds are up, not the second's");
    vi.advanceTimersByTime(1000);
    await s.settle();
    assert.equal(s.said(), "companion.on", "no answer to the second: it says the state it has");
});

test("a request that fails for one switch leaves another switch's press waiting", async context => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const ocr = deferred<void>();
    const s = await setup(context, { reads: { request: action => action === "toggle_ocr" ? ocr.promise : Promise.resolve() } });
    await s.rest(s.point("main_page.ocr"));
    s.dock()?.props.onClick();
    await s.rest(s.point("main_page.transcription_receive"));
    s.dock()?.props.onClick();
    await s.settle();
    assert.equal(s.said(), "companion.switching");
    ocr.reject(new Error("the main window is gone"));
    await s.settle();
    assert.equal(s.said(), "companion.switching", "listening still waits for its answer");
    await s.rest(s.point("main_page.ocr"));
    assert.equal(s.said(), "companion.failed");
});

test("a command the main window does not take is only warned about: the hint, the turn, the card's items, going in", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const s = await setup(context, { current: { ...ready, hinted: false }, refuse: true });
    s.tree().props.onWheel({ deltaY: 100 });
    await s.settle();
    vi.advanceTimersByTime(500);
    await flush();
    await s.rest(s.core());
    const card = s.menu();
    assert.ok(card);
    const items = nodesIn(card).filter(node => node.type === "button" && node.props.className === "menuItem");
    for (const item of items) item.props.onClick();
    s.core().props.onClick();
    s.state.layout = { out: true, edge: "right", x: 330, y: 120, width: 360, height: 240, leaving: true };
    await s.callbacks.layout();
    await s.settle();
    vi.advanceTimersByTime(motion.MOTION_FAST * 1000);
    await flush();
    assert.deepEqual(s.calls.map(call => call.join(" ")), ["request wheel_hint_seen", "request turn_4", "request open_main", "request open_settings",
        "panel", "panel", "retracted"]);
    assert.deepEqual(warn.mock.calls.map(([words]) => words), ["Companion hint could not be kept", "Companion turns could not be kept",
        "Companion request failed", "Companion request failed", "Companion panel could not be opened", "Companion panel could not be opened",
        "Companion hexagram could not go in"]);
});

test("an edge it does not know is taken as the right one", async context => {
    const s = await setup(context, { layout: { out: true, edge: "middle", x: 330, y: 120, width: 360, height: 240, leaving: false } });
    assert.equal(s.tree().props["data-edge"], "right");
    assert.deepEqual(s.shown(), ["main_page.rvc", "main_page.transcription_receive", "main_page.ocr"]);
});

test("a wheel turned sideways does not turn it", async context => {
    const s = await setup(context);
    const before = s.shown();
    s.tree().props.onWheel({ deltaY: 0 });
    await s.settle();
    vi.advanceTimersByTime(1000);
    await flush();
    assert.deepEqual([s.shown(), s.calls], [before, []]);
});

test("before the app says the window's size, a docked label and the card take what room they need", async context => {
    const s = await setup(context, { layout: { out: true, edge: "right", x: 330, y: 120, width: 0, height: 0, leaving: false } });
    await s.rest(s.point("main_page.ocr"));
    const label = s.dock();
    assert.ok(label);
    assert.equal(label.props.style.maxWidth, undefined);
    await s.rest(s.core());
    const card = s.menu();
    assert.ok(card);
    assert.deepEqual([card.props.style.maxWidth, card.props.style.maxHeight], [undefined, undefined]);
});
