import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { findIn, hooks, kitStandIns, loadModule, nodesIn, treeNode } from "../../../../../../../logics/test/hookHarness.ts";
import type { RecommendationReason } from "../../../../../../../logics/voice/recommendedModels.ts";

// #1514: the option recommended carries one mark wherever it is chosen: the badge, and why as its
// hint, the reason first and then that it is advice. A list's status says whether what is set is it.

async function mark(context: TestContext, language = "en") {
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const t = (key: string, values?: object) => values ? `${key} ${JSON.stringify(values)}` : key;
    const module = await loadModule<typeof import("./Recommended.tsx")>(new URL("./Recommended.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t, i18n: { language } }) },
        "../../../../../../../logics/common/languageNames": await import("../../../../../../../logics/common/languageNames.ts"),
        "../hint/Hint": { Hint: "hint" },
    });
    return { module, runtime };
}

const textOf = (value: unknown): string => {
    if (typeof value === "string") return value;
    if (Array.isArray(value)) return value.map(textOf).join("");
    const node = treeNode(value);
    return node ? textOf(node.props.children) : "";
};

test("the badge says Recommended, and its hint says why and that it is advice", async context => {
    const { module, runtime } = await mark(context);
    const tree = runtime.render(module.RecommendedBadge, { reason: { kind: "setup" } });
    assert.deepEqual([tree.type, tree.props["data-hint-host"], tree.props.className], ["span", true, "mark"]);
    const badge = findIn(tree, node => node.type === kitStandIns.Badge);
    assert.deepEqual([badge.props.tone, textOf(badge)], ["accent", "recommended.badge"]);
    const hint = findIn(tree, node => node.type === "hint");
    assert.deepEqual([hint.props.text, hint.props.focusable], ["recommended.reason.setup\nrecommended.advice", true]);
});

test("each reason has its words, with the language named in the screen's language", async context => {
    const reasons = async (language: string) => {
        const { module, runtime } = await mark(context, language);
        const all: RecommendationReason[] = [{ kind: "language", language: "ja", screen: true }, { kind: "language", language: "en", screen: false },
            { kind: "detects", count: 29 }, { kind: "built_in" }, { kind: "setup" }, { kind: "talk_ai" }];
        return all.map(reason =>
            findIn(runtime.render(module.RecommendedBadge, { reason }), node => node.type === "hint").props.text.split("\n")[0]);
    };
    assert.deepEqual(await reasons("en"), [`recommended.reason.language_screen {"language":"Japanese"}`, `recommended.reason.language {"language":"English"}`,
        `recommended.reason.detects {"count":29}`, "recommended.reason.built_in", "recommended.reason.setup", "recommended.reason.talk_ai"]);
    assert.equal((await reasons("ja"))[0], `recommended.reason.language_screen {"language":"日本語"}`);
});

test("a list's status is the badge when what is set is recommended, and names the recommended option otherwise", async context => {
    const { module, runtime } = await mark(context);
    const reason = { kind: "built_in" } as const;
    let tree = runtime.render(module.RecommendedStatus, { reason, name: "M2M100 418M", current: true });
    assert.deepEqual([tree.props["data-recommended"], tree.props["data-hint-host"]], ["current", true]);
    assert.equal(textOf(findIn(tree, node => node.type === kitStandIns.Badge)), "recommended.badge");
    tree = runtime.render(module.RecommendedStatus, { reason, name: "M2M100 418M", current: false });
    assert.equal(tree.props["data-recommended"], "other");
    assert.deepEqual(nodesIn(tree).filter(node => node.type === kitStandIns.Badge), []);
    assert.equal(textOf(findIn(tree, node => node.type === "span" && node !== tree)), `recommended.other {"name":"M2M100 418M"}`);
    assert.equal(findIn(tree, node => node.type === "hint").props.text, "recommended.reason.built_in\nrecommended.advice");
});
