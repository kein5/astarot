// The codes the backend's sources name, for the tests that check each code the core can answer
// with has its words. A source names a code as a string ("talk_not_ready"), or, for a code of the
// core's table (native/error-codes/src/codes.rs, #1796), as a variant (UiErrorCode::TalkNotReady)
// whose row gives its wire string.
import { readFileSync } from "node:fs";

const read = (path: string) => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");

// Each variant of the core's table, by name, with its wire string.
function tableRows(): Map<string, string> {
    const table = read("native/error-codes/src/codes.rs");
    return new Map([...table.matchAll(/^\s*(\w+) = "([a-z][a-z0-9_]*)" =>/gm)].map(([, variant, wire]) => [variant, wire]));
}

// The codes `paths` (from the repository's root) name that match `pattern`: the strings, and the
// wire strings of the table's variants they name.
export function codesNamedIn(paths: readonly string[], pattern: RegExp): Set<string> {
    const sources = paths.map(read).join("\n");
    const rows = tableRows();
    const strings = [...sources.matchAll(/"([a-z][a-z0-9_]*)"/g)].map(([, code]) => code);
    const variants = [...sources.matchAll(/UiErrorCode::(\w+)/g)].map(([, variant]) => rows.get(variant))
        .filter((code): code is string => code !== undefined);
    const whole = new RegExp(`^(?:${pattern.source})$`);
    return new Set([...strings, ...variants].filter(code => whole.test(code)));
}
