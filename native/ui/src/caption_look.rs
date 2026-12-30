//! The look of the caption overlays of the VR headset: where each stands, how it is turned, how
//! large and how opaque it is, how long a caption stays, and which tracker it follows.
//!
//! The rules are the shipping app's (`Vr.tsx`), with one difference that is this app's own rule
//! for every slider (DESIGN.md):
//!
//! - There are two overlays, one line and several lines, and one editor: a choice says which
//!   of the two it edits, the one-line overlay first.
//! - The look of an overlay is one value of the settings (`OVERLAY_SMALL_LOG_SETTINGS`,
//!   `OVERLAY_LARGE_LOG_SETTINGS`). A change names the one part that changed and leaves the
//!   others to the core, which keeps what is saved for them: a part another screen or the
//!   headset changed meanwhile is not put back.
//! - A slider is saved when it is let go, and a step by the keyboard at once. The shipping app
//!   also sends while a slider is dragged; here the overlay moves when the slider is let go.
//! - "Check how it looks" sends sample text to the overlays every second while it is on, so
//!   that a change can be seen in the headset. It can be turned on only while an overlay is
//!   on, it stops when the page is left or both overlays are off, and it never starts again by
//!   itself.
//! - "Reset to default settings" writes the defaults of both overlays.
//!
//! Drawing the editor sends nothing: every change, and the sample text, starts with a press.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, Setting, keys};
use astarot_core::dispatch::{CoreCommand, OverlayLogKind};
use astarot_core::protocol::input::{FromRequest, LogWindow, OverlaySampleText};
use astarot_i18n::keys::config_page::common as common_text;
use astarot_i18n::keys::config_page::vr as text;
use astarot_i18n::{Key, tr};
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot};
use crate::setting_rows::{ButtonRow, ChoiceRow, SliderRow, Sliders, Writes, button_row, choice_row, slider_row};
use crate::settings_frame::{PageUi, sections};

/// How often the sample text is sent while "Check how it looks" is on.
pub const SAMPLE_EVERY: Duration = Duration::from_millis(1000);
/// The sample text is sent once, then twice, up to this many times in one caption, and then
/// once again: captions of several lengths are seen.
const SAMPLE_REPEATS: u8 = 5;

/// One of the two caption overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Log {
    /// The overlay of one line.
    Small,
    /// The overlay of several lines.
    Large,
}

impl Log {
    pub const ALL: [Log; 2] = [Log::Small, Log::Large];

    fn setting(self) -> Setting<Value> {
        match self {
            Log::Small => keys::OVERLAY_SMALL_LOG_SETTINGS.as_json(),
            Log::Large => keys::OVERLAY_LARGE_LOG_SETTINGS.as_json(),
        }
    }

    /// The look's name in its endpoint (`/set/data/<name>`).
    pub const fn name(self) -> &'static str {
        match self {
            Log::Small => "overlay_small_log_settings",
            Log::Large => "overlay_large_log_settings",
        }
    }

    /// The id its changes wait and are refused under.
    pub const fn write_id(self) -> &'static str {
        match self {
            Log::Small => "vr.look.small",
            Log::Large => "vr.look.large",
        }
    }

    /// Its place among the two.
    const fn index(self) -> usize {
        match self {
            Log::Small => 0,
            Log::Large => 1,
        }
    }

    fn label(self) -> Key {
        match self {
            Log::Small => text::SINGLE_LINE,
            Log::Large => text::MULTI_LINES,
        }
    }
}

/// The look a new profile has for an overlay: in front of the eyes for one line, on the left
/// hand for several.
pub fn default_look(log: Log) -> Value {
    let tracker = match log {
        Log::Small => "HMD",
        Log::Large => "LeftHand",
    };
    json!({
        "x_pos": 0.0, "y_pos": 0.0, "z_pos": 0.0, "x_rotation": 0.0, "y_rotation": 0.0, "z_rotation": 0.0,
        "display_duration": 5, "fadeout_duration": 2, "opacity": 1.0, "ui_scaling": 1.0, "tracker": tracker,
    })
}

