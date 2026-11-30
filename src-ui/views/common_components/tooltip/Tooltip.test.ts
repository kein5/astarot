import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { createElement } from "react";
import type { ReactNode } from "react";
import type { TestContext } from "vitest";
import { hooks, loadModule, find, eventTarget, setRef, stubGlobals } from "../../../logics/test/hookHarness.ts";
import * as placement from "./tooltipPlacement.ts";
import * as rootRem from "../../../logics/common/rootRem.ts";
import type { TooltipProps } from "./Tooltip.tsx";
import { styleOf } from "../../../logics/test/styleSource.ts";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
// The bubble's look, shared by the styles that draw a tooltip: the tooltipContent object of mixins.ts.
const mixins = read("../../common_css/mixins.ts");


// docs/design/components/shadcn-alignment.md, item 10: shadcn/ui's TooltipContent (rounded-md,
// px-3 py-1.5, text-xs) is the app's one tooltip look.
test("the tooltip look is shadcn/ui's TooltipContent, read by DESIGN.md's rules", () => {
    const look = mixins.slice(mixins.indexOf("export const tooltipContent"));
    assert.match(look, /padding: "\.6rem 1\.2rem",/);
    assert.match(look, /borderRadius: "var\(--vox_radius, \.8rem\)",/);
    assert.match(look, /fontSize: "1\.2rem",/);
    // As wide as its words up to a reading measure, keeping the text's line breaks.
    assert.match(look, /width: "max-content",\s*maxWidth: "min\(36rem, 90cqi\)",/);
    assert.match(look, /whiteSpace: "pre-line",/);
    // The colours are unchanged until D-22 (whether they are inverted) is decided.
    assert.match(look, /backgroundColor: "var\(--dark_700_color\)",\s*color: "var\(--dark_basic_text_color\)",/);
});

test("the common tooltip and the settings' Hint draw the same bubble, and only it", () => {
    // The common tooltip and the settings' Hint, in vanilla-extract: each bubble spreads the same
    // look and writes none over it.
    for (const [name, source, style] of [
        ["common_components/tooltip", read("./Tooltip.css.ts"), "tooltipBox"],
        ["the settings' Hint", read("../../app/config_page/setting_section/setting_box/_components/hint/Hint.css.ts"), "tip"],
    ]) {
        const box = styleOf(source, style);
        assert.match(box, /\.\.\.tooltipContent,/, name);
        assert.doesNotMatch(box, /\b(padding|borderRadius|backgroundColor|fontSize|fontWeight|lineHeight|whiteSpace)\s*:/, name);
    }
    // The resend button's words take the bubble's size and colour, not their own.
    const resend = "../../app/main_page/main_section/message_container/log_box/message_container/message_sub_menu_container/";
    assert.doesNotMatch(read(resend + "MessageSubMenuContainer.css.ts"), /tooltip_title/);
});

// The tooltip drawn without a page: its bubble stays in the tree where the test can read it.
// wrapper: the element the page puts in its wrapper's ref (the control is its first element).
// A portal is drawn as an element named "portal" that keeps where it draws.
async function tooltip(props: TooltipProps, wrapper?: object) {
    const runtime = hooks();
    const { Tooltip } = await loadModule<typeof import("./Tooltip.tsx")>(new URL("./Tooltip.tsx", import.meta.url), runtime, {
        "react-dom": { createPortal: (node: ReactNode, target: unknown) => createElement("portal", { target }, node) }, "./tooltipPlacement.ts": placement,
        "../../../logics/common/rootRem.ts": rootRem,
    });
    const draw = () => runtime.render(Tooltip, props, tree => { if (wrapper) setRef(tree, wrapper); });
    const content = () => find(draw(), node => node.props?.["data-slot"] === "tooltip-content");
    return { runtime, draw, content };
}

test("the tooltip's parts carry shadcn/ui's data-slot", async () => {
    const { runtime, draw, content } = await tooltip({ title: "words", children: "button" });
    const trigger = draw();
    assert.equal(trigger.props["data-slot"], "tooltip-trigger");
    assert.equal(content(), null, "closed at first");
    trigger.props.onMouseEnter();
    const bubble = content();
    assert.ok(bubble);
    assert.equal(bubble.props.children, "words");
    runtime.unmount();
    // The settings' Hint: its bubble is the content.
    assert.match(read("../../app/config_page/setting_section/setting_box/_components/hint/Hint.tsx"), /role="tooltip" aria-hidden="true" data-slot="tooltip-content"/);
});

