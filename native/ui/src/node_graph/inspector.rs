//! Node detail inspector for the C-plan node graph canvas.
//!
//! From the top: the heading, the state with the memory the node uses, its models, its settings by
//! sections, and the commands on the node (decided on 2026-12-23).
//!
//! ## Winc + Segal UI Grammar (`InspectorRowLayout`)
//!
//! Following the 2026-12-19 priority decision, the node inspector and graph workspace
//! define the canonical row and layout grammar for ASTAROT:
//! 1. **Single right-aligned control column**: toggles, segmented groups, buttons, and
//!    read-only values all flush to the same right edge inside each section card.
//! 2. **Item names**: labels can wrap inside the space left by the control.
//! 3. **Descriptions**: secondary text can wrap. Safety and consent notices
//!    stay visible at the top and are never hidden in tooltips.
//! 4. **Readable max-width**: bottom/wide drawers cap content to [`INSPECTOR_MAX_CONTENT_WIDTH`]
//!    while contracting cleanly to narrow and VR overlay widths.
//! 5. **Consistent button & input placement**: row-level standalone buttons and button
//!    groups sit flush-right inside their Winc row; input widths follow kind constants.

use astarot_core::controller::messages::plan::free_graph::{GraphNode, default_xy, is_safety_guarded_kind};
use astarot_core::controller::messages::plan::{Project, files};
use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{FontWeight, IconName, Key, Rect, Response, Ui};
use segal_cpui::{ItemMark, ReadoutTone, SegalTheme, SwitchOptions, danger_theme, scaled_switch, status_readout};

use crate::settings_frame::PageId;

use super::catalog::{NodeCardState, kind_description};
use super::search::NodeMeta;

/// Base readable maximum width (logical px at 100% UI scale) for node inspector content
/// inside the detail panel only (never applied to Common Settings).
pub const INSPECTOR_MAX_CONTENT_WIDTH: f32 = 680.0;
/// Approved mock control-column width (logical px at 100% UI scale) at >= 680px app width.
pub const CONTROL_COL_WIDTH_WIDE: f32 = 172.0;
/// Approved mock control-column width (logical px at 100% UI scale) below 680px app width.
pub const CONTROL_COL_WIDTH_COMPACT: f32 = 152.0;
/// Standard input width (logical px) for short numeric/code fields.
pub const INPUT_WIDTH_SHORT: f32 = 120.0;
/// Standard input width (logical px) for medium text fields (e.g. plan names).
pub const INPUT_WIDTH_MEDIUM: f32 = 220.0;
/// Minimum row height (logical px at 100% UI scale) for single-line Winc rows.
const ROW_MIN_HEIGHT: f32 = 36.0;
/// Panel height (logical px at 100% UI scale) from which the state and the commands keep their
/// place. A lower one has no room to scroll between them.
const FIXED_PARTS_FROM: f32 = 440.0;

/// Canonical Winc + Segal row and section layout for the node inspector.
///
/// Centralizes grouped section cards, hairline dividers, single-line labels, and the
/// single right-aligned control column inside the node panel, scaled with `ui_scaling_percent`.
pub struct InspectorRowLayout<'a> {
    theme: &'a SegalTheme,
    /// Scaled maximum readable measure for inspector content (panel-local only).
    pub max_width: f32,
    /// Scaled right-aligned control column reference width (`172px` wide / `152px` compact).
    pub control_col_width: f32,
    /// Scaled minimum row height.
    pub row_min_height: f32,
}

impl<'a> InspectorRowLayout<'a> {
    pub fn new(theme: &'a SegalTheme, compact: bool) -> Self {
        let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
        let control_base = if compact {
            CONTROL_COL_WIDTH_COMPACT
        } else {
            CONTROL_COL_WIDTH_WIDE
        };
        Self {
            theme,
            max_width: (INSPECTOR_MAX_CONTENT_WIDTH * scale).round(),
            control_col_width: (control_base * scale).round(),
            row_min_height: (ROW_MIN_HEIGHT * scale).round(),
        }
    }

