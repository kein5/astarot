import { style } from "@vanilla-extract/css";

// The avatar fills its window; the window itself is placed and sized by the shell.
export const canvas = style({
    display: "block",
    width: "100%",
    height: "100%",
});