test("the tooltip opens on the pointer and on keyboard focus, and a press or an acting key puts it away", async () => {
    const { draw, content } = await tooltip({ title: "words", children: "button" });
    // Keyboard focus opens it; losing the focus closes it.
    draw().props.onFocus({ target: {} });
    const bubble = content();
    assert.ok(bubble);
    // The bubble is a picture of words the control carries already: it is never read by itself.
    assert.equal(bubble.props.role, "tooltip");
    assert.equal(bubble.props["aria-hidden"], "true");
    draw().props.onBlur();
    assert.equal(content(), null);
    // The pointer opens it; a press closes it, so it does not cover what the control opens.
    draw().props.onMouseEnter();
    assert.ok(content());
    draw().props.onPointerDown();
    assert.equal(content(), null);
    // Escape, Enter and Space close it for the keyboard; other keys leave it.
    for (const [key, stays] of [["Tab", true], ["Escape", false], ["Enter", false], [" ", false]] satisfies [string, boolean][]) {
        draw().props.onFocus({ target: {} });
        draw().props.onKeyDown({ key });
        assert.equal(content() !== null, stays, key);
        draw().props.onBlur();
    }
});

test("without words the tooltip draws its control alone; a bare wrapper makes no box", async () => {
    const none = await tooltip({ title: undefined, children: "button" });
    assert.equal(none.draw().props["data-slot"], undefined, "no trigger, no handlers");
    assert.equal(none.draw().props.children, "button");
    const bare = await tooltip({ title: "words", children: "button", bare: true });
    assert.match(bare.draw().props.className, /\bbare\b/);
    assert.match(styleOf(read("./Tooltip.css.ts"), "bare"), /display: "contents",/);
    // The bubble is placed in the window, so nothing that scrolls or clips its control cuts it.
    assert.match(styleOf(read("./Tooltip.css.ts"), "tooltipBox"), /position: "fixed",/);
});

// #1534: the kit's select ends a long value with an ellipsis, so the words are in its box all the
// same; it says itself whether they are cut, and keeps its wrapper while it has no words.
test("a control that says whether its words are in sight decides when the bubble opens", async () => {
    let cut = false;
    const asked: unknown[] = [];
    const select = { name: "the select" };
    const props: TooltipProps = { title: "Headset Stereo Microphones", children: "select", bare: true, inSight: control => { asked.push(control); return !cut; } };
    const runtime = hooks();
    const { Tooltip } = await loadModule<typeof import("./Tooltip.tsx")>(new URL("./Tooltip.tsx", import.meta.url), runtime, {
        "react-dom": { createPortal: (node: unknown) => node }, "./tooltipPlacement.ts": placement,
        "../../../logics/common/rootRem.ts": rootRem,
    });
    const draw = (own = props) => runtime.render(Tooltip, own, tree => setRef(tree, { firstElementChild: select }));
    const content = () => find(draw(), node => node.props?.["data-slot"] === "tooltip-content");
    // The value fits: the pointer and the keyboard open nothing, and the control was asked.
    draw().props.onMouseEnter();
    draw().props.onFocus({ target: {} });
    assert.equal(content(), null);
    assert.deepEqual(asked, [select, select]);
    // The value is cut: the bubble shows the whole of it.
    cut = true;
    draw().props.onMouseEnter();
    assert.equal(content()?.props.children, "Headset Stereo Microphones");
    draw().props.onMouseLeave();
    // No words yet (the list has not arrived): the wrapper stays, so the select is not drawn anew
    // when the words come, and nothing opens.
    const empty = draw({ ...props, title: "" });
    assert.equal(empty.props["data-slot"], "tooltip-trigger");
    empty.props.onMouseEnter();
    assert.equal(find(draw({ ...props, title: "" }), node => node.props?.["data-slot"] === "tooltip-content"), null);
});

const box = (left: number, top: number, width: number, height: number) => ({ left, top, width, height });
const window1200 = { width: 1200, height: 800 };

test("the bubble opens on the wanted side, moves to another when it does not fit, and stays in the window", () => {
    const bubble = { width: 200, height: 40 };
    // Above a control in the middle: centred on it, a gap away.
    assert.deepEqual(placement.placeTooltip(box(500, 300, 100, 30), bubble, window1200, "top", 8, 8), { side: "top", left: 450, top: 252 });
    // A control in the top bar has no room above: the bubble goes below.
    assert.deepEqual(placement.placeTooltip(box(500, 10, 100, 30), bubble, window1200, "top", 8, 8), { side: "bottom", left: 450, top: 48 });
    // Beside a switch of the rail, level with its middle.
    assert.deepEqual(placement.placeTooltip(box(10, 100, 220, 40), bubble, window1200, "right", 8, 8), { side: "right", left: 238, top: 100 });
    // The window's corner (the close button): below, and held inside the right edge.
    assert.deepEqual(placement.placeTooltip(box(1160, 0, 40, 30), bubble, window1200, "bottom", 8, 8), { side: "bottom", left: 992, top: 38 });
    // No room beside a control that spans the window: the bubble goes below it.
    assert.equal(placement.placeTooltip(box(0, 100, 1200, 40), bubble, window1200, "right", 8, 8).side, "bottom");
    // A bubble wider than the window keeps its left edge in sight.
    assert.equal(placement.placeTooltip(box(100, 300, 50, 30), { width: 400, height: 40 }, { width: 300, height: 800 }, "top", 8, 8).left, 8);
    // At the window's right edge, beside a control: on its left, level with it.
    assert.deepEqual(placement.placeTooltip(box(1000, 300, 100, 30), bubble, window1200, "left", 8, 8), { side: "left", left: 792, top: 295 });
    assert.deepEqual(placement.placeTooltip(box(1000, 300, 100, 30), bubble, window1200, "right", 8, 8), { side: "left", left: 792, top: 295 });
    // A window too small for the bubble on any side: it stays on the side asked for, held inside the top edge.
    assert.deepEqual(placement.placeTooltip(box(10, 10, 30, 20), bubble, { width: 100, height: 60 }, "right", 8, 8), { side: "right", left: 48, top: 8 });
});

