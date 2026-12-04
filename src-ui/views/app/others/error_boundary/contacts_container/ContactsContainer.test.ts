import assert from "node:assert/strict";
import { test } from "vitest";
import { draw, findIn, hooks, loadModule } from "../../../../../logics/test/hookHarness.ts";

// Where the error screen sends the user to report the problem: the project's issue list, opened
// outside the app, without telling the page where the user came from.
test("the error screen links to the issue list in a new window, with its name and icon", async () => {
    const { ContactsContainer } = await loadModule<typeof import("./ContactsContainer.tsx")>(new URL("./ContactsContainer.tsx", import.meta.url), hooks(), {
        "@images/about_vrct/dev_github_icon.png": "github-icon.png",
    });
    const link = draw(findIn(ContactsContainer(), node => typeof node.type === "function", "link"));
    assert.equal(link.type, "a");
    assert.deepEqual([link.props.href, link.props.target, link.props.rel], ["https://github.com/kein5/astarot/issues", "_blank", "noreferrer"]);
    assert.equal(findIn(link, node => node.type === "img").props.src, "github-icon.png");
    assert.equal(findIn(link, node => node.type === "p").props.children, "ASTAROT Issues");
});
