import { fallbackVar, globalStyle, style } from "@vanilla-extract/css";
import { vars } from "../theme/vars.css.ts";

// The tray companion's control panel: a small popover, so every size is in rem of the UI scale. The
// colours are the theme's; where a token is missing, the fallback is its Dark Plum and Lilac value
// from variables.css, not the navy of the palette before the brand (#1503).
// CompanionPanel.test.ts holds the fallbacks to variables.css.

export const panel = style({
    display: "flex", flexDirection: "column", gap: "1.2rem", height: "100%", boxSizing: "border-box",
    padding: "1.4rem 1.6rem", fontSize: "1.4rem",
    background: fallbackVar(vars.vox_canvas, "#261633"),
    color: fallbackVar(vars.dark_basic_text_color, "#fafafc"),
    border: `.1rem solid ${fallbackVar(vars.dark_750_color, "#614f70")}`,
    // A dialog's corners (DESIGN.md, rounded.dialog).
    borderRadius: "12px",
});

export const header = style({
    display: "flex", flexWrap: "wrap", alignItems: "baseline", justifyContent: "space-between", gap: ".4rem 1rem",
});

export const title = style({ margin: 0, fontSize: "1.5rem", fontWeight: 600 });

export const state = style({
    display: "inline-flex", alignItems: "center", gap: ".6rem", margin: 0, fontSize: "1.3rem",
    color: fallbackVar(vars.dark_400_color, "#d4ccdc"),
    selectors: { '&[data-state="active"]': { color: fallbackVar(vars.dark_basic_text_color, "#fafafc") } },
});

export const dot = style({
    width: ".8rem", height: ".8rem", borderRadius: "50%", flexShrink: 0,
    background: fallbackVar(vars.dark_600_color, "#988ba5"),
});

globalStyle(`${state}[data-state="active"] ${dot}`, { background: fallbackVar(vars.primary_400_color, "#a47af5") });

// The top bar's Stop speech and Mute, side by side at the top (#1521).
export const voice = style({ display: "flex", gap: ".6rem" });

export const voiceButton = style({ flex: "1 1 0", minWidth: 0, gap: ".6rem" });

// While muted, beside Mute's name, as the top bar has it.
export const mutedBadge = style({
    padding: ".1rem .6rem", borderRadius: ".4rem", fontSize: "1.2rem",
    color: fallbackVar(vars.dark_1000_color, "#12081a"),
    background: fallbackVar(vars.vox_state_warning, "#d4a162"),
});

// The switches and the saved phrases under them. The window is sized to hold the six switches; the
// phrases (#445), or a font that needs more room, make this part scroll, and the buttons below stay
// in sight.
export const body = style({ display: "flex", flexDirection: "column", gap: "1.2rem", flexShrink: 1, minHeight: 0, overflowY: "auto" });

// The main screen's six switches (#1235).
export const switches = style({ display: "flex", flexDirection: "column", gap: ".6rem" });

// The saved phrases with words in them (#445), under their heading.
export const phrases = style({ display: "flex", flexDirection: "column", gap: ".6rem" });

export const phrasesTitle = style({
    margin: 0, fontSize: "1.3rem", fontWeight: 600, color: fallbackVar(vars.dark_400_color, "#d4ccdc"),
});

export const phraseList = style({ display: "flex", flexDirection: "column", gap: ".6rem", margin: 0, padding: 0, listStyle: "none" });

// One phrase: its number, then its words on one line, cut at the end.
export const phrase = style({ display: "flex", alignItems: "center", gap: ".8rem", width: "100%", justifyContent: "flex-start", textAlign: "start" });

export const phraseNumber = style({
    flexShrink: 0, minWidth: "1.6rem", fontVariantNumeric: "tabular-nums", color: fallbackVar(vars.dark_400_color, "#d4ccdc"),
});

export const phraseLabel = style({ flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" });

// A row is the label of the kit's switch at its end: pressing anywhere on it presses the switch.
// Its words dim as the switch does; the kit's switch dims itself while it cannot be used.
export const switchRow = style({
    display: "flex", alignItems: "center", gap: "1rem", width: "100%", minHeight: "4.4rem", padding: ".6rem 1.2rem",
    boxSizing: "border-box", cursor: "pointer",
    background: fallbackVar(vars.dark_900_color, "#2f1f3c"),
    border: `.1rem solid ${fallbackVar(vars.dark_800_color, "#4e3d5d")}`,
    borderRadius: fallbackVar(vars.vox_radius, ".8rem"),
    selectors: {
        '&:hover:not([data-disabled="true"])': { background: fallbackVar(vars.dark_850_color, "#3f2f4e") },
        '&[data-disabled="true"]': { cursor: "default" },
    },
});

export const switchLabel = style({ flex: 1, minWidth: 0, overflowWrap: "anywhere" });

export const switchValue = style({
    fontSize: "1.2rem", whiteSpace: "nowrap", color: fallbackVar(vars.dark_400_color, "#d4ccdc"),
});

globalStyle(`${switchRow}[data-checked="true"] ${switchValue}`, { color: fallbackVar(vars.dark_basic_text_color, "#fafafc") });
// Its main switch is greyed out: drawn as such, still pressable to hear why (#562). The switch
// itself is not disabled then, so the row dims it too; a disabled switch dims itself.
globalStyle(`${switchRow}[data-disabled="true"] > span, ${switchRow}[data-blocked="true"] > span`, { opacity: 0.55 });
globalStyle(`${switchRow}[data-blocked="true"][data-disabled="false"] > [data-slot="switch"]`, { opacity: 0.55 });
globalStyle(`${switchRow}[data-busy="true"] > span`, { opacity: 0.75 });

// Two rows of two: the main window and the settings, then closing the panel and quitting the app
// (#1538). Each button takes half the width, so the words of either language fit.
export const footer = style({
    display: "grid", gridTemplateColumns: "1fr 1fr", gap: ".6rem", marginTop: "auto",
});
