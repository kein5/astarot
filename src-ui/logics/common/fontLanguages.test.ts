import assert from "node:assert/strict";
import { test } from "vitest";
import { missingLanguagesText } from "./fontLanguages.ts";
import { unchecked } from "../test/hookHarness.ts";

test("missing languages are named and joined in the UI language", () => {
    assert.equal(missingLanguagesText(["Japanese", "Korean"], "en"), "Japanese and Korean");
    assert.equal(missingLanguagesText(["Chinese Simplified"], "en"), "Simplified Chinese");
    assert.match(missingLanguagesText(["Japanese", "Korean"], "ja"), /日本語.*韓国語/);
});

test("without Intl the English names are joined", () => {
    assert.equal(missingLanguagesText(["Japanese", "Korean"], "ja", {}), "Japanese, Korean");
});

test("a UI language Intl cannot read falls back to the English names, joined by commas", () => {
    // "en_US" is not a language tag: DisplayNames and ListFormat both refuse it.
    assert.equal(missingLanguagesText(["Japanese", "Korean"], "en_US"), "Japanese, Korean");
});

test("a language Intl has no name for keeps its English name; without a UI language the names are English", () => {
    const asked: [string[], string][] = [];
    // An Intl whose DisplayNames knows only Japanese, and that has no ListFormat.
    class DisplayNames {
        readonly locales: string[];
        constructor(locales: string[]) { this.locales = locales; }
        of(code: string) {
            asked.push([this.locales, code]);
            return code === "ja" ? "Japanese (named)" : undefined;
        }
    }
    const intl = { DisplayNames: unchecked<typeof Intl.DisplayNames>(DisplayNames) };
    assert.equal(missingLanguagesText(["Japanese", "Esperanto"], null, intl), "Japanese (named), Esperanto");
    assert.deepEqual(asked, [[["en"], "ja"], [["en"], "Esperanto"]]);
});
