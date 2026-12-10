import { globalStyle, style } from "@vanilla-extract/css";
import { vars } from "../../../../theme/vars.css.ts";

// A block of the rail's foot, above the settings button (OpenSettings.css.ts): its own hairline on
// top, so the figures do not read as the end of the scrolling switches.
export const container = style({
    flexShrink: 0,
    width: "100%",
    display: "flex",
    padding: ".6rem 1rem",
    borderTop: `.1rem solid ${vars.dark_850_color}`,
    backgroundColor: vars.vox_rail,
});

// The kit's plain Button, as wide as the rail, its figures from the left. The level's colour is a
// stripe at its start: lilac within the lines, the warning colour past the line left for VRChat,
// the failure colour when a memory is nearly full; none until the first reading.
export const button = style({
    width: "100%",
    minHeight: "auto",
    flexDirection: "column",
    alignItems: "stretch",
    gap: ".2rem",
    padding: ".5rem .8rem",
    borderLeftWidth: ".4rem",
    fontSize: "1.2rem",
    fontWeight: 400,
    textAlign: "start",
    selectors: {
        '&[data-level="within"]': { borderLeftColor: vars.vox_state_active },
        '&[data-level="over_line"]': { borderLeftColor: vars.vox_state_warning },
        '&[data-level="nearly_full"]': { borderLeftColor: vars.vox_state_failed },
        '&[data-compact="true"]': { padding: ".4rem .4rem .4rem .5rem", alignItems: "center", textAlign: "center" },
    },
});

// Each figure under its short name, side by side; in the icon rail, the one figure.
export const figures = style({ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(0, 1fr))", gap: ".6rem", minWidth: 0 });
export const figure = style({ display: "grid", gap: 0, minWidth: 0 });
// The short names in the smallest step, told from the figures by their colour.
export const label = style({ fontSize: "1.2rem", color: vars.vox_secondary_text, letterSpacing: ".02em" });
export const value = style({ fontVariantNumeric: "tabular-nums", whiteSpace: "nowrap", color: vars.dark_200_color });
export const state = style({ color: vars.vox_secondary_text });

// Past the line or nearly full, the level's words under the figures, in its colour.
export const level = style({ fontWeight: 600, overflowWrap: "anywhere" });
globalStyle(`${button}[data-level="over_line"] ${level}`, { color: vars.vox_state_warning });
globalStyle(`${button}[data-level="nearly_full"] ${level}`, { color: vars.vox_state_failed });

// The breakdown beside the rail: as wide as it needs up to a column of text, never wider than the
// window.
export const panel = style({ display: "grid", gap: ".8rem", width: "30rem", maxWidth: "calc(100vw - 4rem)" });
export const title = style({ margin: 0, fontWeight: 600, fontSize: "1.4rem" });
