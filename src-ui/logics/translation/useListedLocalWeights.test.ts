import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { ctranslate2_weight_type_status } from "../ui_configs.ts";
import * as localModelListModule from "./localModelList.ts";
import type { TranslationCatalog } from "../main/setupNeeds.ts";

// The local weights that Settings → Translation lists, as the translation catalog's built-in entries
// read them (#565): the same rule (localModelList.ts, tested there) over the same three values, the
// weight list and the selected weight from the translation settings, and the download catalog.
const DEFAULT = "m2m100_418M-ct2-int8";
const NLLB = "nllb-200-distilled-600M-ct2-int8";
const published = (...ids: string[]): TranslationCatalog => ({ models: ids.map(id => ({ id, target: "translation" })) });

const listed = async (selected: string, catalog: TranslationCatalog | null, downloaded: string[] = []) => {
    const rows = [...ctranslate2_weight_type_status.map(weight => ({ ...weight, is_downloaded: downloaded.includes(weight.id) })),
        { id: "user:tr-0", is_custom: true, is_downloaded: true }];
    const { useListedLocalWeights } = await loadModule<typeof import("./useListedLocalWeights.ts")>(new URL("./useListedLocalWeights.ts", import.meta.url), hooks(), {
        "@logics_configs": { useTranslation: () => ({ currentCTranslate2WeightTypeStatus: { data: rows }, currentSelectedCTranslate2WeightType: { data: selected } }) },
        "../voice/useModelDownloads": { useModelDownloads: () => ({ catalog }) },
        "./localModelList": localModelListModule,
    });
    return useListedLocalWeights();
};

test("the listed weights are the ids of the model list's rows: offered, downloaded, selected and the user's", async () => {
    // The catalog offers the default model; NLLB is listed only because it is the selected one.
    assert.deepEqual([...await listed(NLLB, published("m2m100-418m-onnx-int8"))].sort(), [DEFAULT, NLLB, "user:tr-0"].sort());
    // With nothing offered, NLLB stays while it is downloaded and goes once it is neither downloaded
    // nor selected.
    assert.deepEqual([...await listed(DEFAULT, published(), [NLLB])].sort(), [DEFAULT, NLLB, "user:tr-0"].sort());
    assert.deepEqual([...await listed(DEFAULT, published())].sort(), [DEFAULT, "user:tr-0"].sort());
});

test("while the download catalog is unknown, only the selected weight and the user's are listed", async () => {
    assert.deepEqual([...await listed(DEFAULT, null)].sort(), [DEFAULT, "user:tr-0"].sort());
});
