import { fallbackVar, globalStyle, style } from "@vanilla-extract/css";
import { vars } from "../theme/vars.css.ts";

// The Talk AI sending pill (#1501): one line in a window of its own, over a transparent page, in the
// sending band's tint and line (TalkAiIndicator.css.ts) on the app's canvas, so it stays readable
// over a bright game.

globalStyle("html, body, #root", { margin: 0, height: "100%", background: "transparent", overflow: "hidden" });

export const pill = style({
    display: "flex", alignItems: "center", gap: ".8rem", height: "100%", boxSizing: "border-box",
    padding: ".4rem .6rem .4rem 1.2rem", fontSize: "1.3rem",
    background: fallbackVar(vars.vox_canvas, "#1a1124"),
    boxShadow: `inset 0 0 0 100vmax ${fallbackVar(vars.vox_highlight_tint, "rgba(164, 122, 245, .14)")}`,
    color: fallbackVar(vars.dark_basic_text_color, "#fafafc"),
    border: `.1rem solid ${fallbackVar(vars.vox_state_active, "#a47af5")}`,
    borderRadius: "999px",
});

// A filled dot in the active colour, as a recording light; the words say the same.
export const mark = style({
    width: ".8rem", height: ".8rem", borderRadius: "50%", flexShrink: 0,
    background: fallbackVar(vars.vox_state_active, "#a47af5"),
});

export const words = style({
    flex: 1, minWidth: 0, margin: 0, display: "flex", gap: ".8rem", whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis",
});

export const title = style({ fontWeight: 600 });

export const stop = style({ flexShrink: 0 });
