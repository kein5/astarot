//! The app's themes: a few presets and the user's own, each made of two colors.
//!
//! This port preserves the colors of saved `THEME` settings from the former TypeScript UI.
//! The base color sets the hue of backgrounds, greys and text. The accent color sets the hue
//! of primary actions, selections, active states and keyboard focus. Dark themes start each step
//! with the lightness of its counterpart in the Lilac theme (`DESIGN.md` "Colors"). Light themes
//! keep the same lightest-to-darkest scale order (50 to 900) and map grounds to the light end and
//! text, borders and focus to the darker end. A step that misses a contrast `DESIGN.md` asks for
//! is then made lighter or darker within its hue until it reaches it. Warning, failed, the
//! destructive fills and the speakers keep their hues in every theme: they carry a meaning, not
//! the theme's look.
//!
//! Tokens retain the original CSS variable names. The Rust tests compare dark theme values
//! with the former TypeScript implementation's output in `tests/data/theme_tokens.txt`.

use cpui::Color;

use crate::color::{
    Oklch, Rgb, contrast, from_oklch, from_oklch_keeping_hue, from_u32, luminance, parse_hex, to_oklch, to_u32,
};
use crate::tokens::{FOCUS_RING_ALPHA, KeptColors, SegalPalette, SegalScale, SegalTheme, tint_over};

/// The preset name of the user's own two colors.
pub const CUSTOM_PRESET: &str = "custom";
/// The preset a new installation starts with.
pub const DEFAULT_PRESET: &str = "graphite";
/// The id of Lilac, the former default, which the screens once called Dark Plum. Saved settings
/// name it by this id, so the id stays.
const LILAC_PRESET: &str = "dark_plum";
/// Diurnal keeps the saved id of its former name, Paper.
const DIURNAL_PRESET: &str = "paper";

/// Diurnal keeps the original storage key so old settings and new selections agree.
pub fn canonical_preset(id: &str) -> &str {
    match id {
        "Paper" | "Diurnal" | "diurnal" => DIURNAL_PRESET,
        _ => id,
    }
}

/// The two colors a theme is made of, together with whether it derives a light or dark palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeColors {
    base: Rgb,
    accent: Rgb,
    light: bool,
}

impl ThemeColors {
    /// The colors of the default theme, Graphite.
    pub const DEFAULT: Self = Self::from_rgb(0x1f1f22, 0x9aa8f0);
    /// Dark Plum and Lilac, the brand colors [`TOKENS`] was made for (`DESIGN.md` "Colors"). The
    /// other dark themes, the default too, are derived from the tokens of these two.
    pub(crate) const LILAC: Self = Self::from_rgb(0x261633, 0xa47af5);
    /// The original Paper palette, now called Diurnal.
    pub(crate) const DIURNAL: Self = Self::from_rgb(0xf3f4f8, 0x4c58c2).with_light(true);

    /// Two colors as `0xrrggbb` for a dark theme.
    pub const fn from_rgb(base: u32, accent: u32) -> Self {
        Self { base: from_u32(base), accent: from_u32(accent), light: false }
    }

    /// Two colors as `#rrggbb`, in either case; `None` when either is anything else.
    pub fn from_hex(base: &str, accent: &str) -> Option<Self> {
        Some(Self { base: parse_hex(base)?, accent: parse_hex(accent)?, light: false })
    }

    /// Returns a copy configured to derive a light (`true`) or dark (`false`) palette.
    #[must_use]
    pub const fn with_light(mut self, light: bool) -> Self {
        self.light = light;
        self
    }

    /// Whether this theme derives a light palette.
    pub const fn is_light(self) -> bool {
        self.light
    }

    /// The colors of the theme a saved `THEME` setting names: its preset and the user's own two
    /// colors. Diurnal accepts its saved id `paper` and the aliases `Paper`, `diurnal` and `Diurnal`.
    /// A preset this version does not know (one a newer version saved) is the default,
    /// and so is a setting whose own colors are not `#rrggbb`, whichever preset it names.
    pub fn for_setting(preset: &str, custom_base: &str, custom_accent: &str) -> Self {
        let Some(custom) = Self::from_hex(custom_base, custom_accent) else {
            return Self::DEFAULT;
        };
        if preset == CUSTOM_PRESET {
            return custom;
        }
        let preset = canonical_preset(preset);
        PRESETS.iter().find(|known| known.id == preset).map_or(Self::DEFAULT, |known| known.colors)
    }

    /// The color of the grounds, the greys and the text.
    pub const fn base(self) -> Color {
        Color::hex(to_u32(self.base))
    }

    /// The color of the primary actions, the selection, the active state and the focus.
    pub const fn accent(self) -> Color {
        Color::hex(to_u32(self.accent))
    }

    /// The base color as the setting saves it: `#rrggbb` in lower case.
    pub fn base_hex(self) -> String {
        format!("#{:06x}", to_u32(self.base))
    }

    /// The accent color as the setting saves it: `#rrggbb` in lower case.
    pub fn accent_hex(self) -> String {
        format!("#{:06x}", to_u32(self.accent))
    }
}

impl Default for ThemeColors {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A theme the app offers by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePreset {
    /// The id the `THEME` setting saves. It does not change when the theme's name does.
    pub id: &'static str,
    pub colors: ThemeColors,
}

impl ThemePreset {
    /// The English name to show for the preset: Graphite, Lilac and so on. A preset that is not
    /// one of [`PRESETS`] shows its id.
    pub fn name(&self) -> &'static str {
        match self.id {
            DEFAULT_PRESET => "Graphite",
            LILAC_PRESET => "Lilac",
            "midnight" => "Midnight",
            "lagoon" => "Lagoon",
            "forest" => "Forest",
            "rose" => "Rose",
            DIURNAL_PRESET => "Diurnal",
            "tabloid" => "Tabloid",
            "papyrus" => "Papyrus",
            id => id,
        }
    }
}

