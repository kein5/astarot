//! The desktop captions' rows of the "Captions and VR" page: the switch, and where the captions
//! stand and how they look.
//!
//! The rules are the shipping app's (`DesktopCaptionOverlay.tsx`), as far as the CPUI captions go:
//!
//! - The rows are shown only where this PC can show desktop captions.
//! - The switch is the one of the voice route and of the quick settings: it goes through the
//!   realtime controller, which opens and closes the caption window, and saves the choice.
//! - Where the captions stand (the bottom or the top of the screen), the text size, how long a
//!   caption stays and the darkness of the plate behind the words are one saved value
//!   (`/set/data/overlay_desktop_settings`). A change names every part, and leaves all but the
//!   changed one empty, which the core reads as "keep what is saved". A slider saves when it is
//!   let go.
//! - Until the core has answered, the rows show what was sent, and take no other change.
//!
//! The shipping captions also move with Ctrl and a drag, change size with Ctrl and "+" or "-",
//! and show a strip of how each input went; the CPUI caption window does none of these yet, so
//! no row offers them.

use astarot_core::config::{Config, keys};
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{DesktopCaptions as DesktopCaptionsInput, FromRequest};
use astarot_i18n::keys::config_page::common as common_text;
use astarot_i18n::keys::config_page::vr as text;
use astarot_i18n::keys::cpui::settings::desktop_captions as own_text;
use astarot_i18n::tr;
use cpui::Ui;
use segal_cpui::{SegalTheme, SwitchOptions, TrailingControl, scaled_switch, setting_row_trailing};
use serde_json::{Value, json};

use crate::caption_look::with_part;
use crate::core_link::CoreLink;
use crate::setting_rows::{ChoiceRow, SliderRow, Sliders, Writes, choice_row, land, slider_row};
use crate::settings_frame::{PageUi, sections};

/// The id under which a change of the look is sent.
pub const WRITE_ID: &str = "vr.desktop_overlay_settings";
/// The parts of the saved value, as the core names them.
pub const FIELDS: [&str; 4] = ["position", "font_size", "display_duration", "opacity"];

/// The request that changes one part of the look and nothing else.
pub fn change_of(field: &str, value: Value) -> Value {
    let mut request: serde_json::Map<String, Value> = FIELDS.iter().map(|name| ((*name).to_owned(), Value::Null)).collect();
    request.insert(field.to_owned(), value);
    Value::Object(request)
}

/// The desktop captions' rows.
#[derive(Debug, Default)]
pub struct DesktopCaptions {
    sliders: Sliders,
    /// The look as it was sent, while the core has not answered.
    sent: Option<Value>,
    /// What the switch was pressed for, for its host to hand to the realtime controller.
    toggled: Option<bool>,
}