    /// Winc-style grouped section: muted section heading above a rounded surface card.
    pub fn section(&self, ui: &mut Ui<'_>, title: &str, body: impl FnOnce(&mut Ui<'_>)) {
        ui.column()
            .w_fill()
            .gap(self.theme.spacing.xsmall)
            .children(|ui| {
                ui.text(title)
                    .text_size(self.theme.typography.description)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(self.theme.palette.secondary_text)
                    .w_fill();
                ui.column()
                    .w_fill()
                    .bg(self.theme.palette.surface)
                    .rounded(self.theme.radii.control)
                    .border(1.0, self.theme.palette.border)
                    .px(self.theme.spacing.small)
                    .py(self.theme.spacing.xsmall)
                    .gap(0.0)
                    .children(body);
            });
    }

    /// 1px hairline divider separating rows inside a section card.
    pub fn divider(&self, ui: &mut Ui<'_>) {
        ui.row()
            .w_fill()
            .h(1.0)
            .bg(self.theme.palette.border)
            .children(|_| {});
    }

    /// Two-column read-only info row: single-line label on left, value flush right.
    pub fn info_row(&self, ui: &mut Ui<'_>, label: &str, value: &str) {
        ui.row()
            .w_fill()
            .min_h(self.row_min_height)
            .py(4.0)
            .gap(self.theme.spacing.small)
            .items_center()
            .children(|ui| {
                ui.text(label)
                    .w_fill()
                    .text_size(self.theme.typography.body)
                    .text_color(self.theme.palette.text);
                ui.text(value)
                    .text_size(self.theme.typography.description)
                    .text_color(self.theme.palette.secondary_text);
            });
    }

    /// Generic control row: single-line title (+ optional 1-line subtitle) on left,
    /// arbitrary control or segmented button group flush right.
    pub fn control_row(
        &self,
        ui: &mut Ui<'_>,
        label: &str,
        subtitle: Option<&str>,
        control: impl FnOnce(&mut Ui<'_>),
    ) {
        ui.row()
            .w_fill()
            .min_h(self.row_min_height)
            .py(4.0)
            .gap(self.theme.spacing.small)
            .items_center()
            .children(|ui| {
                self.words(ui, label, subtitle);
                control(ui);
            });
    }

    /// The name of a row with its line of explanation.
    fn words(&self, ui: &mut Ui<'_>, label: &str, subtitle: Option<&str>) {
        ui.column().w_fill().gap(2.0).children(|ui| {
            ui.text(label)
                .w_fill()
                .text_size(self.theme.typography.body)
                .text_color(self.theme.palette.text);
            if let Some(sub) = subtitle {
                ui.text(sub)
                    .w_fill()
                    .text_size(self.theme.typography.description)
                    .text_color(self.theme.palette.secondary_text);
            }
        });
    }

    /// Whether a control of the full column leaves too little of a panel for the words beside it:
    /// the panel keeps its width while the text grows.
    pub fn stacks_in(&self, panel_width: f32) -> bool {
        panel_width - self.control_col_width - self.theme.spacing.small * 4.0 < self.theme.typography.body * 8.0
    }

    /// [`control_row`](Self::control_row) with the control under the words, at its right edge.
    pub fn stacked_row(&self, ui: &mut Ui<'_>, label: &str, subtitle: Option<&str>, control: impl FnOnce(&mut Ui<'_>)) {
        ui.column().w_fill().py(self.theme.spacing.xsmall).gap(self.theme.spacing.xsmall).children(|ui| {
            self.words(ui, label, subtitle);
            ui.row().w_fill().justify_end().children(control);
        });
    }

    /// Generic control row whose entire bar responds to clicks and hover when `clickable` is true.
    pub fn clickable_control_row<R>(
        &self,
        ui: &mut Ui<'_>,
        label: &str,
        subtitle: Option<&str>,
        clickable: bool,
        control: impl FnOnce(&mut Ui<'_>) -> R,
    ) -> (R, Response) {
        let row = ui
            .row()
            .w_fill()
            .min_h(self.row_min_height)
            .mx(-self.theme.spacing.xsmall)
            .px(self.theme.spacing.xsmall)
            .py(4.0)
            .gap(self.theme.spacing.small)
            .items_center()
            .rounded(self.theme.radii.control);
        let row = if clickable {
            row.hover(|style| style.bg(self.theme.palette.secondary_hover))
        } else {
            row
        };
        let (result, row_resp) = row.children_with_response(|ui| {
            self.words(ui, label, subtitle);
            control(ui)
        });
        if clickable && row_resp.hovered() {
            ui.set_cursor(cpui::CursorIcon::Pointer);
        }
        (result, row_resp)
    }

    /// Single-line toggle row with the switch flush to the right control column. Clicking anywhere
    /// on an enabled row toggles the switch.
    pub fn toggle_row(
        &self,
        ui: &mut Ui<'_>,
        id: &'static str,
        label: &str,
        subtitle: Option<&str>,
        value: &mut bool,
        disabled: bool,
    ) -> ToggleRowResponse {
        ui.key(("ng-insp-toggle", id), |ui| {
            let (switch, row_resp) = self.clickable_control_row(ui, label, subtitle, !disabled, |ui| {
                scaled_switch(
                    ui,
                    self.theme,
                    value,
                    "",
                    SwitchOptions {
                        disabled,
                        name: Some(label),
                        at_row_end: true,
                        ..SwitchOptions::default()
                    },
                )
            });
            let row_toggled = !disabled && row_resp.clicked() && !switch.clicked();
            if row_toggled {
                *value = !*value;
                ui.focus(&switch);
                ui.request_repaint();
            }
            ToggleRowResponse { changed: !disabled && (switch.changed() || row_toggled) }
        })
    }

    /// Single-line action row with its standalone button flush to the right control column.
    pub fn action_row(
        &self,
        ui: &mut Ui<'_>,
        id: &'static str,
        label: &str,
        subtitle: Option<&str>,
        button_label: &str,
        aria_label: Option<&str>,
        primary: bool,
        disabled: bool,
    ) -> Response {
        ui.key(("ng-insp-action", id), |ui| {
            let mut resp = None;
            self.control_row(ui, label, subtitle, |ui| {
                let mut btn = ui.button(button_label).small().disabled(disabled);
                btn = if primary { btn.primary() } else { btn.outline() };
                if let Some(aria) = aria_label {
                    btn = btn.aria_label(aria);
                }
                resp = Some(btn.response());
            });
            resp.expect("action row renders button")
        })
    }
}

