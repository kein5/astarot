import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { componentName, draw, find, findIn, hooks, loadModule, stubGlobals } from "../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../logics/test/hookHarness.ts";

// What the error screen reads: the app's version, whether the log was copied, and the update found.
interface ScreenState {
    version: string | null;
    copied: boolean;
    updating: boolean;
}

async function setup(context: TestContext, initial: Partial<ScreenState> = {}) {
    vi.useFakeTimers({ toFake: ["Date"], now: Date.UTC(2026, 10, 30, 12, 34, 56, 789) });
    stubGlobals(context, { window: { location: { origin: "http://localhost:1420" } } });
    const runtime = hooks(), calls: unknown[][] = [];
    const state: ScreenState = { version: "0.8.0", copied: false, updating: false, ...initial };
    const { AppErrorBoundary } = await loadModule<typeof import("./AppErrorBoundary.tsx")>(new URL("./AppErrorBoundary.tsx", import.meta.url), runtime, {
        "react-error-boundary": { ErrorBoundary: "error-boundary" },
        "./contacts_container/ContactsContainer": { ContactsContainer: "contacts" },
        "@common_components": { CloseButton: "close-button" },
        "../../../../logics/common/useAppUpdate": { useAppUpdate: () => ({ appUpdate: { info: { mode: "install" } } }) },
        "@logics_common": {
            useWindow: () => ({ asyncQuitApp: () => calls.push(["quit"]), asyncCloseApp: () => calls.push(["close"]) }),
            useSoftwareVersion: () => ({ currentSoftwareVersion: { data: state.version },
                currentLatestSoftwareVersionInfo: { data: { is_update_available: true } } }),
            useCopyToClipboard: () => ({ is_copied: state.copied, copyToClipboard: (text: string) => calls.push(["copy", text]) }),
            useUpdateSoftware: () => ({ updateSoftware: () => calls.push(["update"]) }),
            useIsSoftwareUpdating: () => ({ currentIsSoftwareUpdating: { data: state.updating },
                updateIsSoftwareUpdating: (value: unknown) => calls.push(["updating", value]) }),
        },
    });
    context.onTestFinished(() => runtime.unmount());
    const boundary = () => runtime.render(AppErrorBoundary, { closes: "app" });
    // The screen the boundary shows for what was thrown.
    const screen = (error: unknown) => {
        const fallback = boundary().props.fallbackRender({ error });
        return runtime.render(fallback.type, fallback.props);
    };
    const log = (tree: unknown) => String(findIn(tree, node => node.type === "p" && node.props.className === "error_stack", "error log").props.children);
    return { state, calls, boundary, screen, log };
}

// The log the user copies into a report: the version, when, what was thrown and in which components,
// without the page's own address (the app's origin) in the paths.
test("the error log names the version, the time, the error's stack and the components it was thrown in", async context => {
    const s = await setup(context);
    const error = new Error("broken");
    error.stack = "Error: broken\n    at Broken (http://localhost:1420/src/Broken.tsx:3:9)";
    s.boundary().props.onError(error, { componentStack: "\n    at Broken (http://localhost:1420/src/Broken.tsx:3:9)\n    at App" });
    const tree = s.screen(error);
    assert.equal(s.log(tree), [
        "Version: 0.8.0",
        "Date: 2026-11-30 12:34:56",
        "",
        "=== Error Stack ===",
        "Error: broken\n    at Broken (/src/Broken.tsx:3:9)",
        "",
        "=== Component Stack ===",
        "\n    at Broken (/src/Broken.tsx:3:9)\n    at App",
    ].join("\n"));
    findIn(tree, node => node.type === "button" && find(node, inner => inner.props?.children === "common_error.copy_error_log") !== null,
        "copy button").props.onClick();
    assert.deepEqual(s.calls, [["copy", s.log(tree)]]);
});

// Something other than an Error can be thrown; it has no stack to show. A version not known yet,
// and components React did not name, are said as such.
test("a thrown value that is not an Error, an unknown version and no components still give a log", async context => {
    const s = await setup(context, { version: null });
    assert.equal(s.log(s.screen("broken")), [
        "Version: Unknown",
        "Date: 2026-11-30 12:34:56",
        "",
        "=== Error Stack ===",
        "",
        "",
        "=== Component Stack ===",
        "Not available",
    ].join("\n"));
});

// The icons are SVG images (the harness draws them as nothing); each has its own class.
test("the copy button shows that the log was copied", async context => {
    const icons = (tree: unknown) => {
        const button = findIn(tree, node => node.type === "button", "copy button");
        return [find(button, node => node.props?.className === "copy_svg") !== null, find(button, node => node.props?.className === "check_mark_svg") !== null];
    };
    const s = await setup(context);
    assert.deepEqual(icons(s.screen(new Error("broken"))), [true, false]);
    s.state.copied = true;
    assert.deepEqual(icons(s.screen(new Error("broken"))), [false, true]);
});

// A copy that updates itself offers the update on the error screen: pressing it marks the update as
// running, so the button waits, and then asks for it.
test("the update button marks the update as running, then asks for it", async context => {
    const s = await setup(context);
    const actions = findIn(s.screen(new Error("broken")), node => componentName(node) === "ActionButtons", "action buttons");
    const update = (tree: TreeNode) => findIn(tree, node => node.type === "button", "update button");
    const before = update(draw(actions));
    assert.deepEqual([before.props.children, before.props.disabled], ["common_error.update_now", false]);
    before.props.onClick();
    assert.deepEqual(s.calls, [["updating", true], ["update"]]);
    s.state.updating = true;
    const during = update(draw(actions));
    assert.deepEqual([during.props.children, during.props.disabled], ["common_error.updating", true]);
});
