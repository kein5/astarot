import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { hooks, loadModule, find, unchecked, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import { styleOf } from "../../../../../../logics/test/styleSource.ts";
import * as languageNames from "../../../../../../logics/common/languageNames.ts";

type OpenButtonModule = typeof import("./LanguageSelectorOpenButton.tsx");
type OpenButtonProps = Parameters<OpenButtonModule["LanguageSelectorOpenButton"]>[0];

const slots = { 1: { "1": { language: "Japanese", country: "Japan", enable: true }, "2": { language: "English", country: "United States", enable: false } } };

async function field(selector_key: OpenButtonProps["selector_key"], is_turned_on = false) {
    const runtime = hooks();
    const { LanguageSelectorOpenButton } = await loadModule<OpenButtonModule>(new URL("./LanguageSelectorOpenButton.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: "en" } }) },
        "../../../../../../logics/common/languageNames.ts": { createLanguageNames: () => ({ name: (slot: { language: string }) => ({ language: slot.language, country: "" }) }) },
        "@store": { useStore_IsOpenedLanguageSelector: () => ({ updateIsOpenedLanguageSelector: () => {},
            currentIsOpenedLanguageSelector: { data: { your_language: false, target_language: false, target_key: "1" } } }) },
        "@logics_main": {
            useIsMainPageCompactMode: () => ({ closeOverlay: () => {} }),
            useLanguageSettings: () => ({ currentSelectedPresetTabNumber: { data: 1 },
                currentSelectedYourLanguages: { data: slots }, currentSelectedTargetLanguages: { data: slots } }),
        },
    });
    // On purpose: a tag name stands in for the icon component the type asks for; the test reads
    // only the button.
    const tree = runtime.render(LanguageSelectorOpenButton, { TurnedOnSvgComponent: unchecked<OpenButtonProps["TurnedOnSvgComponent"]>("svg"),
        is_turned_on, selector_key, target_key: "1" });
    // The kit's plain Button at the compact size (decided on 2026-11-25, H-05).
    const button = find(tree, node => node.type === kitStandIns.Button);
    assert.ok(button);
    const description = find(tree, node => node.props?.id !== undefined && node.props.id === button.props["aria-describedby"]);
    // The tooltip around the field: an element named "tooltip" that keeps the bubble's words (hookHarness).
    const tip = find(tree, node => node.type === "tooltip");
    // The mark that the side is on, drawn by the tag that stands in for the icon.
    const mark = find(tree, node => node.type === "svg");
    return { button, description, tip, mark };
}

// The swap button no longer says that the pair is translated both ways (#569): each language
// field says what its language is for, in both directions, as its tooltip and its description.
test("each language field is described by what its language is for, in both directions (#569)", async () => {
    for (const [selector_key, hint] of [["your_language", "main_page.your_language_hint"], ["target_language", "main_page.target_language_hint"]] as const) {
        const { button, description, tip } = await field(selector_key);
        // The tooltip opens beside the rail, on the pointer and on keyboard focus; no title attribute is left.
        assert.ok(tip, selector_key);
        assert.deepEqual([tip.props.title, tip.props.placement], [hint, "right"], selector_key);
        assert.ok(find(tip, node => node.type === kitStandIns.Button), "the tooltip is the field's");
        assert.equal(button.props.size, "compact", selector_key);
        assert.equal(button.props.title, undefined, selector_key);
        assert.ok(description, `${selector_key}: aria-describedby points at an element`);
        assert.equal(description.props.children, hint, selector_key);
        assert.equal(description.props.className, "visually_hidden", "the description takes no room in the rail");
        assert.match(button.props["aria-label"], /^main_page\.(your|target)_language: Japanese$/, "the name stays the role and the language");
    }
});

// #1364: the mark that the side is on (the mic for yours, the speaker for theirs) is always drawn
// and only hidden while the side is off, so its place is kept: the role beside it does not move
// when the switch turns on.
test("the mark that a language's side is on keeps its place while it is hidden (#1364)", async () => {
    for (const selector_key of ["your_language", "target_language"] as const) {
        assert.equal((await field(selector_key, false)).mark?.props.className, "category_svg", selector_key);
        assert.equal((await field(selector_key, true)).mark?.props.className, "category_svg is_turned_on", selector_key);
    }
    const mark = styleOf(readFileSync(new URL("./LanguageSelectorOpenButton.css.ts", import.meta.url), "utf8"), "category_svg");
    assert.match(mark, /display: "block",/);
    assert.match(mark, /visibility: "hidden",/);
    assert.match(mark, /\[`&\.\$\{is_turned_on\}`\]: \{ visibility: "visible" \}/);
    assert.doesNotMatch(mark, /display: "none"/);
});

type Slot = { language: string; country: string; enable: boolean };
interface FieldSetup {
    selector_key: OpenButtonProps["selector_key"];
    target_key?: string;
    targets?: Record<string, Slot>;
    opened?: { your_language: boolean; target_language: boolean; target_key: string };
}

// A field drawn with the real language names, its slots and which list is open as the test says.
async function fieldOf({ selector_key, target_key = "1", targets = slots[1], opened = { your_language: false, target_language: false, target_key: "1" } }: FieldSetup) {
    const runtime = hooks(), requests: unknown[] = [];
    const { LanguageSelectorOpenButton } = await loadModule<OpenButtonModule>(new URL("./LanguageSelectorOpenButton.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: "en" } }) },
        "../../../../../../logics/common/languageNames.ts": languageNames,
        "@store": { useStore_IsOpenedLanguageSelector: () => ({ updateIsOpenedLanguageSelector: (value: unknown) => { requests.push(value); },
            currentIsOpenedLanguageSelector: { data: opened } }) },
        "@logics_main": {
            useIsMainPageCompactMode: () => ({ closeOverlay: () => { requests.push("close rail"); } }),
            useLanguageSettings: () => ({ currentSelectedPresetTabNumber: { data: 1 },
                currentSelectedYourLanguages: { data: slots }, currentSelectedTargetLanguages: { data: { 1: targets } } }),
        },
    });
    // On purpose: a tag name stands in for the icon component the type asks for.
    const tree = runtime.render(LanguageSelectorOpenButton, { TurnedOnSvgComponent: unchecked<OpenButtonProps["TurnedOnSvgComponent"]>("svg"),
        is_turned_on: true, selector_key, target_key });
    return { tree, requests, button: tree && find(tree, node => node.type === kitStandIns.Button) };
}

test("the open field's button closes its list; a closed one opens it, putting the rail away first", async () => {
    const open = await fieldOf({ selector_key: "target_language", opened: { your_language: false, target_language: true, target_key: "1" } });
    assert.equal(open.button?.props["aria-expanded"], true);
    open.button?.props.onClick();
    assert.deepEqual(open.requests, [{ your_language: false, target_language: false, target_key: "1" }], "closed, and the rail left as it is");
    // Another field of the same side is not the open one: it opens its own list.
    const other = await fieldOf({ selector_key: "target_language", target_key: "2", opened: { your_language: false, target_language: true, target_key: "1" },
        targets: { ...slots[1], "2": { language: "Korean", country: "South Korea", enable: true } } });
    assert.equal(other.button?.props["aria-expanded"], false);
    other.button?.props.onClick();
    assert.deepEqual(other.requests, ["close rail", { your_language: false, target_language: true, target_key: "2" }]);
});

test("with a second language to translate into, each field says which one it is; an unused slot draws nothing", async () => {
    const two = { ...slots[1], "2": { language: "Korean", country: "South Korea", enable: true } };
    const first = await fieldOf({ selector_key: "target_language", targets: two });
    assert.ok(find(first.tree, node => node.type === "p" && node.props.children === "main_page.target_language 1"));
    const second = await fieldOf({ selector_key: "target_language", target_key: "2", targets: two });
    assert.ok(find(second.tree, node => node.type === "p" && node.props.children === "main_page.target_language 2"));
    // A slot that is off (the third, here) has no field.
    const third = await fieldOf({ selector_key: "target_language", target_key: "3",
        targets: { ...two, "3": { language: "French", country: "France", enable: false } } });
    assert.equal(third.tree, null);
});

test("a language of a country says the country beside it, in its words and its name", async () => {
    const { button } = await fieldOf({ selector_key: "your_language" });
    assert.ok(button);
    assert.equal(button.props["aria-label"], "main_page.your_language: Japanese (Japan)");
    const words = (button.props.children as unknown[]).filter(child => find(child, node => node.props?.className === "selected_language"))
        .map(child => find(child, () => true)?.props.children);
    assert.deepEqual(words, ["Japanese", ["(", "Japan", ")"]]);
    // A language not read yet says it is loading.
    const loading = await fieldOf({ selector_key: "target_language", targets: { ...slots[1], "1": { language: "", country: "", enable: true } } });
    assert.equal(loading.button?.props["aria-label"], "main_page.target_language: common.loading");
});
