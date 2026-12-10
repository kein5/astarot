import { globalStyle, style } from "@vanilla-extract/css";
import { vars } from "../../theme/vars.css.ts";

// The breakdown is laid out as the flow panel's GPU memory (IoFlowView.css.ts): a name in bold, the
// figures in the secondary text's colour with digits of one width, a legend under each bar.
export const body = style({ display: "grid", gap: "1.2rem", minWidth: 0 });

export const state = style({ margin: 0, color: vars.vox_secondary_text });

// The level, in its state colour: a dot and its word, and a sentence that says what it means.
export const level = style({ display: "grid", gap: ".2rem" });
export const level_word = style({ display: "flex", alignItems: "center", gap: ".6rem", margin: 0, fontWeight: 600 });
export const dot = style({
    flexShrink: 0, width: ".9rem", height: ".9rem", borderRadius: "50%", background: vars.vox_state_active,
    selectors: {
        [`${level}[data-usage-level="over_line"] &`]: { background: vars.vox_state_warning },
        [`${level}[data-usage-level="nearly_full"] &`]: { background: vars.vox_state_failed },
    },
});
globalStyle(`${level}[data-usage-level="over_line"] ${level_word}`, { color: vars.vox_state_warning });
globalStyle(`${level}[data-usage-level="nearly_full"] ${level_word}`, { color: vars.vox_state_failed });
export const level_note = style({ margin: 0, fontSize: "1.2rem", color: vars.vox_secondary_text, overflowWrap: "anywhere" });

export const rows = style({ display: "grid", gap: "1.2rem", margin: 0, padding: 0, listStyle: "none" });
export const row = style({ display: "grid", gap: ".3rem", minWidth: 0 });
export const head = style({ display: "flex", flexWrap: "wrap", alignItems: "baseline", gap: ".2rem 1rem", margin: 0 });
export const name = style({ fontWeight: 600 });
export const device = style({ minWidth: 0, fontSize: "1.2rem", color: vars.vox_secondary_text, overflowWrap: "anywhere" });
export const app = style({ margin: 0, fontVariantNumeric: "tabular-nums" });

// The legend of the bar: one item per part, its swatch in the bar's colour.
export const parts = style({
    display: "flex", flexWrap: "wrap", gap: ".2rem 1.2rem", margin: 0, padding: 0, listStyle: "none",
    fontSize: "1.2rem", color: vars.vox_secondary_text, fontVariantNumeric: "tabular-nums",
});
globalStyle(`${parts} li`, { display: "flex", alignItems: "center", gap: ".5rem" });
export const swatch = style({ flexShrink: 0, width: ".9rem", height: ".9rem", borderRadius: ".2rem" });

// The memory's whole use and its line; in the state colours once it is nearly full or the app is
// past the line, as the level says.
export const fact = style({
    display: "flex", alignItems: "center", gap: ".5rem", margin: 0,
    fontSize: "1.2rem", color: vars.vox_secondary_text, fontVariantNumeric: "tabular-nums", overflowWrap: "anywhere",
    selectors: {
        '&[data-over="true"]': { color: vars.vox_state_warning },
        '&[data-full="true"]': { color: vars.vox_state_failed },
    },
});
// The line's mark in the legend, as it stands in the bar.
export const line_swatch = style({ flexShrink: 0, width: ".2rem", height: "1.2rem", borderRadius: ".1rem", background: "currentColor" });
