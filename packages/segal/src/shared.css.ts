import type { StyleRule } from "@vanilla-extract/css";
import { vars } from "./theme.css.ts";

// Pieces every control of the kit shares (#452). They are plain objects, not classes, so each
// recipe puts them where it needs them.

// Keyboard focus: a light lilac ring outside the control, visible on the canvas, the rail and
// the surface (brandPalette.test.ts checks 3:1 on all three).
export const focusRing = {
    outline: `.2rem solid ${vars.vox_focus}`,
    outlineOffset: ".2rem",
} as const;

// Colour changes follow DESIGN.md "Motion"; root.css shortens every transition for reduced motion.
export const colourTransition = [
    `background-color ${vars.vox_motion_fast} ${vars.vox_ease}`,
    `border-color ${vars.vox_motion_fast} ${vars.vox_ease}`,
    `color ${vars.vox_motion_fast} ${vars.vox_ease}`,
].join(", ");

// A control that cannot be used keeps its place and its words, only dimmer: half, as in
// shadcn/ui (disabled:opacity-50). Whether it also stops taking the pointer, as shadcn/ui's
// buttons do, is still open (D-07 of the shadcn/ui inventory, docs/design/components/).
export const disabledLook = {
    cursor: "not-allowed",
    opacity: .5,
} as const;

// A tooltip's bubble: shadcn/ui's TooltipContent read by DESIGN.md's
// rules, as wide as its words up to a reading measure, keeping the line breaks of its text. Its
// colours stay the light words on dark_700 until D-22 decides whether they are inverted.
export const tooltipContent: StyleRule = {
    width: "max-content",
    maxWidth: "min(36rem, 90cqi)",
    padding: ".6rem 1.2rem",
    borderRadius: "var(--vox_radius, .8rem)",
    backgroundColor: "var(--dark_700_color)",
    color: "var(--dark_basic_text_color)",
    fontSize: "1.2rem",
    // Not shadcn/ui's text-xs weight (400), line height (1.33) or text-balance: the Hint's
    // descriptions run to several lines, so they keep DESIGN.md's description line height (D-42).
    fontWeight: 500,
    lineHeight: 1.6,
    textAlign: "left",
    whiteSpace: "pre-line",
    overflowWrap: "anywhere",
};
