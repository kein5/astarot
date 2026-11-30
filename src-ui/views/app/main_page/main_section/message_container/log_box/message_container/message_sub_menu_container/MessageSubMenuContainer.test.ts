import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, find, findIn, eventTarget, setRef, stubGlobals, draw } from "../../../../../../../../logics/test/hookHarness.ts";
import { readLocale, textAt } from "../../../../../../../../logics/test/locales.ts";

const setup = async (context: TestContext) => {
    const runtime = hooks(), window = eventTarget(), timers = new Map<number, () => void>(), sent: string[] = [], edited: string[] = [], hovered: boolean[] = [];
    let timerId = 0;
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window, setTimeout: (fn: () => void, delay: number) => {
        assert.equal(delay, 500);
        timers.set(++timerId, fn);
        return timerId;
    }, clearTimeout: (id: number) => timers.delete(id) });
    const { MessageSubMenuContainer } = await loadModule<typeof import("./MessageSubMenuContainer.tsx")>(new URL("./MessageSubMenuContainer.tsx", import.meta.url), runtime, {
        "@common_components": { Tooltip: () => null },
    });
    const props = { is_shown: true, resendFunction: () => sent.push("resend"), editFunction: () => edited.push("edit"),
        setIsHovered: (value: boolean) => hovered.push(value) };
    const render = () => {
        const button = find(runtime.render(MessageSubMenuContainer, props), node => node.type === "button");
        assert.ok(button);
        return button;
    };
    const captured = new Set<number>(), target = { setPointerCapture: (id: number) => captured.add(id),
        hasPointerCapture: (id: number) => captured.has(id), releasePointerCapture: (id: number) => captured.delete(id),
        getBoundingClientRect: () => ({ left: 0, right: 100, top: 0, bottom: 50 }) };
    const down = (button = 0, isPrimary = true) => {
        const control = render();
        (control.props.onPointerDown ?? control.props.onMouseDown)({ button, isPrimary, pointerId: 1, currentTarget: target });
    };
    return { runtime, window, timers, sent, edited, hovered, render, down, captured };
};

test("resend accepts only a primary pointer hold; a click still edits", async context => {
    const s = await setup(context);
    for (const [button, primary] of [[1, true], [2, true], [0, false]] as const) {
        s.down(button, primary);
        for (const fn of [...s.timers.values()]) fn();
        assert.deepEqual(s.sent, []);
        assert.equal(s.timers.size, 0);
    }
    s.render().props.onClick();
    assert.deepEqual(s.edited, ["edit"]);
    s.down();
    const complete = [...s.timers.values()][0];
    complete();
    complete();
    assert.deepEqual(s.sent, ["resend"]);
    assert.deepEqual(s.hovered, [false]);
    assert.equal(s.timers.size, 0);
    assert.equal(s.captured.size, 0);
});

test("the click that ends a completed resend hold does not also edit (replace the draft)", async context => {
    const s = await setup(context);
    s.down();
    [...s.timers.values()][0]();
    assert.deepEqual(s.sent, ["resend"]);
    s.render().props.onPointerUp({ pointerId: 1 });
    s.render().props.onClick({ detail: 1 });
    assert.deepEqual(s.edited, []);
    // Only that one click is absorbed: a later short press or a keyboard click edits.
    s.render().props.onClick({ detail: 0 });
    assert.deepEqual(s.edited, ["edit"]);
    s.down();
    [...s.timers.values()][0]();
    s.down();
    s.render().props.onPointerUp({ pointerId: 1 });
    s.render().props.onClick({ detail: 1 });
    assert.deepEqual(s.sent, ["resend", "resend"]);
    assert.deepEqual(s.edited, ["edit", "edit"]);
});

// The mouse events a pointer event stood in for before.
const OLD_NAMES: Record<string, string> = { onPointerUp: "onMouseUp", onPointerLeave: "onMouseLeave" };

for (const cancel of ["onPointerUp", "onPointerLeave", "onPointerCancel", "onLostPointerCapture", "onBlur", "window blur", "unmount"])
    test(`resend ${cancel} invalidates the hold, including a queued timer callback`, async context => {
        const s = await setup(context);
        s.down();
        const stale = [...s.timers.values()][0];
        if (cancel === "unmount") s.runtime.unmount();
        else if (cancel === "window blur") s.window.dispatch("blur");
        else {
            const oldName = OLD_NAMES[cancel];
            const props = s.render().props;
            (props[cancel] ?? props[oldName])?.({ pointerId: 1 });
        }
        assert.equal(s.timers.size, 0);
        stale();
        assert.deepEqual(s.sent, []);
        assert.equal(s.captured.size, 0);
        if (cancel !== "unmount") {
            s.down();
            const current = [...s.timers.values()][0];
            stale();
            assert.deepEqual(s.sent, []);
            current();
            assert.deepEqual(s.sent, ["resend"]);
        }
        s.runtime.unmount();
        assert.deepEqual(s.window.removed, s.window.added);
    });

const key = (name: string, extra: { repeat?: boolean } = {}) => ({ key: name, repeat: false, prevented: false, preventDefault() { this.prevented = true; }, ...extra });

