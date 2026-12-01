import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, stubGlobals } from "../../../logics/test/hookHarness.ts";

// Windows 11 draws windows with round corners and Windows 10 with square ones; the window's body
// follows the system, and a maximized window has square corners on both. The version comes from
// the browser's client hints, which only WebView2 (Chromium) has: Windows 11 reports a
// platformVersion of 13 or more.
async function corners(context: TestContext, userAgentData: unknown) {
    const runtime = hooks(), body = { style: { borderRadius: "unset" } };
    const state = { maximized: false };
    stubGlobals(context, { document: { body }, navigator: { userAgentData } });
    context.onTestFinished(() => runtime.unmount());
    const { CornerRadiusController } = await loadModule<typeof import("./CornerRadiusController.tsx")>(new URL("./CornerRadiusController.tsx", import.meta.url), runtime, {
        "@logics_common": { useWindowMaximized: () => state.maximized },
    });
    // Draws it, lets the version's answer arrive, and draws it with that answer.
    const radius = async () => {
        assert.equal(runtime.render(CornerRadiusController), null);
        await new Promise(resolve => setTimeout(resolve, 0));
        runtime.render(CornerRadiusController);
        return body.style.borderRadius;
    };
    return { state, body, radius, render: () => runtime.render(CornerRadiusController) };
}

const reporting = (answer: () => Promise<unknown>) => {
    const asked: unknown[] = [];
    return { asked, data: { getHighEntropyValues: (hints: unknown) => { asked.push(hints); return answer(); } } };
};

test("on Windows 11 the corners are round until the window is maximized", async context => {
    const hints = reporting(async () => ({ platformVersion: "15.0.0" }));
    const s = await corners(context, hints.data);
    assert.equal(await s.radius(), "10px");
    assert.deepEqual(hints.asked, [["platformVersion"]], "only the version is asked for, once");
    s.state.maximized = true;
    s.render();
    assert.equal(s.body.style.borderRadius, "0");
    s.state.maximized = false;
    s.render();
    assert.equal(s.body.style.borderRadius, "10px");
    assert.equal(hints.asked.length, 1);
});

test("Windows 10, no version, a failed answer or no client hints at all: square corners", async context => {
    const first = await corners(context, reporting(async () => ({ platformVersion: "13.0.0" })).data);
    assert.equal(await first.radius(), "10px", "13 is the first version of Windows 11");
    const square: [string, unknown][] = [
        ["Windows 10", reporting(async () => ({ platformVersion: "10.0.0" })).data],
        ["no version", reporting(async () => ({})).data],
        ["a version that is not a number", reporting(async () => ({ platformVersion: "" })).data],
        ["a failed answer", reporting(async () => { throw new Error("not allowed"); }).data],
        // WebKitGTK and WebKit have no client hints.
        ["no client hints", undefined],
        ["client hints without the high entropy values", {}],
    ];
    for (const [name, userAgentData] of square) {
        const s = await corners(context, userAgentData);
        assert.equal(await s.radius(), "0", name);
    }
});
