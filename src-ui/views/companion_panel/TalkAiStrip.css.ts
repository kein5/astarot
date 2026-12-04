import { fallbackVar, globalStyle, style } from "@vanilla-extract/css";
import { vars } from "../theme/vars.css.ts";

// Talk AI's strip at the top of the control panel (#1501): the sending band's tint and line
// (TalkAiIndicator.css.ts), so it reads as "something leaves the PC" before its words are read.

export const strip = style({
    display: "flex", flexDirection: "column", gap: ".6rem", padding: ".8rem 1rem", flexShrink: 0,
    background: fallbackVar(vars.vox_highlight_tint, "rgba(164, 122, 245, .14)"),
    border: `.1rem solid ${fallbackVar(vars.vox_state_active, "#a47af5")}`,
    borderRadius: fallbackVar(vars.vox_radius, ".8rem"),
});

export const title = style({ display: "flex", alignItems: "center", gap: ".6rem", margin: 0, fontSize: "1.3rem", fontWeight: 600 });

// A filled dot in the active colour, as a recording light; the words say the same.
export const mark = style({
    width: ".8rem", height: ".8rem", borderRadius: "50%", flexShrink: 0,
    background: fallbackVar(vars.vox_state_active, "#a47af5"),
});

export const words = style({ display: "flex", flexWrap: "wrap", gap: ".2rem .8rem", margin: 0, fontSize: "1.3rem", lineHeight: 1.45 });

export const partner = style({ fontWeight: 600 });

export const item = style({});

// The virtual microphone is said apart: others in VRChat hear the answer.
globalStyle(`${item}[data-sent="virtual_mic"]`, { fontWeight: 600 });

export const actions = style({ display: "flex", flexWrap: "wrap", gap: ".6rem" });

// A proxy session's state mark (ProxyStateMark.tsx, #1565): lines in the text's colour, beside the
// state's words.
export const stateMark = style({
    width: "1.4rem", height: "1.4rem", flexShrink: 0, fill: "none", stroke: "currentColor", strokeWidth: 1.5,
    strokeLinecap: "round", strokeLinejoin: "round", verticalAlign: "-0.2rem",
});

export const state = style({ display: "inline-flex", alignItems: "center", gap: ".4rem" });
