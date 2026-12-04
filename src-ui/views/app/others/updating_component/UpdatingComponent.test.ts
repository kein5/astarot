import assert from "node:assert/strict";
import { test } from "vitest";
import i18next from "i18next";
import { findIn, hooks, loadModule } from "../../../../logics/test/hookHarness.ts";
import { readLocale } from "../../../../logics/test/locales.ts";

// The screen the app shows while it updates itself: the mark, a progress ring with no amount (the
// update reports none) and the words.
const CircularProgress = () => null;
for (const language of ["en", "ja"]) test(`${language}: while updating, the screen says so under a progress ring with no amount`, async () => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation: readLocale(language) } } });
    const t = i18n.t.bind(i18n);
    const { UpdatingComponent } = await loadModule<typeof import("./UpdatingComponent.tsx")>(new URL("./UpdatingComponent.tsx", import.meta.url), hooks(), {
        "@useI18n": { useI18n: () => ({ t }) },
        "@common_components": { CircularProgress },
        "@images/brand/icon-small.svg": "icon-small.svg",
    });
    const tree = UpdatingComponent();
    const words = findIn(tree, node => node.type === "p").props.children;
    assert.equal(words, t("main_page.updating"));
    assert.notEqual(words, "main_page.updating");
    const ring = findIn(tree, node => node.type === CircularProgress, "progress ring");
    assert.equal(ring.props.variant, undefined);
    assert.equal(ring.props.value, undefined);
    // The ring is drawn large, in the primary color.
    assert.deepEqual([ring.props.size, ring.props.sx], ["20rem", { color: "var(--primary_300_color)" }]);
    // The mark is decoration: the words say what is happening.
    const mark = findIn(tree, node => node.type === "img");
    assert.deepEqual([mark.props.src, mark.props.alt], ["icon-small.svg", ""]);
});
