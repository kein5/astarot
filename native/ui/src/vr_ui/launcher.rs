//! The launcher on the wrist: icons alone. The upper row has the pages of the desktop's sidebar and,
//! apart from them, Stop all. The lower row has the inputs and the outputs. The name of what the
//! laser is on stands over the card.
use std::sync::Arc;

use astarot_i18n::keys::io_flow as flow_text;
use cpui::{App, Color, Font, FontWeight, IconName, Painter, Rect, Response, Sizing, Ui};
use segal_cpui::{ItemMark, SegalTheme, danger_theme, mark_turn, paint_item_mark, tint_over};

use super::io::{IoState, IoView};
use super::{ArmedStopView, Page, Shown};
use crate::drawn_button::drawn_button;
use crate::node_graph::card_frame::draw_kind_icon_zoomed;
use crate::node_graph::catalog::kind_visual;
use crate::node_graph::paint_workflows;

/// The side of a button. At its place on the wrist it is about three degrees wide.
const SIDE: f32 = 42.;
const GAP: f32 = 4.;
/// The room between the two rows, and between the last page and Stop all or the inputs and the
/// outputs.
const ROW_GAP: f32 = 6.;
const APART: f32 = 12.;
const PAD: f32 = 8.;
const ICON: f32 = 22.;
/// The room over the card for the name of what the laser is on (tall enough for a wrapped armed
/// stop confirmation plate including file-saving notice).
const NAME: f32 = 96.;
const CARD: f32 = 2. * (SIDE + PAD) + ROW_GAP;
/// The launcher, in the px of its page.
pub(super) const SIZE: (f32, f32) = (7. * SIDE + 5. * GAP + APART + 2. * PAD, NAME + CARD);
/// The icon of all workflows is drawn larger than in the sidebar, as the others are.
const WORKFLOWS_SCALE: i64 = 125;

/// What was pressed on the launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LauncherPress {
    Page(Page),
    StopAll,
    ConfirmStopAll,
    Io(super::io::Io),
}

/// The words over the card.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Said {
    name: String,
    state: String,
}

pub(super) struct LauncherPage {
    pub theme: SegalTheme,
    pub shown: Arc<Shown>,
    /// The page of the open panel.
    pub open: Option<Page>,
    /// Armed inline 5-second confirmation on the Stop all button.
    pub armed_stop: Option<ArmedStopView>,
    pub pressed: Option<LauncherPress>,
    said: Option<Said>,
}

impl LauncherPage {
    pub fn new(theme: SegalTheme, shown: Arc<Shown>) -> Self {
        Self { theme, shown, open: None, armed_stop: None, pressed: None, said: None }
    }
}

