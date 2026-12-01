import type { VrPanelLayout } from "../../configs/config_page_setter/settingTypes.ts";
import { codec, numbers, object, optional, count } from "./decode.ts";

// Where the VR panel draws each of its windows in its one off-screen page (layout_json in
// native/vr-overlay/src/engine.rs): the page's size, and a rectangle [x, y, width, height] for
// each window. The panel takes them apart as it draws (VrApp.tsx), with no error page to fall to.
const rectangle = numbers(4);
export const vrPanelLayoutShape = object({
    atlas: numbers(2),
    regions: object({ panel: rectangle, launcher: rectangle, popup: rectangle, toolbar: rectangle, tooltip: rectangle }),
    tooltip_epoch: optional(count),
});

// /get/data/vr_panel_layout, and /run/vr_panel_layout when the log's size changes it.
export const vrPanelLayout = codec<VrPanelLayout>(vrPanelLayoutShape);