/// How a number of the look is saved, and how its slider counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// Saved as a fraction; the slider counts hundredths.
    Hundredths,
    /// Saved as degrees.
    Degrees,
    /// Saved as a fraction of one; the slider counts percent.
    Percent,
    /// Saved as whole seconds.
    Seconds,
}

impl Unit {
    /// What the slider shows for a saved value. A value that is no number counts as zero.
    pub fn of_saved(self, value: &Value) -> i64 {
        let number = value.as_f64().unwrap_or_default();
        match self {
            Unit::Hundredths | Unit::Percent => (number * 100.0).round() as i64,
            Unit::Degrees | Unit::Seconds => number.round() as i64,
        }
    }

    /// What is saved for what the slider shows.
    pub fn to_saved(self, shown: i64) -> Value {
        match self {
            Unit::Hundredths | Unit::Percent => json!(shown as f64 / 100.0),
            Unit::Degrees => json!(shown as f64),
            Unit::Seconds => json!(shown),
        }
    }

    /// The value in words.
    pub fn said(self, shown: i64) -> String {
        match self {
            Unit::Hundredths => format!("{:.2}", shown as f64 / 100.0),
            // i18n-exempt: a number with its unit sign
            Unit::Degrees => format!("{shown}°"),
            // i18n-exempt: a number with its unit sign
            Unit::Percent => format!("{shown}%"),
            Unit::Seconds => tr!(common_text::DURATION_SECONDS, count = shown).to_string(),
        }
    }
}

/// One number of the look and its slider.
#[derive(Debug, Clone, Copy)]
pub struct Part {
    /// The slider's id.
    pub id: &'static str,
    /// Its name in the saved value.
    pub field: &'static str,
    pub label: Key,
    pub min: i64,
    pub max: i64,
    pub step: i64,
    pub unit: Unit,
}

const fn part(id: &'static str, field: &'static str, label: Key, min: i64, max: i64, step: i64, unit: Unit) -> Part {
    Part { id, field, label, min, max, step, unit }
}

/// The numbers of the look, in the shipping app's order and with its ranges.
pub const PARTS: [Part; 10] = [
    part("vr.look.x_pos", "x_pos", text::X_POSITION, -50, 50, 5, Unit::Hundredths),
    part("vr.look.y_pos", "y_pos", text::Y_POSITION, -80, 80, 5, Unit::Hundredths),
    part("vr.look.z_pos", "z_pos", text::Z_POSITION, -50, 150, 5, Unit::Hundredths),
    part("vr.look.x_rotation", "x_rotation", text::X_ROTATION, -180, 180, 5, Unit::Degrees),
    part("vr.look.y_rotation", "y_rotation", text::Y_ROTATION, -180, 180, 5, Unit::Degrees),
    part("vr.look.z_rotation", "z_rotation", text::Z_ROTATION, -180, 180, 5, Unit::Degrees),
    part("vr.look.opacity", "opacity", text::OPACITY, 10, 100, 5, Unit::Percent),
    part("vr.look.ui_scaling", "ui_scaling", text::UI_SCALING, 40, 200, 10, Unit::Percent),
    part("vr.look.display_duration", "display_duration", text::DISPLAY_DURATION, 1, 60, 1, Unit::Seconds),
    part("vr.look.fadeout_duration", "fadeout_duration", text::FADEOUT_DURATION, 0, 5, 1, Unit::Seconds),
];

/// The trackers an overlay can follow, as they are saved.
const TRACKERS: [(&str, Key); 3] = [("HMD", text::HMD), ("LeftHand", text::LEFT_HAND), ("RightHand", text::RIGHT_HAND)];

/// The look with one of its parts changed: what the editor shows while the change is on its way.
pub fn with_part(look: &Value, field: &str, value: Value) -> Value {
    let mut changed = look.clone();
    if let Some(parts) = changed.as_object_mut() {
        parts.insert(field.to_owned(), value);
    }
    changed
}

