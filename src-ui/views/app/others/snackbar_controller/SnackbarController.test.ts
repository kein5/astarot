import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import type { ToastOptions } from "react-toastify";
import { hooks, loadModule, stubGlobals } from "../../../../logics/test/hookHarness.ts";

interface Notification {
    state: string;
    // The words, or an element (NotificationStatus.message is a ReactNode).
    data: { status: string; is_open: boolean; message: unknown; category_id?: string | null; options?: object };
}

const setup = async (context: TestContext) => {
    const runtime = hooks(), toasts: { message: unknown; options: ToastOptions }[] = [], timers: (() => void)[] = [];
    stubGlobals(context, { setTimeout: (callback: () => void) => { timers.push(callback); } });
    context.onTestFinished(() => runtime.unmount());
    const notification = runtime.jotai.atom<Notification>({ state: "ok", data: { status: "", is_open: false, message: "" } });
    let closes = 0;
    const page = { settings: false };
    const { SnackbarController } = await loadModule<typeof import("./SnackbarController.tsx")>(new URL("./SnackbarController.tsx", import.meta.url), runtime, {
        "@common_components": { CloseButton: "close-button" },
        "react-toastify": { ToastContainer: "toasts", cssTransition: () => ({}), toast: (message: unknown, options: ToastOptions) => toasts.push({ message, options }) },
        "@store": { Atom_NotificationStatus: notification },
        "@logics_common": { useNotificationStatus: () => ({ closeNotification: () => {
            closes++;
            runtime.store.set(notification, old => ({ ...old, data: { ...old.data, is_open: false } }));
        } }), useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { state: "ok", data: page.settings } }) },
    });
    const show = (message: unknown, extra: Partial<Notification["data"]> = {}) => runtime.store.set(notification,
        { state: "ok", data: { status: "error", is_open: true, category_id: null, message, options: {}, ...extra } });
    const flush = () => timers.splice(0).forEach(callback => { callback(); });
    return { runtime, render: () => runtime.render(SnackbarController), notification, toasts, show, flush, closes: () => closes, page };
};

test("notifications raised in the same tick each get their own toast", async context => {
    const s = await setup(context);
    s.render();
    // e.g. several hotkeys that failed to register at launch, reported in one loop
    s.show("first"); s.show("second"); s.show("third", { category_id: "third_id", status: "warning" });
    s.render();
    s.flush();
    assert.deepEqual(s.toasts.map(item => [item.message, item.options.toastId, item.options.type]),
        [["first", "first", "error"], ["second", "second", "error"], ["third", "third_id", "warning"]]);
});

test("closing or republishing a notification does not show it again, and unmount stops listening", async context => {
    const s = await setup(context);
    s.render();
    s.show("only");
    s.flush();
    assert.equal(s.toasts.length, 1);
    // A republish keeps the same notification object.
    s.runtime.store.set(s.notification, old => ({ ...old }));
    const { onClose } = s.toasts[0].options;
    assert.ok(onClose);
    onClose();
    assert.equal(s.closes(), 1);
    s.render();
    s.flush();
    assert.equal(s.toasts.length, 1);
    s.runtime.unmount();
    s.show("after unmount");
    s.flush();
    assert.equal(s.toasts.length, 1);
});

test("notices sit over the log on the main page and at the bottom of the content in settings", async context => {
    const s = await setup(context);
    // One container: a notice that is already showing moves with the page.
    const main = s.render();
    assert.equal(main.props.position, "top-left");
    assert.doesNotMatch(main.props.className, /over_settings/);
    s.page.settings = true;
    const settings = s.render();
    assert.equal(settings.props.position, "top-left");
    assert.match(settings.props.className, /over_settings/);
});

// A notice that waits for the user stays until closed; one with a time of its own lasts that long;
// any other goes after five seconds. Its bar of the time left hides only when it asks.
test("a notice lasts the time it asks for, stays when it asks to, and hides its time bar only when asked", async context => {
    const s = await setup(context);
    s.render();
    s.show("default");
    s.show("stays", { options: { hide_duration: null } });
    s.show("longer", { options: { hide_duration: 8000 } });
    s.show("no bar", { options: { to_hide_progress_bar: true } });
    s.flush();
    assert.deepEqual(s.toasts.map(item => [item.message, item.options.autoClose, item.options.hideProgressBar]), [
        ["default", 5000, false],
        ["stays", false, false],
        ["longer", 8000, false],
        ["no bar", 5000, true],
    ]);
});

// A notice is known by its category, else by its words, so the same words do not pile up. An
// element has no words to go by: the library gives each its own id.
test("a notice whose message is an element and has no category gets an id of its own", async context => {
    const s = await setup(context);
    s.render();
    const element = { type: "p", props: { children: "words" } };
    s.show(element);
    s.show(element, { category_id: "element_notice" });
    s.flush();
    assert.deepEqual(s.toasts.map(item => [item.message, item.options.toastId]), [[element, undefined], [element, "element_notice"]]);
});

test("each kind of notice shows its own mark beside its words, and a plain notice none", async context => {
    const s = await setup(context);
    const { icon } = s.render().props;
    const kinds = ["info", "error", "success", "warning"];
    const marks = kinds.map(type => icon({ type, theme: "dark" }));
    assert.deepEqual(marks.map(mark => mark.props.className), ["megaphone_svg", "error_svg", "check_mark_svg", "warning_svg"]);
    assert.equal(new Set(marks.map(mark => mark.type)).size, kinds.length, "a picture of its own for each kind");
    assert.equal(icon({ type: "default", theme: "dark" }), null);
});
