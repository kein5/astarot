import assert from "node:assert/strict";
import { test } from "vitest";
import { createElement } from "react";
import { hooks, loadModule, find, findIn } from "../../../../../../../logics/test/hookHarness.ts";

// A section's heading on a settings page (SectionLabelComponent.tsx): a category heading, or a
// subheading inside a fold such as 「詳細設定」 (#554); its line under it, or the heading's hint on
// a page that keeps descriptions out of sight (#614); and the label the settings search reads.

async function load(hints: boolean) {
    const runtime = hooks();
    const { SectionLabelComponent } = await loadModule<typeof import("./SectionLabelComponent.tsx")>(new URL("./SectionLabelComponent.tsx", import.meta.url), runtime, {
        "../hint/Hint": { Hint: "hint", useHintDescriptions: () => hints },
    });
    return (props: Parameters<typeof SectionLabelComponent>[0]) => runtime.render(SectionLabelComponent, props);
}

test("a section's heading is a level-2 heading the search can find, with its line under it", async () => {
    const heading = await load(false);
    const tree = heading({ label: "Devices", desc: "Where the voice comes in and goes out." });
    assert.deepEqual([tree.props["data-section-label"], tree.props["data-subheading"], tree.props["data-setting-label"]], [true, undefined, "Devices"]);
    const row = findIn(tree, node => node.props?.className === "heading_row");
    assert.equal(row.props["data-hint-host"], undefined);
    assert.equal(findIn(row, node => node.type === "h2").props.children, "Devices");
    assert.ok(find(row, node => node.props?.className === "section_line"));
    assert.ok(!find(tree, node => node.type === "hint"));
    assert.equal(findIn(tree, node => node.props?.className === "section_desc").props.children, "Where the voice comes in and goes out.");
    // A heading with no line draws none.
    assert.ok(!find(heading({ label: "Devices" }), node => node.type === "p"));
});

test("a group inside a fold is a level-3 subheading, not one of the page's categories", async () => {
    const heading = await load(false);
    const tree = heading({ label: "Performance", desc: "How often chat is read.", sub: true });
    assert.deepEqual([tree.props["data-subheading"], tree.props["data-section-label"], tree.props["data-setting-label"]], [true, undefined, "Performance"]);
    assert.equal(findIn(tree, node => node.type === "h3").props.children, "Performance");
    assert.ok(!find(tree, node => node.type === "h2"));
    assert.equal(findIn(tree, node => node.props?.className === "section_desc").props.children, "How often chat is read.");
});

test("with hints on, a text line is the heading's hint, whose mark takes the focus; other lines stay in sight", async () => {
    const heading = await load(true);
    for (const sub of [false, true]) {
        const tree = heading({ label: "Talk AI", desc: "Keys for an open conversation.", sub });
        const host = findIn(tree, node => node.props?.["data-hint-host"] === true, "the heading's hint host");
        assert.ok(find(host, node => node.type === (sub ? "h3" : "h2")), "the pointer on the heading opens it");
        const hint = findIn(host, node => node.type === "hint");
        assert.deepEqual([hint.props.text, hint.props.focusable], ["Keys for an open conversation.", true]);
        assert.ok(!find(tree, node => node.type === "p"), "no line under the heading");
        // A line that is not text (a link inside it) cannot be a bubble's words: it stays under the heading.
        const kept = heading({ label: "Talk AI", desc: ["Keys for ", "a conversation"], sub });
        assert.ok(!find(kept, node => node.type === "hint"));
        assert.ok(!find(kept, node => node.props?.["data-hint-host"] === true));
        assert.deepEqual(findIn(kept, node => node.props?.className === "section_desc").props.children, ["Keys for ", "a conversation"]);
    }
});

test("a heading whose label is not text gives the settings search no label to read", async () => {
    const heading = await load(false);
    const label = createElement("span", null, "Devices");
    for (const sub of [false, true]) assert.equal(heading({ label, sub }).props["data-setting-label"], undefined);
});
