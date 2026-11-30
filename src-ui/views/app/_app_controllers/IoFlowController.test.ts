import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";
import { GPU_MEMORY_POLL_MS } from "../../../logics/flow/gpuMemory.ts";

const ROUTES = "/get/data/io_flow", GPUS = "/get/data/gpu_memory";
const asked = (routes: number, gpus: number) => ({ routes, gpus, other: [] });

// The route map is read again every second while something shows it (the panel in this window,
// the desktop strip or the VR window), and the GPUs' memory every GPU_MEMORY_POLL_MS while the
// panel is open (#448); nothing is asked of a core that is not ready or has stopped.
async function flow(context: TestContext) {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const runtime = hooks(), sent: string[] = [];
    const state = { ready: true, stopped: false, panel: false, desktop: false as boolean | undefined, vr: false };
    const sessionRegistry = { get backend_stopped() { return state.stopped; } };
    context.onTestFinished(() => runtime.unmount());
    const { IoFlowController } = await loadModule<typeof import("./IoFlowController.tsx")>(new URL("./IoFlowController.tsx", import.meta.url), runtime, {
        "@store": { sessionRegistry },
        "@useStdoutToPython": { useStdoutToPython: () => ({ asyncStdoutToPython: (endpoint: string) => { sent.push(endpoint); } }) },
        "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { state: "ok", data: state.ready } }) },
        "@logics_configs": { useVr: () => ({ currentIsEnabledOverlayVrPanel: { state: "ok", data: state.vr },
            currentIoFlowOverlaySettings: { state: "ok", data: state.desktop === undefined ? null : { desktop: state.desktop } } }) },
        "../../../logics/flow/useIoFlow": { useIoFlow: () => ({ isPanelOpen: state.panel }) },
        "../../../logics/flow/gpuMemory.ts": { GPU_MEMORY_POLL_MS },
    });
    // How many times it asks for each while it is drawn as it is now and the time passes. Two
    // timers due at the same moment go in either order.
    const after = (ms: number) => {
        sent.length = 0;
        assert.equal(runtime.render(IoFlowController), null);
        vi.advanceTimersByTime(ms);
        return { routes: sent.filter(endpoint => endpoint === ROUTES).length, gpus: sent.filter(endpoint => endpoint === GPUS).length,
            other: sent.filter(endpoint => endpoint !== ROUTES && endpoint !== GPUS) };
    };
    return { state, after, sent, unmount: () => runtime.unmount() };
}

test("with the panel open, the route map is read every second and the GPUs' memory every two", async context => {
    const s = await flow(context);
    assert.deepEqual(s.after(0), asked(0, 0), "nothing shows the route map");
    s.state.panel = true;
    // Both at once when the panel opens, then each at its own pace.
    assert.deepEqual(s.after(0), asked(1, 1));
    assert.deepEqual(s.after(GPU_MEMORY_POLL_MS), asked(2, 1));
    // Drawn again while it stays open, it keeps its timers: nothing more is asked at once.
    assert.deepEqual(s.after(999), asked(0, 0));
    // Closed: the timers stop.
    s.state.panel = false;
    assert.deepEqual(s.after(10_000), asked(0, 0));
});

test("the desktop strip and the VR window read the route map, never the GPUs' memory", async context => {
    for (const shown of ["desktop", "vr"] as const) {
        const s = await flow(context);
        s.state[shown] = true;
        assert.deepEqual(s.after(GPU_MEMORY_POLL_MS), asked(3, 0), shown);
        s.unmount();
        s.sent.length = 0;
        vi.advanceTimersByTime(10_000);
        assert.deepEqual(s.sent, [], `${shown}: put away, it reads nothing`);
    }
    // The strip's settings not read yet: nothing shows it.
    const s = await flow(context);
    s.state.desktop = undefined;
    assert.deepEqual(s.after(GPU_MEMORY_POLL_MS), asked(0, 0));
});

test("nothing is asked before the core is ready, nor of a core that has stopped", async context => {
    const s = await flow(context);
    s.state.panel = true;
    s.state.ready = false;
    assert.deepEqual(s.after(GPU_MEMORY_POLL_MS), asked(0, 0));
    s.state.ready = true;
    assert.deepEqual(s.after(0), asked(1, 1));
    // The core stopped: the timers go on, and ask for nothing until it is back.
    s.state.stopped = true;
    assert.deepEqual(s.after(GPU_MEMORY_POLL_MS * 2), asked(0, 0));
    s.state.stopped = false;
    assert.deepEqual(s.after(GPU_MEMORY_POLL_MS), asked(2, 1));
});
