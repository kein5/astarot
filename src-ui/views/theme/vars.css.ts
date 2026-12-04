import { createGlobalThemeContract } from "@vanilla-extract/css";
import { vars as segalVars } from "astarot-segal/theme";
import type { TokenName as SegalTokenName } from "astarot-segal/theme";

// The design tokens for vanilla-extract styles (ADR-010). The values stay where they are, in
// views/app/_index_css/variables.css, which the SCSS modules read too; this contract only gives
// the same custom properties typed names, so `vars.dark_850_color` is `var(--dark_850_color)`.
// It emits no CSS. The tokens Segal's parts use are named in Segal's contract (astarot-segal/theme);
// the ones below are the app's own, and `vars` holds both. views/theme/vars.test.ts checks that
// every name in either is defined in variables.css.
const NAMES = [
    "primary_100_color", "primary_150_color", "primary_250_color", "primary_300_color", "primary_350_color",
    "primary_400_color", "primary_450_color", "primary_650_color", "primary_750_color", "primary_800_color",
    "primary_900_color", "primary_600_color_44",
    "sent_400_color", "received_300_color",
    "error_bc_color", "error_bc_active_color", "success_bc_color", "warning_color", "warning_bc_color",
    "dark_50_color", "dark_100_color", "dark_350_color", "dark_400_color", "dark_450_color", "dark_650_color",
    "dark_725_color", "dark_750_color", "dark_775_color", "dark_863_color", "dark_888_color", "dark_975_color",
    "dark_1000_color",
    "dark_550_color_22", "dark_825_color_cc", "dark_1000_color_66", "dark_1000_color_aa", "dark_1000_color_dd",
    "title_bar_height", "main_page_topbar_height", "config_page_sidebar_width", "config_page_content_padding_top",
    "vox_rail", "vox_speaker_a", "vox_speaker_b", "vox_speaker_c", "vox_speaker_d",
    "vox_chatbox_preview", "vox_skeleton",
    "font_family",
] as const;

type AppTokenName = (typeof NAMES)[number];
export type TokenName = SegalTokenName | AppTokenName;

export const vars = {
    ...segalVars,
    ...createGlobalThemeContract(Object.fromEntries(NAMES.map(name => [name, name])) as Record<AppTokenName, AppTokenName>),
};
