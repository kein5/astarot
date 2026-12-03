import { globalStyle, style } from "@vanilla-extract/css";
import type { GlobalStyleRule } from "@vanilla-extract/css";
import { vars } from "../../theme/vars.css.ts";

// The first-run setup (#557): the kit's Dialog with its parts (Header, Title, Description, Footer),
// and its findings as the kit's Item list (packages/segal/src/Item.tsx), which draws the rows itself
// (DESIGN.md "Components"). The kit draws the dialog's frame and parts, and the forms
// (VoiceSettings.css.ts) its native controls; these rules lay out what is inside it. Each part is
// scoped under the dialog (`${dialog} &`), so the forms' rules for every p and heading do not
// reach it.

export const dialog = style({});

// A part's rules under the dialog; `more` adds rules for selectors of the part itself ("& + &").
const within = (rules: GlobalStyleRule, more: Record<string, GlobalStyleRule> = {}) => style({
    selectors: { [`${dialog} &`]: rules, ...Object.fromEntries(Object.entries(more).map(([selector, rule]) => [`${dialog} ${selector}`, rule])) },
});
const separated = { "& + &": { borderTop: `.1rem solid ${vars.vox_border}` } };

// A part of the setup: its subheading, then its contents.
export const section = within({ display: "grid", gap: "1.2rem", minWidth: 0 });
export const sectionTitle = within({
    margin: 0,
    fontSize: "1.5rem",
    fontWeight: 600,
    lineHeight: 1.4,
    color: vars.vox_secondary_text,
});
export const text = within({
    margin: 0,
    maxWidth: "none",
    fontSize: "1.3rem",
    lineHeight: 1.6,
    color: vars.vox_description_text,
});

// One frame around a list, a hairline between its rows, as the kit's outline ItemGroup draws the
// findings: the models to consent to and the steps of the run.
const list = {
    display: "grid",
    margin: 0,
    padding: 0,
    listStyle: "none",
    border: `.1rem solid ${vars.vox_border}`,
    borderRadius: vars.vox_radius,
} as const;

// The model a section prepares, chosen from a list (#955): its name, and the forms' field beside it.
export const choice = within({
    display: "grid", gridTemplateColumns: "minmax(0, 1fr) minmax(0, 1.6fr)", alignItems: "center", gap: ".8rem 1.6rem",
    fontSize: "1.4rem", fontWeight: 500, color: vars.vox_secondary_text,
    "@media": { "(max-width: 700px)": { gridTemplateColumns: "minmax(0, 1fr)" } },
});
// Under the choice, where its field starts: whether the model chosen is the one recommended (#1514).
export const choiceStatus = within({
    margin: "-.4rem 0 0", paddingLeft: "calc((100% - 1.6rem) / 2.6 + 1.6rem)",
    "@media": { "(max-width: 700px)": { paddingLeft: 0 } },
});
// The models to download: the same frame, one line per model, its name then its license and size
// (decided on 2026-11-27, #1266); a narrow window wraps the facts under the name.
export const models = within(list);
export const model = within({
    display: "flex",
    flexWrap: "wrap",
    alignItems: "baseline",
    columnGap: "1.6rem",
    rowGap: ".2rem",
    padding: "1rem 1.6rem",
}, separated);
export const modelName = within({ fontSize: "1.4rem", fontWeight: 500, color: vars.dark_200_color, overflowWrap: "anywhere" });
export const modelFacts = within({
    display: "flex",
    flexWrap: "wrap",
    columnGap: "1.2rem",
    rowGap: ".2rem",
    fontSize: "1.2rem",
    lineHeight: 1.6,
    color: vars.vox_description_text,
});
// A label stays with its value; Japanese labels are not broken inside a word.
globalStyle(`${dialog} ${modelFacts} > *`, { minWidth: 0, wordBreak: "keep-all", overflowWrap: "anywhere" });
export const total = within({
    margin: 0,
    maxWidth: "none",
    fontSize: "1.3rem",
    color: vars.vox_secondary_text,
    fontVariantNumeric: "tabular-nums",
});

// The run: one row per step, numbered in its own column, its state at the end. The state's column
// takes at most 40% of the row: a long state cannot squeeze the step's name to a column of single
// characters (#1253).
export const steps = within({ ...list, counterReset: "step" });
export const step = within({
    display: "grid",
    gridTemplateColumns: "2rem minmax(0, 1fr) fit-content(40%)",
    columnGap: "1.2rem",
    rowGap: ".6rem",
    alignItems: "baseline",
    padding: "1.2rem 1.6rem",
    fontSize: "1.3rem",
    color: vars.dark_200_color,
    counterIncrement: "step",
}, {
    ...separated,
    // The steps are done in order, so they show their numbers (#476).
    "&::before": { content: 'counter(step) "."', color: vars.vox_description_text, fontVariantNumeric: "tabular-nums" },
});
// A long step name breaks between phrases, not inside a word.
export const stepLabel = within({ minWidth: 0, overflowWrap: "anywhere", wordBreak: "auto-phrase" });
export const stepState = within({
    color: vars.vox_secondary_text,
    textAlign: "end",
    fontVariantNumeric: "tabular-nums",
}, {
    [`${step}[data-state="done"] &`]: { color: vars.vox_state_active },
    // A failure is a sentence in a notice's frame (the forms' alert): it goes under the step's
    // name, as wide as the name and the state together (#1253).
    [`${step}[data-state="failed"] &`]: { color: vars.dark_200_color, fontWeight: 500, gridColumn: "2 / -1", textAlign: "start" },
});
globalStyle(`${dialog} ${step} progress`, { gridColumn: "2 / -1", display: "block", width: "100%" });

