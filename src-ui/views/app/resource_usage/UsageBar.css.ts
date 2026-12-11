import { style, styleVariants } from "@vanilla-extract/css";
import { vars } from "../../theme/vars.css.ts";

// The bar is the flow panel's GPU bar (IoFlowView.css.ts), with room above and below the track for
// the line's mark, which stands out of it so that it shows over any colour.
export const bar = style({ position: "relative", display: "block", padding: ".3rem 0" });

export const track = style({ display: "flex", height: "1rem", overflow: "hidden", borderRadius: ".2rem", background: vars.vox_canvas });

export const segment = style({
    height: "100%",
    "@media": { "(prefers-reduced-motion: no-preference)": { transition: "width 200ms" } },
});

// What a switch would add (#1925) is striped, whatever its color, so it stands apart from what is
// on also where colors are hard to tell apart.
const added = "repeating-linear-gradient(135deg, transparent 0 .25rem, rgb(0 0 0 / .3) .25rem .45rem)";

// The app's parts in the flow panel's colours, and the other programs in the border's grey. In a
// forecast (#1925), what is on in the secondary text's grey and what a switch would add in the
// active state's color, past the limit in the warning color and past the whole memory in the
// failure color, as the readout's level says them.
export const tone = styleVariants({
    speech: { background: "#e0a656" },
    conversion: { background: "#f08cc2" },
    other: { background: "#5b92ff" },
    others: { background: vars.vox_border },
    in_use: { backgroundColor: vars.vox_secondary_text },
    in_use_past: { backgroundColor: vars.vox_state_failed },
    candidate: { backgroundColor: vars.vox_state_active, backgroundImage: added },
    over_line: { backgroundColor: vars.vox_state_warning, backgroundImage: added },
    past: { backgroundColor: vars.vox_state_failed, backgroundImage: added },
});

// The line left for VRChat: a mark across the track in the text's colour, in the warning colour
// once the app is past it.
export const line = style({
    position: "absolute", top: 0, bottom: 0, width: ".2rem", marginLeft: "-.1rem", borderRadius: ".1rem",
    background: vars.dark_200_color,
    selectors: { '&[data-over="true"]': { background: vars.vox_state_warning } },
});

// Where the whole memory ends (#1925): a mark in the failure color, as what runs past it is.
export const capacity = style({
    position: "absolute", top: 0, bottom: 0, width: ".2rem", marginLeft: "-.1rem", borderRadius: ".1rem",
    background: vars.vox_state_failed,
});