/// Outcome of [`InspectorRowLayout::toggle_row`].
#[derive(Clone, Copy, Debug)]
pub struct ToggleRowResponse {
    changed: bool,
}

impl ToggleRowResponse {
    pub fn changed(&self) -> bool {
        self.changed
    }
}

/// Actions emitted from the node detail inspector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectorAction {
    Close,
    DuplicateToEdit,
    ToggleNodeEnabled { id: String, on: bool },
    DuplicateNode(String),
    /// Starts to connect the node without a drag.
    Connect(String),
    DeleteNode(String),
    SetRouteOn { route: &'static str, on: bool },
    SetRouteTranslate { route: &'static str, translate: bool },
    SetFileBit { source_index: usize, bit: u8, on: bool },
    ResetNodePosition(String),
    OpenCommonSettingsPage(PageId),
    /// Shows one setting in its place on its page.
    OpenSetting(&'static str),
    OpenControlPanel,
    /// What the workflow saves to files, with the folder.
    OpenFiles,
    /// Shows the resources in place of the graph.
    OpenResources,
    Catalog,
}

/// The state of a node in the summary at the top of its panel.
struct Band {
    mark: ItemMark,
    title: String,
    /// What makes a stopped node run, beside its state.
    hint: Option<String>,
    /// Where it sends and what is chosen, or why it stands.
    detail: String,
    /// Where that is changed.
    way: Option<InspectorAction>,
}

impl Band {
    fn of(meta: &NodeMeta, emergency_stopped: bool) -> Self {
        use ng::{band as words, stage2};
        let plain = |mark, title: astarot_i18n::Key, detail: String| Self { mark, title: title.to_string(), hint: None, detail, way: None };
        if emergency_stopped && !matches!(meta.card_state, NodeCardState::ConsentRequired | NodeCardState::StoppedBySafeMode) {
            return plain(ItemMark::Off, stage2::STATUS_PREFIX_STOPPED, ng::EMERGENCY_STOPPED_INSPECTOR.to_string());
        }
        // A stopped node says what it lacks in place of what is chosen, and then a start is not enough.
        let way = || meta.leads().cloned();
        let stopped = |title, hint: astarot_i18n::Key| match (&meta.attention, &meta.idle) {
            (Some(reason), idle) => {
                Self { way: way(), ..plain(ItemMark::Attention, title, idle.as_ref().map_or(reason, |idle| &idle.detail).clone()) }
            }
            (None, Some(idle)) => Self { hint: Some(idle.short.clone()), way: way(), ..plain(ItemMark::Off, title, idle.detail.clone()) },
            (None, None) => Self { hint: Some(hint.to_string()), ..plain(ItemMark::Off, title, meta.summary.clone()) },
        };
        match meta.card_state {
            NodeCardState::Running => plain(ItemMark::Running, ng::STATE_RUNNING, meta.outlet.as_ref().unwrap_or(&meta.summary).clone()),
            NodeCardState::Starting => plain(ItemMark::Starting, stage2::STATUS_PREFIX_STARTING, words::STARTING_TAKES_TIME.to_string()),
            NodeCardState::Failed => Self {
                way: way(),
                ..plain(ItemMark::Failed, stage2::STATUS_PREFIX_FAILED, meta.attention.clone().unwrap_or_else(|| meta.summary.clone()))
            },
            NodeCardState::StoppedByWorkflow => stopped(stage2::STATUS_PREFIX_STOPPED, words::APPLY_TO_RUN),
            NodeCardState::SelfOff => stopped(stage2::STATUS_PREFIX_OFF, words::TURN_ON_TO_RUN),
            NodeCardState::EmergencyStopped => plain(ItemMark::Off, stage2::STATUS_PREFIX_STOPPED, ng::EMERGENCY_STOPPED_INSPECTOR.to_string()),
            NodeCardState::ConsentRequired => plain(ItemMark::Attention, stage2::STATUS_CONSENT_REQUIRED, ng::RESTORE_CONSENT.to_string()),
            NodeCardState::InputDisconnected => plain(ItemMark::Attention, stage2::STATUS_PREFIX_DISCONNECTED, stage2::INSPECTOR_STATUS_DISCONNECTED.to_string()),
            NodeCardState::StoppedBySafeMode => Self {
                way: way(),
                ..plain(ItemMark::Attention, stage2::STATUS_PREFIX_SAFE_MODE, stage2::INSPECTOR_STATUS_SAFE_MODE.to_string())
            },
        }
    }

    /// Draws the summary. Answers where the user asked to go.
    fn show(&self, ui: &mut Ui<'_>, theme: &SegalTheme, usage: Option<&str>) -> Option<InspectorAction> {
        let p = theme.palette;
        let warns = matches!(self.mark, ItemMark::Attention | ItemMark::Failed);
        let turn = segal_cpui::mark_turn(ui, theme, self.mark);
        let mut open = None;
        ui.row().w_fill().px(theme.spacing.xsmall).py(theme.spacing.xsmall).gap(theme.spacing.small).items_start()
            .children(|ui| {
                let size = theme.typography.body.round();
                let mark = self.mark;
                ui.canvas(size, theme.typography.body * 1.4).paint(move |painter| {
                    let (w, h) = painter.size();
                    segal_cpui::paint_item_mark(painter, theme, mark, (((w - size) / 2.).round(), ((h - size) / 2.).round()), size, turn);
                });
                ui.column().w_fill().gap(2.0).children(|ui| {
                    let spoken = [Some(self.title.as_str()), Some(self.detail.as_str()), self.hint.as_deref(), usage]
                        .into_iter().flatten().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(" · ");
                    ui.flow().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                        ui.text(&self.title).text_size(theme.typography.body).font_weight(FontWeight::SEMIBOLD)
                            .aria_role(Role::Status).aria_label(&spoken);
                        if let Some(hint) = &self.hint {
                            ui.text(hint).text_size(theme.typography.description).text_color(p.secondary_text);
                        }
                    });
                    if !self.detail.is_empty() {
                        ui.text(&self.detail).w_fill().text_size(theme.typography.description)
                            .text_color(if warns { self.mark.color(theme) } else { p.secondary_text });
                    }
                    if let Some(usage) = usage {
                        ui.text(usage).w_fill().text_size(theme.typography.description).text_color(p.secondary_text);
                    }
                    if let Some((way, label)) = self.way.as_ref().and_then(|way| Some((way, super::idle::way_label(way)?)))
                        && segal_cpui::text_link(ui, theme, &label, None).clicked()
                    {
                        open = Some(way.clone());
                    }
                });
            });
        open
    }
}