impl DesktopCaptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// The page is no longer shown: what a slider held is forgotten.
    pub fn left(&mut self) {
        self.sliders.clear();
    }

    /// What the switch was pressed for since the last look, once.
    pub fn take_toggle(&mut self) -> Option<bool> {
        self.toggled.take()
    }

    /// The switch. `on` is whether the captions are on; `ready` whether the app can change it now.
    pub fn show_switch(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, on: bool, ready: bool) {
        page.section(ui, sections::VR_DESKTOP, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::SECTION_LABEL_DESKTOP_OVERLAY).to_string()}>
                    {
                        let label = text::desktop_overlay::LABEL.to_string();
                        let description = own_text::SWITCH_DESC.to_string();
                        let disabled = !ready;
                        let mut switch_resp = None;
                        let interaction = setting_row_trailing(
                            ui,
                            theme,
                            &label,
                            Some(&description),
                            TrailingControl::Switch,
                            |ui| {
                                let mut shown = on;
                                let response = scaled_switch(
                                    ui,
                                    theme,
                                    &mut shown,
                                    "",
                                    SwitchOptions { disabled, name: Some(&label), description: Some(&description), at_row_end: true, ..SwitchOptions::default() },
                                );
                                land(ui, page, "vr.desktop_overlay", &response, disabled);
                                let focused = response.focused();
                                switch_resp = Some(response);
                                focused
                            },
                            |_| {},
                        );
                        if switch_resp.as_ref().is_some_and(|switch| interaction.toggle_switch(ui, switch, disabled)) {
                            self.toggled = Some(!on);
                            ui.request_repaint();
                        }
                    }
                </setting_group>
            });
        });
    }

    /// Where the captions stand and how they look.
    pub fn show_look(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, writes: &mut Writes) {
        let ready = link.is_some_and(CoreLink::is_ready);
        if !writes.is_pending(WRITE_ID) {
            self.sent = None;
        }
        let pending = writes.is_pending(WRITE_ID);
        let look: Value = self.sent.clone().unwrap_or_else(|| config.read_json(keys::OVERLAY_DESKTOP_SETTINGS));
        let disabled = !ready || pending;
        let mut changed: Option<(&str, Value)> = None;
        let sliders = &mut self.sliders;
        page.section(ui, sections::VR_DESKTOP_LOOK, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::SECTION_LABEL_DESKTOP_OVERLAY).to_string()}>
                    {
                        let positions = [
                            ("bottom".to_owned(), text::desktop_overlay_position::BOTTOM.to_string()),
                            ("top".to_owned(), text::desktop_overlay_position::TOP.to_string()),
                        ];
                        let position = if look["position"].as_str() == Some("top") { "top" } else { "bottom" };
                        let chosen = choice_row(
                            ui,
                            theme,
                            page,
                            ChoiceRow {
                                blocked: None,
                                id: "vr.desktop_overlay_position",
                                label: text::desktop_overlay_position::LABEL,
                                description: Some(own_text::POSITION_DESC),
                                value: position,
                                options: &positions,
                                disabled,
                                refusal: writes.refusal(WRITE_ID),
                            },
                        );
                        if let Some(position) = chosen {
                            changed = Some(("position", json!(position)));
                        }

                        // i18n-exempt: a size with its unit sign
                        let px = |shown: i64| format!("{shown} px");
                        let size = slider_row(
                            ui,
                            theme,
                            page,
                            sliders,
                            SliderRow {
                                blocked: None,
                                id: "vr.desktop_overlay_font_size",
                                label: text::desktop_overlay_font_size::LABEL,
                                description: None,
                                value: look["font_size"].as_i64().unwrap_or(28),
                                min: 16,
                                max: 72,
                                step: 2,
                                said: &px,
                                disabled,
                                refusal: None,
                            },
                        );
                        if let Some(size) = size {
                            changed = Some(("font_size", json!(size)));
                        }

                        let seconds = |shown: i64| tr!(common_text::DURATION_SECONDS, count = shown).to_string();
                        let display = slider_row(
                            ui,
                            theme,
                            page,
                            sliders,
                            SliderRow {
                                blocked: None,
                                id: "vr.desktop_overlay_display_duration",
                                label: text::desktop_overlay_display_duration::LABEL,
                                description: Some(own_text::DISPLAY_DESC),
                                value: look["display_duration"].as_i64().unwrap_or(6),
                                min: 1,
                                max: 60,
                                step: 1,
                                said: &seconds,
                                disabled,
                                refusal: None,
                            },
                        );
                        if let Some(display) = display {
                            changed = Some(("display_duration", json!(display)));
                        }

                        // i18n-exempt: a number with its unit sign
                        let percent = |shown: i64| format!("{shown}%");
                        let opacity = slider_row(
                            ui,
                            theme,
                            page,
                            sliders,
                            SliderRow {
                                blocked: None,
                                id: "vr.desktop_overlay_opacity",
                                label: text::desktop_overlay_opacity::LABEL,
                                description: Some(text::desktop_overlay_opacity::DESC),
                                value: (look["opacity"].as_f64().unwrap_or(0.6) * 100.0).round() as i64,
                                min: 0,
                                max: 100,
                                step: 5,
                                said: &percent,
                                disabled,
                                refusal: None,
                            },
                        );
                        if let Some(opacity) = opacity {
                            changed = Some(("opacity", json!(opacity as f64 / 100.0)));
                        }
                    }
                </setting_group>
            });
        });

        if let Some(link) = link
            && let Some((field, value)) = changed
            && writes.send_command(
                link,
                WRITE_ID,
                CoreCommand::SetOverlayDesktopSettings(Option::<DesktopCaptionsInput>::from_request(
                    &change_of(field, value.clone()),
                )),
            )
        {
            self.sent = Some(with_part(&look, field, value));
            ui.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_names_every_part_and_leaves_all_but_one_to_the_core() {
        assert_eq!(
            change_of("font_size", json!(40)),
            json!({ "position": null, "font_size": 40, "display_duration": null, "opacity": null })
        );
        assert_eq!(change_of("position", json!("top"))["position"], "top");
    }
}
