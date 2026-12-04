import { globalStyle, style } from "@vanilla-extract/css";

export const container = style({
    display: "flex",
    flexDirection: "column",
});

// That the hotkeys wait while this page is shown is a state of this session: a readout, as on the
// Hotkeys page (#614).
export const paused_notice = style({
    margin: ".8rem 0 1.6rem",
});
// The notice is above the first slot, so its heading needs no room above it.
globalStyle(`${paused_notice} + * > [data-section-label]:first-child`, { paddingTop: 0 });
