//! The settings one changes with the headset on: where the captions are and how large, how loud the
//! speech is, and the languages of the translation. Everything else is on the desktop.
use astarot_core::config::{Config, TABS, keys};
use astarot_core::controller::Core;
use astarot_core::dispatch::{CoreCommand, CoreSwitch, OverlayLogKind};
use astarot_core::protocol::input::{FromRequest, Int, LogWindow, OverlaySampleText, TabNoChoice};
use astarot_i18n::keys::vr_pages::settings as words;
use astarot_i18n::keys::config_page::vr as look_text;
use astarot_i18n::tr;
use cpui::{FontWeight, IconName, Ui};
use segal_cpui::{ItemMark, SegalTheme, SwitchOptions, paint_item_mark, scaled_switch};
use serde_json::{Value, json};

use crate::caption_look::{Log, PARTS, change_of, sample_text};
use crate::core_link::CoreLink;
use crate::setting_rows::Writes;

/// How loud the speech can be, as the core takes it (%).
const VOLUMES: [i64; 3] = [50, 100, 200];
const VOLUME: &str = "vr.pages.volume";
const PRESET: &str = "vr.pages.preset";
/// What says where a caption is, besides what it is attached to.
const PLACE: [&str; 6] = ["x_pos", "y_pos", "z_pos", "x_rotation", "y_rotation", "z_rotation"];
const TRACKERS: [(&str, astarot_i18n::Key); 3] = [("HMD", words::HEAD), ("LeftHand", look_text::LEFT_HAND), ("RightHand", look_text::RIGHT_HAND)];
const ROW: f32 = 34.;

/// A part of the look that two buttons change by its step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Step {
    field: &'static str,
    up: bool,
}

/// What a press asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Change {
    /// Which of the two captions the rows are about.
    Edit(Log),
    Show(Log, bool),
    Step(Log, Step),
    Attach(Log, &'static str),
    ResetPlace(Log),
    Volume(i64),
    Preset(&'static str),
}

/// The settings as they are now.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tune {
    log: Log,
    on: bool,
    look: Value,
    volume: i64,
    preset: String,
    /// The languages of each preset.
    languages: Vec<String>,
    /// The saved workflow that is on, which keeps the preset it was saved with.
    fixed: Option<String>,
    /// What the core refused of the last change of the captions, the volume and the preset.
    refusals: [Option<String>; 3],
}

/// Which of the captions is edited first: the one that is on.
pub(super) fn first_log(config: &Config) -> Log {
    if !config.read(keys::OVERLAY_SMALL_LOG) && config.read(keys::OVERLAY_LARGE_LOG) { Log::Large } else { Log::Small }
}

fn is_on(config: &Config, log: Log) -> bool {
    config.read(match log {
        Log::Small => keys::OVERLAY_SMALL_LOG,
        Log::Large => keys::OVERLAY_LARGE_LOG,
    })
}

/// The look as it will be once the core took the changes that are on their way. The next step goes
/// on from there.
fn look_of(config: &Config, log: Log, writes: &Writes) -> Value {
    let mut look = config.read_json(match log {
        Log::Small => keys::OVERLAY_SMALL_LOG_SETTINGS,
        Log::Large => keys::OVERLAY_LARGE_LOG_SETTINGS,
    });
    if let Some(waiting) = writes.latest(log.write_id()) {
        lay_over(&mut look, waiting);
    }
    look
}

/// Lays the parts that `change` names over `look`. The others are null ([`change_of`]).
fn lay_over(look: &mut Value, change: &Value) {
    for (part, value) in change.as_object().into_iter().flatten().filter(|(_, value)| !value.is_null()) {
        look[part] = value.clone();
    }
}

/// The row that turns a caption on. Its look is another one, so that neither takes the place of the
/// other while both wait for the core.
fn show_id(log: Log) -> &'static str {
    match log {
        Log::Small => "vr.pages.show_small",
        Log::Large => "vr.pages.show_large",
    }
}

impl Tune {
    pub fn read(core: &Core, log: Log, writes: &Writes) -> Self {
        let config = core.config();
        let saved = core.language_project();
        let fixed = saved.as_ref().map(|project| project.name.clone());
        let project = saved.unwrap_or_else(|| core.default_project());
        let refusal = |id: &str| writes.refusal(id).map(str::to_owned);
        Self {
            log,
            on: writes.switch_value(show_id(log), is_on(config, log)),
            look: look_of(config, log, writes),
            volume: config.read(keys::TTS_OUTPUT_VOLUME),
            preset: project.tab.clone(),
            languages: TABS.iter().map(|tab| crate::language_names::preset(&project.languages_of(tab))).collect(),
            fixed,
            refusals: [refusal(show_id(log)).or_else(|| refusal(log.write_id())), refusal(VOLUME), refusal(PRESET)],
        }
    }

