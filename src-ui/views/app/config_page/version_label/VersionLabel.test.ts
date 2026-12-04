import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { find, hooks, loadModule, treeNode } from "../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../logics/test/hookHarness.ts";

// The version under the settings menu (#288: one package for every PC): in full, copied by a click,
// Enter or Space, where the rail is open; on the narrow icon rail, only the number and a Beta mark,
// with nothing to press.
async function label(context: TestContext) {
    const runtime = hooks(), copied: string[] = [];
    const state = { version: "0.8.0-beta.2", copied: false };
    context.onTestFinished(() => runtime.unmount());
    const { VersionLabel } = await loadModule<typeof import("./VersionLabel.tsx")>(new URL("./VersionLabel.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key} ${JSON.stringify(values)}` : key }) },
        "@logics_common": {
            useSoftwareVersion: () => ({ currentSoftwareVersion: { state: "ok", data: state.version } }),
            useCopyToClipboard: () => ({ is_copied: state.copied, copyToClipboard: (text: string) => { copied.push(text); } }),
        },
    });
    const draw = (isCompact: boolean) => {
        const tree = treeNode(runtime.render(VersionLabel, { isCompact }));
        assert.ok(tree);
        // The part that copies: the frame's only child.
        const wrapper = treeNode(tree.props.children);
        assert.ok(wrapper);
        return { tree, wrapper };
    };
    return { state, copied, draw };
}

const text = (tree: unknown, tag: string) => find(tree, node => node.type === tag)?.props.children;
const classes = (node: TreeNode) => String(node.props.className).split(" ");

test("the full version is copied by a click, Enter or Space, and says when it was copied", async context => {
    const s = await label(context);
    const { tree, wrapper } = s.draw(false);
    assert.equal(text(tree, "p"), "v0.8.0-beta.2");
    assert.equal(find(tree, node => node.type === "span"), null, "the full version needs no Beta mark");
    assert.deepEqual([wrapper.props.role, wrapper.props.tabIndex, wrapper.props["aria-label"]],
        ["button", 0, 'common.copy_version {"version":"0.8.0-beta.2"}']);
    assert.ok(find(tree, node => node.props?.className === "copy_svg"), "the copy icon until it is copied");
    wrapper.props.onClick();
    assert.deepEqual(s.copied, ["0.8.0-beta.2"]);
    // The keys of a button copy it, and nothing else does.
    for (const [key, copies] of [["Enter", true], [" ", true], ["Tab", false], ["c", false]] as const) {
        let prevented = false;
        const before = s.copied.length;
        wrapper.props.onKeyDown({ key, preventDefault: () => { prevented = true; } });
        assert.deepEqual([s.copied.length - before, prevented], [copies ? 1 : 0, copies], JSON.stringify(key));
    }
    // Copied: a check mark in place of the copy icon, and the copied look.
    s.state.copied = true;
    const done = s.draw(false);
    assert.ok(find(done.tree, node => node.props?.className === "check_mark_svg"));
    assert.equal(find(done.tree, node => node.props?.className === "copy_svg"), null);
    assert.ok(classes(done.wrapper).includes("is_copied"));
    assert.ok(!classes(s.draw(false).wrapper).includes("is_compact"));
});

test("on the narrow rail the number is shortened with a Beta mark, and nothing is pressed or copied", async context => {
    const s = await label(context);
    const { tree, wrapper } = s.draw(true);
    assert.equal(text(tree, "p"), "v0.8.0");
    assert.equal(text(tree, "span"), "Beta");
    assert.ok(classes(tree).includes("is_compact") && classes(wrapper).includes("is_compact"));
    assert.deepEqual([wrapper.props.role, wrapper.props.tabIndex, wrapper.props["aria-label"], wrapper.props.onKeyDown],
        [undefined, undefined, undefined, undefined], "not a button there");
    wrapper.props.onClick();
    assert.deepEqual(s.copied, []);
    // A release has no mark, whatever the case of the word it is spelled with.
    for (const [version, beta] of [["0.8.0", false], ["0.8.0-BETA.1", true], ["0.8.0-rc.1", false]] as const) {
        s.state.version = version;
        const drawn = s.draw(true);
        assert.deepEqual([text(drawn.tree, "p"), !!find(drawn.tree, node => node.type === "span")], [`v${version.split("-")[0]}`, beta], version);
    }
});
