//! The rows of the Appearance page the core keeps: the language of the screen, the theme, how
//! the message box sends, and the reading aids. Also the font of the headset's captions, which
//! is drawn on the "Captions and VR" page.
//!
//! The rules are the shipping app's (`Appearance.tsx`, `ThemePicker.tsx`, `themes.ts`,
//! `OverlayFontFamily.tsx`):
//!
//! - The language is one of the two the app is written in and switches at once without a restart.
//! - The theme is one of the presets or the user's own two colors. Choosing a preset keeps the
//!   user's colors for later. A color is sent only as `#` and six hex digits, in lower case; a
//!   preset this version does not know shows as the default one.
//! - The font of the captions is "Automatic" or a family by its name. The core refuses a
//!   family it cannot find while the headset's captions run, and says which languages no
//!   installed font can show.
//!
//! Showing the rows writes nothing. The languages no font can show are read when the captions'
//! page is shown.

use astarot_core::config::{Config, Theme, keys};
use astarot_i18n::keys::companion::LIST_SEPARATOR;
use astarot_i18n::keys::config_page::vr::overlay_font_family as font_text;
use astarot_i18n::keys::config_page::{appearance as text, others};
use astarot_i18n::keys::cpui::settings::appearance as own_text;
use astarot_i18n::keys::cpui::settings::placeholders as placeholder_text;
use astarot_i18n::{Key, tr};
use cpui::Ui;
use segal_cpui::themes::{ALL_PRESETS, CUSTOM_PRESET, DEFAULT_PRESET, ThemeColors};
use segal_cpui::{
    ReadoutTone, SegalPalette, SegalTheme, ThemePreviewCard,
};
use serde_json::{Value, json};

use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{
    FromRequest, OverlayFontFamily, SendMessageButtonTypeInput, ThemeInput, UiLanguageInput,
};
use crate::core_link::{CoreLink, RequestSlot};
use crate::setting_rows::{ChoiceRow, SwitchRow, TextRow, Texts, Writes, choice_row, land, said_under, switch_row, text_row};
use crate::settings_frame::{PageUi, sections};

/// The rows, by their ids among the settings the search finds.
pub mod rows {
    pub const LANGUAGE: &str = "appearance.ui_language";
    pub const THEME: &str = "appearance.theme";
    pub const THEME_BASE: &str = "appearance.theme_base";
    pub const THEME_ACCENT: &str = "appearance.theme_accent";
    pub const SEND_BUTTON: &str = "appearance.send_message_button_type";
    pub const HIRAGANA: &str = "appearance.convert_message_to_hiragana";
    pub const ROMAJI: &str = "appearance.convert_message_to_romaji";
    pub const CAPTION_FONT: &str = "vr.overlay_font_family";
}

/// The languages the app is written in, with their own names.
// i18n-exempt: each language's name in that language
pub const LANGUAGES: [(&str, &str); 2] = [("en", "English"), ("ja", "日本語")];
/// How the message box sends, in the order the choices are shown.
const SEND_BUTTON_TYPES: [&str; 3] = ["hide", "show", "show_and_disable_enter_key"];
/// Let the color field fill the same control column as the other settings.
const COLOR_WIDTH: f32 = 0.0;

/// The color a typed text names: `#` and six hex digits, in lower case.
pub fn color_of(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let digits = typed.strip_prefix('#')?;
    (digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit())).then(|| typed.to_ascii_lowercase())
}

/// The preset a saved theme names, as one of the choices: one this version does not know shows
/// as the default.
pub fn preset_choice(saved: &str) -> &str {
    if saved == CUSTOM_PRESET {
        return CUSTOM_PRESET;
    }
    // Resolve retired IDs before Segal loads a palette. The custom colors are
    // required to be valid even for a preset, where they do not affect the result.
    let colors = ThemeColors::for_setting(Theme::preset_id(saved), "#000000", "#ffffff");
    ALL_PRESETS
        .iter()
        .find(|preset| preset.colors == colors)
        .map_or(DEFAULT_PRESET, |preset| Theme::preset_id(preset.id))
}

