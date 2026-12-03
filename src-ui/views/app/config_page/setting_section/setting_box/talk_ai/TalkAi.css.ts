import { fallbackVar, keyframes, style } from "@vanilla-extract/css";
import { vars } from "../../../../../theme/vars.css.ts";

// The Talk AI page: its sections stacked as the other pages' are, spaced by their headings.
export const container = style({ display: "flex", flexDirection: "column" });

export const section = style({ display: "flex", flexDirection: "column", gap: "1.2rem", minWidth: 0 });

// A section's rows on one settings group's ground (#1233): the readout, the rows and the buttons.
export const group = style({ display: "flex", flexDirection: "column", gap: "1.2rem", minWidth: 0 });

// The conversation's phase in words, in an environment readout whose tone repeats them (DESIGN.md
// "Roles in settings").
export const status = style({ margin: 0 });

// The partner chosen, named beside Start (#1540).
export const partner = style({ margin: 0, fontSize: "1.4rem", lineHeight: 1.5, fontWeight: 500 });

// A short line about what applies now, beside the controls it is about.
export const note = style({
    margin: 0,
    display: "flex",
    flexWrap: "wrap",
    alignItems: "center",
    gap: ".8rem 1.2rem",
    fontSize: "1.3rem",
    lineHeight: 1.5,
    color: fallbackVar(vars.vox_description_text, "#adbed6"),
});

// What a disabled button waits for, under it in the control column at the rows' right end (#1096).
export const reason = style({
    margin: 0,
    textAlign: "end",
    fontSize: "1.3rem",
    lineHeight: 1.5,
    color: fallbackVar(vars.vox_description_text, "#adbed6"),
});

export const problem = style({
    margin: 0,
    fontSize: "1.3rem",
    lineHeight: 1.5,
    color: fallbackVar(vars.vox_state_failed, "#f08a8a"),
});

// The consent's own checkbox in a dialog (a native input, D-16).
export const check = style({
    display: "flex",
    alignItems: "flex-start",
    gap: ".8rem",
    fontSize: "1.3rem",
    lineHeight: 1.5,
});

// The proxy conversation's transcript (#1564), a conversation of bubbles (decided on 2026-12-03):
// what was heard on the left, the proxy's answers on the right, as the main log puts what is
// received and what the user sends. Who said it and when are over the bubble, what became of an
// answer under it.
export const transcript = style({ margin: 0, padding: 0, listStyle: "none", display: "flex", flexDirection: "column", gap: "1.2rem", minWidth: 0 });

export const turn = style({
    display: "flex",
    flexDirection: "column",
    alignItems: "flex-start",
    alignSelf: "flex-start",
    gap: ".4rem",
    maxWidth: "min(80%, 64rem)",
    minWidth: 0,
    selectors: { '&[data-role="proxy"]': { alignItems: "flex-end", alignSelf: "flex-end" } },
});

export const turnMeta = style({
    margin: 0,
    display: "flex",
    alignItems: "center",
    flexWrap: "wrap",
    gap: ".4rem .8rem",
    fontSize: "1.2rem",
    lineHeight: 1.5,
});

// The bubble's corner nearest its speaker is the least round, so the side reads as who said it.
export const bubble = style({
    margin: 0,
    padding: ".8rem 1.2rem",
    border: `1px solid ${fallbackVar(vars.vox_border, "#4e3d5d")}`,
    borderRadius: "12px",
    borderStartStartRadius: "4px",
    background: fallbackVar(vars.vox_surface, "#332341"),
    fontSize: "1.4rem",
    lineHeight: 1.5,
    whiteSpace: "pre-wrap",
    overflowWrap: "anywhere",
    selectors: {
        [`${turn}[data-role="proxy"] &`]: {
            borderStartStartRadius: "12px",
            borderStartEndRadius: "4px",
            background: fallbackVar(vars.vox_highlight_tint, "#a47af529"),
        },
    },
});

export const outcome = style({ margin: 0, fontSize: "1.2rem", lineHeight: 1.5, color: fallbackVar(vars.vox_description_text, "#adbed6") });

export const time = style({ color: fallbackVar(vars.vox_description_text, "#adbed6"), fontVariantNumeric: "tabular-nums" });

export const who = style({ fontWeight: 500, color: vars.received_300_color });

// Three dots that rise one after another while something is under way (DESIGN.md "Motion": it
// shows that work runs). Under reduced motion they stay still, at full strength.
const typingDot = keyframes({
    "0%, 60%, 100%": { opacity: 0.35, transform: "translateY(0)" },
    "30%": { opacity: 1, transform: "translateY(-0.3rem)" },
});

export const typing = style({ display: "inline-flex", alignItems: "center", gap: ".5rem", minHeight: "2.1rem" });

export const dot = style({
    width: ".7rem",
    height: ".7rem",
    borderRadius: "50%",
    background: fallbackVar(vars.vox_description_text, "#adbed6"),
    animation: `${typingDot} 1.2s ${vars.vox_ease} infinite`,
    selectors: {
        "&:nth-child(2)": { animationDelay: ".15s" },
        "&:nth-child(3)": { animationDelay: ".3s" },
    },
    "@media": { "(prefers-reduced-motion: reduce)": { animation: "none" } },
});

// The reasons a start waits for, under Start in the control column and flush at its right end as
// the conversation's reason is; the button to the page a reason is set on comes under its words,
// at the same edge, never after them on their line (DESIGN.md "Where a button sits", #1096).
export const missing = style({
    margin: 0,
    marginBlockStart: ".6rem",
    padding: 0,
    listStyle: "none",
    display: "flex",
    flexDirection: "column",
    alignItems: "flex-end",
    gap: ".8rem",
    textAlign: "end",
    fontSize: "1.3rem",
    lineHeight: 1.5,
    color: fallbackVar(vars.vox_description_text, "#adbed6"),
});

export const missingItem = style({ display: "flex", flexDirection: "column", alignItems: "flex-end", gap: ".4rem", maxWidth: "100%" });