/// The presets, in the order the settings show them. The default first.
pub const PRESETS: [ThemePreset; 9] = [
    ThemePreset { id: DEFAULT_PRESET, colors: ThemeColors::DEFAULT },
    ThemePreset { id: LILAC_PRESET, colors: ThemeColors::LILAC },
    ThemePreset { id: "midnight", colors: ThemeColors::from_rgb(0x14203a, 0x6ea8fe) },
    ThemePreset { id: "lagoon", colors: ThemeColors::from_rgb(0x10272b, 0x3fc8c2) },
    ThemePreset { id: "forest", colors: ThemeColors::from_rgb(0x15261c, 0x62c98c) },
    ThemePreset { id: "rose", colors: ThemeColors::from_rgb(0x2a1523, 0xec7fc0) },
    ThemePreset { id: DIURNAL_PRESET, colors: ThemeColors::DIURNAL },
    ThemePreset { id: "tabloid", colors: ThemeColors::from_rgb(0xf0f5f2, 0x426b57).with_light(true) },
    ThemePreset { id: "papyrus", colors: ThemeColors::from_rgb(0xf5e4ae, 0x806114).with_light(true) },
];

/// Where a token's color comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// From the base color: the grounds, the greys and the text.
    Base,
    /// From the accent color.
    Accent,
    /// Its own hue in every theme; only its lightness may move, so it stays readable on the
    /// theme's grounds: the log's sent and received colors and the four speakers' colors.
    Kept,
}

/// The color tokens a theme sets, with their values in the Lilac theme: `KEPT_HUE_TOKENS` of
/// `themes.ts`, then `DERIVED_TOKENS` of `palette.ts`, in their order. The last two digits of an
/// eight-digit value are its alpha, which a theme leaves as it is.
#[rustfmt::skip]
const TOKENS: &[(&str, u32, Option<u8>, Source)] = &[
    ("--sent_400_color", 0x6197b4, None, Source::Kept),
    ("--received_300_color", 0xc084cc, None, Source::Kept),
    ("--vox_speaker_a", 0xcf86e6, None, Source::Kept),
    ("--vox_speaker_b", 0xe6a84a, None, Source::Kept),
    ("--vox_speaker_c", 0x5fcf8c, None, Source::Kept),
    ("--vox_speaker_d", 0xee7f95, None, Source::Kept),
    ("--primary_100_color", 0xeee8fe, None, Source::Accent),
    ("--primary_150_color", 0xe2d9fe, None, Source::Accent),
    ("--primary_200_color", 0xd9c8fc, None, Source::Accent),
    ("--primary_250_color", 0xc8b0fa, None, Source::Accent),
    ("--primary_300_color", 0xb797f8, None, Source::Accent),
    ("--primary_350_color", 0xad88f6, None, Source::Accent),
    ("--primary_400_color", 0xa47af5, None, Source::Accent),
    ("--primary_450_color", 0xac85f6, None, Source::Accent),
    ("--primary_500_color", 0xb08bf6, None, Source::Accent),
    ("--primary_550_color", 0xb897f7, None, Source::Accent),
    ("--primary_600_color", 0xa47af5, None, Source::Accent),
    ("--primary_650_color", 0x9f75ef, None, Source::Accent),
    ("--primary_700_color", 0x9a70ea, None, Source::Accent),
    ("--primary_750_color", 0x7551be, None, Source::Accent),
    ("--primary_800_color", 0x6644ad, None, Source::Accent),
    ("--primary_900_color", 0x4e2888, None, Source::Accent),
    ("--primary_600_color_44", 0xa47af5, Some(0x44), Source::Accent),
    ("--vox_on_primary", 0x261633, None, Source::Base),
    ("--vox_focus", 0xd9c8fc, None, Source::Accent),
    ("--dark_basic_text_color", 0xfafafc, None, Source::Base),
    ("--dark_100_color", 0xfafafc, None, Source::Base),
    ("--dark_200_color", 0xeeebf1, None, Source::Base),
    ("--dark_300_color", 0xe0dbe6, None, Source::Base),
    ("--dark_350_color", 0xdad4e2, None, Source::Base),
    ("--dark_400_color", 0xd4ccdc, None, Source::Base),
    ("--dark_450_color", 0xcfc4d6, None, Source::Base),
    ("--dark_500_color", 0xbcb2c6, None, Source::Base),
    ("--dark_550_color", 0xaba0b5, None, Source::Base),
    ("--dark_600_color", 0x988ba5, None, Source::Base),
    ("--dark_650_color", 0x787081, None, Source::Base),
    ("--dark_700_color", 0x746284, None, Source::Base),
    ("--dark_725_color", 0x6a597b, None, Source::Base),
    ("--dark_750_color", 0x614f70, None, Source::Base),
    ("--dark_775_color", 0x584767, None, Source::Base),
    ("--dark_800_color", 0x4e3d5d, None, Source::Base),
    ("--dark_825_color", 0x463655, None, Source::Base),
    ("--dark_850_color", 0x3f2f4e, None, Source::Base),
    ("--dark_863_color", 0x3b2b49, None, Source::Base),
    ("--dark_875_color", 0x382745, None, Source::Base),
    ("--dark_888_color", 0x332341, None, Source::Base),
    ("--dark_900_color", 0x2f1f3c, None, Source::Base),
    ("--dark_925_color", 0x261633, None, Source::Base),
    ("--dark_950_color", 0x1c0f27, None, Source::Base),
    ("--dark_975_color", 0x170b20, None, Source::Base),
    ("--dark_1000_color", 0x12081a, None, Source::Base),
    ("--dark_550_color_22", 0xaba0b5, Some(0x22), Source::Base),
    ("--dark_825_color_cc", 0x463655, Some(0xcc), Source::Base),
    ("--dark_1000_color_66", 0x12081a, Some(0x66), Source::Base),
    ("--dark_1000_color_aa", 0x12081a, Some(0xaa), Source::Base),
    ("--dark_1000_color_dd", 0x12081a, Some(0xdd), Source::Base),
    ("--vox_canvas", 0x261633, None, Source::Base),
    ("--vox_rail", 0x1c0f27, None, Source::Base),
    ("--vox_surface", 0x332341, None, Source::Base),
    ("--vox_border", 0x4e3d5d, None, Source::Base),
    ("--vox_field_border", 0x877a94, None, Source::Base),
    ("--vox_secondary_text", 0xcfc4d6, None, Source::Base),
    ("--vox_description_text", 0xaba0b5, None, Source::Base),
    ("--vox_state_active", 0xb797f8, None, Source::Accent),
    ("--vox_readout_rule", 0xa47af5, None, Source::Accent),
    ("--vox_highlight_tint", 0xa47af5, Some(0x29), Source::Accent),
];

