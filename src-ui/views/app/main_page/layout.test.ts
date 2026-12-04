import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { MAIN_PAGE_CONTAINER, MAIN_SECTION_CONTAINER, SHORT_REGION, SHORT_TOPBAR_HEIGHT, shorterThan } from "./layout.ts";

// The main page's layout follows the size of its regions (docs/design/main-layout-revision): the
// page and the conversation column are size containers under these names, and the styles inside
// query them. The styles are vanilla-extract, built with the app, so the test reads them as text.
const style = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("the page and the conversation column are the size containers the styles query", () => {
    assert.match(style("./MainPage.css.ts"), /containerName: MAIN_PAGE_CONTAINER,/);
    assert.match(style("./main_section/MainSection.css.ts"), /containerName: MAIN_SECTION_CONTAINER,/);
    assert.notEqual(MAIN_PAGE_CONTAINER, MAIN_SECTION_CONTAINER);
});

test("a short region is a container query on its height, the same for the page and the column", () => {
    assert.equal(shorterThan(MAIN_PAGE_CONTAINER), `main_page (max-height: ${SHORT_REGION})`);
    assert.equal(shorterThan(MAIN_SECTION_CONTAINER), `main_section (max-height: ${SHORT_REGION})`);
    // The smallest main window is short; the default one is not (at the 100% UI size, 1rem is 10px).
    const [main] = JSON.parse(style("../../../../src-tauri/tauri.conf.json")).app.windows;
    const rem = (value: string) => Number(value.replace("rem", "")) * 10;
    assert.ok(rem(SHORT_REGION) > main.minHeight && rem(SHORT_REGION) < main.height, `${main.minHeight} < ${SHORT_REGION} < ${main.height}`);
    // A short page gives the top bar's rows a lower height.
    assert.match(style("./MainPage.css.ts"), /\[shorterThan\(MAIN_PAGE_CONTAINER\)\]: \{ vars: \{ \[vars\.main_page_topbar_height\]: SHORT_TOPBAR_HEIGHT \} \}/);
    assert.ok(rem(SHORT_TOPBAR_HEIGHT) > 0);
});
