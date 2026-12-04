import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "vitest";

// #462: blue marks the main action (DESIGN.md). Every download review's start button is one,
// so each button that says model_downloads.start is the kit's primary Button (tone="primary"), or
// carries the forms' className="primary" while it is still written by hand.
const root = fileURLToPath(new URL("../../../../../../../", import.meta.url));
const sources = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap(entry =>
    entry.isDirectory() ? sources(join(dir, entry.name)) : /\.(jsx|tsx)$/.test(entry.name) ? [join(dir, entry.name)] : []);

test("#462: every download review's start button is the primary button", () => {
    const starts: { file: string; primary: boolean }[] = [];
    for (const file of sources(root)) {
        const text = readFileSync(file, "utf8");
        for (const match of text.matchAll(/"model_downloads\.start"/g)) {
            const opened = Math.max(text.lastIndexOf("<button", match.index), text.lastIndexOf("<Button", match.index));
            const button = text.slice(opened, match.index);
            // The path with "/" between its folders, on Windows too.
            starts.push({ file: file.slice(root.length).split(sep).join("/"), primary: button.includes('className="primary"') || button.startsWith('<Button tone="primary"') });
        }
    }
    // The built-in CTranslate2 review had one too, until #1015. The voice and chat reading pages share
    // theirs (catalogCard.tsx, #1332).
    assert.ok(starts.some(start => start.file.endsWith("advanced_settings/catalogCard.tsx")), "the voice and chat reading review");
    assert.deepEqual(starts.filter(start => !start.primary), []);
});