/// The tile with the icon of a node's kind, in its color.
pub(super) fn kind_tile(ui: &mut Ui<'_>, theme: &SegalTheme, kind: &str, side: f32, scale: f32) {
    let (glyph, color) = super::catalog::kind_visual(kind, theme);
    let ground = segal_cpui::tint_over(color.alpha(0.16), theme.palette.surface_elevated);
    let zoom = scale * (side / 36.).min(1.);
    let side = (side * scale).round();
    ui.canvas(side, side).pointer_events_none().paint(move |p| {
        p.rounded(Rect::new(0., 0., side, side), theme.radii.control, ground);
        super::card_frame::draw_kind_icon_zoomed(p, glyph, (side / 2., side / 2.), zoom, color);
    });
}

/// The node of a panel and what is known of it.
pub(super) struct Inspected<'a> {
    pub project: &'a Project,
    pub meta: &'a NodeMeta,
    /// Where the panel stands.
    pub panel: Rect,
    pub is_editable_copy: bool,
    pub unlocked: bool,
    pub compact: bool,
    pub emergency_stopped: bool,
}

/// Renders the node detail inspector in the right or bottom detail drawer: the heading, the state
/// with the memory the node uses, its models, its settings by sections, and the commands on the
/// node. In a tall panel the state and the commands stay in place while the rest scrolls.
pub(super) fn show_inspector(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    of: &Inspected<'_>,
    focus_first: &mut bool,
    plugins: &mut super::plugin::Panel,
    settings: super::node_settings::CardSettings<'_>,
    models: &mut super::node_models::NodeModels,
) -> Option<InspectorAction> {
    let &Inspected { project, meta, panel, is_editable_copy, unlocked, compact, emergency_stopped } = of;
    let mut action = None;
    let rows = InspectorRowLayout::new(theme, compact);
    let node = project.graph.nodes.iter().find(|n| n.id == meta.id);
    let custom = node.is_some_and(|n| n.custom_name().is_some());
    let resolved = project.unresolved.is_empty();
    // Reserve the tile, the switch and the close button before placing a single-line heading.
    // Use the scrollable body for arbitrary names and narrow panels.
    let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
    let in_body = custom || (meta.title.chars().count() + 3) as f32 * theme.typography.subheading
        + 156. * scale > panel.w;
    let heading_name = if in_body {
        super::catalog::short_card_name(&meta.kind).unwrap_or_else(|| meta.kind_name.clone())
    } else {
        meta.title.clone()
    };
    let band = Band::of(meta, emergency_stopped);
    // What a node lacks comes before what it would use.
    let usage = if matches!(band.mark, ItemMark::Attention | ItemMark::Failed) && band.way != Some(InspectorAction::OpenResources) { None } else {
        let listening = node.is_some_and(|node| super::node_models::is_listening(node, &project.graph));
        models.usage(meta, listening, meta.card_state == NodeCardState::Running)
    };
    // A short panel scrolls everything under its heading.
    let tall = panel.h >= FIXED_PARTS_FROM * scale;

    ui.column()
        .fill()
        .p(theme.spacing.small)
        .gap(theme.spacing.small)
        .bg(theme.palette.surface_elevated)
        .children(segal_cpui::on_raised(theme, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(theme.spacing.small)
                .children(|ui| {
                    // Large text leaves the name no room beside it.
                    if panel.w >= 300. * scale {
                        kind_tile(ui, theme, &meta.kind, 36., scale);
                    }
                    ui.column().w_fill().gap(2.0).children(|ui| {
                        let heading = format!("{:02}  {}", meta.number, heading_name);
                        ui.text(&heading)
                            .text_size(theme.typography.subheading)
                            .font_weight(FontWeight::SEMIBOLD)
                            .w_fill();
                        let sub = kind_description(&meta.kind);
                        ui.text(&sub)
                            .text_size(theme.typography.description)
                            .text_color(theme.palette.secondary_text)
                            .w_fill();
                    });
                    let mut node_on = meta.enabled;
                    let toggle_resp = scaled_switch(
                        ui,
                        theme,
                        &mut node_on,
                        "",
                        SwitchOptions {
                            disabled: !unlocked || !resolved,
                            name: Some(&meta.title),
                            at_row_end: true,
                            ..SwitchOptions::default()
                        },
                    );
                    if toggle_resp.changed() && unlocked && resolved {
                        action = Some(InspectorAction::ToggleNodeEnabled {
                            id: meta.id.clone(),
                            on: node_on,
                        });
                    }
                    let label = ng::INSPECTOR_CLOSE.to_string();
                    let close = ui.button("").icon(IconName::Close).icon_only().small().ghost()
                        .aria_label(&label).tooltip(&label).response();
                    if std::mem::take(focus_first) {
                        ui.focus(&close);
                    }
                    if close.clicked() || (close.focused() && ui.take_key(Key::Escape)) {
                        action = Some(InspectorAction::Close);
                    }
                });

            let state = |ui: &mut Ui<'_>, action: &mut Option<InspectorAction>| {
                ui.column().w_fill().items_center().children(|ui| {
                    ui.column().w_fill().max_w(rows.max_width).children(|ui| {
                        if let Some(way) = band.show(ui, theme, usage.as_deref()) {
                            *action = Some(way);
                        }
                    });
                });
            };
            if tall {
                state(ui, &mut action);
            }
            ui.scroll().fill().children(|ui| {
                // Center content within readable max-width on wide/bottom drawers,
                // while shrinking smoothly on narrow & VR overlay widths.
                ui.column()
                    .w_fill()
                    .items_center()
                    .children(|ui| {
                        ui.column()
                            .w_fill()
                            .max_w(rows.max_width)
                            .gap(theme.spacing.small)
                            .children(|ui| {
                                // Enter opens this panel. Keep the full name in the scrollable
                                // body so a long plugin name cannot displace the close button.
                                if in_body && heading_name != meta.title {
                                    ui.text(&meta.title).w_fill().text_size(theme.typography.body);
                                }
                                if !tall {
                                    state(ui, &mut action);
                                }
                                if let Some(node) = node {
                                    guard_notice(ui, theme, &node.kind);
                                }
                                if !resolved {
                                    let kinds = project.unresolved.join(", ");
                                    status_readout(ui, theme, ReadoutTone::Warning, &tr!(ng::UNRESOLVED_NOTICE, kinds = kinds).to_string());
                                    return;
                                }
                                let can_edit = is_editable_copy && unlocked;

                                if meta.kind == "core.plugin" {
                                    plugins.show(ui, theme, &rows, project, meta, can_edit);
                                }
                                models.show(ui, theme, &rows, rows.stacks_in(panel.w), meta, &mut action);
                                if !is_editable_copy {
                                    ui.column().w_fill().bg(theme.palette.surface).rounded(theme.radii.control)
                                        .border(1.0, theme.palette.border).px(theme.spacing.small).py(theme.spacing.xsmall)
                                        .children(|ui| {
                                            let copy = rows.action_row(
                                                ui,
                                                "duplicate-to-edit",
                                                &ng::DUPLICATE_ROW_TITLE.to_string(),
                                                Some(&ng::EDIT_NEEDS_DUPLICATE.to_string()),
                                                &ng::DUPLICATE_PLAN.to_string(),
                                                None,
                                                true,
                                                !unlocked,
                                            );
                                            if copy.clicked() {
                                                action = Some(InspectorAction::DuplicateToEdit);
                                            }
                                        });
                                }

                                // The rows of the card that are the node's own: the card and this panel
                                // show one value of each.
                                let own = settings.state.of(meta, project, can_edit, settings.unlocked);
                                if let Some(way) = settings.state.show_in_panel(ui, theme, &rows, panel.w, meta, &own, settings.unlocked) {
                                    action = Some(way);
                                }
                                route_section(ui, &rows, project, meta, can_edit, &mut action);
                                file_section(ui, &rows, project, meta, can_edit, &mut action);
                                layout_section(ui, &rows, node, meta, can_edit, &mut action);
                                if !tall {
                                    commands(ui, theme, meta, unlocked, &mut action);
                                }
                            });
                    });
            });
            if tall && resolved {
                rows.divider(ui);
                commands(ui, theme, meta, unlocked, &mut action);
            }
        }));

    action
}