    /// Asks the core for `change`. Returns whether the look of the captions changed, which they
    /// show at once with a sample.
    pub fn send(change: Change, link: &CoreLink, writes: &mut Writes) -> bool {
        // Of the requests that wait only the last is sent, so it has the parts of those before it.
        let look = |writes: &mut Writes, log: Log, change: Value| {
            let mut request = writes.latest(log.write_id()).cloned().unwrap_or_else(|| change.clone());
            lay_over(&mut request, &change);
            let kind = match log {
                Log::Small => OverlayLogKind::Small,
                Log::Large => OverlayLogKind::Large,
            };
            writes.send_command(
                link,
                log.write_id(),
                CoreCommand::SetOverlayLogSettings {
                    kind,
                    settings: Option::<LogWindow>::from_request(&request),
                },
            )
        };
        let sent = match change {
            Change::Edit(_) => return false,
            Change::Show(log, on) => {
                let switch = match log {
                    Log::Small => CoreSwitch::OverlaySmallLog,
                    Log::Large => CoreSwitch::OverlayLargeLog,
                };
                writes.send_command(link, show_id(log), CoreCommand::SetSwitch { switch, enabled: on }) && on
            }
            Change::Step(log, step) => {
                let look_now = look_of(link.backend().core().config(), log, writes);
                let Some(value) = step.of(&look_now) else { return false };
                look(writes, log, change_of(step.field, value))
            }
            Change::Attach(log, tracker) => look(writes, log, placed(change_of("tracker", json!(tracker)))),
            Change::ResetPlace(log) => look(writes, log, placed(change_of("tracker", Value::Null))),
            Change::Volume(volume) => {
                writes.send_command(link, VOLUME, CoreCommand::SetTtsOutputVolume(Int(Some(volume))));
                return false;
            }
            Change::Preset(tab) => {
                writes.send_command(
                    link,
                    PRESET,
                    CoreCommand::SetSelectedTabNo(Option::<TabNoChoice>::from_request(&json!(tab))),
                );
                return false;
            }
        };
        if sent {
            // Its answer echoes the text, and nobody waits for it.
            let sample = sample_text(0);
            link.send_command(CoreCommand::SendTextOverlay(OverlaySampleText::from_request(&json!(sample))));
        }
        sent
    }
}

/// `request` with the caption back in the middle of what it is attached to, where it is in sight.
fn placed(mut request: Value) -> Value {
    for field in PLACE {
        request[field] = json!(0.0);
    }
    request
}

/// Whether a caption is away from the middle of what it is attached to.
fn is_moved(look: &Value) -> bool {
    PLACE.iter().any(|field| look[field].as_f64().is_some_and(|value| value != 0.))
}

impl Step {
    /// The value one step from that of `look`. `None`: it is as far as it goes.
    fn of(self, look: &Value) -> Option<Value> {
        let part = PARTS.iter().find(|part| part.field == self.field)?;
        let before = part.unit.of_saved(&look[part.field]);
        let after = (before + if self.up { part.step } else { -part.step }).clamp(part.min, part.max);
        (after != before).then(|| part.unit.to_saved(after))
    }
}

