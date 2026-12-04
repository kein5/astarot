import { style } from "@vanilla-extract/css";

// The window's container is the shell's (window_shell/WindowShell.css.ts).
export const pages_wrapper = style({
    position: "relative",
    width: "100%",
    height: "100%",
    overflow: "hidden",
});
