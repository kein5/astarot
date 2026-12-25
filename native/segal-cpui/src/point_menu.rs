//! A menu that opens at a point of the window: where the user pressed the second button, or beside
//! what had the keyboard on Shift+F10.
use crate::SegalTheme;
use cpui::{Key, Rect, Ui, accesskit::Role};
use std::hash::Hash;

/// One entry of a [`PointMenu`].
#[derive(Debug, Clone, Copy)]
pub struct PointMenuItem<'a> {
    pub label: &'a str,
    pub destructive: bool,
}

/// What became of the menu in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointMenuResult {
    /// It stays open: keep it for the next frame.
    Open,
    /// The user went on elsewhere.
    Dismiss,
    /// Escape closed it. The keyboard goes back to what the menu belongs to.
    Return,
    /// The entry with this index was pressed.
    Choose(usize),
}

/// The menu while it is open. Keep it from one frame to the next until it says that it is done.
#[derive(Debug)]
pub struct PointMenu {
    at: (f32, f32),
    focus: Option<usize>,
}

impl PointMenu {
    /// Opens at `at`, with the keyboard on the first entry.
    pub fn new(at: (f32, f32)) -> Self {
        Self { at, focus: Some(0) }
    }

    /// Draws the menu over the window. `key` tells it from the other menus of the caller.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, key: impl Hash, items: &[PointMenuItem<'_>]) -> PointMenuResult {
        if ui.take_key(Key::Escape) {
            return PointMenuResult::Return;
        }
        let (w, h) = ui.window_size();
        // The text floor also applies below 100%.
        let width = (210. * (theme.ui_scaling_percent as f32 / 100.).max(1.)).min(w - 12.).max(1.);
        let mut controls = ui.theme();
        controls.control_height_sm = controls.control_height_sm.min(44.);
        controls.font_size_sm = controls.font_size_sm.min(20.);
        let count = items.len();
        let height = (controls.control_height_sm * count as f32 + 12.).min(h - 12.).max(1.);
        let x = self.at.0.clamp(0., (w - width - 6.).max(0.));
        let y = self.at.1.clamp(0., (h - height - 6.).max(0.));
        let rect = Rect::new(x, y, width, height);
        if (ui.input().pressed || ui.input().secondary)
            && self.focus.is_none()
            && ui.input().pointer.is_some_and(|(px, py)| !rect.contains(px, py))
        {
            return PointMenuResult::Dismiss;
        }
        let mut result = PointMenuResult::Open;
        ui.key(key, |ui| {
            ui.with_theme(controls, |ui| {
                let panel = ui.overlay(cpui::Place::At(x, y)).w(width).h(height);
                panel.bg(theme.palette.dialog).rounded(8.).p(6.).children(|ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(0.).children(|ui| {
                            let mut rows = Vec::with_capacity(count);
                            for (i, item) in items.iter().enumerate() {
                                let mut style = ui.theme();
                                if item.destructive {
                                    style.foreground = theme.palette.state_failed;
                                }
                                let response = ui.with_theme(style, |ui| {
                                    ui.button(item.label).small().ghost().w_fill().aria_role(Role::MenuItem).response()
                                });
                                if response.clicked() {
                                    result = PointMenuResult::Choose(i);
                                }
                                rows.push(response);
                            }
                            if let Some(i) = rows.iter().position(|r| r.focused()) {
                                if ui.take_key(Key::Up) {
                                    self.focus = Some((i + count - 1) % count);
                                } else if ui.take_key(Key::Down) {
                                    self.focus = Some((i + 1) % count);
                                } else if ui.take_key(Key::Home) {
                                    self.focus = Some(0);
                                } else if ui.take_key(Key::End) {
                                    self.focus = Some(count - 1);
                                }
                            } else if self.focus.is_none() && rows.iter().any(|r| r.lost_focus()) {
                                result = PointMenuResult::Dismiss;
                            }
                            if let Some(i) = self.focus.take()
                                && let Some(row) = rows.get(i.min(count.saturating_sub(1)))
                            {
                                ui.focus(row);
                            }
                        });
                    });
                });
            })
        });
        result
    }
}
