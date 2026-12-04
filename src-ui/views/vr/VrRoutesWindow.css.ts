import { globalStyle, style } from "@vanilla-extract/css";
import { vars } from "../theme/vars.css.ts";

// The route window (#1077), in the pop-up's place (vr_layout.json: 720x640, its body 720x584).
// "Stop all" and the presets on the first row, then what the user sends on the left and what the
// user receives on the right. Every laser target is at least 56px tall (DESIGN.md). Sizes take the
// VR steps: 16px (small text), 19px (names), 22px (titles).
export const body = style({});
export const top = style({});
export const stop_all = style({});
export const is_idle = style({});
export const stop_icon = style({});
export const presets = style({});
export const preset = style({});
export const is_on = style({});
export const is_disabled = style({});
export const locked = style({});
export const sides = style({});
export const column = style({});
export const side = style({});
export const pair = style({});
export const pair_side = style({});
export const pair_languages = style({});
export const group = style({});
export const input = style({});
export const input_icon = style({});
export const route = style({});
export const translate = style({});
export const translate_icon = style({});
export const arrow = style({});
export const output = style({});
export const output_icon = style({});
export const output_label = style({});
export const status = style({});
export const volumes = style({});
export const volume = style({});
export const volume_icon = style({});
export const level = style({});
// The class is named switch; the name is a word of the language, so it is exported as switch_.
export const switch_ = style({}, "switch");

globalStyle(body, {
    flex: 1, minWidth: 0, minHeight: 0, display: "flex", flexDirection: "column", gap: "10px",
    padding: "12px 16px 14px", boxSizing: "border-box", color: vars.dark_basic_text_color,
});
globalStyle(`${body} button`, { touchAction: "manipulation", cursor: "pointer" });
globalStyle(`${body} button:focus-visible`, { outline: `3px solid ${vars.primary_100_color}`, outlineOffset: "-3px" });
// The VR pointer on a control (VrApp's VrPointerHover).
globalStyle(`${body} button[data-vr-hover]`, { boxShadow: `inset 0 0 0 3px ${vars.primary_300_color}` });
globalStyle(`${body} button[aria-disabled="true"]`, { cursor: "default" });
globalStyle(`${body} button[aria-disabled="true"][data-vr-hover]`, { boxShadow: "none" });
globalStyle(`${body} button:active:not([aria-disabled="true"])`, { backgroundColor: vars.primary_600_color, color: vars.vox_on_primary });

// ---- Stop all and the presets ----
globalStyle(top, { display: "flex", gap: "8px", flexShrink: 0 });
// The widest, first and reddest control: the stop of the top bar's look (red words, half strength
// while nothing runs), never locked.
globalStyle(stop_all, {
    width: "176px", minHeight: "64px", flexShrink: 0, display: "flex", alignItems: "center", justifyContent: "center", gap: "10px",
    borderRadius: "14px", backgroundColor: vars.dark_825_color, color: vars.vox_state_failed,
    boxShadow: `inset 0 0 0 2px ${vars.vox_state_failed}`, fontSize: "19px", fontWeight: 700,
});
globalStyle(`${stop_all}.${is_idle}`, { opacity: 0.55 });
globalStyle(stop_icon, { width: "26px", height: "26px", flexShrink: 0, fill: "currentColor", color: "currentColor" });
globalStyle(presets, { flex: 1, minWidth: 0, display: "grid", gridTemplateColumns: "repeat(4, minmax(0, 1fr))", gap: "8px" });
globalStyle(preset, {
    minHeight: "64px", padding: "4px 8px", borderRadius: "12px", backgroundColor: vars.dark_750_color, color: vars.dark_basic_text_color,
    fontSize: "16px", fontWeight: 700, lineHeight: 1.2, textAlign: "center", wordBreak: "keep-all", overflowWrap: "anywhere",
});
globalStyle(`${preset}.${is_on}`, { backgroundColor: vars.primary_800_color, boxShadow: `inset 0 0 0 2px ${vars.primary_300_color}` });
globalStyle(`${preset}[aria-disabled="true"]`, { opacity: 0.55 });

globalStyle(locked, { margin: 0, fontSize: "16px", color: vars.primary_200_color, flexShrink: 0 });

