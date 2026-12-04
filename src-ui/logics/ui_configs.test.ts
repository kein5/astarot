import assert from "node:assert/strict";
import { test } from "vitest";
import { upstream_vrct_document_url } from "./ui_configs.ts";

// The credits for the original VRCT on About link to its documentation in the UI language:
// Japanese has its own pages, every other language reads the English ones at the site's root.
test("the upstream VRCT documentation opens in Japanese for Japanese, and in English for any other UI language", () => {
    assert.equal(upstream_vrct_document_url("ja"), "https://misyaguziya.github.io/VRCT-Docs/ja");
    for (const language of ["en", "ko", "zh-Hant"]) {
        assert.equal(upstream_vrct_document_url(language), "https://misyaguziya.github.io/VRCT-Docs/", language);
    }
});
