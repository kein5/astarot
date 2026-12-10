import { style } from "@vanilla-extract/css";

// The breakdown is sized for the desktop in rem; VR reads it from arm's length, so it is drawn
// larger here, as the inputs and outputs window is (VrIoFlowWindow.css.ts). It fills the window's
// width; two memories and the processor fit its height without scrolling.
export const body = style({
    flex: 1, minWidth: 0, minHeight: 0,
    height: "100%", overflow: "hidden", padding: "16px 24px",
    boxSizing: "border-box", zoom: "1.2",
});
