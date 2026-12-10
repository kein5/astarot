import { fallbackVar, style } from "@vanilla-extract/css";
import { vars } from "../../../../../theme/vars.css.ts";

// The dictionary's file in and out (#792): the buttons on one row, wrapping in a narrow window,
// and what the last one did under them.
export const files = style({
    display: "grid",
    gap: ".8rem",
    minWidth: 0,
});

// What the last one did: a line each, wrapping where it reads well.
export const status = style({ textWrap: "pretty" });

export const actions = style({
    display: "flex",
    flexWrap: "wrap",
    gap: ".8rem",
});

// A file at a URL (#2049): the field and its button on one line while they fit, the button under
// the field in a narrow window.
export const url = style({
    display: "flex",
    flexWrap: "wrap",
    alignItems: "flex-end",
    gap: ".8rem 1.2rem",
});

// The field's name above it, as the new term's fields have theirs (VocabularyList.css.ts).
export const urlField = style({
    display: "grid",
    gridTemplateColumns: "minmax(0, 1fr)",
    gap: ".4rem",
    flex: "1 1 24rem",
    minWidth: 0,
});

export const problem = style({
    color: fallbackVar(vars.vox_state_warning, "#cb944f"),
});