impl App for LauncherPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        let p = theme.palette;
        let shown = Arc::clone(&self.shown);
        let mut said = None;
        let mut pressed = None;
        let mut armed_pressed = None;
        let mut look = |button: &Response, press: Option<LauncherPress>, name: String, state: String| {
            if button.hovered() {
                said = Some(Said { name, state });
            }
            if button.clicked() {
                pressed = press;
            }
        };
        if let Some(armed) = &self.armed_stop {
            ui.request_repaint_after(armed.next_repaint);
        }
        ui.column().fill().children(|ui| {
            ui.column().w_fill().h(NAME).pb(4.).justify_end().items_center().children(|ui| {
                if let Some(said) = &self.said {
                    name_plate(ui, &theme, said);
                } else if let Some(armed) = &self.armed_stop {
                    armed_stop_plate(ui, &theme, armed);
                }
            });
            ui.column().w_fill().h(CARD).p(PAD).gap(ROW_GAP).rounded(PAD + theme.radii.control).bg(p.rail).border(1., p.border).children(|ui| {
                ui.row().w_fill().gap(GAP).children(|ui| {
                    for page in Page::ALL {
                        let name = page.name().to_string();
                        let state = page_state(page, &shown);
                        let button = page_button(ui, &theme, page, &shown, self.open == Some(page), &name, &state);
                        look(&button, Some(LauncherPress::Page(page)), name, state);
                    }
                    if !shown.plugin_actions.is_empty() || self.open == Some(Page::PluginActions) {
                        let page = Page::PluginActions;
                        let name = page.name().to_string();
                        let state = page_state(page, &shown);
                        let button = page_button(ui, &theme, page, &shown, self.open == Some(page), &name, &state);
                        look(&button, Some(LauncherPress::Page(page)), name, state);
                    }
                    ui.column().w_fill().children(|_| {});
                    let red = danger_theme(&ui.theme(), &theme).foreground;
                    if let Some(armed) = &self.armed_stop {
                        let name = flow_text::CONFIRM_STOP_ALL.to_string();
                        let remaining = armed.remaining.clamp(0.0, 1.0);
                        let radius = theme.radii.control;
                        let ground = tint_over(red.alpha(0.20), p.rail);
                        let button = square(ui, &theme, None, !shown.offline, (&name, &armed.detail), |painter| {
                            let edge = 1.5_f32;
                            let inner_w = (SIDE - 2.0 * edge).max(0.0);
                            let inner_h = (SIDE - 2.0 * edge).max(0.0);
                            painter.rounded(Rect::new(0., 0., SIDE, SIDE), radius, red);
                            painter.rounded(Rect::new(edge, edge, inner_w, inner_h), (radius - edge).max(0.0), ground);
                            if remaining > 0.0 {
                                let fill_w = (inner_w * remaining).clamp(0.0, inner_w);
                                painter.rect(Rect::new(edge, edge, fill_w, inner_h), red.alpha(0.18));
                                let bar_h = 3.5_f32.min(inner_h);
                                painter.rect(Rect::new(edge, SIDE - edge - bar_h, fill_w, bar_h), red);
                            }
                            painter.icon(IconName::Stop, middle(painter, ICON), red);
                        });
                        let press = armed.confirmable.then_some(LauncherPress::ConfirmStopAll);
                        if button.clicked() {
                            armed_pressed = press;
                        }
                    } else {
                        let name = flow_text::STOP_ALL.to_string();
                        let red = if shown.offline { red.alpha(FAINT) } else { red };
                        let button = square(ui, &theme, None, !shown.offline, (&name, ""), |painter| painter.icon(IconName::Stop, middle(painter, ICON), red));
                        look(&button, Some(LauncherPress::StopAll), name, String::new());
                    }
                });
                ui.row().w_fill().gap(GAP).children(|ui| {
                    for (at, view) in shown.ios.iter().enumerate() {
                        if at == super::io::Io::INPUTS.len() {
                            // The line between what comes in and what goes out.
                            ui.canvas(APART - 2. * GAP, SIDE).pointer_events_none().paint(|painter| {
                                let (w, h) = painter.size();
                                painter.rect(Rect::new((w / 2.).floor(), h * 0.2, 1., h * 0.6), p.border);
                            });
                        }
                        let button = io_button(ui, &theme, view);
                        look(&button, Some(LauncherPress::Io(view.io)), view.io.name(), view.words.clone());
                    }
                });
            });
        });
        if self.said != said {
            self.said = said;
            ui.request_repaint();
        }
        if let Some(press) = pressed.or(armed_pressed) {
            self.pressed = Some(press);
        }
    }
}

/// How strong an icon is that takes no press.
const FAINT: f32 = 0.4;

/// What the laser is on, on a plate of its own: the launcher has no words else.
fn name_plate(ui: &mut Ui<'_>, theme: &SegalTheme, said: &Said) {
    let p = theme.palette;
    ui.row().max_w(SIZE.0).px(10.).py(4.).gap(8.).items_center().rounded(theme.radii.control).bg(p.surface_elevated).border(1., p.border).children(|ui| {
        // The state gives way, not the name.
        let font = Font::ui(13.).weight(FontWeight::SEMIBOLD);
        let name = ui.font_system().measure(font, &said.name).ceil();
        ui.column().min_w(name).children(|ui| {
            ui.text(&said.name).text_size(font.size).font_weight(FontWeight::SEMIBOLD).text_color(p.text);
        });
        if !said.state.is_empty() {
            ui.text(&said.state).text_size(12.).text_color(p.secondary_text).line_clamp(2);
        }
    });
}

/// Full-width stacked confirmation plate for the armed Stop all button so the confirm hint,
/// stop targets, and any file-saving notice wrap cleanly across the launcher width without
/// horizontal truncation.
fn armed_stop_plate(ui: &mut Ui<'_>, theme: &SegalTheme, armed: &ArmedStopView) {
    let p = theme.palette;
    let title = flow_text::CONFIRM_STOP_ALL.to_string();
    ui.column()
        .w_fill()
        .max_w(SIZE.0)
        .px(10.)
        .py(5.)
        .gap(2.)
        .rounded(theme.radii.control)
        .bg(p.surface_elevated)
        .border(1., p.border)
        .children(|ui| {
            ui.row().w_fill().gap(6.).items_center().children(|ui| {
                ui.text(&title).text_size(12.5).font_weight(FontWeight::SEMIBOLD).text_color(p.text);
                if !armed.hint.is_empty() {
                    ui.text(&armed.hint).text_size(11.5).text_color(p.text);
                }
            });
            if !armed.targets.is_empty() {
                ui.text(&armed.targets).w_fill().text_size(11.).text_color(p.secondary_text).line_clamp(2);
            }
            if let Some(notice) = &armed.file_notice {
                ui.text(notice).w_fill().text_size(11.).text_color(p.state_warning);
            }
        });
}

