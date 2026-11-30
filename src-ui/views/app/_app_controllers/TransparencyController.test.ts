import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, stubGlobals } from "../../../logics/test/hookHarness.ts";

// The Appearance page's transparency, in percent, is the whole window's opacity.
test("the transparency setting is the page's opacity, set again only when it changes", async context => {
    const runtime = hooks(), set: [string, string][] = [];
    let transparency = 100;
    stubGlobals(context, { document: { documentElement: { style: { setProperty: (name: string, value: string) => set.push([name, value]) } } } });
    context.onTestFinished(() => runtime.unmount());
    const { TransparencyController } = await loadModule<typeof import("./TransparencyController.tsx")>(new URL("./TransparencyController.tsx", import.meta.url), runtime, {
        "@logics_configs": { useAppearance: () => ({ currentTransparency: { state: "ok", data: transparency } }) },
    });
    assert.equal(runtime.render(TransparencyController), null);
    assert.deepEqual(set, [["opacity", "1"]]);
    runtime.render(TransparencyController);
    assert.equal(set.length, 1, "the same value is not set again");
    for (const [value, opacity] of [[45, "0.45"], [5, "0.05"], [100, "1"]] as const) {
        transparency = value;
        runtime.render(TransparencyController);
        assert.deepEqual(set.at(-1), ["opacity", opacity], String(value));
    }
    assert.equal(set.length, 4);
});