/// Draws the page and returns what was pressed.
pub(super) fn show(ui: &mut Ui<'_>, theme: &SegalTheme, tune: &Tune) -> Option<Change> {
    // Its groups each ask in their own closure, and one press is in one of them.
    let change = std::cell::Cell::new(None);
    segal_cpui::view!(ui, theme, {
        <scroll class="w-full h-full gap-[8]">
            {
                let reset = |ui: &mut Ui<'_>| {
                    let name = words::RESET.to_string();
                    let btn = ui.button(&name).small().icon(IconName::Undo).ghost().aria_label(&name).disabled(!tune.on || !is_moved(&tune.look)).response();
                    segal_cpui::tooltip(ui, theme, &btn, &name);
                    if btn.clicked() {
                        change.set(Some(Change::ResetPlace(tune.log)));
                    }
                };
                group(ui, theme, words::CAPTIONS, reset, tune.refusals[0].as_deref(), |ui| {
                    row(ui, theme, None, |ui| {
                        let mut log = tune.log;
                        let picked = segal_cpui::segmented(ui, theme, &words::CAPTIONS.to_string(), &mut log, &[
                            segal_cpui::Segment::new(Log::Small, &look_text::SINGLE_LINE.to_string()),
                            segal_cpui::Segment::new(Log::Large, &look_text::MULTI_LINES.to_string()),
                        ], false);
                        if picked {
                            change.set(Some(Change::Edit(log)));
                        }
                    });
                    row(ui, theme, Some(words::SHOW), |ui| {
                        let (mut on, name) = (tune.on, words::SHOW.to_string());
                        if scaled_switch(ui, theme, &mut on, "", SwitchOptions { name: Some(&name), at_row_end: true, ..SwitchOptions::default() }).changed() {
                            change.set(Some(Change::Show(tune.log, !tune.on)));
                        }
                    });
                    ui.column().w_fill().gap(4.).disabled(!tune.on).children(|ui| {
                        row(ui, theme, Some(words::PLACE), |ui| {
                            let mut tracker = tune.look["tracker"].as_str().unwrap_or_default();
                            let picked = ui.segmented(&mut tracker).aria_label(words::PLACE).children(|each| {
                                for (id, name) in TRACKERS {
                                    each.item(id, name);
                                }
                            });
                            if picked && let Some((id, _)) = TRACKERS.iter().find(|(id, _)| *id == tracker) {
                                change.set(Some(Change::Attach(tune.log, id)));
                            }
                        });
                        for (field, name, [down, up]) in [
                            ("y_pos", words::HEIGHT, [words::LOWER, words::RAISE]),
                            ("z_pos", words::DISTANCE, [words::NEARER, words::FARTHER]),
                            ("ui_scaling", words::SIZE, [words::SMALLER, words::LARGER]),
                        ] {
                            row(ui, theme, Some(name), |ui| {
                                if let Some(step) = stepper(ui, theme, &tune.look, field, [down, up]) {
                                    change.set(Some(Change::Step(tune.log, step)));
                                }
                            });
                        }
                    });
                });
                group(ui, theme, words::VOLUME, |_| {}, tune.refusals[1].as_deref(), |ui| {
                    row(ui, theme, None, |ui| {
                        let mut volume = tune.volume;
                        let picked = ui.segmented(&mut volume).w_fill().aria_label(words::VOLUME).children(|each| {
                            for volume in VOLUMES {
                                // i18n-exempt: a number with its unit sign
                                each.item(volume, format!("{volume}%"));
                            }
                        });
                        if picked {
                            change.set(Some(Change::Volume(volume)));
                        }
                    });
                });
                group(ui, theme, words::PRESET, |ui| {
                    if tune.fixed.is_some() {
                        segal_cpui::components::state_chip(ui, theme, &words::PRESET_FIXED_BADGE.to_string(), segal_cpui::ReadoutTone::Warning);
                    }
                }, tune.refusals[2].as_deref(), |ui| {
                    if let Some(name) = &tune.fixed {
                        ui.text(tr!(words::PRESET_FIXED, name = name))
                            .w_fill()
                            .text_size(12.)
                            .text_color(theme.palette.secondary_text);
                    }
                    for (tab, languages) in TABS.into_iter().zip(&tune.languages) {
                        if preset(ui, theme, tab, languages, tune.preset == tab, tune.fixed.is_none()) {
                            change.set(Some(Change::Preset(tab)));
                        }
                    }

                });
            }
        </scroll>
    });
    change.take()
}

fn group(ui: &mut Ui<'_>, theme: &SegalTheme, name: astarot_i18n::Key, beside: impl FnOnce(&mut Ui<'_>), refusal: Option<&str>, rows: impl FnOnce(&mut Ui<'_>)) {
    let p = theme.palette;
    segal_cpui::view!(ui, theme, {
        <col class="w-full px-[4] gap-[4]">
            {
                segal_cpui::view!(ui, theme, {
                    <row class="w-full items-center">
                        {
                            ui.heading(name).w_fill().text_size(14.).font_weight(FontWeight::SEMIBOLD).text_color(p.text);
                            beside(ui);
                        }
                    </row>
                });
                rows(ui);
                if let Some(refusal) = refusal {
                    segal_cpui::components::status_banner(ui, theme, segal_cpui::ReadoutTone::Failed, |ui| {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={segal_cpui::ReadoutTone::Failed} message={refusal} />
                        });
                    });
                }
            }
        </col>
    });
}