// ---- The two sides ----
globalStyle(sides, { flex: 1, minHeight: 0, display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: "16px" });
globalStyle(column, { minWidth: 0, minHeight: 0, display: "flex", flexDirection: "column", gap: "6px" });
globalStyle(side, { minWidth: 0, display: "flex", flexDirection: "column", gap: "6px" });
// The side's heading is its language pair, a button that opens the language window.
globalStyle(pair, {
    minHeight: "56px", display: "flex", alignItems: "center", gap: "10px", padding: "0 12px", borderRadius: "12px",
    backgroundColor: vars.dark_850_color, color: vars.dark_basic_text_color, textAlign: "left",
});
globalStyle(pair_side, { flexShrink: 0, fontSize: "22px", fontWeight: 700 });
globalStyle(pair_languages, {
    minWidth: 0, fontSize: "16px", fontWeight: 600, color: vars.primary_200_color,
    overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap",
});
globalStyle(group, { display: "flex", flexDirection: "column", gap: "6px" });
// The input the routes under it start from.
globalStyle(input, {
    margin: "4px 0 0", display: "flex", alignItems: "center", gap: "8px", fontSize: "16px", fontWeight: 600, color: vars.primary_300_color,
});
globalStyle(input_icon, { width: "20px", height: "20px", flexShrink: 0, fill: "currentColor", color: "currentColor" });

// ---- A route ----
globalStyle(route, { display: "flex", alignItems: "center", gap: "4px" });
// The translation on the way: a small switch before the output, lilac while it translates.
globalStyle(translate, {
    width: "56px", height: "56px", flexShrink: 0, display: "flex", alignItems: "center", justifyContent: "center",
    borderRadius: "12px", backgroundColor: vars.dark_825_color, color: vars.dark_400_color,
    boxShadow: `inset 0 0 0 2px ${vars.dark_600_color}`,
});
globalStyle(`${translate}.${is_on}`, { backgroundColor: vars.primary_800_color, color: vars.primary_100_color, boxShadow: `inset 0 0 0 2px ${vars.primary_300_color}` });
globalStyle(`${translate}[aria-disabled="true"]`, { opacity: 0.45 });
globalStyle(translate_icon, { width: "28px", height: "28px", fill: "currentColor", color: "currentColor" });
globalStyle(arrow, { flexShrink: 0, fontSize: "19px", color: vars.dark_400_color });
// The output and the route's own switch: the whole row turns the route.
globalStyle(output, {
    flex: 1, minWidth: 0, minHeight: "56px", display: "flex", alignItems: "center", gap: "10px", padding: "4px 12px",
    borderRadius: "12px", backgroundColor: vars.dark_850_color, color: vars.dark_basic_text_color, textAlign: "left",
});
globalStyle(`${output}.${is_on}`, { backgroundColor: vars.primary_800_color });
globalStyle(`${output}.${is_disabled}`, { opacity: 0.55 });
globalStyle(output_icon, { width: "26px", height: "26px", flexShrink: 0, fill: "currentColor", color: "currentColor" });
globalStyle(output_label, {
    flex: 1, minWidth: 0, display: "flex", flexDirection: "column", fontSize: "19px", fontWeight: 600, lineHeight: 1.2, overflowWrap: "anywhere",
});
globalStyle(status, { fontSize: "16px", fontWeight: 400, color: vars.vox_state_warning });
globalStyle(switch_, { position: "relative", width: "56px", height: "32px", flexShrink: 0, borderRadius: "16px", backgroundColor: vars.dark_600_color });
globalStyle(`${switch_}::after`, {
    content: '""', position: "absolute", top: "4px", left: "4px", width: "24px", height: "24px", borderRadius: "50%", backgroundColor: vars.dark_400_color,
});
globalStyle(`${switch_}.${is_on}`, { backgroundColor: vars.primary_500_color });
globalStyle(`${switch_}.${is_on}::after`, { left: "auto", right: "4px", backgroundColor: vars.dark_basic_text_color });

// ---- The output volumes (#1837) ----
// Both outputs on one row at the foot of the receive side: each its mark, then small, medium and
// large, the one in use lilac. Every step is a 56px laser target.
globalStyle(volumes, { marginTop: "auto", display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: "12px" });
globalStyle(volume, { minWidth: 0, display: "flex", alignItems: "center", gap: "4px" });
globalStyle(volume_icon, { width: "26px", height: "26px", flexShrink: 0, marginRight: "2px", fill: "currentColor", color: vars.primary_300_color });
globalStyle(level, {
    flex: 1, minWidth: 0, minHeight: "56px", padding: "0 2px", borderRadius: "12px", backgroundColor: vars.dark_850_color,
    color: vars.dark_basic_text_color, fontSize: "16px", fontWeight: 700, lineHeight: 1.2, textAlign: "center", overflowWrap: "anywhere",
});
globalStyle(`${level}.${is_on}`, { backgroundColor: vars.primary_800_color, boxShadow: `inset 0 0 0 2px ${vars.primary_300_color}` });