/// What there is to say of a page beside its name.
fn page_state(page: Page, shown: &Shown) -> String {
    match page {
        // The buttons under it show what runs, so only what needs the user is left to say.
        Page::Workflows => shown.lead().map(|row| match row.run.line.alert {
            Some(alert) => format!("{} ・ {}", row.name, alert.words),
            None => row.name.clone(),
        }).unwrap_or_default(),
        Page::Notices if shown.unread => astarot_i18n::keys::node_graph::UNREAD_NOTIFICATIONS.to_string(),
        _ => String::new(),
    }
}

/// The middle of a button.
fn middle(painter: &Painter<'_>, side: f32) -> Rect {
    let (w, h) = painter.size();
    Rect::new((w - side) / 2., (h - side) / 2., side, side)
}

/// A button on the launcher: `ground` is what it lies on, and `face` paints its icon.
fn square(ui: &mut Ui<'_>, theme: &SegalTheme, ground: Option<Color>, enabled: bool, (name, state): (&str, &str), face: impl FnOnce(&mut Painter<'_>)) -> Response {
    let mut base = ui.theme();
    base.control_height_sm = SIDE;
    base.radius = theme.radii.control;
    let mut colors = *theme;
    if !enabled {
        colors.palette.secondary_hover = colors.palette.secondary_hover.alpha(0.);
    }
    let radius = base.radius;
    ui.with_theme(base, |ui| {
        let face = |painter: &mut Painter<'_>| {
            if let Some(ground) = ground {
                painter.rounded(Rect::new(0., 0., SIDE, SIDE), radius, ground);
            }
            face(painter);
        };
        drawn_button(ui, &colors, (Sizing::from(SIDE), SIDE), face, |ui| {
            ui.button("").small().ghost().w_fill().aria_label(name).aria_description(state).disabled(!enabled).response()
        })
    })
}

fn page_button(ui: &mut Ui<'_>, theme: &SegalTheme, page: Page, shown: &Shown, open: bool, name: &str, state: &str) -> Response {
    let p = theme.palette;
    let ink = if open { p.text } else { p.secondary_text };
    let ground = open.then_some(p.selected);
    if page != Page::Workflows {
        let unread = page == Page::Notices && shown.unread;
        return square(ui, theme, ground, true, (name, state), |painter| {
            painter.icon(page.icon(), middle(painter, ICON), if unread { p.text } else { ink });
            if unread {
                painter.rounded(Rect::new(SIDE - 15., 7., 8., 8.), 4., p.primary_hover);
            }
        });
    }
    let mark = shown.lead().map_or(ItemMark::Off, |row| row.run.mark);
    let turn = mark_turn(ui, theme, mark);
    // It paints in the middle of all it is given.
    let icon = theme.with_ui_scaling(WORKFLOWS_SCALE);
    square(ui, theme, ground, true, (name, state), |painter| paint_workflows(painter, &icon, (mark, turn), ink, ground.unwrap_or(p.rail)))
}

/// An input or an output. Lit, it has the color of its card and a bar at its foot.
fn io_button(ui: &mut Ui<'_>, theme: &SegalTheme, view: &IoView) -> Response {
    let p = theme.palette;
    let (glyph, hue) = kind_visual(view.io.kind(), theme);
    let (ink, mark) = match view.state {
        IoState::On => (hue, None),
        IoState::Off => (p.secondary_text, None),
        IoState::Blocked => (p.secondary_text.alpha(FAINT), None),
        IoState::Moving => (hue, Some(ItemMark::Starting)),
        IoState::Failed => (hue, Some(ItemMark::Failed)),
    };
    let on = view.state == IoState::On;
    let ground = if on { hue.alpha(0.16) } else { p.surface };
    let turn = mark.map_or(0., |mark| mark_turn(ui, theme, mark));
    let colors = *theme;
    let face = move |painter: &mut Painter<'_>| {
        draw_kind_icon_zoomed(painter, glyph, (SIDE / 2., SIDE / 2. - 1.), ICON / 18., ink);
        if on {
            painter.rounded(Rect::new((SIDE - 14.) / 2., SIDE - 6., 14., 3.), 1.5, hue);
        }
        if let Some(mark) = mark {
            let (side, at) = (13., SIDE - 16.);
            painter.rounded(Rect::new(at - 1.5, at - 1.5, side + 3., side + 3.), side, colors.palette.rail);
            paint_item_mark(painter, &colors, mark, (at, at), side, turn);
        }
    };
    square(ui, theme, Some(ground), true, (&view.io.name(), &view.words), face)
}
