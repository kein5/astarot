import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";

type Listener = (event: { payload: unknown }) => void;

// What the hooks hand the controller; a test changes it and draws again.
interface State { ready: boolean; enabled: boolean; channel: string | null }

async function setup(context: TestContext, state: State = { ready: false, enabled: false, channel: null }, { listenFails = false } = {}) {
    const runtime = hooks();
    // As react-i18next 18 does, each drawing gets a t fixed to the language of that moment.
    const ui = { language: "en" };
    const listeners = new Map<string, Listener>(), removed: string[] = [];
    const notices: unknown[][] = [], dismissed: string[] = [];
    const checks: unknown[] = [], switches: unknown[] = [];
    const { AppUpdateController, UPDATE_RESTARTING_EVENT } = await loadModule<typeof import("./AppUpdateController.tsx")>(new URL("./AppUpdateController.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => { const language = ui.language; return { t: (key: string) => `${language}:${key}` }; } },
        "@tauri-apps/api/event": { listen: async (name: string, listener: Listener) => {
            if (listenFails) throw new Error("listen refused");
            listeners.set(name, listener);
            return () => { removed.push(name); };
        } },
        "@logics_common": {
            useIsBackendReady: () => ({ currentIsBackendReady: { data: state.ready } }),
            useNotificationStatus: () => ({
                showNotification_Error: (...args: unknown[]) => notices.push(args),
                dismissNotification: (id: string) => dismissed.push(id),
            }),
        },
        "@logics_configs": {
            useOthers: () => ({ currentEnableCheckSoftwareUpdates: { data: state.enabled } }),
            useExperimentalFeatures: () => ({ currentReleaseChannel: { data: state.channel } }),
        },
        "../../../logics/common/useAppUpdate": { useAppUpdate: () => ({ loadAppUpdateInfo: () => {},
            checkAppUpdate: (options: unknown) => { checks.push(options); },
            switchAppUpdateChannel: async (channel: unknown) => { switches.push(channel); } }) },
    });
    context.onTestFinished(() => runtime.unmount());
    runtime.render(AppUpdateController);
    await flush();
    return { runtime, state, ui, AppUpdateController, listeners, removed, notices, dismissed, checks, switches,
        event: UPDATE_RESTARTING_EVENT };
}

// #561: an update that stopped the backend for the installer, which then did not start, restarts
// the app. The user did not ask for that restart, so it is said first, and the notice of the
// backend's stop goes.
test("a restart after an update that could not be installed is said before it comes", async context => {
    const s = await setup(context);
    assert.equal(s.event, "app-update-restarting");
    const listener = s.listeners.get(s.event);
    assert.ok(listener, "nothing listens for the restart");
    assert.deepEqual(s.notices, []);
    listener({ payload: null });
    assert.deepEqual(s.dismissed, ["backend_stopped"]);
    assert.deepEqual(s.notices, [["en:app_update.restarting_after_failure", { hide_duration: null, category_id: "app_update_restarting" }]]);
});

// The controller is drawn before the saved UI language arrives, in the system's language. The
// notice comes later, in the language the UI has then.
test("the restart notice is in the language the UI has when it comes", async context => {
    const s = await setup(context);
    s.ui.language = "ja";
    s.runtime.render(s.AppUpdateController);
    s.listeners.get(s.event)?.({ payload: null });
    assert.deepEqual(s.notices.map(notice => notice[0]), ["ja:app_update.restarting_after_failure"]);
    assert.equal(s.listeners.size, 1, "drawing again does not listen twice");
});

test("the listener goes with the controller", async context => {
    const s = await setup(context);
    s.runtime.unmount();
    assert.deepEqual(s.removed, ["app-update-restarting"]);
});

// The check at start waits for the settings the core delivers, and runs once in a run: turning the
// setting off and on again does not check twice.
test("updates are checked once a run, after the core is ready and while the check at start is on", async context => {
    const s = await setup(context, { ready: false, enabled: true, channel: "beta" });
    assert.deepEqual(s.checks, [], "nothing is checked before the core is ready");
    s.state.ready = true;
    s.runtime.render(s.AppUpdateController);
    assert.deepEqual(s.checks, [{ silent: true, channel: "beta" }]);
    s.state.enabled = false;
    s.runtime.render(s.AppUpdateController);
    s.state.enabled = true;
    s.runtime.render(s.AppUpdateController);
    assert.equal(s.checks.length, 1, "the run checked already");
    assert.deepEqual(s.switches, [], "the channel the settings came with is not a change");
});

test("no channel in the settings is checked as no channel", async context => {
    const s = await setup(context, { ready: true, enabled: true, channel: null });
    assert.deepEqual(s.checks, [{ silent: true, channel: null }]);
});

test("updates are not checked at start while the check at start is off", async context => {
    const s = await setup(context, { ready: true, enabled: false, channel: "stable" });
    s.runtime.render(s.AppUpdateController);
    assert.deepEqual(s.checks, []);
    assert.deepEqual(s.switches, []);
});

// #466: a channel the user picks is checked at once, even with the check at start off. The channel
// that arrived with the settings before the core was ready is not one the user picked.
test("a channel the user picks is checked at once, and only when it changes", async context => {
    const s = await setup(context, { ready: false, enabled: false, channel: null });
    s.state.channel = "stable";
    s.runtime.render(s.AppUpdateController);
    assert.deepEqual(s.switches, [], "no channel is switched before the core is ready");
    s.state.ready = true;
    s.runtime.render(s.AppUpdateController);
    assert.deepEqual(s.switches, [], "the channel the settings came with");
    s.state.channel = "beta";
    s.runtime.render(s.AppUpdateController);
    s.runtime.render(s.AppUpdateController);
    assert.deepEqual(s.switches, ["beta"]);
    s.state.channel = null;
    s.runtime.render(s.AppUpdateController);
    assert.deepEqual(s.switches, ["beta", null]);
    assert.deepEqual(s.checks, [], "the check at start stays off");
});

// Outside the app (browser preview) there is no restart to hear: the listener's failure is no error.
test("a listener to the restart that cannot be set up says nothing, and the check still runs", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const s = await setup(context, { ready: true, enabled: true, channel: null }, { listenFails: true });
    assert.equal(s.listeners.size, 0);
    assert.deepEqual([s.notices, logged.mock.calls], [[], []]);
    assert.deepEqual(s.checks, [{ silent: true, channel: null }]);
});
