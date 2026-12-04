import { loadModule } from "./hookHarness.ts";
import type { HookRuntime } from "./hookHarness.ts";

// A model catalog's page (ModelDownloads.tsx, OcrModels.tsx) with the cards and the review the
// pages share (catalogCard.tsx, #1332), both loaded with the test's stand-ins. The shared module sits
// beside ModelDownloads.tsx, so chat reading's page names it, and the catalog's layout, from its own
// folder; the stand-in the test gives for the layout serves both.
const SHARED = new URL("../../views/app/config_page/setting_section/setting_box/advanced_settings/catalogCard.tsx", import.meta.url);

export const loadCatalogPage = async <M>(url: URL, runtime: HookRuntime, imports: Record<string, unknown> = {}): Promise<M> => {
    const layout = imports["./catalogLayout"] ?? imports["../advanced_settings/catalogLayout"];
    const card = await loadModule(SHARED, runtime, { ...imports, ...(layout !== undefined && { "./catalogLayout": layout }) });
    const fromOcr = url.href.includes("/setting_box/ocr/");
    return loadModule<M>(url, runtime, { ...imports, [fromOcr ? "../advanced_settings/catalogCard" : "./catalogCard"]: card });
};
