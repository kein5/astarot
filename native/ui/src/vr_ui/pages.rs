//! How the launcher and the panel look. They have the parts of the sidebar: the icon all
//! workflows share, the marks of their states and their switches.
use super::{Ask, Row, Shown};
use crate::confirm::STOP_ALL;
use crate::io_flow::IoFlow;
use crate::node_graph::paint_workflows;
use crate::realtime::RealtimeController;
use crate::settings::stop_question::{LOOK_AGAIN, what_stops};
use std::sync::Arc;

use astarot_i18n::keys::{common, io_flow as flow_text, node_graph::sidebar as words};
use cpui::{App, FontWeight, IconName, Ui};
use segal_cpui::{ItemMark, ReadoutTone, SegalTheme, SwitchOptions, mark_turn, paint_item_mark, scaled_switch, status_readout};

/// The launcher, in the px of its page.
pub(super) const LAUNCHER_SIZE: (f32, f32) = (264., 56.);
pub(super) const LAUNCHER_RADIUS: f32 = LAUNCHER_SIZE.1 / 2.;
/// The panel's width. At its place it is about as large as a page on a monitor.
pub(super) const PANEL_WIDTH: f32 = 480.;
pub(super) const PANEL_RADIUS: f32 = 16.;
const HEADER: f32 = 56.;
/// A hand holds a laser less still than a mouse, so a row is taller than on the desktop, and all of
/// it turns the workflow on or off.
const ROW: f32 = 52.;
const ROW_GAP: f32 = 4.;
const INSET: f32 = 12.;
const MARK: f32 = 18.;
const MARK_GAP: f32 = 12.;
/// The icon of all workflows in the heading. It has the room its mark takes at the lower right.
const HEADING_ICON: f32 = 28.;
/// The same icon on the launcher, where it is larger ([`LAUNCHER_ICON_SCALE`]).
const LAUNCHER_ICON: f32 = 32.;
const LAUNCHER_ICON_SCALE: i64 = 125;
/// The room for a message under the rows. It stays free without one, so that no row moves away
/// from under the laser when a message comes.
const NOTICE: f32 = 64.;
/// The least height of the panel, which a question needs.
const LEAST_HEIGHT: f32 = 300.;
/// The most rows the panel shows at once. The half one tells that there are more.
const MOST_ROWS: f32 = 6.5;

/// The panel is as high as its rows need, up to [`MOST_ROWS`].
pub(super) fn panel_height(rows: usize) -> f32 {
    let list = |rows: f32| HEADER + rows * (ROW + ROW_GAP) + INSET;
    (list(rows as f32) + NOTICE).clamp(LEAST_HEIGHT, list(MOST_ROWS))
}

/// The icon of all workflows with the mark of the one that is on, in a box of `side`.
fn workflows_icon(ui: &mut Ui<'_>, theme: SegalTheme, side: f32, mark: ItemMark, ground: cpui::Color) {
    let turn = mark_turn(ui, &theme, mark);
    ui.canvas(side, side).pointer_events_none().paint(move |p| paint_workflows(p, &theme, (mark, turn), theme.palette.text, ground));
}

/// The strip on the wrist: what runs, and the way to the panel.
pub(super) struct LauncherPage {
    pub theme: SegalTheme,
    pub shown: Arc<Shown>,
    /// Whether the panel is open.
    pub open: bool,
    pub pressed: bool,
}

impl App for LauncherPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = &self.theme;
        let p = theme.palette;
        let lead = self.shown.lead();
        let mark = lead.map_or(ItemMark::Off, |row| row.run.mark);
        let name = lead.map_or_else(|| words::WORKFLOWS.to_string(), |row| row.name.clone());
        let detail = lead.map(|row| row.run.detail.clone());
        let ground = if self.open { p.selected } else { p.rail };
        let (_, strip) = ui
            .row()
            .fill()
            .pl(12.)
            .pr(22.)
            .gap(8.)
            .items_center()
            .rounded(LAUNCHER_RADIUS)
            .bg(ground)
            .border(1., p.border)
            .hover(|style| style.bg(p.surface_elevated))
            .children_with_response(|ui| {
                workflows_icon(ui, theme.with_ui_scaling(LAUNCHER_ICON_SCALE), LAUNCHER_ICON, mark, ground);
                ui.column().w_fill().children(|ui| {
                    ui.text(&name).w_fill().text_size(15.).font_weight(FontWeight::SEMIBOLD).text_color(p.text).truncate();
                    if let Some(detail) = &detail {
                        ui.text(detail).w_fill().text_size(12.).text_color(p.secondary_text).truncate();
                    }
                });
            });
        self.pressed |= strip.clicked();
    }
}

/// What was pressed on the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    Close,
    /// A workflow's switch, and what it was asked to be.
    Switch(u64, bool),
    StopAll,
}

/// The workflows with their switches.
pub(super) struct PanelPage {
    pub theme: SegalTheme,
    pub shown: Arc<Shown>,
    pub controller: Arc<RealtimeController>,
    pub flow: IoFlow,
    pub ask: Ask,
    pub pressed: Option<Press>,
}