/// A contrast `DESIGN.md` "Colors" asks for: the token moved and the grounds it must stand out
/// from.
struct ContrastRule {
    adjust: &'static str,
    against: &'static [&'static str],
    min: f64,
}

const GROUNDS: &[&str] = &["--vox_canvas", "--vox_surface", "--vox_rail"];
const TEXTS: &[&str] = &["--dark_basic_text_color", "--dark_100_color"];

/// The contrasts every theme reaches (`CONTRAST_RULES` of `themes.ts`). The order matters: the
/// text is settled before the deep fills that carry it.
#[rustfmt::skip]
const CONTRAST_RULES: &[ContrastRule] = &[
    ContrastRule { adjust: "--dark_basic_text_color", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--dark_100_color", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_secondary_text", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_description_text", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_state_active", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--sent_400_color", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--received_300_color", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_speaker_a", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_speaker_b", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_speaker_c", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_speaker_d", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--primary_600_color", against: &["--vox_surface"], min: 4.5 },
    ContrastRule {
        adjust: "--vox_on_primary",
        against: &["--primary_450_color", "--primary_500_color", "--primary_550_color", "--primary_600_color",
            "--primary_650_color", "--primary_700_color"],
        min: 4.5,
    },
    ContrastRule { adjust: "--primary_750_color", against: TEXTS, min: 4.5 },
    ContrastRule { adjust: "--primary_800_color", against: TEXTS, min: 4.5 },
    ContrastRule { adjust: "--primary_900_color", against: TEXTS, min: 4.5 },
    ContrastRule { adjust: "--vox_field_border", against: &["--vox_surface"], min: 3.5 },
    ContrastRule {
        adjust: "--vox_field_border",
        against: &["--vox_canvas", "--vox_surface", "--vox_rail", "--dark_875_color", "--dark_850_color",
            "--dark_925_color"],
        min: 3.0,
    },
    ContrastRule { adjust: "--vox_focus", against: GROUNDS, min: 3.0 },
];

/// The colors of every token of one theme, in the order of [`TOKENS`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThemeTokens(Vec<Rgb>);

impl ThemeTokens {
    /// The Lilac theme: the stylesheet's values as they are.
    fn stylesheet() -> Self {
        Self(TOKENS.iter().map(|&(_, value, _, _)| from_u32(value)).collect())
    }

    /// The tokens of a theme. Lilac's two colors give the stylesheet's values, which are the
    /// brand's own and are not derived again.
    fn of(colors: ThemeColors) -> Self {
        if colors == ThemeColors::LILAC { Self::stylesheet() } else { Self::derived(colors) }
    }

    /// Every token derived from a theme's two colors, its contrasts reached.
    fn derived(colors: ThemeColors) -> Self {
        let mut tokens = Self::moved_to(colors);
        for rule in CONTRAST_RULES {
            tokens.reach(rule);
        }
        tokens
    }

    /// Every token moved to a theme's two colors, before its contrasts are reached.
    fn moved_to(colors: ThemeColors) -> Self {
        let mut tokens = Self(TOKENS.iter().map(|&(_, value, _, source)| derive(from_u32(value), source, colors)).collect());
        // Text on a fill is the canvas, as Dark Plum is on Lilac.
        let canvas = tokens.rgb("--vox_canvas");
        tokens.0[index("--vox_on_primary")] = canvas;
        tokens
    }

    fn rgb(&self, token: &str) -> Rgb {
        self.0[index(token)]
    }

    /// A token's color, with the alpha its value in [`TOKENS`] carries.
    fn color(&self, token: &str) -> Color {
        let at = index(token);
        let color = Color::hex(to_u32(self.0[at]));
        match TOKENS[at].2 {
            Some(alpha) => color.alpha(f32::from(alpha) / 255.0),
            None => color,
        }
    }

    /// Lighter or darker within its hue until the token reaches the contrast against every
    /// ground: away from the grounds, which in every theme are darker than what stands on them
    /// except for the dark text on a fill.
    fn reach(&mut self, rule: &ContrastRule) {
        let at = index(rule.adjust);
        let against: Vec<Rgb> = rule.against.iter().map(|token| self.rgb(token)).collect();
        let highest = against.iter().map(|&ground| luminance(ground)).fold(f64::NEG_INFINITY, f64::max);
        let direction = if luminance(self.0[at]) >= highest { 1.0 } else { -1.0 };
        let start = to_oklch(self.0[at]);
        let mut color = self.0[at];
        let mut step = 1;
        while step <= 200 && against.iter().any(|&ground| contrast(color, ground) < rule.min) {
            color = from_oklch(Oklch { lightness: start.lightness + direction * f64::from(step) * 0.005, ..start });
            step += 1;
        }
        self.0[at] = color;
    }
}

fn index(token: &str) -> usize {
    TOKENS.iter().position(|&(name, ..)| name == token).unwrap_or_else(|| panic!("{token} is not a theme token"))
}

/// A step of the Lilac palette moved to another color: the same lightness, the new hue, and
/// the chroma in the same proportion to the new color's as the step's is to its brand color's.
fn derive(value: Rgb, source: Source, colors: ThemeColors) -> Rgb {
    let (from, to) = match source {
        Source::Base => (ThemeColors::LILAC.base, colors.base),
        Source::Accent => (ThemeColors::LILAC.accent, colors.accent),
        Source::Kept => return value,
    };
    let (step, from, to) = (to_oklch(value), to_oklch(from), to_oklch(to));
    // Both brand colors have a chroma above 0.
    let share = (step.chroma / from.chroma).min(1.0);
    from_oklch_keeping_hue(Oklch { lightness: step.lightness, chroma: share * to.chroma, hue: to.hue })
}

impl SegalPalette {
    /// The palette of a theme's two colors. Dark Plum and Lilac give [`SegalPalette::lilac`].
    pub fn from_colors(colors: ThemeColors) -> Self {
        if colors.is_light() { Self::from_light_colors(colors) } else { Self::from_tokens(&ThemeTokens::of(colors)) }
    }

    fn from_tokens(tokens: &ThemeTokens) -> Self {
        let scale = |names: [&str; 10]| SegalScale::new(names.map(|token| tokens.color(token)));
        let brand = scale(BRAND_STEPS);
        let neutral = scale(NEUTRAL_STEPS);
        let kept = KeptColors {
            speaker_a: tokens.color("--vox_speaker_a"),
            speaker_b: tokens.color("--vox_speaker_b"),
            speaker_c: tokens.color("--vox_speaker_c"),
            speaker_d: tokens.color("--vox_speaker_d"),
            // Warning, failed and the destructive fills are the same in every theme.
            ..KeptColors::LILAC
        };
        Self::from_scales(brand, neutral, tokens.color("--vox_on_primary"), kept)
    }

    fn from_light_colors(colors: ThemeColors) -> Self {
        let to_color = |rgb: Rgb| Color::hex(to_u32(rgb));
        let rgb_of = |c: Color| [c.r, c.g, c.b].map(|v| (v * 255.0).round() as u8);
        let blend = |fg: Rgb, bg: Rgb, alpha: f32| rgb_of(tint_over(to_color(fg).alpha(alpha), to_color(bg)));

        let base = to_oklch(colors.base);
        let accent = to_oklch(colors.accent);
        let base_chroma = base.chroma.min(0.03);

        let make_step =
            |lightness: f64, chroma: f64, hue: f64| from_oklch_keeping_hue(Oklch { lightness, chroma, hue });
        let darken_until = |start_l: f64, chroma: f64, hue: f64, ok: &dyn Fn(Rgb) -> bool| {
            let mut color = make_step(start_l, chroma, hue);
            let mut step = 0;
            while step <= 200 && !ok(color) {
                step += 1;
                color = from_oklch(Oklch { lightness: start_l - f64::from(step) * 0.005, chroma, hue });
            }
            color
        };

        // Light grounds and surfaces: step 50 is the crispest elevated white, 200 the canvas,
        // 300 the recessed rail, 400 hairline dividers / grooves / hover fill.
        let n50 = make_step(0.996, base_chroma * 0.25, base.hue);
        let n100 = make_step(0.980, base_chroma * 0.60, base.hue);
        let n200 = make_step(0.959, base_chroma, base.hue);
        let n300 = make_step(0.931, base_chroma, base.hue);
        let n400 = make_step(0.864, base_chroma, base.hue);

        // Light brand tints (50..300), with step 100 as the selection fill.
        let b50 = make_step(0.955, accent.chroma * 0.16, accent.hue);
        let b100 = make_step(0.922, accent.chroma * 0.28, accent.hue);
        let b200 = make_step(0.840, accent.chroma * 0.45, accent.hue);
        let b300 = make_step(0.720, accent.chroma * 0.72, accent.hue);

        // Selected item row ground over the rail (`item_list::selected_ground` uses alpha 0.65).
        let selected_row = blend(b100, n300, 0.65);

        // Dark neutral roles (500..900), strictly decreasing in OKLCH lightness.
        let n500 = darken_until(0.559, base_chroma, base.hue, &|c| {
            contrast(c, n100) >= 3.5
                && [n50, n200, n300, selected_row].into_iter().all(|g| contrast(c, g) >= 3.0)
                && contrast([255, 255, 255], c) >= 3.0
        });
        let n600_start = 0.439_f64.min(to_oklch(n500).lightness - 0.04);
        let n600 = darken_until(n600_start, base_chroma, base.hue, &|c| {
            [n50, n100, n200, n300].into_iter().all(|g| contrast(c, g) >= 4.5)
        });
        let n700_start = 0.285_f64.min(to_oklch(n600).lightness - 0.04);
        let n700 = darken_until(n700_start, base_chroma, base.hue, &|c| {
            [n50, n100, n200, n300, b100].into_iter().all(|g| contrast(c, g) >= 4.5)
                && contrast(blend(c, n100, 0.8), n100) >= 4.5
                && contrast(blend(c, selected_row, 0.52), selected_row) >= 3.0
        });
        let n800_start = 0.215_f64.min(to_oklch(n700).lightness - 0.04);
        let n800 = darken_until(n800_start, base_chroma, base.hue, &|c| {
            [n50, n100, n200, n300, n400, b100, selected_row].into_iter().all(|g| contrast(c, g) >= 4.5)
                && contrast(blend(c, n100, 0.72), n100) >= 4.5
                && contrast(blend(c, n200, 0.72), n200) >= 4.5
        });
        let n900_start = 0.155_f64.min(to_oklch(n800).lightness - 0.04);
        let n900 = make_step(n900_start.max(0.05), base_chroma, base.hue);

        // Dark brand roles (400..900), strictly decreasing in OKLCH lightness.
        let on_primary = n50;
        let b400 = darken_until(0.544, accent.chroma * 0.95, accent.hue, &|c| contrast(on_primary, c) >= 4.5);
        let b500_start = 0.496_f64.min(to_oklch(b400).lightness - 0.035);
        let b500 = darken_until(b500_start, accent.chroma, accent.hue, &|c| {
            contrast(c, n100) >= 4.5 && contrast(on_primary, c) >= 5.0 && contrast(c, selected_row) >= 3.0
        });
        let active_tint_bg = blend(b500, n100, 0x29 as f32 / 255.0);
        let b600_start = 0.444_f64.min(to_oklch(b500).lightness - 0.035);
        let b600 = darken_until(b600_start, accent.chroma, accent.hue, &|c| {
            contrast(on_primary, c) >= 4.5
                && [n100, n200, n300, active_tint_bg].into_iter().all(|g| contrast(c, g) >= 4.5)
                && contrast(c, n400) >= 3.0
                && contrast(c, selected_row) >= 3.0
        });
        let b700_l = 0.376_f64.min(to_oklch(b600).lightness - 0.035).max(0.18);
        let b700 = make_step(b700_l, accent.chroma * 0.92, accent.hue);
        let b800_start = 0.305_f64.min(to_oklch(b700).lightness - 0.035).max(0.12);
        let b800 = darken_until(b800_start, accent.chroma * 0.80, accent.hue, &|c| {
            [n50, n100, n200, n300].into_iter().all(|g| contrast(blend(c, g, FOCUS_RING_ALPHA), g) >= 3.0)
                && contrast(c, selected_row) >= 3.0
        });
        let b900_l = 0.239_f64.min(to_oklch(b800).lightness - 0.035).max(0.05);
        let b900 = make_step(b900_l, accent.chroma * 0.65, accent.hue);

        // Kept semantic hues adjusted for light grounds: warning, failed and the four speakers
        // keep the exact hues of `KeptColors::LILAC`, while `danger` / `danger_active` already
        // meet >= 4.5:1 against `on_danger` (neutral 50).
        let state_tint = 0x26 as f32 / 255.0;
        let warning_ref = to_oklch(rgb_of(KeptColors::LILAC.state_warning));
        let state_warning = darken_until(0.54, 0.125, warning_ref.hue, &|c| {
            let tint_bg = blend(c, n100, state_tint);
            [n50, n100, n200, n300, tint_bg].into_iter().all(|g| contrast(c, g) >= 4.5)
                && contrast(c, n400) >= 3.0
                && contrast(c, selected_row) >= 3.0
        });
        let failed_ref = to_oklch(rgb_of(KeptColors::LILAC.state_failed));
        let state_failed = darken_until(0.54, 0.145, failed_ref.hue, &|c| {
            let tint_bg = blend(c, n100, state_tint);
            let danger_press = blend(c, n200, 0.06);
            [n50, n100, n200, n300, tint_bg, danger_press].into_iter().all(|g| contrast(c, g) >= 4.5)
                && contrast(c, n400) >= 3.0
                && contrast(c, selected_row) >= 3.0
        });
        let derive_speaker = |ref_color: Color| {
            let s = to_oklch(rgb_of(ref_color));
            to_color(darken_until(0.54, s.chroma, s.hue, &|c| {
                [n50, n100, n200, n300].into_iter().all(|g| contrast(c, g) >= 4.5) && contrast(c, selected_row) >= 3.0
            }))
        };
        let kept = KeptColors {
            state_warning: to_color(state_warning),
            state_failed: to_color(state_failed),
            speaker_a: derive_speaker(KeptColors::LILAC.speaker_a),
            speaker_b: derive_speaker(KeptColors::LILAC.speaker_b),
            speaker_c: derive_speaker(KeptColors::LILAC.speaker_c),
            speaker_d: derive_speaker(KeptColors::LILAC.speaker_d),
            ..KeptColors::LILAC
        };

        let brand = SegalScale::new([b50, b100, b200, b300, b400, b500, b600, b700, b800, b900].map(to_color));
        let neutral = SegalScale::new([n50, n100, n200, n300, n400, n500, n600, n700, n800, n900].map(to_color));
        Self::from_light_scales(brand, neutral, to_color(on_primary), kept)
    }
}

/// The tokens the ten steps of the brand scale take, the lightest first. Each is a step the
/// shipping UI derives from the accent color, its contrasts reached ([`CONTRAST_RULES`]).
const BRAND_STEPS: [&str; 10] = [
    "--primary_100_color",
    "--primary_150_color",
    "--vox_focus",
    "--primary_250_color",
    "--vox_state_active",
    "--primary_600_color",
    "--primary_700_color",
    "--primary_750_color",
    "--primary_800_color",
    "--primary_900_color",
];

/// The tokens the ten steps of the neutral scale take, the lightest first, from the base color.
const NEUTRAL_STEPS: [&str; 10] = [
    "--dark_basic_text_color",
    "--vox_secondary_text",
    "--vox_description_text",
    "--vox_field_border",
    "--vox_border",
    "--dark_850_color",
    "--vox_surface",
    "--vox_canvas",
    "--vox_rail",
    "--dark_1000_color",
];

impl SegalTheme {
    /// The theme of two colors at 100% UI scaling.
    pub fn from_colors(colors: ThemeColors) -> Self {
        Self { palette: SegalPalette::from_colors(colors), ..Self::lilac() }
    }

    /// The theme a saved `THEME` setting names, at 100% UI scaling; see
    /// [`ThemeColors::for_setting`].
    pub fn for_setting(preset: &str, custom_base: &str, custom_accent: &str) -> Self {
        Self::from_colors(ThemeColors::for_setting(preset, custom_base, custom_accent))
    }
}

/// The colors of the sweep `themes.test.ts` of 0.8.x made: greys, the corners of the sRGB cube and
/// eight hues at three lightnesses.
#[cfg(test)]
pub(crate) fn sample_seeds() -> Vec<Rgb> {
    let mut seeds: Vec<Rgb> =
        [0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0x00ffff, 0xff00ff, 0x808080].map(from_u32).to_vec();
    for hue in (0..360).step_by(45) {
        for lightness in [0.2, 0.5, 0.85] {
            seeds.push(from_oklch(Oklch { lightness, chroma: 0.2, hue: f64::from(hue) }));
        }
    }
    seeds
}

/// Every pair of [`sample_seeds`] as a theme: the sweep of the user's own colors.
#[cfg(test)]
pub(crate) fn sample_themes() -> Vec<ThemeColors> {
    let seeds = sample_seeds();
    seeds.iter().flat_map(|&base| seeds.iter().map(move |&accent| ThemeColors { base, accent, light: false })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::hue_apart;
    use crate::tokens::{SegalMotion, SegalSpacing, SegalTypography, contrast_ratio};

    /// What 0.8.x's `src-ui/logics/theme` derived, as its `themes.test.ts` wrote it.
    const FROM_TYPESCRIPT: &str = include_str!("../tests/data/theme_tokens.txt");

    fn lines(kind: &str) -> Vec<Vec<&'static str>> {
        FROM_TYPESCRIPT
            .lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>())
            .filter(|words| words.first() == Some(&kind))
            .collect()
    }

    fn hex(rgb: Rgb, alpha: Option<u8>) -> String {
        let alpha = alpha.map(|alpha| format!("{alpha:02x}")).unwrap_or_default();
        format!("#{:06x}{alpha}", to_u32(rgb))
    }

    fn colors(base: &str, accent: &str) -> ThemeColors {
        ThemeColors::from_hex(base, accent).unwrap_or_else(|| panic!("{base} {accent}"))
    }

    fn seeds() -> Vec<Rgb> {
        sample_seeds()
    }

    fn sweep() -> Vec<ThemeColors> {
        sample_themes()
    }

    /// The contrasts of the palette that `DESIGN.md` "Colors" asks for: those of
    /// `lilac_palette_meets_design_md_contrast_targets`, and the rest of the ones a theme
    /// reaches.
    fn assert_design_md_contrasts(p: &SegalPalette, theme: &str) {
        let reaches = |a: Color, b: Color, min: f32, what: &str| {
            assert!(contrast_ratio(a, b) >= min, "{theme}: {what} {:.2}", contrast_ratio(a, b));
        };
        for ground in [p.canvas, p.surface, p.rail] {
            reaches(p.text, ground, 4.5, "text");
            reaches(p.secondary_text, ground, 4.5, "secondary text");
            reaches(p.description_text, ground, 4.5, "description text");
            reaches(p.state_active, ground, 4.5, "active");
            reaches(p.state_warning, ground, 4.5, "warning");
            reaches(p.state_failed, ground, 4.5, "failed");
            reaches(p.speaker_a, ground, 4.5, "speaker a");
            reaches(p.speaker_b, ground, 4.5, "speaker b");
            reaches(p.speaker_c, ground, 4.5, "speaker c");
            reaches(p.speaker_d, ground, 4.5, "speaker d");
            reaches(p.field_border, ground, 3.0, "field border");
            reaches(p.focus, ground, 3.0, "focus");
        }
        reaches(p.primary, p.surface, 4.5, "primary on the surface");
        for fill in [p.primary, p.primary_hover, p.primary_active] {
            reaches(p.on_primary, fill, 4.5, "text on a primary fill");
        }
        reaches(p.field_border, p.surface, 3.5, "field border on the surface");
        reaches(p.field_border, p.surface_elevated, 3.0, "field border on a switch's track");
    }

    #[test]
    fn the_presets_and_the_default_values_are_the_shipping_uis() {
        let expected = lines("preset");
        // The TypeScript reference lists the six dark presets only.
        let dark_presets = PRESETS.iter().filter(|preset| !preset.colors.is_light()).count();
        assert_eq!(dark_presets, expected.len());
        assert_eq!(PRESETS.len(), expected.len() + 3);
        // The file keeps the order from when Lilac was the default.
        for expected in &expected {
            let preset = PRESETS.iter().find(|preset| preset.id == expected[1]).expect(expected[1]);
            assert_eq!(preset.colors, colors(expected[2], expected[3]), "{}", preset.id);
        }
        assert_eq!(PRESETS[0].id, DEFAULT_PRESET);
        assert_eq!(PRESETS[0].colors, ThemeColors::DEFAULT);

        let table = lines("table");
        assert_eq!(TOKENS.len(), table.len());
        for (&(name, value, alpha, source), expected) in TOKENS.iter().zip(&table) {
            assert_eq!(name, expected[1]);
            assert_eq!(hex(from_u32(value), alpha), expected[2], "{name}");
            let source = match source {
                Source::Base => "base",
                Source::Accent => "accent",
                Source::Kept => "kept",
            };
            assert_eq!(source, expected[3], "{name}");
        }
    }

    #[test]
    fn every_token_of_the_presets_and_of_sample_colors_is_what_the_shipping_ui_derives() {
        let mut themes = 0;
        let mut current: Option<(String, ThemeTokens)> = None;
        let mut at = 0;
        for words in FROM_TYPESCRIPT.lines().map(|line| line.split_whitespace().collect::<Vec<_>>()) {
            match words.as_slice() {
                ["theme", base, accent] => {
                    assert!(current.is_none() || at == TOKENS.len(), "a theme of the file is short of tokens");
                    current = Some((format!("{base} {accent}"), ThemeTokens::derived(colors(base, accent))));
                    themes += 1;
                    at = 0;
                }
                ["token", name, value] => {
                    let (theme, tokens) = current.as_ref().expect("a token follows its theme");
                    assert_eq!(TOKENS[at].0, *name, "{theme}");
                    assert_eq!(hex(tokens.0[at], TOKENS[at].2), *value, "{theme}: {name}");
                    at += 1;
                }
                _ => {}
            }
        }
        assert_eq!(at, TOKENS.len());
        // The six presets and eight pairs of the user's own colors.
        assert_eq!(themes, 14);
    }

    #[test]
    fn the_sweep_of_the_users_own_colors_is_what_the_shipping_ui_derives() {
        let expected: Vec<Rgb> = lines("seed").iter().map(|words| parse_hex(words[1]).unwrap()).collect();
        assert_eq!(seeds(), expected);
        // FNV-1a, 32 bits, over the tokens of every pair of seeds, as the generator computes it.
        let mut hash: u32 = 0x811c_9dc5;
        for theme in sweep() {
            let tokens = ThemeTokens::derived(theme);
            for (at, &(_, _, alpha, _)) in TOKENS.iter().enumerate() {
                for byte in hex(tokens.0[at], alpha).bytes() {
                    hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
                }
            }
        }
        assert_eq!(format!("{hash:08x}"), lines("sweep")[0][1]);
    }

    #[test]
    fn the_default_theme_is_graphite() {
        assert_eq!(DEFAULT_PRESET, "graphite");
        let graphite = PRESETS.iter().find(|preset| preset.id == DEFAULT_PRESET).unwrap();
        assert_eq!(graphite.colors, ThemeColors::DEFAULT);
        assert_eq!(ThemeColors::default(), ThemeColors::DEFAULT);
        assert_eq!(SegalTheme::default(), SegalTheme::from_colors(graphite.colors));
        assert_eq!(SegalTheme::default().palette.canvas, Color::hex(0x1e1e20));
        assert_eq!(SegalTheme::default().palette.primary, Color::hex(0x8491d6));
    }

    #[test]
    fn lilac_is_the_former_default_as_it_was() {
        let lilac = PRESETS.iter().find(|preset| preset.id == LILAC_PRESET).unwrap();
        assert_eq!(SegalPalette::from_colors(lilac.colors), SegalPalette::lilac());
        assert_eq!(SegalTheme::from_colors(lilac.colors), SegalTheme::lilac());
        // A setting saved while it was the default names it `dark_plum` and keeps its look.
        assert_eq!(SegalTheme::for_setting("dark_plum", "#261633", "#a47af5"), SegalTheme::lilac());
        // The user's own colors set to the brand's are Lilac too.
        assert_eq!(SegalTheme::for_setting(CUSTOM_PRESET, "#261633", "#A47AF5"), SegalTheme::lilac());
    }

    #[test]
    fn every_preset_has_a_name_of_one_word() {
        let names = PRESETS.map(|preset| preset.name());
        assert_eq!(
            names,
            ["Graphite", "Lilac", "Midnight", "Lagoon", "Forest", "Rose", "Diurnal", "Tabloid", "Papyrus"]
        );
        assert_eq!(ThemePreset { id: "my_own", colors: ThemeColors::DEFAULT }.name(), "my_own");
    }

    #[test]
    fn every_preset_meets_design_md_contrast_targets() {
        for preset in PRESETS {
            let p = SegalPalette::from_colors(preset.colors);
            assert_design_md_contrasts(&p, preset.id);
            // Dark Plum on Lilac is 5.4:1, and every preset's on_primary on its accent reaches 5:1.
            assert!(contrast_ratio(p.on_primary, p.primary) >= 5.0, "{}", preset.id);
            if preset.colors.is_light() {
                assert_eq!(p.on_primary, p.surface_elevated, "{}", preset.id);
            } else {
                // Text on a fill is the theme's canvas, as Dark Plum is on Lilac.
                assert_eq!(p.on_primary, p.canvas, "{}", preset.id);
            }
            // The fills that keep their colors carry the theme's text and canvas.
            assert!(contrast_ratio(p.on_danger, p.danger) >= 4.5, "{}", preset.id);
            assert!(contrast_ratio(p.on_success, p.success) >= 4.5, "{}", preset.id);
            assert!(contrast_ratio(p.on_primary, p.state_warning) >= 4.5, "{}", preset.id);
        }
    }

    #[test]
    fn every_preset_keeps_its_hues_and_its_order_of_lightness() {
        for preset in PRESETS {
            if preset.colors.is_light() {
                let p = SegalPalette::from_colors(preset.colors);
                let to_rgb = |c: Color| [c.r, c.g, c.b].map(|v| (v * 255.0).round() as u8);
                let base = to_oklch(preset.colors.base);
                let accent = to_oklch(preset.colors.accent);
                for (scale, from) in [(p.neutral, base), (p.brand, accent)] {
                    let steps: Vec<_> = scale.steps().into_iter().map(|c| to_oklch(to_rgb(c))).collect();
                    for step in &steps {
                        assert!(step.chroma <= from.chroma + 0.002, "{}: step is more vivid than its color", preset.id);
                        if step.chroma > 0.02 {
                            assert!(hue_apart(step.hue, from.hue) <= 3.0, "{}: hue {:.1}", preset.id, step.hue);
                        }
                    }
                    for pair in steps.windows(2) {
                        assert!(pair[1].lightness < pair[0].lightness, "{}: scale not descending", preset.id);
                    }
                }
                continue;
            }
            // Derived, Lilac too: the stylesheet keeps the brand's own greys as they are.
            let tokens = ThemeTokens::derived(preset.colors);
            let mut greys: Vec<(u32, f64)> = Vec::new();
            for (at, &(name, default, _, source)) in TOKENS.iter().enumerate() {
                let step = to_oklch(tokens.0[at]);
                let from = match source {
                    Source::Base => to_oklch(preset.colors.base),
                    Source::Accent => to_oklch(preset.colors.accent),
                    // Only the lightness of a kept color moves.
                    Source::Kept => {
                        assert!(hue_apart(step.hue, to_oklch(from_u32(default)).hue) <= 3.0, "{}: {name}", preset.id);
                        continue;
                    }
                };
                assert!(step.chroma <= from.chroma + 0.002, "{}: {name} is more vivid than its color", preset.id);
                // A step with almost no chroma has no hue to speak of.
                if step.chroma > 0.02 {
                    assert!(hue_apart(step.hue, from.hue) <= 3.0, "{}: {name} hue {:.1}", preset.id, step.hue);
                }
                let number = name.strip_prefix("--dark_").and_then(|rest| rest.strip_suffix("_color"));
                if let Some(number) = number.and_then(|number| number.parse::<u32>().ok()) {
                    greys.push((number, step.lightness));
                }
            }
            // The greys get darker as their number grows, as in Lilac.
            greys.sort_by_key(|&(number, _)| number);
            assert_eq!(greys.len(), 25);
            for pair in greys.windows(2) {
                assert!(pair[1].1 < pair[0].1, "{}: dark_{}", preset.id, pair[1].0);
            }
        }
    }

    #[test]
    fn the_users_own_colors_reach_the_contrasts_whatever_the_two_colors_are() {
        let themes = sweep();
        assert_eq!(themes.len(), 33 * 33);
        for theme in themes {
            let name = format!("{} {}", theme.base_hex(), theme.accent_hex());
            let tokens = ThemeTokens::derived(theme);
            for rule in CONTRAST_RULES {
                for ground in rule.against {
                    let ratio = contrast(tokens.rgb(rule.adjust), tokens.rgb(ground));
                    assert!(ratio >= rule.min, "{name}: {} on {ground} {ratio:.2}", rule.adjust);
                }
            }
            let palette = SegalPalette::from_tokens(&tokens);
            assert_design_md_contrasts(&palette, &name);
            // No theme is a light one: CPUI keeps its dark appearance.
            assert!(SegalTheme { palette, ..SegalTheme::lilac() }.to_cpui_theme().is_dark(), "{name}");
        }
    }

    #[test]
    fn two_colors_short_of_contrast_are_moved_within_their_hues() {
        // A red accent on the grounds of a green base: at the lightness Lilac has, red is too dark
        // to read on the surface, and the canvas is too light to read on the red fills.
        let theme = colors("#00ff00", "#ff0000");
        let before = ThemeTokens::moved_to(theme);
        let primary = before.rgb("--primary_600_color");
        assert_eq!(before.rgb("--vox_on_primary"), before.rgb("--vox_canvas"));
        assert!(contrast(primary, before.rgb("--vox_surface")) < 4.5);
        let fills = ["--primary_650_color", "--primary_700_color"];
        assert!(fills.iter().any(|fill| contrast(before.rgb("--vox_on_primary"), before.rgb(fill)) < 4.5));

        // The fill is made lighter and the text on it darker, each within its hue, and the rest
        // stays where it was.
        let after = ThemeTokens::derived(theme);
        let palette = SegalPalette::from_colors(theme);
        assert_design_md_contrasts(&palette, "green and red");
        assert_eq!(palette.primary, Color::hex(0xff5e4d));
        assert_eq!(palette.on_primary, Color::hex(0x002300));
        assert_eq!(palette.canvas, Color::hex(0x002700));
        assert_eq!(after.rgb("--vox_canvas"), before.rgb("--vox_canvas"));
        assert_eq!(after.rgb("--vox_surface"), before.rgb("--vox_surface"));
        let (was, is) = (to_oklch(primary), to_oklch(after.rgb("--primary_600_color")));
        assert!(is.lightness > was.lightness);
        assert!(hue_apart(is.hue, to_oklch(theme.accent).hue) <= 3.0, "{:.1}", is.hue);
        let (was, is) = (to_oklch(before.rgb("--vox_on_primary")), to_oklch(after.rgb("--vox_on_primary")));
        assert!(is.lightness < was.lightness);
        assert!(hue_apart(is.hue, to_oklch(theme.base).hue) <= 3.0, "{:.1}", is.hue);
    }

    #[test]
    fn a_setting_names_its_colors_and_one_that_is_not_a_theme_is_the_default() {
        let midnight = PRESETS[2].colors;
        assert_eq!(PRESETS[2].id, "midnight");
        assert_eq!(ThemeColors::for_setting("midnight", "#10272B", "#3fc8c2"), midnight);
        assert_eq!(ThemeColors::for_setting(CUSTOM_PRESET, "#10272B", "#3fc8c2"), ThemeColors::from_rgb(0x10272b, 0x3fc8c2));
        // A preset a newer version saved.
        assert_eq!(ThemeColors::for_setting("a_newer_preset", "#10272b", "#3fc8c2"), ThemeColors::DEFAULT);
        assert_eq!(ThemeColors::for_setting("", "#10272b", "#3fc8c2"), ThemeColors::DEFAULT);
        // The user's own colors must be two "#rrggbb", whichever preset is in use.
        for (base, accent) in [("teal", "#3fc8c2"), ("#10272b", "#3fc8c2ff"), ("#10272b", ""), ("10272b", "#3fc8c2")] {
            assert_eq!(ThemeColors::for_setting(CUSTOM_PRESET, base, accent), ThemeColors::DEFAULT, "{base} {accent}");
            assert_eq!(ThemeColors::for_setting("midnight", base, accent), ThemeColors::DEFAULT, "{base} {accent}");
            assert_eq!(ThemeColors::from_hex(base, accent), None);
        }
        let custom = ThemeColors::from_rgb(0x10272b, 0x3fc8c2);
        assert_eq!((custom.base_hex().as_str(), custom.accent_hex().as_str()), ("#10272b", "#3fc8c2"));
        assert_eq!((custom.base(), custom.accent()), (Color::hex(0x10272b), Color::hex(0x3fc8c2)));
    }

    #[test]
    fn a_theme_keeps_its_colors_under_ui_scaling_and_reduced_motion() {
        for preset in PRESETS {
            let plain = SegalTheme::from_colors(preset.colors);
            assert_eq!(plain.ui_scaling_percent, 100);
            assert_eq!(plain.motion, SegalMotion::default_motion());
            let scaled = plain.with_ui_scaling(150).with_reduced_motion(true);
            assert_eq!(scaled.palette, plain.palette, "{}", preset.id);
            assert_eq!(scaled.ui_scaling_percent, 150);
            assert!(scaled.typography.body > SegalTypography::default_scale().body);
            assert!(scaled.spacing.small > SegalSpacing::default_scale().small);

            let cpui = scaled.to_cpui_theme();
            assert_eq!(cpui.is_dark(), !preset.colors.is_light(), "{}", preset.id);
            assert_eq!(cpui.motion, 0.0);
            assert_eq!(cpui.background, plain.palette.canvas);
            assert_eq!(cpui.accent, plain.palette.primary);
            assert_eq!(cpui.accent_foreground, plain.palette.on_primary);
            assert_eq!(cpui.border_strong, plain.palette.field_border);
            // The colors are the same at every size.
            let colors_at = |percent: i64| {
                let theme = plain.with_ui_scaling(percent).to_cpui_theme();
                (theme.background, theme.surface, theme.border, theme.accent, theme.ring, theme.selection)
            };
            assert_eq!(colors_at(40), colors_at(200), "{}", preset.id);
        }
        // Each preset has grounds and an accent of its own.
        for (i, a) in PRESETS.iter().enumerate() {
            for b in &PRESETS[i + 1..] {
                let (a, b) = (SegalPalette::from_colors(a.colors), SegalPalette::from_colors(b.colors));
                assert_ne!(a.canvas, b.canvas);
                assert_ne!(a.primary, b.primary);
            }
        }
    }

    #[test]
    fn diurnal_preserves_saved_paper_colors() {
        let original = ThemeColors::from_rgb(0xf3f4f8, 0x4c58c2).with_light(true);
        for name in ["paper", "Paper", "diurnal", "Diurnal"] {
            assert_eq!(ThemeColors::for_setting(name, "#123456", "#abcdef"), original);
        }
    }

    #[test]
    fn light_presets_restore_as_light_cpui_themes() {
        for preset in PRESETS.iter().filter(|preset| preset.colors.is_light()) {
            let theme = SegalTheme::for_setting(preset.id, "#123456", "#abcdef");
            assert_eq!(theme, SegalTheme::from_colors(preset.colors));
            assert!(!theme.to_cpui_theme().is_dark());
        }
    }

    #[test]
    fn custom_light_colors_reach_every_contrast_target() {
        for (base, accent) in [
            (0xf3f4f8, 0x4c58c2),
            (0xfaf8f5, 0xb84a2a),
            (0xf2f7f5, 0x0d7a72),
            (0xf8f3f7, 0x9b3472),
            (0xffffff, 0x000000),
            (0xfffbe6, 0xca8a04),
        ] {
            let colors = ThemeColors::from_rgb(base, accent).with_light(true);
            let palette = SegalPalette::from_colors(colors);
            assert_design_md_contrasts(&palette, &format!("light #{base:06x} #{accent:06x}"));
            assert!(!SegalTheme::from_colors(colors).to_cpui_theme().is_dark());
        }
    }
}