/// The request that changes one part of a look and nothing else: every part is named, as the
/// core asks, and each of the others is left empty, which the core reads as "keep what is saved".
pub fn change_of(field: &str, value: Value) -> Value {
    let mut request: serde_json::Map<String, Value> = PARTS.iter().map(|part| (part.field.to_owned(), Value::Null)).collect();
    request.insert("tracker".to_owned(), Value::Null);
    request.insert(field.to_owned(), value);
    Value::Object(request)
}

/// The sample text of a turn: once, twice, up to [`SAMPLE_REPEATS`] times, joined by spaces.
pub fn sample_text(turn: u8) -> String {
    let times = usize::from(turn % SAMPLE_REPEATS) + 1;
    vec![text::sample_text_button::SAMPLE_TEXT.to_string(); times].join(" ")
}

/// The sample text being sent.
#[derive(Debug)]
struct Sample {
    /// When the next one is due.
    next: Instant,
    /// How many were sent.
    turn: u8,
}

/// The editor of the look of the two overlays.
#[derive(Debug)]
pub struct CaptionLook {
    /// Which overlay is edited.
    editing: Log,
    sliders: Sliders,
    /// The look of each overlay as it was sent, while the core has not answered: shown
    /// meanwhile, so that the sliders do not go back to the saved look and forth again. Each
    /// overlay keeps its own until its own change was answered, whichever one is edited.
    sent: [Option<Value>; 2],
    sample: Option<Sample>,
    sample_request: RequestSlot,
}

impl Default for CaptionLook {
    fn default() -> Self {
        Self { editing: Log::Small, sliders: Sliders::new(), sent: [None, None], sample: None, sample_request: RequestSlot::new() }
    }
}