impl App for PanelPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let p = self.theme.palette;
        ui.column().fill().px(INSET).pb(INSET).bg(p.canvas).rounded(PANEL_RADIUS).border(1., p.border).children(|ui| {
            self.header(ui);
            let scroll = ui.scroll().w_fill().h_fill().gap(ROW_GAP);
            scroll.children(|ui| {
                for row in &self.shown.rows {
                    if let Some(on) = ui.key(row.id, |ui| workflow(ui, &self.theme, row, !self.shown.busy)) {
                        self.pressed = Some(Press::Switch(row.id, on));
                    }
                }
            });
            if let Some(notice) = self.shown.notice {
                let tone = if notice == flow_text::STOPPING { ReadoutTone::Active } else { ReadoutTone::Warning };
                ui.column().w_fill().pt(8.).children(|ui| status_readout(ui, &self.theme, tone, &notice.to_string()));
            }
        });
        self.questions(ui);
    }
}

impl PanelPage {
    fn header(&mut self, ui: &mut Ui<'_>) {
        let p = self.theme.palette;
        let mark = self.shown.lead().map_or(ItemMark::Off, |row| row.run.mark);
        // The icon stands over the marks of the rows, and the words over their names.
        let mark_middle = INSET + MARK / 2.;
        let gap = MARK / 2. + MARK_GAP - HEADING_ICON / 2.;
        ui.row().w_fill().h(HEADER).pl(mark_middle - HEADING_ICON / 2.).gap(gap).items_center().children(|ui| {
            workflows_icon(ui, self.theme, HEADING_ICON, mark, p.canvas);
            ui.heading(words::WORKFLOWS.to_string()).w_fill().text_size(16.).font_weight(FontWeight::SEMIBOLD).text_color(p.text);
            let label = common::CLOSE_BUTTON_LABEL.to_string();
            let close = ui.button("").icon(IconName::Close).icon_only().ghost().aria_label(&label).tooltip(&label);
            if close.clicked() {
                self.pressed = Some(Press::Close);
            }
        });
    }

    /// The desktop's own questions, asked where the switch was pressed.
    fn questions(&mut self, ui: &mut Ui<'_>) {
        let requested = std::mem::take(&mut self.ask.switch);
        self.flow.confirm_switch(ui, &self.theme, &self.controller, requested);
        if std::mem::take(&mut self.ask.stop) {
            ui.open_dialog(STOP_ALL);
        }
        self.ask.stop_open = ui.is_dialog_open(STOP_ALL);
        if !self.ask.stop_open {
            return;
        }
        ui.request_repaint_after(LOOK_AGAIN);
        let core = self.controller.backend().core();
        if let Some(idle) = core.workflow_downloads_idle() {
            self.ask.downloading = !idle;
        }
        let detail = what_stops(core, self.ask.downloading);
        if crate::confirm::ask(ui, &self.theme, STOP_ALL, &flow_text::STOP_QUESTION.to_string(), Some(&detail), &flow_text::STOP_ALL.to_string()) {
            self.pressed = Some(Press::StopAll);
        }
        self.ask.stop_open = ui.is_dialog_open(STOP_ALL);
    }
}

/// One workflow. Returns what it was asked to be, once it was pressed anywhere on its row.
fn workflow(ui: &mut Ui<'_>, theme: &SegalTheme, row: &Row, enabled: bool) -> Option<bool> {
    let p = theme.palette;
    let enabled = enabled && row.can_switch;
    // A workflow that is off says so with its switch alone.
    let detail = (row.run.mark != ItemMark::Off).then_some(row.run.detail.as_str());
    let turn = mark_turn(ui, theme, row.run.mark);
    let (colors, mark) = (*theme, row.run.mark);
    let mut on = row.run.on;
    let (switched, whole) = ui
        .row()
        .w_fill()
        .h(ROW)
        .pl(INSET)
        .pr(6.)
        .gap(MARK_GAP)
        .items_center()
        .rounded(theme.radii.control)
        .bg(p.surface.alpha(0.6))
        .when(enabled, |r| r.hover(|style| style.bg(p.surface_elevated)))
        .children_with_response(|ui| {
            ui.canvas(MARK, MARK).pointer_events_none().paint(move |painter| paint_item_mark(painter, &colors, mark, (0., 0.), MARK, turn));
            ui.column().w_fill().children(|ui| {
                ui.text(&row.name).w_fill().text_size(15.).text_color(p.text).truncate();
                if let Some(detail) = detail {
                    ui.text(detail).w_fill().text_size(12.).text_color(p.secondary_text).truncate();
                }
            });
            let options = SwitchOptions { disabled: !enabled, name: Some(&row.name), description: Some(&row.run.detail), at_row_end: true, ..SwitchOptions::default() };
            scaled_switch(ui, theme, &mut on, "", options).changed()
        });
    // The switch turned `on` around itself. A press beside it asks for the same.
    let wanted = !row.run.on;
    (enabled && (switched || whole.clicked())).then_some(wanted)
}
