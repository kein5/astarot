import { style } from "@vanilla-extract/css";

// A path shown as text (#1535). The monospace stack (variables.css, #476) starts with Latin faces,
// whose backslash is a backslash; a Japanese UI face (Yu Gothic UI, Meiryo) draws it as ¥. The
// line breaks after a separator (the <wbr> PathText puts there) or between the words of a name (a
// space, a hyphen), never inside a word, also not inside a word in Japanese (keep-all); only a
// word wider than the whole line is broken where it must be.
export const path = style({
    fontFamily: "var(--vox_font_mono, monospace)",
    wordBreak: "keep-all",
    overflowWrap: "anywhere",
});