// The recognition is ready: the words in the active state's colour.
export const finished = within({ margin: 0, maxWidth: "none", fontSize: "1.4rem", color: vars.vox_state_active });

// A row of buttons.
export const actions = within({ display: "flex", flexWrap: "wrap", alignItems: "center", gap: ".8rem" });

// The dialog's foot (the kit's DialogFooter, #1525): the consent and the buttons that move the setup
// on stay in view while the sections scroll under them. The dialog is the one that scrolls, laid out
// as a column so that its last part can stick to its foot; the foot reaches over the dialog's
// padding (the kit's 2.4rem) so the sections pass under its ground, with a hairline over it. A
// sticky part keeps clear of its scroller's padding, so its offset takes that padding back.
globalStyle(`dialog${dialog}[open]`, { display: "flex", flexDirection: "column" });
export const footer = within({
    position: "sticky",
    bottom: "-2.4rem",
    zIndex: 1,
    marginInline: "-2.4rem",
    marginBottom: "-2.4rem",
    padding: "1.6rem 2.4rem 2.4rem",
    background: vars.dark_875_color,
    borderTop: `.1rem solid ${vars.vox_border}`,
});
// A line of its own in the foot: the consent and each acknowledgement over the buttons.
export const footerWhole = within({ flexBasis: "100%" });
// In the footer, a line of its own under Later and Done. Its bubble (the settings' Hint) opens
// above it, inside the dialog.
export const footerLine = within({ flexBasis: "100%", display: "flex", alignItems: "center", gap: ".4rem" });
globalStyle(`${dialog} ${footerLine} [data-slot="tooltip-content"]`, { top: "auto", bottom: "calc(100% + .6rem)" });

// The first step (#1572): the UI language, where the app is used, and what for. Each question is a
// fieldset with its question as the legend; the choices are rows of the forms' native controls, and
// each use is a card with its line, so the four read apart at a glance.
export const question = within({ display: "grid", gap: ".6rem", margin: 0, padding: 0, border: 0, minWidth: 0 });
export const questionLegend = within({ padding: 0, marginBottom: ".4rem", fontSize: "1.4rem", fontWeight: 600, color: vars.dark_200_color });
export const choices = within({ display: "flex", flexWrap: "wrap", gap: ".8rem" });
export const choiceRow = within({
    display: "inline-flex", alignItems: "center", gap: ".8rem", padding: ".6rem 1.2rem",
    border: `.1rem solid ${vars.vox_border}`, borderRadius: vars.vox_radius, cursor: "pointer",
    fontSize: "1.4rem", color: vars.dark_basic_text_color,
}, { "&:has(input:checked)": { borderColor: vars.primary_300_color, backgroundColor: vars.primary_900_color } });
export const useCards = within({ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(22rem, 1fr))", gap: ".8rem" });
export const useCard = within({
    display: "grid", gridTemplateColumns: "auto minmax(0, 1fr)", alignItems: "start", alignContent: "start", gap: ".4rem 1rem", padding: "1rem 1.2rem",
    border: `.1rem solid ${vars.vox_border}`, borderRadius: vars.vox_radius, cursor: "pointer",
}, { "&:has(input:checked)": { borderColor: vars.primary_300_color, backgroundColor: vars.primary_900_color },
    "&:has(input:disabled)": { cursor: "default" } });
export const useName = within({ fontSize: "1.4rem", fontWeight: 600, color: vars.dark_basic_text_color, overflowWrap: "anywhere" });
export const useLine = within({ gridColumn: "2", fontSize: "1.3rem", lineHeight: 1.5, color: vars.vox_description_text, overflowWrap: "anywhere" });
// "Show everything" is quiet: a plain row under the cards.
export const everything = within({ display: "inline-flex", alignItems: "center", gap: ".8rem", fontSize: "1.3rem", color: vars.vox_secondary_text, cursor: "pointer" });
// The native radios and checkboxes, drawn by the system as in the forms (the reset takes their look
// off). The forms' rule for every input (a field's height, padding, width and frame,
// VoiceSettings.css.ts) is undone here: these are marks beside words, not fields.
const nativeMark = {
    width: "1.6rem", height: "1.6rem", minWidth: "1.6rem", minHeight: "1.6rem", padding: 0, flexShrink: 0,
    border: 0, background: "none", accentColor: vars.primary_300_color,
} as const;
// The forms' rule weighs a class, an attribute and an element (`.container input:not([data-slot])`);
// these weigh more, so they win wherever the two rules are ordered.
export const nativeRadio = style({ selectors: { [`${dialog} &:is(input[type="radio"]):not([data-slot])`]: {
    ...nativeMark, appearance: "auto", WebkitAppearance: "radio", margin: 0 } } });
export const nativeCheck = style({ selectors: { [`${dialog} &:is(input[type="checkbox"]):not([data-slot])`]: {
    ...nativeMark, appearance: "auto", WebkitAppearance: "checkbox", margin: ".2rem 0 0" } } });
