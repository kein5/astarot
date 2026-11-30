import { fallbackVar, keyframes, style } from "@vanilla-extract/css";
import { vars } from "../../../theme/vars.css.ts";

// A band across the window under the title bar, over both pages: it is there only while Talk AI
// sends, so its place and tint say "something leaves the PC" before its words are read. The pages
// under it give it its height for that time (App.css.ts: they shrink in the column).
export const bar = style({
    width: "100%",
    flexShrink: 0,
    boxSizing: "border-box",
    display: "flex",
    flexWrap: "wrap",
    alignItems: "center",
    gap: ".6rem 1.2rem",
    padding: ".6rem 1.6rem",
    background: fallbackVar(vars.vox_highlight_tint, "rgba(164, 122, 245, .14)"),
    borderBottom: `.1rem solid ${fallbackVar(vars.vox_state_active, "#a47af5")}`,
    color: fallbackVar(vars.dark_basic_text_color, "#fafafc"),
});

const breathe = keyframes({ "0%, 100%": { opacity: 1 }, "50%": { opacity: 0.35 } });

// A filled dot in the active colour while sending, as a recording light; a hollow ring that
// breathes while connecting, so the two differ in shape as well as in words (#1499). Where motion
// is reduced the ring stays still.
export const mark = style({
    width: ".9rem",
    height: ".9rem",
    borderRadius: "50%",
    flexShrink: 0,
    boxSizing: "border-box",
    background: fallbackVar(vars.vox_state_active, "#a47af5"),
    selectors: {
        '&[data-state="connecting"]': {
            background: "transparent",
            border: `.2rem solid ${fallbackVar(vars.vox_state_warning, "#e0b25c")}`,
            animation: `${breathe} 1.6s ease-in-out infinite`,
        },
    },
    "@media": { "(prefers-reduced-motion: reduce)": { animation: "none" } },
});

export const words = style({
    flex: "1 1 20rem",
    minWidth: 0,
    margin: 0,
    display: "flex",
    flexWrap: "wrap",
    alignItems: "center",
    gap: ".2rem 1rem",
    fontSize: "1.3rem",
    lineHeight: 1.5,
});

export const name = style({ fontWeight: 600 });

// The shared screen: a screen mark before its words.
export const screen = style({ display: "inline-flex", alignItems: "center", gap: ".4rem" });

export const screenMark = style({
    width: "1.4rem",
    height: "1.4rem",
    flexShrink: 0,
    fill: "none",
    stroke: "currentColor",
    strokeWidth: 1.4,
    strokeLinecap: "round",
});

export const actions = style({ display: "flex", flexWrap: "wrap", alignItems: "center", gap: ".6rem", flexShrink: 0 });