for (const name of ["Enter", " "]) test(`holding ${name === " " ? "Space" : name} resends and a short press edits`, async context => {
    const s = await setup(context);
    // Held: the timer completes before the key comes up.
    const down = key(name);
    s.render().props.onKeyDown(down);
    assert.equal(down.prevented, true, "the browser does not click on its own");
    s.render().props.onKeyDown(key(name, { repeat: true }));
    assert.equal(s.timers.size, 1, "key repeat does not start another hold");
    [...s.timers.values()][0]();
    s.render().props.onKeyUp(key(name));
    s.render().props.onClick({ detail: 0 });
    assert.deepEqual(s.sent, ["resend"]);
    assert.deepEqual(s.edited, []);
    // Short: up before the timer.
    s.render().props.onKeyDown(key(name));
    const stale = [...s.timers.values()][0];
    s.render().props.onKeyUp(key(name));
    assert.equal(s.timers.size, 0);
    stale();
    s.render().props.onClick({ detail: 0 });
    assert.deepEqual(s.sent, ["resend"]);
    assert.deepEqual(s.edited, ["edit"]);
});

test("other keys neither hold nor edit", async context => {
    const s = await setup(context);
    const tab = key("Tab");
    s.render().props.onKeyDown(tab);
    s.render().props.onKeyUp(key("Tab"));
    assert.equal(tab.prevented, false);
    assert.equal(s.timers.size, 0);
    assert.deepEqual(s.edited, []);
});

test("duplicate pointerdown cannot orphan the first hold timer", async context => {
    const s = await setup(context);
    s.down();
    const first = [...s.timers.values()][0];
    s.down();
    assert.equal(s.timers.size, 1);
    s.runtime.unmount();
    first();
    assert.deepEqual(s.sent, []);
});

test("moving a captured pointer outside the resend button cancels the hold", async context => {
    const s = await setup(context);
    s.down();
    const stale = [...s.timers.values()][0];
    s.render().props.onPointerMove({ pointerId: 1, clientX: 50, clientY: 25 });
    assert.equal(s.timers.size, 1);
    s.render().props.onPointerMove({ pointerId: 1, clientX: 101, clientY: 25 });
    assert.equal(s.timers.size, 0);
    stale();
    assert.deepEqual(s.sent, []);
});

test("the bar under the button fills while a press is held and empties when it is let go", async context => {
    const s = await setup(context);
    const bar = { style: { transition: "", width: "" } };
    const control = s.render();
    setRef(findIn(control, node => node.props?.className === "hold_progress_bar"), bar);
    s.down();
    assert.deepEqual(bar.style, { transition: "width 500ms linear", width: "100%" }, "it fills over the time the hold takes");
    s.render().props.onPointerUp({ pointerId: 1 });
    assert.deepEqual(bar.style, { transition: "none", width: "0%" }, "it empties at once");
    // A completed hold empties it too, as it resends.
    s.render().props.onKeyDown(key("Enter"));
    assert.equal(bar.style.width, "100%");
    [...s.timers.values()][0]();
    assert.deepEqual([bar.style.width, s.sent], ["0%", ["resend"]]);
});

test("a key let go here that was pressed elsewhere does nothing", async context => {
    const s = await setup(context);
    // Enter pressed in the composer, say, and let go once the focus is on the button.
    const up = key("Enter");
    s.render().props.onKeyUp(up);
    assert.equal(up.prevented, true, "the browser does not click on its own");
    assert.deepEqual([s.sent, s.edited, s.timers.size], [[], [], 0], "neither a resend nor an edit");
});

test("a pointer moving over the button leaves a key's hold alone", async context => {
    const s = await setup(context);
    s.render().props.onKeyDown(key(" "));
    s.render().props.onPointerMove({ pointerId: 1, clientX: 500, clientY: 500 });
    assert.equal(s.timers.size, 1, "a key hold has no pointer to leave the button");
    [...s.timers.values()][0]();
    assert.deepEqual(s.sent, ["resend"]);
    // With nothing held, a move does nothing either.
    s.render().props.onPointerMove({ pointerId: 1, clientX: 500, clientY: 500 });
    assert.deepEqual([s.sent, s.timers.size], [["resend"], 0]);
});

// The common tooltip, a stand-in that keeps its props.
const Tooltip = () => null;

test("the resend button's tooltip, above it, says that holding it sends the message", async context => {
    const runtime = hooks(), english = readLocale("en");
    stubGlobals(context, { window: eventTarget() });
    const t = (key: string) => textAt(english, key);
    const { MessageSubMenuContainer } = await loadModule<typeof import("./MessageSubMenuContainer.tsx")>(new URL("./MessageSubMenuContainer.tsx", import.meta.url), runtime, {
        "@common_components": { Tooltip }, "@useI18n": { useI18n: () => ({ t }) },
    });
    const tree = runtime.render(MessageSubMenuContainer, { is_shown: true, resendFunction: () => {}, editFunction: () => {}, setIsHovered: () => {} });
    const tooltip = find(tree, node => node.type === Tooltip);
    assert.ok(tooltip);
    assert.equal(tooltip.props.placement, "top");
    assert.equal(find(tooltip, node => node.type === "button")?.props["aria-label"], t("main_page.message_log.resend_button_label"));
    const words = draw(tooltip.props.title);
    assert.deepEqual([words.type, words.props.children], ["p", "Press and hold to send"]);
    runtime.unmount();
});
