import { style } from "@vanilla-extract/css";
import { vars } from "../../../../../../theme/vars.css.ts";

// A change that waits for a restart (#1533): the tag and its sentence on one line that wraps, then
// "Restart now" under them, at the line's start.
export const offer = style({ display: "grid", gap: ".8rem", justifyItems: "start", padding: ".8rem 0" });
export const line = style({ display: "flex", flexWrap: "wrap", alignItems: "baseline", gap: ".4rem .8rem", minWidth: 0 });
export const text = style({ margin: 0, fontSize: "1.3rem", lineHeight: 1.6, color: vars.vox_description_text, overflowWrap: "anywhere" });
export const action = style({});