fn row(ui: &mut Ui<'_>, theme: &SegalTheme, name: Option<astarot_i18n::Key>, control: impl FnOnce(&mut Ui<'_>)) {
    ui.row().w_fill().h(ROW).gap(12.).items_center().children(|ui| {
        if let Some(name) = name {
            segal_cpui::view!(ui, theme, {
                <text class="w-full text-[14] text-default">{name}</text>
            });
        }
        control(ui);
    });
}

/// The saved value between the two buttons that change it.
fn stepper(ui: &mut Ui<'_>, theme: &SegalTheme, look: &Value, field: &'static str, names: [astarot_i18n::Key; 2]) -> Option<Step> {
    let part = PARTS.iter().find(|part| part.field == field)?;
    let mut pressed = None;
    segal_cpui::view!(ui, theme, {
        <row class="gap-[4] items-center">
            {
                for (icon, name, up) in [(IconName::Minus, names[0], false), (IconName::Plus, names[1], true)] {
                    if up {
                        let value = part.unit.of_saved(&look[field]);
                        let said = match field {
                            "z_pos" => format!("{:.2} m", value.abs()),
                            "y_pos" => format!("{value:.2} m"),
                            _ => part.unit.said(value),
                        };
                        ui.text(said).w(60.).text_align(cpui::Align::Center).text_size(14.).text_color(theme.palette.text);
                    }
                    let step = Step { field, up };
                    let name = name.to_string();
                    let (style, side) = crate::icon_square(ui, false);
                    let btn = ui.with_theme(style, |ui| {
                        ui.button("").w(side).icon(icon).outline().aria_label(&name).disabled(step.of(look).is_none()).response()
                    });
                    segal_cpui::tooltip(ui, theme, &btn, &name);
                    if btn.clicked() {
                        pressed = Some(step);
                    }
                }
            }
        </row>
    });
    pressed
}

/// A language preset with its languages. Returns whether it was chosen.
fn preset(ui: &mut Ui<'_>, theme: &SegalTheme, tab: &str, languages: &str, current: bool, enabled: bool) -> bool {
    let p = theme.palette;
    let colors = *theme;
    let words = format!("{tab} {languages}");
    let (_, whole) = ui
        .row()
        .w_fill()
        .h(ROW)
        .px(10.)
        .gap(10.)
        .items_center()
        .rounded(theme.radii.control)
        .bg(if current { p.selected } else { p.surface.alpha(0.6) })
        .when(enabled && !current, |r| r.hover(|style| style.bg(p.surface_elevated)))
        .children_with_response(|ui| {
            let mark = if current { ItemMark::Running } else { ItemMark::Off };
            ui.canvas(16., 16.).pointer_events_none().paint(move |painter| paint_item_mark(painter, &colors, mark, (0., 0.), 16., 0.));
            ui.text(&words).w_fill().text_size(14.).text_color(if enabled { p.text } else { p.secondary_text }).truncate();
        });
    enabled && !current && whole.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caption_look::default_look;

    #[test]
    fn a_step_stops_at_the_end_of_its_range() {
        let look = default_look(Log::Small);
        let step = |look: &Value, field, up| Step { field, up }.of(look);
        assert_eq!(step(&look, "y_pos", true), Some(json!(0.05)));
        assert_eq!(step(&look, "z_pos", false), Some(json!(-0.05)));
        assert_eq!(step(&look, "ui_scaling", true), Some(json!(1.1)));
        let far = json!({"y_pos": 0.8, "z_pos": -0.48, "ui_scaling": 0.4});
        assert_eq!(step(&far, "y_pos", true), None);
        assert_eq!(step(&far, "z_pos", false), Some(json!(-0.5)), "the last step is shorter");
        assert_eq!(step(&far, "ui_scaling", false), None);
        assert_eq!(step(&far, "opacity_of_nothing", true), None);
    }

    #[test]
    fn a_caption_that_is_attached_elsewhere_starts_in_the_middle_of_it() {
        let request = placed(change_of("tracker", json!("LeftHand")));
        assert_eq!(request["tracker"], "LeftHand");
        for field in PLACE {
            assert_eq!(request[field], 0.0, "{field}");
        }
        assert_eq!((&request["ui_scaling"], &request["opacity"]), (&Value::Null, &Value::Null), "the size and the look stay");
        assert_eq!(placed(change_of("tracker", Value::Null))["tracker"], Value::Null, "a reset leaves it where it is attached");
    }
}
