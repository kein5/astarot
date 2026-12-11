import { globalStyle, style } from "@vanilla-extract/css";
import { vars } from "../../theme/vars.css.ts";

// The forecast (#1925) is laid out as the readout's breakdown (ResourceBreakdown.css.ts): a name in
// bold, a legend under each bar, digits of one width. Its text keeps the color of what holds it (a
// tooltip's bubble, a dialog), where the state colors would be too faint to read: the swatches carry
// the colors.
export const body = style({
    display: "grid", gap: ".8rem", width: "min(30rem, 80vw)", minWidth: 0,
    fontSize: "1.2rem", lineHeight: 1.6, whiteSpace: "normal", fontVariantNumeric: "tabular-nums",
});

// In a tooltip, the switch's other words above the forecast.
export const tooltip = style({ display: "grid", gap: ".8rem" });
export const words = style({ whiteSpace: "pre-line" });

export const title = style({ margin: 0, fontWeight: 600 });
export const row = style({ display: "grid", gap: ".2rem", minWidth: 0 });
export const name = style({ margin: 0, fontWeight: 600 });
export const legend = style({ display: "flex", flexWrap: "wrap", gap: ".2rem 1.2rem", margin: 0, padding: 0, listStyle: "none" });
globalStyle(`${legend} li`, { display: "flex", alignItems: "center", gap: ".5rem", minWidth: 0, overflowWrap: "anywhere" });
export const swatch = style({ flexShrink: 0, width: ".9rem", height: ".9rem", borderRadius: ".2rem" });
// The marks of the bar in the legend, as they stand in it (UsageBar.css.ts).
const mark = { flexShrink: 0, width: ".2rem", height: "1.2rem", borderRadius: ".1rem" } as const;
export const line_swatch = style({ ...mark, background: vars.dark_200_color });
export const capacity_swatch = style({ ...mark, background: vars.vox_state_failed });
export const verdict = style({ display: "flex", alignItems: "center", gap: ".5rem", margin: 0, fontWeight: 600, overflowWrap: "anywhere" });
export const cpu = style({ margin: 0, fontWeight: 600 });
export const note = style({ margin: 0, overflowWrap: "anywhere" });