/// What a node that reaches others or reads the screen says for as long as its panel is open.
fn guard_notice(ui: &mut Ui<'_>, theme: &SegalTheme, kind: &str) {
    let (tone, words) = match kind {
        "core.chatbox" => (ReadoutTone::Info, ng::GUARD_CHATBOX_NOTICE),
        "core.output" => (ReadoutTone::Warning, ng::GUARD_OUTPUT_VIRTUAL_MIC_NOTICE),
        "core.ocr" => (ReadoutTone::Info, ng::GUARD_PRIVACY_NOTICE),
        kind if is_safety_guarded_kind(kind) => (ReadoutTone::Info, ng::GUARD_PRIVACY_NOTICE),
        _ => return,
    };
    status_readout(ui, theme, tone, &words.to_string());
}

/// Where the node sends, and the switches of its route.
fn route_section(ui: &mut Ui<'_>, rows: &InspectorRowLayout<'_>, project: &Project, meta: &NodeMeta, can_edit: bool, action: &mut Option<InspectorAction>) {
    rows.section(ui, &ng::SECTION_ROUTE.to_string(), |ui| {
        rows.info_row(ui, &ng::DESTINATION_LABEL.to_string(), &meta.destination);
        let Some(route_id) = meta.route_id else {
            return;
        };
        let route = project.routes.get(route_id);
        rows.divider(ui);
        let mut on = route.on;
        if rows.toggle_row(ui, "route-on", &ng::ROUTE_ENABLED.to_string(), None, &mut on, !can_edit).changed() && can_edit {
            *action = Some(InspectorAction::SetRouteOn { route: route_id, on });
        }
        if meta.kind == "core.translate" {
            rows.divider(ui);
            let mut translate = route.translate;
            let row = rows.toggle_row(ui, "route-translate", &ng::ROUTE_TRANSLATE.to_string(), None, &mut translate, !can_edit || !route.on);
            if row.changed() && can_edit && route.on {
                *action = Some(InspectorAction::SetRouteTranslate { route: route_id, translate });
            }
        }
    });
}