/// The theme to save for a choice of `preset`: the user's own two colors go with it, whichever
/// preset is in use.
pub fn theme_with_preset(saved: &astarot_core::config::Theme, preset: &str) -> Value {
    json!({ "preset": preset, "custom": saved.custom })
}

/// The theme to save for one of the user's own colors: the custom theme with that color.
pub fn theme_with_color(saved: &astarot_core::config::Theme, part: &str, color: &str) -> Value {
    let base = if part == "base" { color } else { &saved.custom.base };
    let accent = if part == "accent" { color } else { &saved.custom.accent };
    let mut theme = theme_with_preset(saved, CUSTOM_PRESET);
    theme["custom"]["base"] = json!(base);
    theme["custom"]["accent"] = json!(accent);
    theme
}

/// The fonts the captions can be given, as (saved name, shown name): "Automatic" first, then
/// the saved family when it is none of `families`, then the families.
pub fn caption_font_options(saved: &str, families: &[(String, String)]) -> Vec<(String, String)> {
    let mut options = vec![(String::new(), font_text::AUTO.to_string())];
    let families: Vec<&(String, String)> = families.iter().filter(|(name, _)| !name.is_empty()).collect();
    if !saved.is_empty() && !families.iter().any(|(name, _)| name == saved) {
        options.push((saved.to_owned(), saved.to_owned()));
    }
    options.extend(families.into_iter().cloned());
    options
}

/// A language the core names for the caption fonts, in the language of the screen
/// (`fontLanguages.ts`); a name this screen does not know is shown as the core gave it.
pub fn caption_language_name(language: &str) -> String {
    use astarot_i18n::keys::cpui::settings::caption_languages as names;
    match language {
        "Japanese" => names::JAPANESE.to_string(),
        "Korean" => names::KOREAN.to_string(),
        "Chinese Simplified" => names::CHINESE_SIMPLIFIED.to_string(),
        "Chinese Traditional" => names::CHINESE_TRADITIONAL.to_string(),
        other => other.to_owned(),
    }
}

/// The desktop supplies the native file picker and the image already loaded for the graph.
pub struct BackgroundControls<'a> {
    pub dialogs: &'a dyn astarot_platform::DialogService,
    pub preview: Option<&'a cpui::Bitmap>,
    pub failed: bool,
}

/// The rows over a [`CoreLink`].
#[derive(Default)]
pub struct AppearancePage {
    writes: Writes,
    background_sliders: crate::setting_rows::Sliders,
    picker_failed: bool,
    pub(crate) reload_background: bool,
    texts: Texts,
    /// The languages no installed font can show in the captions, as the core names them.
    missing: Vec<String>,
    missing_read: RequestSlot,
    /// Whether the captions' page asked for them since it was shown.
    asked: bool,
    /// The font was changed since the last read was sent: the languages are read again.
    read_again: bool,
    was_ready: bool,
}

fn preview_card(ui: &mut Ui<'_>, width: f32, theme: &SegalTheme, spec: ThemePreviewCard<'_>) -> segal_cpui::ThemeCardResponse {
    let pad = theme.spacing.xsmall;
    ui.column().w(width).items_center().gap(pad).p(pad).rounded(theme.radii.control).bg(theme.palette.surface)
        .hover(|style| style.bg(theme.palette.secondary_hover)).children(|ui| {
            let sample = ui.canvas(cpui::Sizing::FILL, width * 0.48).rounded(theme.radii.control).paint(|p| {
                let (w, h) = p.size();
                segal_cpui::paint_theme_preview(p, cpui::Rect::new(0., 0., w, h), spec.palette, spec.selected, theme.palette);
            });
            let mut selected = spec.selected;
            let button = ui.toggle(&mut selected, spec.name).small().disabled(spec.disabled).aria_label(spec.name);
            let button = if spec.selected { button.icon(cpui::IconName::Check) } else { button };
            let button = if let Some(hint) = spec.description { button.aria_description(hint) } else { button };
            let button = button.response();
            segal_cpui::ThemeCardResponse { activated: !spec.disabled && (sample.clicked() || button.changed()), button }
        })
}

