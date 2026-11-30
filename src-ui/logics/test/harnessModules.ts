import Babel from "@babel/standalone";
import type { BabelPluginObject, BabelSourceMap } from "@babel/standalone";
import * as types from "@babel/types";
import type { Plugin } from "vite";

// The sources that tests load with loadModule (hookHarness.ts) go through Vite like any other
// module, so that coverage and mutation testing (mutator instruments sources in Vite's transform)
// reach them. A source imported with the query `?harness` is transformed as usual (TypeScript and
// JSX), then its imports and exports become CommonJS inside a function: the module's default
// export is that function, and loadModule calls it with the dependencies the test hands in, as it
// once called the same code built by `new Function`. Each call runs the source's top level again.
export const HARNESS_QUERY = "harness";

// import.meta.hot, Vite's hot module replacement, is one of the dependencies too: a test hands in its
// own to see what a module keeps across a replacement. Without one it is undefined, as in a build.
export const HOT_DEPENDENCY = "import.meta.hot";
const hotAsDependency = (): BabelPluginObject => ({
    visitor: {
        MemberExpression(path) {
            const node = path.node;
            if (!types.isMemberExpression(node) || node.computed) return;
            const { object, property } = node;
            if (types.isMetaProperty(object) && object.meta.name === "import" && object.property.name === "meta"
                && types.isIdentifier(property, { name: "hot" })) {
                path.replaceWith(types.callExpression(types.identifier("require"), [types.stringLiteral(HOT_DEPENDENCY)]));
            }
        },
    },
});

// The module transform writes statements of its own: Babel's interop helpers
// (_interopRequireDefault, _interopRequireWildcard), the assignments to exports, and the loop that
// copies another module's exports for `export * from`. They have no place in the source, but
// Babel's source map gives code without a place the last place it printed, the source's last
// import (or, for the loop, the `export *` it came from), so coverage counted the helpers'
// branches and functions on that line. Each of these statements gets a placeholder source here,
// and the map leaves it out again (withoutAdded): the code the transform added maps to no source,
// and coverage counts only what the source has.
const ADDED = "\0astarot:harness-added";
const NOWHERE = { line: 1, column: 0, index: 0 };
const REEXPORT = /^export\s*\*/;
const addedHaveNoSource = (): BabelPluginObject => ({
    post(file) {
        for (const statement of file.ast.program.body) {
            const start = statement.loc?.start.index;
            const copiesExports = start !== undefined && types.isExpressionStatement(statement)
                && REEXPORT.test(file.code.slice(start, start + 16));
            if (!statement.loc || copiesExports) statement.loc = { start: NOWHERE, end: NOWHERE, filename: ADDED, identifierName: undefined };
        }
    },
});

// A source map's mappings as numbers (Source Map Revision 3, base 64 VLQ): for each line of the
// code, its segments, each [column] (no source) or [column, source, line, column], with the index
// of a name last. In the text each number is written as the difference from the one before it:
// the column from the one before it on the same line, the others from the one before it in the map.
type Segment = number[];
const BASE64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
export function decodeMappings(mappings: string): Segment[][] {
    const previous = [0, 0, 0, 0, 0];
    return mappings.split(";").map(line => {
        previous[0] = 0;
        if (line === "") return [];
        return line.split(",").map(text => {
            const segment: Segment = [];
            let value = 0, shift = 0;
            for (const char of text) {
                const digit = BASE64.indexOf(char);
                value += (digit & 31) << shift;
                shift += 5;
                if (digit & 32) continue;
                const field = segment.length;
                previous[field] += value & 1 ? -(value >>> 1) : value >>> 1;
                segment.push(previous[field]);
                value = 0;
                shift = 0;
            }
            return segment;
        });
    });
}
export function encodeMappings(lines: readonly (readonly Segment[])[]): string {
    const previous = [0, 0, 0, 0, 0];
    return lines.map(line => {
        previous[0] = 0;
        return line.map(segment => segment.map((value, field) => {
            const difference = value - previous[field];
            previous[field] = value;
            let rest = difference < 0 ? (-difference << 1) | 1 : difference << 1, text = "";
            do {
                const digit = rest & 31;
                rest >>>= 5;
                text += BASE64[rest > 0 ? digit | 32 : digit];
            } while (rest > 0);
            return text;
        }).join("")).join(",");
    }).join(";");
}

// The map without the placeholder source: what mapped there maps to no source.
function withoutAdded(map: BabelSourceMap): BabelSourceMap {
    const added = map.sources.indexOf(ADDED);
    if (added === -1) return map;
    const lines = decodeMappings(map.mappings).map(line => line.map(segment => {
        if (segment.length === 1 || segment[1] === added) return [segment[0]];
        return segment.map((value, field) => field === 1 && value > added ? value - 1 : value);
    }));
    return { ...map, sources: map.sources.filter((_, index) => index !== added),
        sourcesContent: map.sourcesContent?.filter((_, index) => index !== added), mappings: encodeMappings(lines) };
}

// A source as the harness builds it: the code of the function, and its source map.
export function harnessModule(code: string, file: string): { code: string; map: BabelSourceMap | null } {
    const result = Babel.transform(code, {
        filename: file,
        sourceType: "module",
        sourceMaps: true,
        plugins: ["transform-modules-commonjs", hotAsDependency, addedHaveNoSource],
    });
    if (result.code === null || result.code === undefined) throw new Error(`${file}: no code after the module transform`);
    const map = result.map ? withoutAdded(result.map) : null;
    // The wrapper adds one line above the code: the map starts a line later.
    return {
        code: `export default function (require, exports) {\n${result.code}\n}\n`,
        map: map ? { ...map, mappings: `;${map.mappings}` } : null,
    };
}

export function harnessModules(): Plugin {
    return {
        name: "astarot:harness-modules",
        enforce: "post",
        transform(code, id) {
            const [file, query = ""] = id.split("?");
            if (!new URLSearchParams(query).has(HARNESS_QUERY)) return null;
            return harnessModule(code, file);
        },
    };
}