/// The files the node's input is written to.
fn file_section(ui: &mut Ui<'_>, rows: &InspectorRowLayout<'_>, project: &Project, meta: &NodeMeta, can_edit: bool, action: &mut Option<InspectorAction>) {
    let Some(source_index) = source_index_for_node(&meta.id) else {
        return;
    };
    let items = [
        ("file-txt", files::TXT, flow_text::FILE_TXT),
        ("file-srt", files::SRT, flow_text::FILE_SRT),
        ("file-tr", files::TRANSLATED, flow_text::FILE_TRANSLATION),
        ("file-wav", files::WAV, flow_text::FILE_WAV),
    ];
    // Only what the user says or types is read aloud, and so recorded.
    let items = if source_index < 2 { &items[..] } else { &items[..3] };
    rows.section(ui, &ng::SECTION_FILES.to_string(), |ui| {
        for (index, &(id, bit, label)) in items.iter().enumerate() {
            if index > 0 {
                rows.divider(ui);
            }
            let mut on = project.files[source_index] & bit != 0;
            if rows.toggle_row(ui, id, &label.to_string(), None, &mut on, !can_edit).changed() && can_edit {
                *action = Some(InspectorAction::SetFileBit { source_index, bit, on });
            }
        }
    });
}

/// The place of the card, and the ways to the settings that all workflows share.
fn layout_section(ui: &mut Ui<'_>, rows: &InspectorRowLayout<'_>, node: Option<&GraphNode>, meta: &NodeMeta, can_edit: bool, action: &mut Option<InspectorAction>) {
    let open = ng::OPEN_ACTION.to_string();
    rows.section(ui, &ng::SECTION_LAYOUT.to_string(), |ui| {
        if let Some(node) = node {
            // i18n-exempt: coordinate pair
            let coords = format!("X {} · Y {}", node.xy[0], node.xy[1]);
            let label = ng::POSITION_LABEL.to_string();
            if node.xy == default_xy(&node.id) {
                rows.info_row(ui, &label, &coords);
            } else {
                let reset = rows.action_row(ui, "reset-pos", &label, Some(&coords), &ng::RESET_POSITION.to_string(), None, false, !can_edit);
                if reset.clicked() && can_edit {
                    *action = Some(InspectorAction::ResetNodePosition(node.id.clone()));
                }
            }
            rows.divider(ui);
        }
        // The list of models has its own way to the catalog.
        if !super::node_models::has_list(&meta.kind) {
            let catalog = ng::sidebar::CATALOG.to_string();
            if rows.action_row(ui, "open-catalog", &catalog, None, &open, Some(&catalog), false, false).clicked() {
                *action = Some(InspectorAction::Catalog);
            }
        }
        if let Some(page) = meta.settings_page {
            if !super::node_models::has_list(&meta.kind) {
                rows.divider(ui);
            }
            let name = page.label().to_string();
            let spoken = tr!(ng::OPEN_IN_COMMON_SETTINGS, page = name.as_str()).to_string();
            let row = rows.action_row(ui, "open-common-page", &ng::COMMON_SETTINGS.to_string(), Some(&name), &open, Some(&spoken), false, false);
            if row.clicked() {
                *action = Some(InspectorAction::OpenCommonSettingsPage(page));
            }
        }
    });
}