impl AppearancePage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The changes of the rows on their way, for a test that refuses one.
    #[doc(hidden)]
    pub fn writes_mut(&mut self) -> &mut Writes {
        &mut self.writes
    }

    /// Takes the languages no font can show as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_missing_for_test(&mut self, languages: &[&str]) {
        self.missing = languages.iter().map(|language| (*language).to_owned()).collect();
    }

    /// Once a frame while one of its pages is shown: takes the answers. On the captions' page
    /// (`captions`) it also reads once which languages no font can show, and again after the
    /// font was changed.
    pub fn poll(&mut self, link: &CoreLink, captions: bool) {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, writes: self.writes.disconnected(), ..Self::default() };
        }
        if !ready {
            return;
        }
        self.writes.poll(link);
        // A change of the font asks again, also when a read from before it is still on its way:
        // that read is taken, and the new one is sent after it.
        if self.writes.take_ended(rows::CAPTION_FONT) {
            self.read_again = true;
        }
        // An answer that came is taken first: a read that is due then goes out in this look.
        if let Some(Ok(answer)) = self.missing_read.poll(link).map(|reply| reply.outcome) {
            self.missing = answer.as_array().map_or_else(Vec::new, |languages| languages.iter().filter_map(Value::as_str).map(str::to_owned).collect());
        }
        if captions && (!self.asked || self.read_again) && !self.missing_read.is_pending() {
            self.asked = true;
            self.read_again = false;
            self.missing_read.send_command(link, CoreCommand::GetOverlayFontMissingLanguages);
        }
    }

    /// The captions' page is no longer shown: shown anew, it reads again.
    pub fn left_captions(&mut self) {
        self.asked = false;
    }

    /// Whether a change of the page still waits for the core's answer: the app waits for it
    /// before the core stops.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }
    /// The Appearance page is no longer shown: a color that was typed and not saved yet is
    /// saved now, as when the keyboard leaves its field.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        self.background_sliders.clear();
        for (id, typed) in self.texts.take_left() {
            self.save_color(id, &typed, config, link);
        }
    }

    /// Checks a color that was typed, and sends the theme with it or says why it is not sent.
    fn save_color(&mut self, id: &'static str, typed: &str, config: &Config, link: Option<&CoreLink>) {
        let part = if id == rows::THEME_BASE { "base" } else { "accent" };
        let Some(color) = color_of(typed) else {
            self.texts.set_problem(id, Some(own_text::COLOR_INVALID.to_string()));
            return;
        };
        let theme = theme_with_color(&config.read(keys::THEME), part, &color);
        if let Some(link) = link
            && self.writes.send_command(
                link,
                id,
                CoreCommand::SetTheme(Option::<ThemeInput>::from_request(&theme)),
            )
        {
            self.texts.sent(id);
        }
    }

    /// Draws the language and the theme. Returns whether a restart was requested.
    pub fn show_look(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, background: Option<BackgroundControls<'_>>) -> bool {
        let ready = link.is_some_and(CoreLink::is_ready);
        let restart = false;
        page.section(ui, sections::APPEARANCE_LOOK, |ui, page| {
            crate::setting_rows::page_rows(ui, theme, |ui| {
                // The language of the screen switches immediately without restarting.
                let saved: String = config.read(keys::UI_LANGUAGE);
                let options: Vec<(String, String)> = LANGUAGES.iter().map(|(id, name)| ((*id).to_owned(), (*name).to_owned())).collect();
                let refusal = self.writes.refusal(rows::LANGUAGE).map(str::to_owned);
                let chosen = choice_row(
                    ui,
                    theme,
                    page,
                    ChoiceRow {
                        blocked: None,
                        id: rows::LANGUAGE,
                        label: text::ui_language::LABEL,
                        description: None,
                        value: &saved,
                        options: &options,
                        disabled: !ready,
                        refusal: refusal.as_deref(),
                    },
                );
                if let (Some(language), Some(link)) = (chosen, link) {
                    self.writes.send_command(
                        link,
                        rows::LANGUAGE,
                        CoreCommand::SetUiLanguage(Option::<UiLanguageInput>::from_request(&json!(language))),
                    );
                }

                // The theme: a visual preview grid of every preset plus the user's own two colors.
                let saved = config.read(keys::THEME);
                let active_preset = preset_choice(&saved.preset);
                let colors_pending = self.writes.is_pending(rows::THEME_BASE) || self.writes.is_pending(rows::THEME_ACCENT);
                let theme_disabled = !ready || self.writes.is_pending(rows::THEME) || colors_pending;
                let refusal = self.writes.refusal(rows::THEME).map(str::to_owned);
                let gap = theme.spacing.small;
                let room = (page.width() - 2. * theme.spacing.medium).max(1.);
                let columns = ((room + gap) / (148. * theme.ui_scaling_percent as f32 / 100. + gap)).floor().clamp(1., 4.);
                let card_width = ((room + gap) / columns - gap).floor().min(210.);
                let theme_label = text::theme::LABEL.to_string();
                let theme_desc = text::theme::DESC.to_string();

                let custom_base = saved.custom.base.as_str();
                let custom_accent = saved.custom.accent.as_str();
                let custom_colors = ThemeColors::from_hex(custom_base, custom_accent).unwrap_or(ThemeColors::DEFAULT);

                let mut chosen: Option<String> = None;

                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-sm">
                        <row class="w-full items-center gap-sm">
                            <heading class="text-body font-semibold">{theme_label.clone()}</heading>
                            { crate::resources_page::info(ui, theme, &theme_label, &theme_desc); }
                        </row>
                        {
                            for (light, heading) in [
                                (Some(false), text::theme::DARK),
                                (Some(true), text::theme::LIGHT),
                                (None, text::theme::CUSTOM),
                            ] {
                                segal_cpui::view!(ui, theme, {
                                    <text class="text-description text-secondary">{heading.to_string()}</text>
                                    <row class="w-full flex-wrap gap-sm items-start pb-sm">
                                        {
                                            let mut show_card = |id: &str, name: &str, colors| {
                                                let selected = active_preset == id;
                                                let card = preview_card(
                                                    ui, card_width,
                                                    theme,
                                                    ThemePreviewCard {
                                                        name,
                                                        palette: SegalPalette::from_colors(colors),
                                                        selected,
                                                        disabled: theme_disabled,
                                                        description: Some(&theme_desc),
                                                    },
                                                );
                                                if selected {
                                                    land(ui, page, rows::THEME, &card.button, theme_disabled);
                                                } else if !theme_disabled {
                                                    page.tab_stop(&card.button);
                                                }
                                                if card.activated && !selected {
                                                    chosen = Some(id.to_owned());
                                                }
                                            };
                                            if let Some(light) = light {
                                                for item in ALL_PRESETS.iter().filter(|item| item.colors.is_light() == light) {
                                                    let id = Theme::preset_id(item.id);
                                                    let name = Key::find(&format!("config_page.appearance.theme.presets.{id}"))
                                                        .map_or_else(|| id.to_owned(), |key| key.to_string());
                                                    show_card(id, &name, item.colors);
                                                }
                                            } else {
                                                show_card(CUSTOM_PRESET, &text::theme::CUSTOM.to_string(), custom_colors);
                                            }
                                        }
                                    </row>
                                });
                            }

                            said_under(ui, theme, None, refusal.as_deref());
                        }
                    </col>
                });

                if let (Some(preset), Some(link)) = (chosen, link) {
                    let next_theme = theme_with_preset(&saved, &preset);
                    self.writes.send_command(
                        link,
                        rows::THEME,
                        CoreCommand::SetTheme(Option::<ThemeInput>::from_request(&next_theme)),
                    );
                    ui.request_repaint();
                }
                if active_preset != CUSTOM_PRESET {
                    return;
                }
                let pending = colors_pending || self.writes.is_pending(rows::THEME);
                for (id, part, label, description) in
                    [(rows::THEME_BASE, "base", text::theme::base::LABEL, text::theme::base::DESC), (rows::THEME_ACCENT, "accent", text::theme::accent::LABEL, text::theme::accent::DESC)]
                {
                    let color = if part == "base" { saved.custom.base.clone() } else { saved.custom.accent.clone() };
                    let refusal = self.writes.refusal(id).map(str::to_owned);
                    let typed = text_row(
                        ui,
                        theme,
                        page,
                        &mut self.texts,
                        TextRow { blocked: None, range: None, id, label, description: Some(description), saved: &color, placeholder: Some(placeholder_text::HEX_COLOR.to_string()), width: COLOR_WIDTH, disabled: !ready, pending, refusal: refusal.as_deref() },
                    );
                    if let Some(typed) = typed {
                        self.save_color(id, &typed, config, link);
                        ui.request_repaint();
                    }
                }
                if let Some(controls) = background {
                    self.background_rows(ui, theme, page, link, &saved, controls, !ready || pending);
                }
            });
        });
        restart
    }

    fn background_rows(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>, saved: &Theme, controls: BackgroundControls<'_>, disabled: bool) {
        use astarot_platform::{DialogKey, DialogOutcome, FileFilter, PickKind, PickRequest};
        use crate::setting_rows::{slider_row, SliderRow};
        use text::theme as labels;

        let picker = DialogKey::new("theme-background");
        let dialogs = controls.dialogs;
        let mut next = saved.clone();
        match dialogs.take_outcome(&picker) {
            Some(DialogOutcome::Picked(paths)) => {
                if let Some(path) = paths.first().and_then(|path| path.to_str()) {
                    next.custom.background = Some(astarot_core::config::ThemeBackground {
                        path: path.to_owned(),
                        opacity: saved.custom.background.as_ref().map_or(25, |image| image.opacity),
                    });
                    self.reload_background = next.custom.background == saved.custom.background;
                    self.picker_failed = false;
                    ui.request_repaint();
                } else {
                    self.picker_failed = true;
                }
            }
            Some(DialogOutcome::Unavailable) => self.picker_failed = true,
            _ => {}
        }
        let locked = disabled || dialogs.is_pending(&picker);
        page.row(ui, "appearance.background", 0., |ui, _| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                let choose = labels::CHOOSE_IMAGE.to_string();
                let available = dialogs.is_available();
                segal_cpui::setting_row_trailing(ui, theme, &labels::BACKGROUND.to_string(), Some(&labels::BACKGROUND_DESC.to_string()),
                    segal_cpui::TrailingControl::Button, |ui| {
                        let button = ui.button(&choose).disabled(locked || !available).response();
                        if button.clicked() {
                            let request = PickRequest::new(PickKind::File).title(choose.clone())
                                .filter(FileFilter::new("PNG, JPEG, WebP", &["png", "jpg", "jpeg", "webp"]));
                            self.picker_failed = dialogs.request(picker.clone(), request).is_err();
                        }
                        button.focused()
                    }, |_| {});
                if !available {
                    ui.text(labels::PICKER_UNAVAILABLE.to_string()).text_color(theme.palette.secondary_text);
                }
                if let Some(image) = &saved.custom.background {
                    ui.row().w_fill().items_center().gap(theme.spacing.small).children(|ui| {
                        if let Some(bitmap) = controls.preview {
                            let (w, h) = bitmap.size();
                            let scale = (84. / w as f32).min(48. / h as f32);
                            ui.image(bitmap).size(w as f32 * scale, h as f32 * scale);
                        }
                        let name = std::path::Path::new(&image.path).file_name().and_then(|n| n.to_str()).unwrap_or(&image.path);
                        let file = ui.text(name).w_fill().truncate().response();
                        segal_cpui::tooltip(ui, theme, &file, &image.path);
                        let danger = segal_cpui::danger_theme(&ui.theme(), theme);
                        let remove = ui.with_theme(danger, |ui| ui.button(labels::REMOVE_IMAGE.to_string()).small().ghost().disabled(locked).clicked());
                        if remove {
                            next.custom.background = None;
                            self.picker_failed = false;
                        }
                    });
                }
                if controls.failed || self.picker_failed {
                    ui.text(labels::IMAGE_ERROR.to_string()).text_color(theme.palette.state_warning);
                }
            });
        });
        if let Some(image) = &saved.custom.background {
            let value = slider_row(ui, theme, page, &mut self.background_sliders, SliderRow {
                blocked: None, id: "appearance.background_opacity", label: labels::OPACITY, description: None,
                value: i64::from(image.opacity), min: 0, max: 100, step: 1,
                said: &|value| format!("{value}%"), disabled: locked, refusal: None,
            });
            if let (Some(value), Some(image)) = (value, &mut next.custom.background) {
                image.opacity = value as u8;
            }
        }
        if &next != saved && let Some(link) = link {
            self.writes.send_command(link, rows::THEME, CoreCommand::SetTheme(Option::<ThemeInput>::from_request(&json!(next))));
            ui.request_repaint();
        }
    }

    /// Draws what the page keeps behind "More settings": how the message box sends, and the
    /// reading aids.
    pub fn show_more(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let ready = link.is_some_and(CoreLink::is_ready);
        page.advanced(ui, |ui, page| {
            page.section(ui, sections::APPEARANCE_MORE, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(text::SECTION_LABEL_SEND_BUTTONS).to_string()}>
                        {
                            let saved: String = config.read(keys::SEND_MESSAGE_BUTTON_TYPE);
                            let options: Vec<(String, String)> = SEND_BUTTON_TYPES
                                .iter()
                                .map(|kind| {
                                    let name = Key::find(&format!("config_page.appearance.send_message_button_type.{kind}")).map_or_else(|| (*kind).to_owned(), |key| key.to_string());
                                    ((*kind).to_owned(), name)
                                })
                                .collect();
                            let refusal = self.writes.refusal(rows::SEND_BUTTON).map(str::to_owned);
                            let chosen = choice_row(
                                ui,
                                theme,
                                page,
                                ChoiceRow {
                                    blocked: None,
                                    id: rows::SEND_BUTTON,
                                    label: text::send_message_button_type::LABEL,
                                    description: None,
                                    value: &saved,
                                    options: &options,
                                    disabled: !ready,
                                    refusal: refusal.as_deref(),
                                },
                            );
                            if let (Some(kind), Some(link)) = (chosen, link) {
                                self.writes.send_command(
                                    link,
                                    rows::SEND_BUTTON,
                                    CoreCommand::SetSendMessageButtonType(
                                        Option::<SendMessageButtonTypeInput>::from_request(&json!(kind)),
                                    ),
                                );
                                ui.request_repaint();
                            }
                        }
                    </setting_group>
                    <setting_group title={&tr!(others::SECTION_LABEL_READING_AIDS).to_string()}>
                        {
                            let rows = [
                                (rows::HIRAGANA, others::convert_message_to_hiragana::LABEL, config.read(keys::CONVERT_MESSAGE_TO_HIRAGANA), "convert_message_to_hiragana"),
                                (rows::ROMAJI, others::convert_message_to_romaji::LABEL, config.read(keys::CONVERT_MESSAGE_TO_ROMAJI), "convert_message_to_romaji"),
                            ];
                            for (id, label, on, name) in rows {
                                let description = Some(others::common_convert_message_hiragana_romaji::DESC_1);
                                switch_row(ui, theme, page, &mut self.writes, link, SwitchRow { id, label, description, on, name, blocked: None });
                            }
                        }
                    </setting_group>
                });
            });
        });
    }

    /// Draws the font of the headset's captions, on the captions' page. `families` are the
    /// fonts the app offers, as (saved name, shown name).
    pub fn show_caption_font(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, families: &[(String, String)]) {
        let ready = link.is_some_and(CoreLink::is_ready);
        page.section(ui, sections::VR_FONT, |ui, page| {
            crate::setting_rows::page_rows(ui, theme, |ui| {
                let saved: String = config.read(keys::OVERLAY_FONT_FAMILY);
                let options = caption_font_options(&saved, families);
                let refusal = self.writes.refusal(rows::CAPTION_FONT).map(str::to_owned);
                let chosen = choice_row(
                    ui,
                    theme,
                    page,
                    ChoiceRow {
                        blocked: None,
                        id: rows::CAPTION_FONT,
                        label: font_text::LABEL,
                        description: Some(font_text::DESC),
                        value: &saved,
                        options: &options,
                        disabled: !ready,
                        refusal: refusal.as_deref(),
                    },
                );
                if let (Some(family), Some(link)) = (chosen, link) {
                    self.writes.send_command(
                        link,
                        rows::CAPTION_FONT,
                        CoreCommand::SetOverlayFontFamily(Option::<OverlayFontFamily>::from_request(&json!(family))),
                    );
                    ui.request_repaint();
                }
                if !self.missing.is_empty() {
                    let languages = self.missing.iter().map(|language| caption_language_name(language)).collect::<Vec<_>>().join(&LIST_SEPARATOR.to_string());
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Warning} message={&tr!(font_text::MISSING, languages = languages).to_string()} />
                    });
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_is_a_hash_and_six_hex_digits_saved_in_lower_case() {
        assert_eq!(color_of("#A47AF5"), Some("#a47af5".to_owned()));
        assert_eq!(color_of(" #261633 "), Some("#261633".to_owned()));
        for typed in ["", "#fff", "261633", "#26163g", "#2616333", "red"] {
            assert_eq!(color_of(typed), None, "{typed}");
        }
    }

    #[test]
    fn a_preset_keeps_the_users_colors_and_a_color_makes_the_theme_custom() {
        let saved = astarot_core::config::Theme {
            preset: "dark_plum".into(),
            custom: astarot_core::config::ThemeColors { base: "#111111".into(), accent: "#222222".into(), background: None },
        };
        assert_eq!(theme_with_preset(&saved, "burgundy"), json!({ "preset": "burgundy", "custom": { "base": "#111111", "accent": "#222222" } }));
        assert_eq!(theme_with_color(&saved, "accent", "#333333"), json!({ "preset": "custom", "custom": { "base": "#111111", "accent": "#333333" } }));
        // A preset this version does not know shows as the default one; the user's own stays.
        assert_eq!(preset_choice("neon"), DEFAULT_PRESET);
        for preset in ALL_PRESETS {
            let id = Theme::preset_id(preset.id);
            assert_eq!(preset_choice(id), id);
        }
        for (saved, current) in [
            ("dark_plum", "indigo"),
            ("lilac", "indigo"),
            ("rose", "amber"),
            ("lagoon", "burgundy"),
            ("midnight", "nocturnal"),
            ("airmail", "celeste"),
            ("petal", "sakura"),
            ("paper", "diurnal"),
        ] {
            assert_eq!(preset_choice(saved), current);
        }
        assert_eq!(preset_choice(CUSTOM_PRESET), CUSTOM_PRESET);
    }

    #[test]
    fn the_caption_fonts_start_with_automatic_and_keep_a_saved_family_that_is_not_listed() {
        let _language = astarot_i18n::testing::use_language("en");
        let families = [(String::new(), "Packaged".to_owned()), ("Meiryo".to_owned(), "Meiryo".to_owned())];
        let names = |saved: &str| caption_font_options(saved, &families).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        assert_eq!(names(""), ["", "Meiryo"]);
        assert_eq!(names("Meiryo"), ["", "Meiryo"]);
        assert_eq!(names("Noto Sans CJK JP"), ["", "Noto Sans CJK JP", "Meiryo"]);
        assert_eq!(caption_font_options("", &families)[0].1, "Automatic (the system's usual fonts)");
    }
}
