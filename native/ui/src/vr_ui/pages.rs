//! The panel: the workflows with their switches, and the frame of its other pages. It has the parts
//! of the sidebar: the icon all workflows share, the marks of their states and their switches.
use super::tune::{self, Change};
use super::{Ask, Content, Page, Shown, WorkflowRow, readouts};
use crate::confirm::STOP_ALL;
use crate::io_flow::IoFlow;
use crate::node_graph::paint_workflows;
use crate::realtime::RealtimeController;
use crate::resources_page::ResourcesSnapshot;
use crate::settings::stop_question::{LOOK_AGAIN, what_stops};
use std::sync::Arc;

use astarot_i18n::keys::{common, io_flow as flow_text};
use cpui::{App, FontWeight, IconName, Rect, Sizing, Ui};
use segal_cpui::{ItemLine, ItemMark, ReadoutTone, SegalTheme, SwitchOptions, mark_turn, paint_item_mark, scaled_switch, status_readout};

/// The panel's width. At its place it is about as large as a page on a monitor.
pub(super) const PANEL_WIDTH: f32 = 480.;
pub(super) const PANEL_RADIUS: f32 = 16.;
const HEADER: f32 = 56.;
/// A hand holds a laser less still than a mouse, so a row is taller than on the desktop, and all of
/// it turns the workflow on or off.
const ROW: f32 = 52.;
const ROW_GAP: f32 = 4.;
/// The height of the line of icons under a name.
const LINE: f32 = 18.;
const INSET: f32 = 12.;
const MARK: f32 = 18.;
const MARK_GAP: f32 = 12.;
/// The icon of all workflows in the heading. It has the room its mark takes at the lower right.
const HEADING_ICON: f32 = 28.;
/// The icon of another page there.
const PAGE_ICON: f32 = 18.;
/// The room for a message under the rows. It stays free without one, so that no row moves away
/// from under the laser when a message comes.
const NOTICE: f32 = 64.;
/// The least height of the panel, which a question needs.
const LEAST_HEIGHT: f32 = 300.;
/// The most rows the panel shows at once. The half one tells that there are more.
const MOST_ROWS: f32 = 6.5;

/// How high the panel is with `rows` workflows: as high as they need, up to [`MOST_ROWS`]. The other
/// pages have what scrolls, and are as high as it gets.
pub(super) fn panel_height(page: Page, rows: usize) -> f32 {
    let list = |rows: f32| HEADER + rows * (ROW + ROW_GAP) + INSET;
    let most = list(MOST_ROWS);
    if page == Page::Workflows { (list(rows as f32) + NOTICE).clamp(LEAST_HEIGHT, most) } else { most }
}

/// The icon of all workflows with the mark of the one that is on, in a box of `side`.
fn workflows_icon(ui: &mut Ui<'_>, theme: SegalTheme, side: f32, mark: ItemMark, ground: cpui::Color) {
    let turn = mark_turn(ui, &theme, mark);
    ui.canvas(side, side).pointer_events_none().paint(move |p| paint_workflows(p, &theme, (mark, turn), theme.palette.text, ground));
}

/// What was pressed on the panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Press {
    Close,
    /// A workflow's switch, and what it was asked to be.
    Switch(u64, bool),
    StopAll,
    /// The question before Stop all was answered with the way back.
    KeepAll,
    Change(Change),
}

pub(super) struct PanelPage {
    pub theme: SegalTheme,
    pub shown: Arc<Shown>,
    /// What the page of the resources shows.
    pub memory: ResourcesSnapshot,
    pub controller: Arc<RealtimeController>,
    pub flow: IoFlow,
    pub ask: Ask,
    pub pressed: Option<Press>,
}

impl App for PanelPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let p = self.theme.palette;
        let shown = Arc::clone(&self.shown);
        ui.column().fill().px(INSET).pb(INSET).bg(p.canvas).rounded(PANEL_RADIUS).border(1., p.border).children(|ui| {
            self.header(ui);
            match &shown.content {
                Content::Workflows => self.workflows(ui),
                Content::Log(rows) => readouts::show_log(ui, &self.theme, rows),
                Content::Notices(rows) => readouts::show_notices(ui, &self.theme, rows),
                Content::Resources => readouts::show_resources(ui, &self.theme, &self.memory),
                Content::Settings(tune) => {
                    if let Some(change) = tune::show(ui, &self.theme, tune) {
                        self.pressed = Some(Press::Change(change));
                    }
                }
            }
        });
        self.questions(ui);
    }
}

impl PanelPage {
    fn workflows(&mut self, ui: &mut Ui<'_>) {
        let scroll = ui.scroll().w_fill().h_fill().gap(ROW_GAP);
        scroll.children(|ui| {
            for row in &self.shown.rows {
                if let Some(on) = workflow(ui, &self.theme, row, !self.shown.busy) {
                    self.pressed = Some(Press::Switch(row.id, on));
                }
            }
        });
        for &notice in &self.shown.notices {
            let tone = if notice == flow_text::STOPPING { ReadoutTone::Active } else { ReadoutTone::Warning };
            ui.column().w_fill().pt(8.).children(|ui| status_readout(ui, &self.theme, tone, &notice.to_string()));
        }
    }

    fn header(&mut self, ui: &mut Ui<'_>) {
        let p = self.theme.palette;
        let page = self.shown.content.page();
        let mark = self.shown.lead().map_or(ItemMark::Off, |row| row.run.mark);
        // The icon stands over the marks of the rows, and the words over their names.
        let mark_middle = INSET + MARK / 2.;
        let gap = MARK / 2. + MARK_GAP - HEADING_ICON / 2.;
        ui.row().w_fill().h(HEADER).pl(mark_middle - HEADING_ICON / 2.).gap(gap).items_center().children(|ui| {
            if page == Page::Workflows {
                workflows_icon(ui, self.theme, HEADING_ICON, mark, p.canvas);
            } else {
                ui.canvas(HEADING_ICON, HEADING_ICON).pointer_events_none().paint(move |painter| {
                    let at = (HEADING_ICON - PAGE_ICON) / 2.;
                    painter.icon(page.icon(), Rect::new(at, at, PAGE_ICON, PAGE_ICON), p.text);
                });
            }
            ui.heading(page.name().to_string()).w_fill().text_size(16.).font_weight(FontWeight::SEMIBOLD).text_color(p.text);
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
        if !self.ask.stop_open && self.pressed.is_none() {
            self.pressed = Some(Press::KeepAll);
        }
    }
}

/// One workflow. Returns what it was asked to be, once it was pressed anywhere on its row.
fn workflow(ui: &mut Ui<'_>, theme: &SegalTheme, row: &WorkflowRow, enabled: bool) -> Option<bool> {
    let p = theme.palette;
    let enabled = enabled && row.can_switch;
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
                // A workflow that is off says so with its switch alone.
                if !row.run.line.is_empty() {
                    ui.canvas(Sizing::FILL, LINE).pointer_events_none().paint(|painter| {
                        let (w, h) = painter.size();
                        row.run.line.paint(painter, theme, Rect::new(0., 1., w, h - 1.), 12.);
                    });
                }
            });
            let options = SwitchOptions { disabled: !enabled, name: Some(&row.name), description: Some(&row.run.detail), at_row_end: true, ..SwitchOptions::default() };
            scaled_switch(ui, theme, &mut on, "", options).changed()
        });
    // The switch turned `on` around itself. A press beside it asks for the same.
    let wanted = !row.run.on;
    (enabled && (switched || whole.clicked())).then_some(wanted)
}