/// The commands on the node: a copy (+36 px, starts off), a connection without a drag, and Delete.
fn commands(ui: &mut Ui<'_>, theme: &SegalTheme, meta: &NodeMeta, unlocked: bool, action: &mut Option<InspectorAction>) {
    ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
        let copy = ui.button(tr!(ng::stage2::INSPECTOR_DUPLICATE_NODE)).small().outline().disabled(!unlocked);
        if copy.clicked() && unlocked {
            *action = Some(InspectorAction::DuplicateNode(meta.id.clone()));
        }
        let connect = ng::stage2::KEYBOARD_WIRE_BUTTON.to_string();
        if ui.button("").icon(IconName::Link).icon_only().small().outline().disabled(!unlocked)
            .aria_label(&connect).tooltip(&connect).clicked() && unlocked {
            *action = Some(InspectorAction::Connect(meta.id.clone()));
        }
        ui.column().w_fill().children(|_| {});
        let delete = ui.with_theme(danger_theme(&ui.theme(), theme), |ui| {
            ui.button(tr!(ng::stage2::INSPECTOR_DELETE_NODE)).small().outline().disabled(!unlocked).response()
        });
        if delete.clicked() && unlocked {
            *action = Some(InspectorAction::DeleteNode(meta.id.clone()));
        }
    });
}

