import { createGlobalThemeContract } from "@vanilla-extract/css";

// Segal's design tokens: the CSS custom properties its parts are drawn with (ADR-010). The page
// that uses Segal defines their values (ASTAROT does in src-ui/views/app/_index_css/variables.css);
// this contract only gives them typed names, so `vars.dark_850_color` is `var(--dark_850_color)`.
// It emits no CSS. It lists the tokens Segal's own files use and no others (kit.test.ts): a part
// that needs another token moves its name here from the app's contract (src-ui/views/theme/vars.css.ts).
const NAMES = [
    "primary_200_color", "primary_500_color", "primary_550_color", "primary_600_color", "primary_700_color",
    "dark_basic_text_color", "dark_200_color", "dark_300_color", "dark_500_color", "dark_550_color",
    "dark_600_color", "dark_700_color", "dark_800_color", "dark_825_color", "dark_850_color", "dark_875_color",
    "dark_900_color", "dark_925_color", "dark_950_color",
    "vox_canvas", "vox_surface", "vox_border", "vox_field_border", "vox_radius",
    "vox_secondary_text", "vox_description_text", "vox_state_active", "vox_state_warning", "vox_state_failed",
    "vox_secondary_hover", "vox_readout_rule", "vox_shadow_overlay", "vox_on_primary", "vox_focus",
    "vox_ease", "vox_ease_settle", "vox_motion_fast", "vox_motion",
    "vox_highlight_tint", "vox_warning_tint",
] as const;

export type TokenName = (typeof NAMES)[number];

export const vars = createGlobalThemeContract(
    Object.fromEntries(NAMES.map(name => [name, name])) as Record<TokenName, TokenName>,
);