// A control as the words are looked for in it: elements with a text, a size and a parent.
interface Part { text?: string; size?: [number, number]; parts?: Part[] }
function control(part: Part, parent: placement.WordsHolder | null = null): placement.WordsHolder {
    const [width, height] = part.size ?? [80, 20];
    const children: placement.WordsHolder[] = [];
    const node: placement.WordsHolder = {
        get textContent() { return part.text ?? children.map(child => child.textContent).join(""); },
        get childElementCount() { return children.length; },
        parentElement: parent,
        getBoundingClientRect: () => ({ width, height }),
        querySelectorAll: () => children.flatMap(child => [child, ...child.querySelectorAll("*")]),
    };
    children.push(...(part.parts ?? []).map(child => control(child, node)));
    return node;
}

test("a tooltip does not repeat words its control shows, and comes back where they are hidden", () => {
    // The quick settings button in a wide bar: its label is on screen.
    const wide = control({ parts: [{ parts: [{ text: "Quick settings" }, { text: "All off" }] }] });
    assert.equal(placement.wordsInSight(wide, "Quick settings"), true);
    assert.equal(placement.wordsInSight(wide, "Quick  settings "), true, "spaces do not make other words");
    assert.equal(placement.wordsInSight(wide, "Show where your voice goes"), false, "other words are a tooltip");
    // A narrow bar clips the label's holder to a dot for screen readers: the tooltip is back.
    const narrow = control({ parts: [{ size: [1, 1], parts: [{ text: "Quick settings" }, { text: "All off" }] }] });
    assert.equal(placement.wordsInSight(narrow, "Quick settings"), false);
    // An icon-only control and an empty tooltip have nothing to repeat.
    assert.equal(placement.wordsInSight(control({ parts: [{ size: [20, 20] }] }), "Open settings"), false);
    assert.equal(placement.wordsInSight(wide, ""), false);
    // The control's own text counts when it holds no elements.
    assert.equal(placement.wordsInSight(control({ text: "Close" }), "Close"), true);
});

// The browser's elements, as the tooltip asks them whether the focus came from the keyboard.
const browser = (context: TestContext, body: unknown = undefined) => {
    class FakeElement {
        keyboard: boolean;
        constructor(keyboard: boolean) { this.keyboard = keyboard; }
        matches(selector: string) { return selector === ":focus-visible" && this.keyboard; }
    }
    stubGlobals(context, { Element: FakeElement, document: { body } });
    return { focusFrom: (keyboard: boolean) => ({ target: new FakeElement(keyboard) }) };
};

test("the focus a press leaves on the control opens no bubble; the keyboard's does", async context => {
    const page = browser(context);
    const { draw, content } = await tooltip({ title: "words", children: "button" });
    draw().props.onFocus(page.focusFrom(false));
    assert.equal(content(), null, "a pressed button does not keep its tooltip over what it opened");
    draw().props.onFocus(page.focusFrom(true));
    assert.ok(content());
});

test("the pointer leaving the control puts the bubble away", async () => {
    const { draw, content } = await tooltip({ title: "words", children: "button" });
    draw().props.onMouseEnter();
    assert.ok(content());
    draw().props.onMouseLeave();
    assert.equal(content(), null);
});

test("a tooltip whose words the control already shows opens on neither the pointer nor the keyboard", async context => {
    const page = browser(context);
    // The quick settings button in a wide bar: its label is on screen.
    const wide = { firstElementChild: control({ parts: [{ text: "Quick settings" }, { text: "All off" }] }) };
    const same = await tooltip({ title: "Quick settings", children: "button" }, wide);
    same.draw().props.onMouseEnter();
    same.draw().props.onFocus(page.focusFrom(true));
    assert.equal(same.content(), null);
    // Words the control does not show open as before.
    const other = await tooltip({ title: "Turn things on and off", children: "button" }, wide);
    other.draw().props.onMouseEnter();
    assert.ok(other.content());
});