fn source_index_for_node(id: &str) -> Option<usize> {
    match id {
        "in.mic" | "asr.mic" | "tx.mic" => Some(0),
        "in.chat" | "tx.chat" => Some(1),
        "in.speaker" | "asr.speaker" | "tx.speaker" => Some(2),
        "in.ocr" | "tx.ocr" => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct InspectorToggleHarness {
        theme: SegalTheme,
        on: bool,
        disabled: bool,
        changes: usize,
    }

    impl App for InspectorToggleHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let layout = InspectorRowLayout::new(&self.theme, false);
            ui.column().fill().p(12.0).children(|ui| {
                layout.section(ui, "Section", |ui| {
                    if layout.toggle_row(ui, "route-on", "Route enabled", None, &mut self.on, self.disabled).changed() {
                        self.changes += 1;
                    }
                });
            });
        }
    }

    #[test]
    fn inspector_toggle_row_clicks_across_the_entire_row() {
        let font_set = segal_cpui::FontConfig::default().to_cpui_font_set();
        let theme = SegalTheme::lilac();
        let mut target = Offscreen::with_fonts(420.0, 140.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut app = InspectorToggleHarness { theme, on: false, disabled: false, changes: 0 };

        let click = |target: &mut Offscreen, ctx: &mut Context, app: &mut InspectorToggleHarness, x: f32, y: f32| {
            ctx.input.pointer = Some((x, y));
            ctx.input.pressed = true;
            ctx.input.down = true;
            ctx.input.released = false;
            let _ = ctx.frame(target, app);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            let _ = ctx.frame(target, app);
            ctx.input.released = false;
            let _ = ctx.frame(target, app);
        };

        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);
        let tree = ctx.accessibility();
        let label = tree.nodes.iter().find(|(_, n)| n.role() == Role::Label && n.value() == Some("Route enabled")).and_then(|(_, n)| n.bounds()).expect("label");
        let switch = tree.nodes.iter().find(|(_, n)| n.role() == Role::Switch).and_then(|(_, n)| n.bounds()).expect("switch");

        click(&mut target, &mut ctx, &mut app, ((label.x0 + label.x1) * 0.5) as f32, ((label.y0 + label.y1) * 0.5) as f32);
        assert!(app.on);
        assert_eq!(app.changes, 1);

        click(&mut target, &mut ctx, &mut app, (switch.x0 + 10.0) as f32, ((switch.y0 + switch.y1) * 0.5) as f32);
        assert!(!app.on);
        assert_eq!(app.changes, 2);

        app.disabled = true;
        let _ = ctx.frame(&mut target, &mut app);
        click(&mut target, &mut ctx, &mut app, ((label.x0 + label.x1) * 0.5) as f32, ((label.y0 + label.y1) * 0.5) as f32);
        assert!(!app.on);
        assert_eq!(app.changes, 2);
    }
}
