//! The panel: the workflows with their switches, and the frame of its other pages. It has the parts
//! of the sidebar: the icon all workflows share, the marks of their states and their switches.
use super::tune::{self, Change};
use super::{ArmedStopView, Ask, Content, Page, Shown, WorkflowRow, readouts};
use crate::io_flow::IoFlow;
use crate::node_graph::paint_workflows;
use crate::realtime::RealtimeController;
use crate::resources_page::ResourcesSnapshot;
use std::sync::Arc;

use astarot_core::plugin::PluginActionInfo;
use astarot_i18n::keys::{common, companion, io_flow as flow_text};
use cpui::{App, FontWeight, IconName, Rect, Sizing, Ui};
use segal_cpui::{ItemLine, ItemMark, ReadoutTone, SegalTheme, SwitchOptions, danger_theme, mark_turn, paint_item_mark, scaled_switch, status_readout, tint_over};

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
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Press {
    Close,
    /// A workflow's switch, and what it was asked to be.
    Switch(u64, bool),
    /// Second press on an armed workflow row after the 0.4s guard.
    ConfirmStopAll(u64),
    Change(Change),
    /// Trigger one VR-menu safe action declared by an active resident plugin (Issue #2793).
    PluginAction(PluginActionInfo),
}

pub(super) struct PanelPage {
    pub theme: SegalTheme,
    pub shown: Arc<Shown>,
    /// What the page of the resources shows.
    pub memory: ResourcesSnapshot,
    pub controller: Arc<RealtimeController>,
    pub flow: IoFlow,
    pub ask: Ask,
    /// Armed inline 5-second Stop all confirmation on a workflow row.
    pub armed_stop: Option<(u64, ArmedStopView)>,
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
                Content::PluginActions(actions) => self.plugin_actions(ui, actions),
            }
        });
        self.questions(ui);
    }
}

impl PanelPage {
    fn workflows(&mut self, ui: &mut Ui<'_>) {
        if let Some((_, armed)) = &self.armed_stop {
            ui.request_repaint_after(armed.next_repaint);
        }
        let scroll = ui.scroll().w_fill().h_fill().gap(ROW_GAP);
        scroll.children(|ui| {
            for row in &self.shown.rows {
                let armed = self.armed_stop.as_ref().filter(|(id, _)| *id == row.id).map(|(_, view)| view);
                if let Some(press) = workflow(ui, &self.theme, row, !self.shown.busy, armed) {
                    self.pressed = Some(press);
                }
            }
        });
        for &notice in &self.shown.notices {
            let tone = if notice == flow_text::STOPPING { ReadoutTone::Active } else { ReadoutTone::Warning };
            ui.column().w_fill().pt(8.).children(|ui| status_readout(ui, &self.theme, tone, &notice.to_string()));
        }
    }

