import { style } from "@vanilla-extract/css";
import { vars } from "../../../../../../theme/vars.css.ts";

// The mark of the option recommended and its question mark, on one line with what it marks; the
// bubble is anchored to them (Hint.css.ts: [data-hint-host] is positioned).
export const mark = style({
    display: "inline-flex",
    alignItems: "center",
    flexWrap: "nowrap",
    verticalAlign: "middle",
});

// Under a choice's label: whether what is set is the one recommended, in the description's size.
export const status = style({
    display: "inline-flex",
    alignItems: "center",
    flexWrap: "wrap",
    gap: ".4rem",
    color: vars.vox_description_text,
    fontSize: "1.2rem",
    lineHeight: 1.6,
});