impl CaptionLook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Which overlay the editor edits.
    pub fn editing(&self) -> Log {
        self.editing
    }

    /// Whether the sample text is being sent.
    pub fn is_sampling(&self) -> bool {
        self.sample.is_some()
    }

    /// Once a frame while the page is shown: sends the sample text when one is due, and stops
    /// sending once both overlays are off. Returns how long until the next one, while sending.
    pub fn poll(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        // The answers echo the text; nothing is done with them.
        let _ = self.sample_request.poll(link);
        let any_on = config.read(keys::OVERLAY_SMALL_LOG) || config.read(keys::OVERLAY_LARGE_LOG);
        if !any_on || !link.is_ready() {
            self.sample = None;
        }
        let sample = self.sample.as_mut()?;
        if now >= sample.next {
            let sample_value = json!(sample_text(sample.turn));
            self.sample_request.send_command(
                link,
                CoreCommand::SendTextOverlay(OverlaySampleText::from_request(&sample_value)),
            );
            sample.turn = sample.turn.wrapping_add(1);
            sample.next = now + SAMPLE_EVERY;
        }
        Some(sample.next.saturating_duration_since(now))
    }

    /// The page is no longer shown: the sample text stops, and what a slider held is forgotten.
    pub fn left(&mut self) {
        self.sample = None;
        self.sliders.clear();
    }

    /// Draws the editor. `now` is when the sample text starts counting from.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, writes: &mut Writes, now: Instant) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let log = self.editing;
        // What was sent is kept for each overlay until its own change was answered.
        for other in Log::ALL {
            if !writes.is_pending(other.write_id()) {
                self.sent[other.index()] = None;
            }
        }
        let pending = writes.is_pending(log.write_id());
        // A reset writes both overlays: not while a change of either still waits, or the reset
        // of that one would not be sent.
        let any_pending = Log::ALL.iter().any(|log| writes.is_pending(log.write_id()));
        // The look shown: what was sent while the core has not answered, else what is saved.
        let look = self.sent[log.index()].clone().unwrap_or_else(|| config.read(log.setting()));
        let disabled = !ready || pending;
        let any_on = config.read(keys::OVERLAY_SMALL_LOG) || config.read(keys::OVERLAY_LARGE_LOG);
        let sampling = self.is_sampling();
        // The part that was changed, by its name in the saved value, with its new value.
        let mut changed: Option<(&str, Value)> = None;
        let mut edit_other: Option<Log> = None;
        let (mut toggle_sample, mut restore) = (false, false);
        let sliders = &mut self.sliders;
        page.section(ui, sections::VR_LOOK, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::SECTION_LABEL_OVERLAY_LOOK).to_string()}>
                    {
                        // Which of the two overlays the rows under it set.
                        let mut selected = log;
                        let mut current = None;
                        ui.segmented(&mut selected).small().aria_label(text::SECTION_LABEL_OVERLAY).children(|group| {
                            for other in Log::ALL {
                                let button = group.item(other, other.label()).response();
                                if other == log { current = Some(button); }
                            }
                        });
                        if let Some(button) = current { page.reveal_target(ui, "vr.overlay_look", &button); }
                        if selected != log { edit_other = Some(selected); }
                        if let Some(reason) = writes.refusal(log.write_id()) {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Failed} message={reason} />
                            });
                        }
                        let info = crate::resources_page::quiet_line_with_hint(ui, theme, &text::PREVIEW_TITLE.to_string(), &text::PREVIEW_HINT.to_string());
                        page.tab_stop(&info);
                        let mut sample = look.clone();
                        for part in PARTS {
                            if let Some(held) = sliders.held(part.id) {
                                sample[part.field] = part.unit.to_saved(held);
                            }
                        }
                        preview(ui, theme, &sample);
                        let mut draw_part = |ui: &mut Ui<'_>, part: Part| {
                            let said = |shown: i64| part.unit.said(shown);
                            let value = part.unit.of_saved(&look[part.field]);
                            let let_go = slider_row(
                                ui,
                                theme,
                                page,
                                sliders,
                                SliderRow { blocked: None, id: part.id, label: part.label, description: None, value, min: part.min, max: part.max, step: part.step, said: &said, disabled, refusal: None },
                            );
                            if let Some(shown) = let_go {
                                changed = Some((part.field, part.unit.to_saved(shown)));
                            }
                        };
                        for [a, b] in [[0, 1], [2, 6]] {
                            let pair = if ui.available_width() >= 4.4 * theme.ui_scaling_percent as f32 { ui.row() } else { ui.column() };
                            pair.w_fill().gap(theme.spacing.small).children(|ui| {
                                for index in [a, b] {
                                    ui.column().w_fill().children(|ui| draw_part(ui, PARTS[index]));
                                }
                            });
                        }
                        for index in [3, 4, 5, 7, 8, 9] { draw_part(ui, PARTS[index]); }

                        let trackers: Vec<(String, String)> = TRACKERS.iter().map(|(id, label)| ((*id).to_owned(), label.to_string())).collect();
                        let tracker = look["tracker"].as_str().unwrap_or_default();
                        let chosen = choice_row(
                            ui,
                            theme,
                            page,
                            ChoiceRow { blocked: None, id: "vr.look.tracker", label: text::TRACKER, description: None, value: tracker, options: &trackers, disabled, refusal: None },
                        );
                        if let Some(tracker) = chosen {
                            changed = Some(("tracker", json!(tracker)));
                        }

                        // Sample text in the headset while the look is adjusted: only with an overlay on.
                        let needs_overlay = text::sample_text_button::NEEDS_OVERLAY.to_string();
                        let sample_desc = text::sample_text_button::DESC.to_string();
                        toggle_sample = button_row(
                            ui,
                            theme,
                            page,
                            writes,
                            ready,
                            ButtonRow {
                                id: "vr.sample_text",
                                label: text::sample_text_button::LABEL,
                                description: Some(&sample_desc),
                                button: if sampling { text::sample_text_button::STOP } else { text::sample_text_button::START },
                                blocked: (!any_on).then_some(needs_overlay.as_str()),
                            },
                        );
                        restore = button_row(
                            ui,
                            theme,
                            page,
                            writes,
                            ready && !any_pending,
                            ButtonRow {
                                id: "vr.restore_default_settings",
                                label: text::RESTORE_DEFAULT_SETTINGS,
                                description: None,
                                button: astarot_i18n::keys::common::RESET_TO_DEFAULT,
                                blocked: None,
                            },
                        );
                    }
                </setting_group>
            });
        });

        if let Some(other) = edit_other {
            // The other overlay: what a slider held of this one says nothing of it.
            self.editing = other;
            self.sliders.clear();
            ui.request_repaint();
        }
        if toggle_sample {
            self.sample = if sampling { None } else { Some(Sample { next: now, turn: 0 }) };
            ui.request_repaint();
        }
        let Some(link) = link else { return };
        let log_kind = |log: Log| match log {
            Log::Small => OverlayLogKind::Small,
            Log::Large => OverlayLogKind::Large,
        };
        if restore {
            // The defaults name every part: a reset is the whole look.
            for log in Log::ALL {
                let default = default_look(log);
                let settings = Option::<LogWindow>::from_request(&default);
                if writes.send_command(
                    link,
                    log.write_id(),
                    CoreCommand::SetOverlayLogSettings { kind: log_kind(log), settings },
                ) {
                    self.sent[log.index()] = Some(default);
                }
            }
            self.sliders.clear();
            ui.request_repaint();
        } else if let Some((field, value)) = changed {
            let patch = change_of(field, value.clone());
            let settings = Option::<LogWindow>::from_request(&patch);
            if writes.send_command(
                link,
                log.write_id(),
                CoreCommand::SetOverlayLogSettings { kind: log_kind(log), settings },
            ) {
                self.sent[log.index()] = Some(with_part(&look, field, value));
                ui.request_repaint();
            }
        }
    }
}