    fn plugin_actions(&mut self, ui: &mut Ui<'_>, actions: &[PluginActionInfo]) {
        let p = self.theme.palette;
        if actions.is_empty() {
            return readouts::nothing(ui, &self.theme, IconName::Code, &companion::PLUGIN_ACTION_EMPTY.to_string());
        }
        let enabled = !self.shown.offline && !self.shown.busy;
        ui.scroll().w_fill().h_fill().gap(ROW_GAP).children(|ui| {
            for act in actions {
                ui.key(("vr-plugin-action", act.generation, &act.node_id, &act.action_id), |ui| {
                    let desc = act.description.trim();
                    let mut hit = None;
                    ui.stack().w_fill().children(|ui| {
                        ui.row().w_fill().items_center().p(10.).gap(8.)
                            .rounded(self.theme.radii.control).bg(p.surface).border(1., p.border)
                            .when(enabled, |r| r.hover(|s| s.bg(p.surface_elevated)))
                            .disabled(!enabled)
                            .children(|ui| {
                                ui.column().w_fill().gap(4.).children(|ui| {
                                    ui.row().w_fill().items_center().gap(8.).children(|ui| {
                                        ui.text(&act.label).w_fill().font_weight(cpui::FontWeight::SEMIBOLD);
                                        ui.text(&act.plugin_name).text_size(12.).text_color(p.secondary_text);
                                    });
                                    if !desc.is_empty() {
                                        ui.text(desc).w_fill().text_size(12.).text_color(p.secondary_text);
                                    }
                                });
                                ui.icon(IconName::Play).size(20.).text_color(p.primary);
                            });
                        if enabled {
                            hit = Some(ui.canvas(cpui::Sizing::FILL, cpui::Sizing::FILL).keys(&[cpui::Key::Enter, cpui::Key::Space]).aria_role(cpui::accesskit::Role::Button)
                                .aria_label(&act.label).aria_description(desc).paint(|_| {}));
                        }
                    });
                    if enabled && hit.is_some_and(|button| button.clicked() ||
                        (button.focused() && (ui.take_key(cpui::Key::Enter) || ui.take_key(cpui::Key::Space)))) {
                        self.pressed = Some(Press::PluginAction(act.clone()));
                    }
                });
            }
        });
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
            let (style, side) = crate::icon_square(ui, false);
            let close = ui.with_theme(style, |ui| {
                ui.button("").w(side).icon(IconName::Close).ghost().aria_label(&label).response()
            });
            segal_cpui::tooltip(ui, &self.theme, &close, &label);
            if close.clicked() {
                self.pressed = Some(Press::Close);
            }
        });
    }

    /// The desktop's workflow-switch question, asked where the switch was pressed.
    fn questions(&mut self, ui: &mut Ui<'_>) {
        let requested = std::mem::take(&mut self.ask.switch);
        self.flow.confirm_switch(ui, &self.theme, &self.controller, requested);
    }
}

/// One workflow. Returns what was pressed anywhere on its row.
fn workflow(ui: &mut Ui<'_>, theme: &SegalTheme, row: &WorkflowRow, enabled: bool, armed: Option<&ArmedStopView>) -> Option<Press> {
    let p = theme.palette;
    let enabled = enabled && row.can_switch;
    let turn = mark_turn(ui, theme, row.run.mark);
    let (colors, mark) = (*theme, row.run.mark);
    let mut on = row.run.on;
    let (bg, hover_bg) = if armed.is_some() {
        let red = danger_theme(&ui.theme(), theme).foreground;
        (tint_over(red.alpha(0.14), p.surface), tint_over(red.alpha(0.22), p.surface))
    } else {
        (p.surface.alpha(0.6), p.surface_elevated)
    };
    let (control_pressed, whole) = ui
        .row()
        .w_fill()
        .h(ROW)
        .pl(INSET)
        .pr(6.)
        .gap(MARK_GAP)
        .items_center()
        .rounded(theme.radii.control)
        .bg(bg)
        .when(enabled, |r| r.hover(|style| style.bg(hover_bg)))
        .children_with_response(|ui| {
            ui.canvas(MARK, MARK).pointer_events_none().paint(move |painter| paint_item_mark(painter, &colors, mark, (0., 0.), MARK, turn));
            segal_cpui::view!(ui, theme, {
                <col class="w-full">
                    {
                        ui.text(&row.name).w_fill().text_size(15.).text_color(p.text).truncate();
                        // A workflow that is off says so with its switch alone.
                        if !row.run.line.is_empty() {
                            ui.canvas(Sizing::FILL, LINE).pointer_events_none().paint(|painter| {
                                let (w, h) = painter.size();
                                row.run.line.paint(painter, theme, Rect::new(0., 1., w, h - 1.), 12.);
                            });
                        }
                    }
                </col>
            });
            if let Some(armed) = armed {
                crate::confirm::armed_button(
                    ui,
                    theme,
                    &flow_text::CONFIRM_STOP_ALL.to_string(),
                    Some(&armed.detail),
                    armed.remaining,
                    true,
                )
                .clicked()
            } else {
                let options = SwitchOptions { disabled: !enabled, name: Some(&row.name), description: Some(&row.run.detail), at_row_end: true, ..SwitchOptions::default() };
                scaled_switch(ui, theme, &mut on, "", options).changed()
            }
        });
    if !enabled || !(control_pressed || whole.clicked()) {
        return None;
    }
    if let Some(armed) = armed {
        armed.confirmable.then_some(Press::ConfirmStopAll(row.id))
    } else {
        // The switch turned `on` around itself. A press beside it asks for the same.
        Some(Press::Switch(row.id, !row.run.on))
    }
}
