import assert from "node:assert/strict";
import { test } from "vitest";
import i18next from "i18next";
import { findIn, hooks, loadModule } from "../../../../logics/test/hookHarness.ts";
import { readLocale } from "../../../../logics/test/locales.ts";

// The main page is inert while the engine starts, which hides it from screen readers too. This
// live region, outside it and off screen, says that the app is starting and which models it is
// fetching; the percentages stay on screen only.
const VisuallyHidden = () => null;
const announce = async (downloads: unknown[], language = "en") => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation: readLocale(language) } } });
    const t = i18n.t.bind(i18n);
    const { StartupAnnouncer } = await loadModule<typeof import("./StartupAnnouncer.tsx")>(new URL("./StartupAnnouncer.tsx", import.meta.url), hooks(), {
        "@useI18n": { useI18n: () => ({ t }) },
        "@radix-ui/react-visually-hidden": { VisuallyHidden },
        "../../../../logics/common/useStartupProgress": { useStartupProgress: () => ({ step: 2, downloads }) },
    });
    return { tree: StartupAnnouncer(), t };
};

for (const language of ["en", "ja"]) test(`${language}: the announcement says the app is starting, then each model it fetches`, async () => {
    const downloads = [{ kind: "translation", id: "m2m100_418M-ct2-int8", progress: 40 }];
    const { tree, t } = await announce(downloads, language);
    // Off screen, as Radix keeps it: the paragraph itself is the hidden element.
    assert.equal(tree.type, VisuallyHidden);
    assert.equal(tree.props.asChild, true);
    const region = findIn(tree, node => node.type === "p", "live region");
    assert.equal(region.props.role, "status");
    assert.equal(region.props.children, `${t("studio.startup_status")} ${t("studio.startup_download_translation", { id: "m2m100_418M-ct2-int8" })}`);
    assert.match(region.props.children, /m2m100_418M-ct2-int8/);
    // The percentage is not read out.
    assert.doesNotMatch(region.props.children, /40/);
});

test("with nothing to fetch it says only that the app is starting", async () => {
    const { tree, t } = await announce([]);
    assert.equal(findIn(tree, node => node.type === "p").props.children, t("studio.startup_status"));
});
