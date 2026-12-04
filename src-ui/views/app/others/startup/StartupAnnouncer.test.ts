import assert from "node:assert/strict";
import { test } from "vitest";
import i18next from "i18next";
import { findIn, hooks, loadModule } from "../../../../logics/test/hookHarness.ts";
import { readLocale } from "../../../../logics/test/locales.ts";

// The main page is inert while the engine starts, which hides it from screen readers too. This
// live region, outside it and off screen, says that the app is starting; the steps stay on screen only.
const VisuallyHidden = () => null;
const announce = async (language = "en") => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation: readLocale(language) } } });
    const t = i18n.t.bind(i18n);
    const { StartupAnnouncer } = await loadModule<typeof import("./StartupAnnouncer.tsx")>(new URL("./StartupAnnouncer.tsx", import.meta.url), hooks(), {
        "@useI18n": { useI18n: () => ({ t }) },
        "@radix-ui/react-visually-hidden": { VisuallyHidden },
    });
    return { tree: StartupAnnouncer(), t };
};

for (const language of ["en", "ja"]) test(`${language}: the announcement says the app is starting`, async () => {
    const { tree, t } = await announce(language);
    // Off screen, as Radix keeps it: the paragraph itself is the hidden element.
    assert.equal(tree.type, VisuallyHidden);
    assert.equal(tree.props.asChild, true);
    const region = findIn(tree, node => node.type === "p", "live region");
    assert.equal(region.props.role, "status");
    assert.equal(region.props.children, t("studio.startup_status"));
});
