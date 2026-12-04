import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, stubGlobals } from "../logics/test/hookHarness.ts";
import type { TreeNode } from "../logics/test/hookHarness.ts";

// The pages of the small windows the shell opens beside the main one: the Talk AI pill, the caption
// overlay, the AI's avatar (#977) and the hexagram at the screen's edge. Each draws its window's part into #root, and a page
// without #root draws nothing, as the VR panel's page does (vr/index.test.ts). Which of them puts the
// saved theme in place first is in themedEntries.test.ts.
const TalkAiPill = () => null, CaptionOverlay = () => null, AvatarOverlay = () => null, CompanionHandle = () => null;
const entries = [
    { name: "the Talk AI pill", url: new URL("./talk_ai_pill/index.tsx", import.meta.url), part: TalkAiPill,
        dependencies: { "../../../locales/config": {}, "../app/_index_css/root.css": {}, "./TalkAiPill.tsx": { TalkAiPill },
            "../../logics/theme/startupTheme.ts": { applyStartupTheme: () => {} } } },
    { name: "the caption overlay", url: new URL("./caption_overlay/index.tsx", import.meta.url), part: CaptionOverlay,
        dependencies: { "./page.css": {}, "./CaptionOverlay": { CaptionOverlay } } },
    { name: "the AI's avatar", url: new URL("./avatar_overlay/index.tsx", import.meta.url), part: AvatarOverlay,
        dependencies: { "./page.css": {}, "./AvatarOverlay": { AvatarOverlay } } },
    { name: "the hexagram", url: new URL("./companion_handle/index.tsx", import.meta.url), part: CompanionHandle,
        dependencies: { "../../../locales/config": {}, "./CompanionHandle.tsx": { CompanionHandle } } },
];

const start = async (entry: (typeof entries)[number]) => {
    const roots: unknown[] = [], drawn: TreeNode[] = [];
    await loadModule(entry.url, hooks(), { ...entry.dependencies,
        "react-dom/client": { createRoot: (element: unknown) => { roots.push(element); return { render: (tree: TreeNode) => { drawn.push(tree); } }; } } });
    return { roots, drawn };
};

for (const entry of entries) test(`${entry.name}'s page draws its part into #root once`, async context => {
    const root = { id: "root" };
    stubGlobals(context, { document: { getElementById: (id: string) => (id === "root" ? root : null) } });
    const page = await start(entry);
    assert.deepEqual(page.roots, [root]);
    assert.equal(page.drawn.length, 1);
    assert.equal(page.drawn[0].type, entry.part);
});

for (const entry of entries) test(`without #root ${entry.name}'s page draws nothing`, async context => {
    stubGlobals(context, { document: { getElementById: () => null } });
    const page = await start(entry);
    assert.deepEqual([page.roots, page.drawn], [[], []]);
});
