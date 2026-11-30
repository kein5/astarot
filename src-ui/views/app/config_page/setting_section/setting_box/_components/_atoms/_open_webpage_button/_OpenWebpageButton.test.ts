import assert from "node:assert/strict";
import { test } from "vitest";
import { findIn, hooks, loadModule } from "../../../../../../../../logics/test/hookHarness.ts";

// The link beside a setting's name, and on the update page, to a page about it: opened outside the
// app, without telling the page where the user came from; the arrow is decoration.
test("the link opens its page in a new window with its words, and the arrow is hidden from screen readers", async () => {
    const { _OpenWebpageButton } = await loadModule<typeof import("./_OpenWebpageButton.tsx")>(new URL("./_OpenWebpageButton.tsx", import.meta.url), hooks());
    const tree = _OpenWebpageButton({ webpage_url: "https://example.com/guide", open_webpage_label: "Open the guide" });
    const link = findIn(tree, node => node.type === "a", "link");
    assert.deepEqual([link.props.href, link.props.target, link.props.rel], ["https://example.com/guide", "_blank", "noreferrer"]);
    assert.equal(findIn(link, node => node.type === "p").props.children, "Open the guide");
    assert.equal(findIn(link, node => typeof node.type === "function", "arrow").props["aria-hidden"], "true");
});
