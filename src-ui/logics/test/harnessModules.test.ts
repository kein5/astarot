import assert from "node:assert/strict";
import { test } from "vitest";
import Babel from "@babel/standalone";
import { decodeMappings, encodeMappings, harnessModule } from "./harnessModules.ts";

// A module with each kind of import and export that the module transform rewrites.
const SOURCE = [
    'import Icon from "./icon.svg?react";',
    'import React, { useState } from "react";',
    'import { named } from "./named.ts";',
    'import * as all from "./all.ts";',
    'export * from "./more.ts";',
    'export { other as renamed } from "./other.ts";',
    "export const list = () => [Icon, useState, named, all];",
    "export let count = 0;",
    "export function bump() { count += 1; }",
    "export default React.memo(list);",
].join("\n");

// Each line of the built module, with the lines of the source it maps to (counted from 1).
function mappedLines(code: string, mappings: string) {
    const lines = decodeMappings(mappings);
    return code.split("\n").map((text, index) => ({
        text,
        from: [...new Set((lines[index] ?? []).filter(segment => segment.length > 1).map(segment => segment[2] + 1))],
    }));
}

// Coverage reads where each piece of the built module comes from in its source map. The code
// the transform writes itself (Babel's interop helpers, the assignments to exports, the loop that
// copies another module's exports) must come from nowhere: coverage once counted the helpers'
// branches on the source's last import line.
test("the code the module transform adds maps to no place in the source", () => {
    const built = harnessModule(SOURCE, "/src/module.ts");
    assert.ok(built.map);
    assert.deepEqual(built.map.sources, ["module.ts"]);
    const lines = mappedLines(built.code, built.map.mappings);
    const matching = (pattern: RegExp) => lines.filter(line => pattern.test(line.text));
    for (const added of [/^function _interopRequireDefault\(/, /^function _interopRequireWildcard\(/, /^Object\.defineProperty\(exports, "__esModule"/,
        /^exports\.bump = bump;$/, /^Object\.keys\(_more\)\.forEach\(/, /^ {2}if \(key === "default"/]) {
        const found = matching(added);
        assert.ok(found.length > 0, `the built module has ${added}`);
        for (const line of found) assert.deepEqual(line.from, [], line.text);
    }
    // The source's own statements still map to their lines: its imports, and its code.
    assert.deepEqual(matching(/require\("\.\/icon\.svg\?react"\)/).map(line => line.from), [[1]]);
    assert.deepEqual(matching(/require\("\.\/more\.ts"\)/).map(line => line.from), [[5]]);
    assert.deepEqual(matching(/^const list = /).map(line => line.from), [[7]]);
    assert.deepEqual(matching(/^function bump\(\)/).map(line => line.from), [[9]]);
    // The wrapper's own first line maps to nothing.
    assert.deepEqual(lines[0], { text: "export default function (require, exports) {", from: [] });
});

// The mappings are rewritten from numbers, so reading Babel's own and writing them back must give
// the same text.
test("the mappings read back as Babel wrote them", () => {
    const result = Babel.transform(SOURCE, { filename: "/src/module.ts", sourceType: "module", sourceMaps: true,
        plugins: ["transform-modules-commonjs"] });
    assert.ok(result.map);
    assert.equal(encodeMappings(decodeMappings(result.map.mappings)), result.map.mappings);
});
