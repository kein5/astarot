import { style } from "@vanilla-extract/css";
import { vars } from "../../../theme/vars.css.ts";

const RAIL = "24rem";
const ICON_RAIL = "7.2rem";

// The rail is a column: the logo, the scrolling switches and languages, and the settings
// button at the foot. The button is a flex child, so the scrolling part ends where it
// starts, whatever its size (no hand-added margins).
export const container = style({
    position: "relative",
    width: RAIL,
    minWidth: RAIL,
    height: "100%",
    display: "flex",
    flexDirection: "column",
    backgroundColor: vars.vox_rail,
});

export const isCompactMode = style({ width: ICON_RAIL, minWidth: ICON_RAIL });

// The opened rail never reaches the window's right edge: at a large UI size 24rem can be
// wider than a narrow window, which pushed the close button out of it and left no place
// outside the rail to press. A strip of conversation stays beside it.
const OVERLAY_RAIL = `min(${RAIL}, calc(100vw - 4.8rem))`;

// Opened from the icon rail in a narrow window: the full rail lies over the conversation,
// which keeps the width of the icon rail beside it.
export const isOverlay = style({
    zIndex: 40,
    width: OVERLAY_RAIL,
    minWidth: OVERLAY_RAIL,
    marginInlineEnd: `calc(${ICON_RAIL} - ${OVERLAY_RAIL})`,
    boxShadow: vars.vox_shadow_overlay,
});

// The track is quiet and the thumb stands out from it, so a rail that goes on below the
// window says so. Without overflow there is no thumb to see.
export const scrollContainer = style({
    flex: "1 1 auto",
    minHeight: 0,
    width: "100%",
    overflowY: "scroll",
    overflowX: "hidden",
    selectors: {
        "&::-webkit-scrollbar": { width: "0.8rem" },
        // The icon rail has 72px; its scrollbar takes less of them.
        [`${isCompactMode} &::-webkit-scrollbar`]: { width: ".6rem" },
        "&::-webkit-scrollbar-track": { backgroundColor: "transparent" },
        "&::-webkit-scrollbar-thumb": {
            backgroundColor: vars.dark_750_color,
            border: `.2rem solid ${vars.vox_rail}`,
            borderRadius: "0.4rem",
        },
        "&:hover::-webkit-scrollbar-thumb": { backgroundColor: vars.dark_650_color },
    },
});

// Closes the opened rail; in the logo row, where the top bar's toggle would be.
// Closing the opened rail is the kit's icon Button (SidebarSection.tsx); this class places it at
// the rail's top right, level with the top bar.
export const closeOverlay = style({
    position: "absolute",
    top: `calc((${vars.main_page_topbar_height} - 4rem) / 2)`,
    right: ".8rem",
});

export const closeOverlaySvg = style({ width: "1.2rem", height: "2rem" });

// Stop and mute on the opened rail (#1523): it lies over the top bar's, so it carries its own, the
// kit's compact buttons as the top bar draws them, in a row under the logo row and above the
// switches. The short words, as the top bar's at the default window size; the row wraps, mute
// under stop, before a word is cut.
export const stop_actions = style({
    display: "flex",
    flexWrap: "wrap",
    alignItems: "center",
    gap: ".6rem .8rem",
    flexShrink: 0,
    padding: "0 1.2rem 1.2rem",
});
export const stop = style({ flexShrink: 0 });
export const muted_badge = style({
    padding: ".1rem .6rem",
    borderRadius: ".4rem",
    fontSize: "1.2rem",
    color: vars.dark_1000_color,
    background: vars.vox_state_warning,
});
export const long = style({ display: "none" });
export const short = style({ fontVariantNumeric: "tabular-nums" });
