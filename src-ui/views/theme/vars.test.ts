import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";

// The vanilla-extract contracts name custom properties that variables.css defines; a typo or a
// removed token would otherwise become an empty var() in the built CSS. Segal's contract names
// the tokens its parts use, and the app's adds its own.
const read = (url: URL) => readFileSync(url, "utf8");
const names = (url: URL) => {
    const contract = read(url);
    const list = contract.slice(contract.indexOf("const NAMES = ["), contract.indexOf("] as const"));
    return [...list.matchAll(/"([a-z0-9_]+)"/g)].map(match => match[1]);
};

test("every token in the vanilla-extract contracts is defined in variables.css", () => {
    const segal = names(new URL("../../../packages/segal/src/theme.css.ts", import.meta.url));
    const app = names(new URL("./vars.css.ts", import.meta.url));
    assert.ok(segal.length > 30, `found ${segal.length} names in Segal's contract: it no longer matches this test`);
    assert.ok(app.length > 30, `found ${app.length} names in the app's contract: it no longer matches this test`);
    const all = [...segal, ...app];
    const defined = new Set([...read(new URL("../app/_index_css/variables.css", import.meta.url)).matchAll(/--([a-z0-9_]+)\s*:/g)].map(match => match[1]));
    assert.deepEqual(all.filter(name => !defined.has(name)), []);
    assert.equal(new Set(all).size, all.length, "a token is listed twice, in one contract or in both");
});
