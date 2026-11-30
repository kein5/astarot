import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, windowState } from "../../../logics/test/hookHarness.ts";
import * as utils from "../../../logics/utils.ts";
import * as startupPhase from "../../../logics/common/startupPhase.ts";
import type { SidecarHandlersGetter, SidecarSessionOwnerOptions } from "../../../logics/common/sidecarSession.ts";

// What the controller hands the core's command.
interface CommandOptions {
    invoke: unknown;
    Channel: unknown;
    newSessionId: () => string;
}

// The controller with the session owner replaced: the test reads the handlers it attaches, and runs
// them as the session would.
async function setup(context: TestContext, { fonts = async () => [] as string[] }: { fonts?: () => Promise<string[]> } = {}) {
    const runtime = hooks(), sent: string[] = [], notices: [string, unknown][] = [], fontLists: unknown[] = [];
    const commands: CommandOptions[] = [];
    const registry: { backend_session_owner?: unknown } = {};
    let owner: SidecarSessionOwnerOptions | null = null, attached: SidecarHandlersGetter | null = null;
    const invoke = async (command: string) => command === "get_font_list" ? fonts() : undefined;
    class Channel {}
    const { StartPythonController } = await loadModule<typeof import("./StartPythonController.tsx")>(new URL("./StartPythonController.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke, Channel },
        "@useI18n": { useI18n: () => ({ t: (key: string, options?: object) => options ? `${key}:${JSON.stringify(options)}` : key }) },
        "@useStdoutToPython": { useStdoutToPython: () => ({ asyncStdoutToPython: async (endpoint: string) => { sent.push(endpoint); return true; } }) },
        "@useReceiveRoutes": { useReceiveRoutes: () => ({ receiveRoutes: () => {}, backendStopped: () => {} }) },
        "@store": { ...windowState(registry),
            useStore_SelectableFontFamilyList: () => ({ updateSelectableFontFamilyList: (value: unknown) => fontLists.push(value) }),
            useStore_BackendStartupState: () => ({ updateBackendStartupState: () => {} }),
            useStore_BackendStartupFailure: () => ({ updateBackendStartupFailure: () => {} }),
            useStore_InitProgress: () => ({ updateInitProgress: () => {} }) },
        "@utils": utils,
        "@logics_common": {
            useNotificationStatus: () => ({ showNotification_Error: (message: string, options: unknown) => notices.push([message, options]) }),
            useIsBackendReady: () => ({ updateIsBackendReady: () => {} }),
        },
        "../../../logics/common/sidecarSession.ts": { createSidecarSessionOwner: (options: SidecarSessionOwnerOptions) => {
            owner = options;
            return { attach: (getHandlers: SidecarHandlersGetter) => { attached = getHandlers; return () => {}; }, retry: async () => true };
        } },
        "../../../logics/common/backendCommand.ts": { createCoreBackendCommand: (options: CommandOptions) => { commands.push(options); return {}; } },
        "../../../logics/common/startupPhase.ts": startupPhase,
    });
    context.onTestFinished(() => runtime.unmount());
    runtime.render(StartPythonController);
    // The handlers the session runs, which the controller must have attached.
    const handlers = () => {
        assert.ok(attached, "the controller attached no handlers");
        return attached();
    };
    const options = () => {
        assert.ok(owner, "the controller made no session owner");
        return owner;
    };
    return { sent, notices, fontLists, commands, handlers, options, invoke, Channel };
}

test("the session feeds the core's watchdog with its request", async context => {
    const s = await setup(context);
    s.handlers().feedWatchdog();
    assert.deepEqual(s.sent, ["/run/feed_watchdog"]);
});

// Each start of the core is a session of its own: its lines and its end are told apart by the id.
test("every command the session makes starts the core in the app with a new session id", async context => {
    const s = await setup(context);
    s.options().createCommand();
    s.options().createCommand();
    assert.equal(s.commands.length, 2);
    assert.equal(s.commands[0].invoke, s.invoke);
    assert.equal(s.commands[0].Channel, s.Channel);
    const ids = [s.commands[0].newSessionId(), s.commands[0].newSessionId(), s.commands[1].newSessionId()];
    for (const id of ids) assert.match(id, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
    assert.equal(new Set(ids).size, 3);
});

// The core's exit channel answers null when the run ended without an exit code (backendCommand.ts).
test("a core that stops unexpectedly is said with its exit code, or ? without one", async context => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await setup(context);
    s.handlers().unexpectedExit({ code: 3, signal: null });
    s.handlers().unexpectedExit({ code: null, signal: null });
    const options = { hide_duration: null, category_id: "backend_stopped" };
    assert.deepEqual(s.notices, [
        ['common_error.backend_stopped:{"code":3}', options],
        ['common_error.backend_stopped:{"code":"?"}', options],
    ]);
});

test("the installed fonts are offered in alphabetical order, whatever their case", async context => {
    const s = await setup(context, { fonts: async () => ["Meiryo", "arial", "Yu Gothic UI", "consolas", "BIZ UDGothic"] });
    await s.handlers().started(() => true);
    assert.deepEqual(s.fontLists.map(list => Object.keys(list as object)), [["arial", "BIZ UDGothic", "consolas", "Meiryo", "Yu Gothic UI"]]);
});

// The list belongs to the run that asked: a core started again since then has asked for its own.
test("a font list that comes after its run ended is dropped, and so is its failure", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const stale = await setup(context, { fonts: async () => ["Meiryo"] });
    await stale.handlers().started(() => false);
    assert.deepEqual(stale.fontLists, []);
    const failure = new Error("no fonts");
    const failing = await setup(context, { fonts: async () => { throw failure; } });
    await failing.handlers().started(() => false);
    assert.deepEqual(logged.mock.calls, []);
    await failing.handlers().started(() => true);
    assert.deepEqual(failing.fontLists, []);
    assert.deepEqual(logged.mock.calls, [["Error fetching fonts:", failure]]);
});