test("on a page the bubble is drawn at the end of the body, where nothing around the control clips it", async context => {
    const body = { name: "body" };
    browser(context, body);
    const { draw } = await tooltip({ title: "words", children: "button" });
    draw().props.onMouseEnter();
    const portal = find(draw(), node => node.type === "portal");
    assert.ok(portal);
    assert.equal(portal.props.target, body);
    assert.equal(find(portal, node => node.props?.["data-slot"] === "tooltip-content")?.props.children, "words");
});

// The tooltip on a page: an icon button (no words of its own) at `own`, in a row at `row`, in a
// window of 1200 by 800 whose text is `rem` px; its bubble measures 200 by 40.
async function measured(context: TestContext, props: TooltipProps, { rem = "10px", own = box(500, 300, 100, 30), row = box(10, 90, 220, 60) } = {}) {
    const runtime = hooks(), window = { ...eventTarget(), innerWidth: 1200, innerHeight: 800 }, asked: string[] = [];
    stubGlobals(context, { window, document: { documentElement: {} }, getComputedStyle: () => ({ fontSize: rem }) });
    const { Tooltip } = await loadModule<typeof import("./Tooltip.tsx")>(new URL("./Tooltip.tsx", import.meta.url), runtime, {
        "react-dom": { createPortal: (node: unknown) => node }, "./tooltipPlacement.ts": placement,
        "../../../logics/common/rootRem.ts": rootRem,
    });
    const button = { textContent: "", childElementCount: 0, parentElement: null, querySelectorAll: () => [],
        getBoundingClientRect: () => own, closest: (selector: string) => { asked.push(selector); return { getBoundingClientRect: () => row }; } };
    const wrapper = { firstElementChild: button }, bubble = { getBoundingClientRect: () => ({ width: 200, height: 40 }) };
    const content = (tree: unknown) => find(tree, node => node.props?.["data-slot"] === "tooltip-content");
    const draw = () => runtime.render(Tooltip, props, tree => {
        setRef(tree, wrapper);
        const shown = content(tree);
        if (shown) setRef(shown, bubble);
    });
    // Unmounted by each test while the window it listens on is still the fake one.
    return { draw, window, asked, content: () => content(draw()), unmount: () => runtime.unmount() };
}

test("an open bubble is placed from its control's box, hidden until then, and closes when anything scrolls or the window is resized", async context => {
    const s = await measured(context, { title: "Open settings", children: "button" });
    s.draw().props.onMouseEnter();
    // Drawn once to be measured, out of sight, then placed above the control a gap away.
    assert.deepEqual(s.content()?.props.style, { left: 0, top: 0, visibility: "hidden" });
    assert.deepEqual(s.content()?.props.style, { left: 450, top: 252 });
    assert.deepEqual(s.window.added.map(([type]) => type), ["scroll", "resize"]);
    for (const event of ["scroll", "resize"]) {
        s.draw().props.onMouseEnter();
        assert.ok(s.content());
        // The bubble does not follow a control that moves.
        s.window.dispatch(event);
        assert.equal(s.content(), null, event);
    }
    assert.deepEqual(s.window.removed.map(([type]) => type), ["scroll", "resize", "scroll", "resize"]);
    assert.deepEqual(s.asked, [], "no row is looked for without beside");
    s.unmount();
});

test("the gap to the control follows the text size, and the resend button's margin brings the bubble closer", async context => {
    const larger = await measured(context, { title: "Open settings", children: "button" }, { rem: "16px" });
    larger.draw().props.onMouseEnter();
    larger.draw();
    assert.deepEqual(larger.content()?.props.style, { left: 450, top: 247.2 });
    larger.unmount();
    for (const [sx, top] of [[{ marginBottom: "0.2em" }, 257.6], [{ marginTop: "1em" }, 252]] as const) {
        const s = await measured(context, { title: "Press and hold to send", children: "button", slotProps: { popper: { sx } } });
        s.draw().props.onMouseEnter();
        s.draw();
        assert.deepEqual(s.content()?.props.style, { left: 450, top }, JSON.stringify(sx));
        s.unmount();
    }
});

test("beside a row, the bubble opens beside the row, level with its control", async context => {
    const s = await measured(context, { title: "Open the translator list", children: "button", placement: "right", beside: ".switch_row" },
        { own: box(20, 100, 30, 40) });
    s.draw().props.onFocus({ target: {} });
    s.draw();
    // Right of the row (10 + 220 + the gap), level with the control's middle.
    assert.deepEqual(s.content()?.props.style, { left: 238, top: 100 });
    assert.deepEqual(s.asked, [".switch_row"]);
    s.unmount();
    assert.deepEqual(s.window.removed.map(([type]) => type), ["scroll", "resize"]);
});