/// Schematic front and side views. Drawing this never starts headset sampling.
fn preview(ui: &mut Ui<'_>, theme: &SegalTheme, look: &Value) {
    use cpui::{Font, Rect, Sizing};
    let p = theme.palette;
    let number = |field: &str| look[field].as_f64().unwrap_or_default() as f32;
    let (x,y,z) = (number("x_pos"),number("y_pos"),number("z_pos"));
    let opacity = number("opacity").clamp(0.,1.);
    let scale = theme.ui_scaling_percent as f32 / 100.;
    let lines = [text::PREVIEW_ORIGINAL.to_string(),text::PREVIEW_TRANSLATION.to_string()];
    ui.canvas(Sizing::FILL, 124.*scale).pointer_events_none().paint(|draw| {
        let (width,h) = draw.size();
        let w = width*0.72;
        let mid = h*0.5;
        draw.rounded(Rect::new(0.,0.,w,h),6.,p.track);
        draw.rounded(Rect::new(w+5.,0.,width-w-5.,h),6.,p.track);
        draw.line((0.,mid),(w,mid),1.,p.secondary_text.alpha(0.42));
        draw.line((w*0.5,0.),(w*0.5,h),1.,p.secondary_text.alpha(0.42));
        let point = |i: usize| {
            let angle = std::f32::consts::TAU*i as f32/80.;
            (w*(0.5+0.45*angle.cos()),h*(0.5+0.43*angle.sin()))
        };
        for i in (0..80).step_by(2) { draw.line(point(i),point(i+1),1.,p.secondary_text.alpha(0.45)); }
        let font = Font::ui((theme.typography.description * number("ui_scaling").clamp(0.7,1.5)).min(w/9.));
        let bw = lines.iter().map(|line| draw.measure(font,line)).fold(0.,f32::max) + 12.;
        let bh = font.size*3.2;
        let left = (w-bw)*(0.5+x).clamp(0.,1.);
        let top = (h-bh)*(0.5-y/1.6).clamp(0.,1.);
        draw.rounded(Rect::new(left,top,bw,bh),5.,p.surface.alpha(opacity));
        for (i,line) in lines.iter().enumerate() {
            let ink = if i == 0 { p.text } else { p.primary };
            draw.text(font,(left+(bw-draw.measure(font,line))*0.5,top+font.size*(0.15+1.4*i as f32)),line,ink.alpha(opacity));
        }
        let side = width-w;
        let eye = w+side*0.32;
        let end = width-side*0.08;
        for dy in [-0.28,0.28] { draw.line((eye,mid),(end,mid+h*dy),1.,p.secondary_text.alpha(0.42)); }
        draw.rounded(Rect::new(eye-3.,mid-3.,6.,6.),3.,p.secondary_text);
        let depth = eye+z.clamp(-0.5,1.5)*(end-eye)/1.5;
        draw.line((depth,h*0.29),(depth,h*0.71),3.,p.primary);
        let label = format!("Z {z:.2}");
        let font = Font::ui(theme.typography.description.min(side/5.));
        let offset = (side-draw.measure(font,&label))*0.5;
        draw.text(font,(w+offset,h*0.8),&label,p.text);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_counts_what_is_saved_and_gives_it_back() {
        assert_eq!(Unit::Hundredths.of_saved(&json!(-0.35)), -35);
        assert_eq!(Unit::Hundredths.to_saved(-35), json!(-0.35));
        assert_eq!(Unit::Percent.of_saved(&json!(0.6)), 60);
        assert_eq!(Unit::Percent.to_saved(60), json!(0.6));
        assert_eq!(Unit::Degrees.of_saved(&json!(-90.0)), -90);
        assert_eq!(Unit::Degrees.to_saved(45), json!(45.0));
        // Seconds are saved as whole numbers: the core keeps the saved value for a fraction.
        assert_eq!(Unit::Seconds.to_saved(7), json!(7));
        assert!(Unit::Seconds.to_saved(7).is_i64());
        assert_eq!(Unit::Seconds.of_saved(&json!(7)), 7);
        // A part that is no number counts as zero, and is put right by the next change.
        assert_eq!(Unit::Percent.of_saved(&json!("x")), 0);
        for part in PARTS {
            for shown in [part.min, part.max] {
                assert_eq!(part.unit.of_saved(&part.unit.to_saved(shown)), shown, "{}", part.field);
            }
        }
    }

    #[test]
    fn a_value_is_said_with_its_unit() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(Unit::Hundredths.said(-35), "-0.35");
        assert_eq!(Unit::Degrees.said(90), "90°");
        assert_eq!(Unit::Percent.said(60), "60%");
        assert_eq!(Unit::Seconds.said(1), "1 second");
        assert_eq!(Unit::Seconds.said(5), "5 seconds");
    }

    #[test]
    fn a_change_keeps_the_other_parts_and_the_defaults_have_every_part() {
        let look = default_look(Log::Large);
        let changed = with_part(&look, "opacity", json!(0.5));
        assert_eq!(changed["opacity"], json!(0.5));
        assert_eq!(changed["tracker"], json!("LeftHand"), "the rest is as it was");
        assert_eq!(default_look(Log::Small)["tracker"], json!("HMD"));
        for part in PARTS {
            assert!(look.get(part.field).is_some_and(Value::is_number), "{}", part.field);
            let shown = part.unit.of_saved(&look[part.field]);
            assert!((part.min..=part.max).contains(&shown), "{}: {shown}", part.field);
        }
    }

    #[test]
    fn a_change_names_every_part_and_leaves_all_but_one_to_the_core() {
        let request = change_of("opacity", json!(0.5));
        let parts = request.as_object().expect("an object");
        // The eleven parts the core asks for, and no other.
        assert_eq!(parts.len(), 11);
        assert_eq!(parts["opacity"], json!(0.5));
        assert!(parts.iter().filter(|(name, _)| name.as_str() != "opacity").all(|(_, value)| value.is_null()), "{request}");
        // The same names as a whole look has.
        let whole = default_look(Log::Small);
        let mut names: Vec<&String> = parts.keys().collect();
        let mut expected: Vec<&String> = whole.as_object().expect("an object").keys().collect();
        names.sort();
        expected.sort();
        assert_eq!(names, expected);
        assert_eq!(change_of("tracker", json!("RightHand"))["tracker"], json!("RightHand"));
    }

    #[test]
    fn the_sample_text_grows_and_starts_over() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(sample_text(0), "Sample text.");
        assert_eq!(sample_text(1), "Sample text. Sample text.");
        assert_eq!(sample_text(4).matches("Sample text.").count(), 5);
        assert_eq!(sample_text(5), "Sample text.");
    }
}
