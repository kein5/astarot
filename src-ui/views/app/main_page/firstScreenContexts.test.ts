import assert from "node:assert/strict";
import { test } from "vitest";
import React, { createElement } from "react";
import type { ComponentType, ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { hooks, loadModule } from "../../../logics/test/hookHarness.ts";

// What MainPage hands down to the first screen: the start-up list while
// the engine starts (startupContext.ts), and the line about VRChat (vrchatHintContext.ts). They are
// passed down, not read from the atoms, so the VR panel, which shares the log and has no provider,
// gets neither. React draws them here, so the contexts work as in the app.
const load = <M>(path: string) => loadModule<M>(new URL(path, import.meta.url), hooks(), { react: React });

test("while MainPage holds the start-up list the first screen is starting and shows it; otherwise not", async () => {
    const { StartupContext, useIsStartingUp, useStartupPlaceholder } = await load<typeof import("./startupContext.ts")>("./startupContext.ts");
    const Probe = () => createElement("i", null, `${useIsStartingUp()}:`, useStartupPlaceholder());
    const within = (value: ReactElement | null) => renderToStaticMarkup(createElement(StartupContext.Provider, { value }, createElement(Probe)));
    assert.equal(within(createElement("b", null, "starting")), "<i>true:<b>starting</b></i>");
    // MainPage once the engine is ready, and the VR panel, which has no provider.
    assert.equal(within(null), "<i>false:</i>");
    assert.equal(renderToStaticMarkup(createElement(Probe)), "<i>false:</i>");
});

test("the first screen draws the VRChat line MainPage gives it, and the VR panel gets none", async () => {
    const { VrchatHintContext, useVrchatHint } = await load<typeof import("./vrchatHintContext.ts")>("./vrchatHintContext.ts");
    const Hint: ComponentType<{ className?: string }> = ({ className }) => createElement("p", { className }, "VRChat");
    const Probe = () => {
        const Line = useVrchatHint();
        return Line ? createElement(Line, { className: "hint" }) : createElement("span", null, "none");
    };
    assert.equal(renderToStaticMarkup(createElement(VrchatHintContext.Provider, { value: Hint }, createElement(Probe))), '<p class="hint">VRChat</p>');
    assert.equal(renderToStaticMarkup(createElement(Probe)), "<span>none</span>");
});
