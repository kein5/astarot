import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, stubGlobals } from "../../../logics/test/hookHarness.ts";

// The Appearance page's UI size, in percent, scales the root font size, which every rem in the
// styles follows: 62.5% (10px) at 100%.
test("the UI size sets the root font size before the page is painted, and again only when it changes", async context => {
    const runtime = hooks(), set: [string, string][] = [];
    let scaling = 100;
    stubGlobals(context, { document: { documentElement: { style: { setProperty: (name: string, value: string) => set.push([name, value]) } } } });
    context.onTestFinished(() => runtime.unmount());
    const { UiSizeController } = await loadModule<typeof import("./UiSizeController.tsx")>(new URL("./UiSizeController.tsx", import.meta.url), runtime, {
        // A passive effect would draw the first frame after the size arrived at the old size.
        react: { ...runtime.api, useEffect: () => assert.fail("the size is set in a layout effect") },
        "@logics_configs": { useAppearance: () => ({ currentUiScaling: { state: "ok", data: scaling } }) },
    });
    assert.equal(runtime.render(UiSizeController), null);
    assert.deepEqual(set, [["font-size", "62.5%"]]);
    runtime.render(UiSizeController);
    assert.equal(set.length, 1, "the same size is not set again");
    for (const [value, size] of [[120, "75%"], [80, "50%"], [150, "93.75%"]] as const) {
        scaling = value;
        runtime.render(UiSizeController);
        assert.deepEqual(set.at(-1), ["font-size", size], String(value));
    }
    assert.equal(set.length, 4);
});
