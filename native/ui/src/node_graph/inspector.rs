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

use astarot_core::controller::messages::plan::free_graph::{
    AUDIO_DELAY_KIND, CAPTION_DELAY_KIND, GraphNode, SCREEN_REGION_KIND, default_xy,
    is_safety_guarded_kind,
};
use astarot_core::controller::messages::plan::{Project, files};
use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{Font, FontWeight, IconName, Key, Rect, Response, Sizing, Ui};
use segal_cpui::node_card::PORT_IMAGE_COLOR;
use segal_cpui::{ItemMark, ReadoutTone, SegalTheme, SwitchOptions, danger_theme, scaled_switch, status_readout};

use crate::settings_frame::PageId;

use super::canvas::EdgeKey;
use super::card_frame::PortDirection;
use super::catalog::{NodeCardState, kind_description, multi_input_rule, port_display_label, shared_server_peers};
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
        self.section_with_header(ui, title, |_| {}, body);
    }

    /// Grouped section with an optional trailing header slot (e.g., `ⓘ` tooltip or source badge).
    /// High-density narrow-drawer (398px) variant explicitly allowed alongside `setting_group`
    /// (`8px` radius, `1px` border, row dividers, `Role::Heading` on section titles; Decision Set 694 D-2).
    pub fn section_with_header(
        &self,
        ui: &mut Ui<'_>,
        title: &str,
        header_trailing: impl FnOnce(&mut Ui<'_>),
        body: impl FnOnce(&mut Ui<'_>),
    ) {
        ui.column()
            .w_fill()
            .gap(self.theme.spacing.xsmall)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(self.theme.spacing.xsmall).children(|ui| {
                    ui.text(title)
                        .aria_role(Role::Heading)
                        .aria_label(title)
                        .text_size(self.theme.typography.description)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(self.theme.palette.secondary_text)
                        .w_fill();
                    header_trailing(ui);
                });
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

    /// Grouped section with an info tooltip mark placed immediately beside the section title.
    pub fn section_with_hint(
        &self,
        ui: &mut Ui<'_>,
        title: &str,
        hint: &str,
        body: impl FnOnce(&mut Ui<'_>),
    ) {
        ui.column()
            .w_fill()
            .gap(self.theme.spacing.xsmall)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(self.theme.spacing.xsmall).children(|ui| {
                    ui.text(title)
                        .aria_role(Role::Heading)
                        .aria_label(title)
                        .text_size(self.theme.typography.description)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(self.theme.palette.secondary_text);
                    crate::resources_page::info(ui, self.theme, title, hint);
                });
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
        self.control_row_with_hint(ui, label, None, None, subtitle, control);
    }

    /// The name of a row with an optional inline subtitle, optional `Custom` pill, and optional `ⓘ` hint.
    fn words_with_hint(&self, ui: &mut Ui<'_>, label: &str, badge: Option<&str>, hint: Option<&str>, subtitle: Option<&str>) {
        ui.column().w_fill().gap(2.0).children(|ui| {
            ui.flow().w_fill().items_center().gap(4.0).children(|ui| {
                ui.text(label)
                    .text_size(self.theme.typography.body)
                    .text_color(self.theme.palette.text);
                if let Some(pill) = badge {
                    ui.row()
                        .px(5.0)
                        .py(1.0)
                        .rounded(self.theme.radii.control)
                        .bg(segal_cpui::tint_over(self.theme.palette.primary.alpha(0.14), self.theme.palette.surface))
                        .children(|ui| {
                            ui.text(pill)
                                .text_size(self.theme.typography.description)
                                .text_color(self.theme.palette.primary);
                        });
                }
                if let Some(tip) = hint {
                    crate::resources_page::info(ui, self.theme, label, tip);
                }
            });
            if let Some(sub) = subtitle {
                ui.text(sub)
                    .w_fill()
                    .text_size(self.theme.typography.description)
                    .text_color(self.theme.palette.secondary_text);
            }
        });
    }

    pub fn control_row_with_hint(
        &self,
        ui: &mut Ui<'_>,
        label: &str,
        badge: Option<&str>,
        hint: Option<&str>,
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
                self.words_with_hint(ui, label, badge, hint, subtitle);
                control(ui);
            });
    }

    pub fn stacked_row_with_hint(
        &self,
        ui: &mut Ui<'_>,
        label: &str,
        badge: Option<&str>,
        hint: Option<&str>,
        subtitle: Option<&str>,
        control: impl FnOnce(&mut Ui<'_>),
    ) {
        ui.column().w_fill().py(self.theme.spacing.xsmall).gap(self.theme.spacing.xsmall).children(|ui| {
            self.words_with_hint(ui, label, badge, hint, subtitle);
            ui.row().w_fill().justify_end().children(control);
        });
    }

    pub fn clickable_control_row_with_hint<R>(
        &self,
        ui: &mut Ui<'_>,
        label: &str,
        badge: Option<&str>,
        hint: Option<&str>,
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
            self.words_with_hint(ui, label, badge, hint, subtitle);
            control(ui)
        });
        if clickable && row_resp.hovered() {
            ui.set_cursor(cpui::CursorIcon::Pointer);
        }
        (result, row_resp)
    }

    /// Whether a control of the full column leaves too little of a panel for the words beside it:
    /// the panel keeps its width while the text grows.
    pub fn stacks_in(&self, panel_width: f32) -> bool {
        panel_width - self.control_col_width - self.theme.spacing.small * 4.0 < self.theme.typography.body * 8.0
    }

    /// [`control_row`](Self::control_row) with the control under the words, at its right edge.
    pub fn stacked_row(&self, ui: &mut Ui<'_>, label: &str, subtitle: Option<&str>, control: impl FnOnce(&mut Ui<'_>)) {
        self.stacked_row_with_hint(ui, label, None, None, subtitle, control);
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
        self.clickable_control_row_with_hint(ui, label, None, None, subtitle, clickable, control)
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
    AvatarPhrase { slot: usize, text: String },
    ToggleNodeEnabled { id: String, on: bool },
    DuplicateNode(String),
    /// Starts to connect the node without a drag.
    Connect(String),
    /// Jumps focus/selection to an upstream connected node.
    SelectNode(String),
    /// Disconnects one incoming edge from a multi-input node.
    DisconnectEdge(EdgeKey),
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
    /// Applies a caption/audio delay pairing preset atomically in the active workflow.
    ApplyDelayPreset {
        caption_node_id: String,
        caption_delay_ms: u64,
        audio_delay_ms: u64,
        ensure_audio_delay_node: bool,
    },
    /// Updates `regionX`, `regionY`, `regionW`, and `regionH` atomically from the region picker UI.
    SetScreenRegionBounds {
        node_id: String,
        x: u64,
        y: u64,
        w: u64,
        h: u64,
    },
    /// Opens the explicit screen-capture consent dialog for a `core.screen_region` node.
    RequestScreenRegionConsent(String),
    /// Revokes capture consent and disables a `core.screen_region` node (ADR-039).
    RevokeScreenRegionConsent(String),
    /// Triggers one explicit single-shot screen-region capture (never continuous polling).
    TriggerScreenRegionOnce(String),
    OpenFocusedText(u64, String),
}

/// Built-in pairing preset combining `core.caption_delay` and `core.audio_delay`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DelaySyncPreset {
    pub id: &'static str,
    pub caption_delay_ms: u64,
    pub audio_delay_ms: u64,
    pub ensure_audio_delay_node: bool,
    pub title: astarot_i18n::Key,
    pub description: astarot_i18n::Key,
}

/// Common caption/audio delay compensation combinations offered in the `core.caption_delay` inspector.
pub const DELAY_SYNC_PRESETS: &[DelaySyncPreset] = &[
    DelaySyncPreset {
        id: "delay-preset-none",
        caption_delay_ms: 0,
        audio_delay_ms: 0,
        ensure_audio_delay_node: false,
        title: ng::settings::DELAY_PRESET_NONE_TITLE,
        description: ng::settings::DELAY_PRESET_NONE_DESC,
    },
    DelaySyncPreset {
        id: "delay-preset-tts",
        caption_delay_ms: 500,
        audio_delay_ms: 0,
        ensure_audio_delay_node: false,
        title: ng::settings::DELAY_PRESET_TTS_TITLE,
        description: ng::settings::DELAY_PRESET_TTS_DESC,
    },
    DelaySyncPreset {
        id: "delay-preset-translate",
        caption_delay_ms: 1200,
        audio_delay_ms: 0,
        ensure_audio_delay_node: false,
        title: ng::settings::DELAY_PRESET_TRANSLATE_TITLE,
        description: ng::settings::DELAY_PRESET_TRANSLATE_DESC,
    },
    DelaySyncPreset {
        id: "delay-preset-captions-first-light",
        caption_delay_ms: 0,
        audio_delay_ms: 300,
        ensure_audio_delay_node: true,
        title: ng::settings::DELAY_PRESET_CAPTIONS_FIRST_LIGHT_TITLE,
        description: ng::settings::DELAY_PRESET_CAPTIONS_FIRST_LIGHT_DESC,
    },
    DelaySyncPreset {
        id: "delay-preset-captions-first-stream",
        caption_delay_ms: 0,
        audio_delay_ms: 600,
        ensure_audio_delay_node: true,
        title: ng::settings::DELAY_PRESET_CAPTIONS_FIRST_STREAM_TITLE,
        description: ng::settings::DELAY_PRESET_CAPTIONS_FIRST_STREAM_DESC,
    },
];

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
    fn of(meta: &NodeMeta, emergency_stopped: bool, summary: impl Fn() -> String) -> Self {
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
            (None, None) => Self { hint: Some(hint.to_string()), ..plain(ItemMark::Off, title, summary()) },
        };
        match meta.card_state {
            NodeCardState::Running => match &meta.waiting {
                Some(reason) => plain(ItemMark::Attention, ng::STATE_RUNNING, reason.clone()),
                None => plain(ItemMark::Running, ng::STATE_RUNNING, meta.outlet.clone().unwrap_or_else(summary)),
            },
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
    fn show(&self, ui: &mut Ui<'_>, theme: &SegalTheme, usage: Option<&str>, ram: Option<&str>) -> Option<InspectorAction> {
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
                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-[2.0]">
                        {
                            let spoken = [Some(self.title.as_str()), Some(self.detail.as_str()), self.hint.as_deref(), usage]
                                .into_iter().flatten().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(" · ");
                            let status = |ui: &mut Ui<'_>| ui.flow().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                                ui.text(&self.title).text_size(theme.typography.body).font_weight(FontWeight::SEMIBOLD)
                                    .aria_role(Role::Status).aria_label(&spoken);
                                if let Some(hint) = &self.hint {
                                    ui.text(hint).text_size(theme.typography.description).text_color(p.secondary_text);
                                }
                            });
                            if let Some((ram, full)) = ram.zip(usage) {
                                segal_cpui::view!(ui, theme, {
                                    <row class="w-full items-center gap-xs">
                                        {
                                            ui.column().w_fill().children(status);
                                            let badge = ui.row().rounded_full().bg(p.surface).px(theme.spacing.small).py(2.0)
                                                .children_with_response(|ui| {
                                                    ui.text(ram).mono().text_size(theme.typography.description).text_color(p.secondary_text);
                                                }).1;
                                            segal_cpui::tooltip(ui, theme, &badge, full);
                                        }
                                    </row>
                                });
                            } else {
                                status(ui);
                            }
                            if !self.detail.is_empty() {
                                ui.text(&self.detail).w_fill().text_size(theme.typography.description)
                                    .text_color(if warns { self.mark.color(theme) } else { p.secondary_text });
                            }
                            if let Some(usage) = usage.filter(|_| ram.is_none()) {
                                ui.text(usage).w_fill().text_size(theme.typography.description).text_color(p.secondary_text);
                            }
                            if let Some((way, label)) = self.way.as_ref().and_then(|way| Some((way, super::idle::way_label(way)?)))
                                && segal_cpui::text_link(ui, theme, &label, None).clicked()
                            {
                                open = Some(way.clone());
                            }
                        }
                    </col>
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
    pub catalog: &'a [NodeMeta],
    pub meta: &'a NodeMeta,
    /// Where the panel stands.
    pub panel: Rect,
    pub is_editable_copy: bool,
    pub unlocked: bool,
    pub compact: bool,
    pub emergency_stopped: bool,
}

/// Keep the first explanation on screen until the user leaves the empty section.
/// A row laid out below the fold does not count as a view.
#[derive(Default)]
pub(super) struct WiringHint {
    pub(super) seen: bool,
    active_node: Option<String>,
    drawn: bool,
}

impl WiringHint {
    pub(super) fn begin_frame(&mut self) {
        if !std::mem::take(&mut self.drawn) {
            self.active_node = None;
        }
    }

    fn offer(&self, node: &str) -> bool {
        !self.seen || self.active_node.as_deref() == Some(node)
    }

    fn observe(&mut self, node: &str, row: Rect, area: Rect) {
        self.drawn = true;
        if !self.seen && row.h > 0. && row.y >= area.y && row.y + row.h <= area.y + area.h {
            self.seen = true;
            self.active_node = Some(node.to_owned());
        }
    }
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
    let &Inspected { project, catalog, meta, panel, is_editable_copy, unlocked, compact, emergency_stopped } = of;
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
    let translation = meta.kind == "core.translate";
    let band = Band::of(meta, emergency_stopped, || {
        let Some(node) = node.filter(|node| translation && super::catalog::translation_enabled(node, project)) else {
            return meta.summary.clone();
        };
        let tab = project.preset_of_node(node);
        let languages = project.languages_at(node, tab);
        let engine = project.engine_of(tab);
        let label = crate::language_settings::engine_label(engine);
        let name = if label == engine { label } else { format!("{label} / {engine}") };
        if languages.trim().is_empty() { name } else { format!("{languages} · {name}") }
    });
    // What a node lacks comes before what it would use.
    let usage = if matches!(band.mark, ItemMark::Attention | ItemMark::Failed) && band.way != Some(InspectorAction::OpenResources) {
        None
    } else if meta.kind == "core.rvc" && meta.card_state != NodeCardState::Running
        && settings.state.values.direct["rvc_model"].as_str().unwrap_or_default().trim().is_empty()
    {
        Some(ng::stage2::SUMMARY_MODEL_UNSET.to_string())
    } else {
        let listening = node.is_some_and(|node| super::node_models::is_listening(node, &project.graph));
        models.usage(meta, listening, meta.card_state == NodeCardState::Running)
    };
    let ram = usage.as_ref().filter(|_| translation && !rows.stacks_in(panel.w)).and_then(|_| models.translation_ram());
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
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full items-center gap-xs">
                            {
                                ui.text(&heading_name)
                                    .text_size(theme.typography.subheading)
                                    .font_weight(FontWeight::SEMIBOLD);
                                let sub = kind_description(&meta.kind);
                                crate::resources_page::info(ui, theme, &heading_name, &sub);
                            }
                        </row>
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
                    let (style, side) = crate::icon_square(ui, true);
                    let close = ui.with_theme(style, |ui| {
                        ui.button("").w(side).icon(IconName::Close).small().ghost()
                            .aria_label(&label).response()
                    });
                    segal_cpui::tooltip(ui, theme, &close, &label);
                    if std::mem::take(focus_first) {
                        ui.focus(&close);
                    }
                    if close.clicked() || (close.focused() && ui.take_key(Key::Escape)) {
                        action = Some(InspectorAction::Close);
                    }
                });

            let state = |ui: &mut Ui<'_>, action: &mut Option<InspectorAction>| {
                segal_cpui::view!(ui, theme, {
                    <col class="w-full items-center">
                        {
                            ui.column().w_fill().max_w(rows.max_width).children(|ui| {
                                if let Some(way) = band.show(ui, theme, usage.as_deref(), ram.as_deref()) {
                                    *action = Some(way);
                                }
                            });
                        }
                    </col>
                });
            };
            if tall {
                state(ui, &mut action);
            }
            let mut hint_row = None;
            let (_, area) = ui.scroll().fill().children_with_response(|ui| {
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
                                    segal_cpui::view!(ui, theme, {
                                        <text class="w-full text-body">{&meta.title}</text>
                                    });
                                }
                                if !tall {
                                    state(ui, &mut action);
                                }
                                if let Some(node) = node {
                                    guard_notice(ui, theme, &node.kind);
                                }
                                if !resolved {
                                    let kinds = project.unresolved.join(", ");
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Warning} message={&tr!(ng::UNRESOLVED_NOTICE, kinds = kinds).to_string()} />
                                    });
                                    return;
                                }
                                let can_edit = is_editable_copy && unlocked;

                                if meta.kind == "core.avatar_link" {
                                    rows.section(ui, &ng::stage2::AVATAR_PHRASES.to_string(), |ui| {
                                        for slot in 1..=32 {
                                            let label = tr!(ng::stage2::AVATAR_PHRASE, number = slot).to_string();
                                            let mut text = project.graph.avatar_phrases().get(slot - 1)
                                                .and_then(|v| v.as_str()).unwrap_or_default().to_owned();
                                            rows.stacked_row(ui, &label, None, |ui| {
                                                if ui.text_input(&mut text).small().w_fill().disabled(!can_edit)
                                                    .aria_label(&label).response().changed() {
                                                    action = Some(InspectorAction::AvatarPhrase { slot, text });
                                                }
                                            });
                                        }
                                    });
                                }
                                if meta.kind == "core.plugin" {
                                    plugins.show(ui, theme, &rows, panel.w, project, meta, can_edit, &mut action);
                                }
                                models.show(ui, theme, &rows, rows.stacks_in(panel.w), meta, &mut action);
                                if translation && !is_editable_copy {
                                    let p = theme.palette;
                                    ui.row().w_fill().items_center().px(theme.spacing.small).py(theme.spacing.xsmall).gap(theme.spacing.small).rounded(theme.radii.small)
                                        .bg(segal_cpui::tint_over(p.highlight_tint, p.surface)).children(|ui| {
                                            ui.text(ng::settings::TRANSLATION_DEFAULTS.to_string()).w_fill()
                                                .text_size(theme.typography.description).text_color(p.text);
                                            let hint = ng::EDIT_NEEDS_DUPLICATE.to_string();
                                            let copy = ui
                                                .button(ng::DUPLICATE_PLAN.to_string())
                                                .small()
                                                .outline()
                                                .disabled(!unlocked)
                                                .aria_description(&hint)
                                                .response();
                                            segal_cpui::tooltip(ui, theme, &copy, &hint);
                                            if copy.clicked() && unlocked {
                                                action = Some(InspectorAction::DuplicateToEdit);
                                            }
                                        });
                                } else if !is_editable_copy {
                                    let hint = ng::EDIT_NEEDS_DUPLICATE.to_string();
                                    let title = ng::DUPLICATE_ROW_TITLE.to_string();
                                    let copy = ui
                                        .button(&title)
                                        .small()
                                        .outline()
                                        .disabled(!unlocked)
                                        .aria_description(&hint)
                                        .response();
                                    segal_cpui::tooltip(ui, theme, &copy, &hint);
                                    if copy.clicked() && unlocked {
                                        action = Some(InspectorAction::DuplicateToEdit);
                                    }
                                }

                                // The rows of the card that are the node's own: the card and this panel
                                // show one value of each.
                                let own = settings.state.of(meta, project, can_edit, settings.unlocked);
                                if let Some(way) = settings.state.show_in_panel(ui, theme, &rows, panel.w, meta, &own, settings.unlocked) {
                                    action = Some(way);
                                }
                                if meta.kind == "core.trimasel_input" {
                                    settings.state.trimasel.show(ui, &rows, unlocked);
                                }
                                if meta.kind == "core.focused_text_input" {
                                    let available = meta.enabled && unlocked && !emergency_stopped;
                                    let open = rows.action_row(
                                        ui, "focused-open", &ng::stage2::KIND_FOCUSED_TEXT_INPUT.to_string(),
                                        Some(&ng::stage2::FOCUSED_APPLY.to_string()),
                                        &ng::stage2::FOCUSED_OPEN.to_string(), None, false, !available,
                                    );
                                    if open.clicked() && available {
                                        action = Some(InspectorAction::OpenFocusedText(project.id, meta.id.clone()));
                                    }
                                }
                                delay_pairing_section(ui, theme, &rows, project, node, meta, can_edit, &mut action);
                                screen_region_section(ui, theme, &rows, node, meta, can_edit, unlocked, settings.state, &mut action);
                                let peers = shared_server_peers(project, catalog, &meta.id);
                                let names = (!peers.is_empty()).then(|| peers.join(&flow_text::LIST_SEPARATOR.to_string()));
                                route_section(ui, &rows, project, meta, can_edit, &mut action, names.as_deref());
                                connected_inputs_section(ui, theme, &rows, project, catalog, meta, scale, can_edit, settings.state, &mut hint_row, &mut action);
                                file_section(ui, &rows, project, meta, can_edit, &mut action);
                                layout_section(ui, &rows, node, meta, can_edit, &mut action);
                                if !tall {
                                    commands(ui, theme, meta, unlocked, &mut settings.state.delete_armed, &mut action);
                                }
                            });
                    });
            });
            if let Some(row) = hint_row {
                settings.state.wiring_hint.observe(&meta.id, row, area.rect());
            }
            if tall && resolved {
                rows.divider(ui);
                commands(ui, theme, meta, unlocked, &mut settings.state.delete_armed, &mut action);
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
        SCREEN_REGION_KIND => (ReadoutTone::Info, ng::GUARD_SCREEN_REGION_NOTICE),
        kind if is_safety_guarded_kind(kind) => (ReadoutTone::Info, ng::GUARD_PRIVACY_NOTICE),
        _ => return,
    };
    if kind == "core.chatbox" {
        let notice = words.to_string();
        segal_cpui::view!(ui, theme, {
            <row class="w-full items-center flex-wrap gap-xs">
                {
                    for label in [ng::CONFIRM_FIXED, ng::FILTER_FIXED] {
                        segal_cpui::components::state_chip(ui, theme, &label.to_string(), ReadoutTone::Info);
                    }
                    crate::resources_page::info(ui, theme, &ng::CONFIRM_FIXED.to_string(), &notice);
                }
            </row>
        });
        return;
    }
    segal_cpui::view!(ui, theme, {
        <status_readout tone={tone} message={&words.to_string()} />
    });
}

/// Interactive region selector, quick bounds presets, and capture permission flow for `core.screen_region`.
#[allow(clippy::too_many_arguments)]
fn screen_region_section(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    rows: &InspectorRowLayout<'_>,
    node: Option<&GraphNode>,
    meta: &NodeMeta,
    can_edit: bool,
    unlocked: bool,
    state: &mut super::node_settings::NodeSettings,
    action: &mut Option<InspectorAction>,
) {
    if meta.kind != SCREEN_REGION_KIND {
        return;
    }
    let consented = node.is_some_and(GraphNode::consent_confirmed);
    let saved_bounds = node.map_or((0, 0, 1000, 1000), GraphNode::screen_region_permille);

    // 1. Interactive region picker + quick region presets.
    let region_title = ng::settings::REGION_PICKER_SECTION.to_string();
    let region_hint = ng::settings::REGION_PICKER_HINT.to_string();
    rows.section_with_hint(ui, &region_title, &region_hint, |ui| {

        let active_drag = state
            .region_drag
            .as_ref()
            .filter(|(id, _, _)| id == &meta.id)
            .map(|(_, a, b)| normalized_drag_to_permille(*a, *b));
        let (rx, ry, rw, rh) = active_drag.unwrap_or(saved_bounds);

        let aria = tr!(
            ng::settings::REGION_PICKER_ARIA,
            x = format!("{:.1}", rx as f64 / 10.0),
            y = format!("{:.1}", ry as f64 / 10.0),
            w = format!("{:.1}", rw as f64 / 10.0),
            h = format!("{:.1}", rh as f64 / 10.0)
        )
        .to_string();
        let palette = theme.palette;
        let radius = theme.radii.control;
        let badge_text = format!(
            "{:.0}%, {:.0}%  {:.0}×{:.0}%",
            rx as f64 / 10.0,
            ry as f64 / 10.0,
            rw as f64 / 10.0,
            rh as f64 / 10.0,
        );
        let picker_resp = ui.key(("ng-region-picker", meta.id.as_str()), |ui| {
            ui.canvas(Sizing::FILL, 180.0)
                .track_pointer()
                .aria_role(Role::Canvas)
                .aria_label(&aria)
                .rounded(radius)
                .paint(move |p| {
                    let (w, h) = p.size();
                    p.rounded(Rect::new(0.0, 0.0, w, h), radius, palette.canvas);
                    // Subtle 3x3 rule-of-thirds grid to help orient screen coordinates.
                    for i in 1..3 {
                        let gx = w * (i as f32 / 3.0);
                        let gy = h * (i as f32 / 3.0);
                        p.line((gx, 1.0), (gx, h - 1.0), 1.0, palette.border.alpha(0.45));
                        p.line((1.0, gy), (w - 1.0, gy), 1.0, palette.border.alpha(0.45));
                    }

                    let sx = (rx as f32 / 1000.0) * w;
                    let sy = (ry as f32 / 1000.0) * h;
                    let sw = ((rw as f32 / 1000.0) * w).max(4.0).min(w - sx);
                    let sh = ((rh as f32 / 1000.0) * h).max(4.0).min(h - sy);

                    // Dim outside the selected capture region so the active window area stands out.
                    let scrim = palette.canvas.alpha(0.62);
                    if sy > 0.0 {
                        p.rect(Rect::new(0.0, 0.0, w, sy), scrim);
                    }
                    if sy + sh < h {
                        p.rect(Rect::new(0.0, sy + sh, w, h - (sy + sh)), scrim);
                    }
                    if sx > 0.0 {
                        p.rect(Rect::new(0.0, sy, sx, sh), scrim);
                    }
                    if sx + sw < w {
                        p.rect(Rect::new(sx + sw, sy, w - (sx + sw), sh), scrim);
                    }

                    // Highlight selected rectangle with PORT_IMAGE_COLOR + corner handles.
                    p.rect(Rect::new(sx, sy, sw, sh), PORT_IMAGE_COLOR.alpha(0.18));
                    p.line((sx, sy), (sx + sw, sy), 2.0, PORT_IMAGE_COLOR);
                    p.line((sx, sy + sh), (sx + sw, sy + sh), 2.0, PORT_IMAGE_COLOR);
                    p.line((sx, sy), (sx, sy + sh), 2.0, PORT_IMAGE_COLOR);
                    p.line((sx + sw, sy), (sx + sw, sy + sh), 2.0, PORT_IMAGE_COLOR);

                    let handle = 6.0;
                    for (hx, hy) in [
                        (sx, sy),
                        (sx + sw - handle, sy),
                        (sx, sy + sh - handle),
                        (sx + sw - handle, sy + sh - handle),
                    ] {
                        p.rounded(Rect::new(hx, hy, handle, handle), 1.5, PORT_IMAGE_COLOR);
                    }

                    // Coordinate badge pinned inside bottom-right of canvas.
                    let font = Font::ui(theme.typography.description).weight(FontWeight::SEMIBOLD);
                    let tw = p.measure(font, &badge_text).ceil();
                    let bh = (theme.typography.description + 6.0).ceil();
                    let bx = (w - tw - 14.0).max(6.0);
                    let by = (h - bh - 4.0).max(4.0);
                    p.rounded(Rect::new(bx, by, tw + 10.0, bh), 4.0, palette.rail.alpha(0.88));
                    p.text(font, (bx + 5.0, by + 2.0), &badge_text, palette.text);
                })
        });

        let rect = picker_resp.rect();
        if can_edit && rect.w > 1.0 && rect.h > 1.0 {
            if let Some((px, py)) = ui.input().pointer {
                let norm = [
                    ((px - rect.x) / rect.w).clamp(0.0, 1.0),
                    ((py - rect.y) / rect.h).clamp(0.0, 1.0),
                ];
                if picker_resp.pressed() && rect.contains(px, py) {
                    state.region_drag = Some((meta.id.clone(), norm, norm));
                    ui.request_repaint();
                } else if let Some((drag_id, anchor, current)) = state.region_drag.as_mut()
                    && drag_id == &meta.id
                {
                    if ui.input().down {
                        *current = norm;
                        ui.request_repaint();
                    } else {
                        let (x, y, w, h) = normalized_drag_to_permille(*anchor, norm);
                        state.region_drag = None;
                        *action = Some(InspectorAction::SetScreenRegionBounds {
                            node_id: meta.id.clone(),
                            x,
                            y,
                            w,
                            h,
                        });
                    }
                }
            } else if ui.input().released
                && let Some((drag_id, anchor, current)) = state.region_drag.take()
                && drag_id == meta.id
            {
                let (x, y, w, h) = normalized_drag_to_permille(anchor, current);
                *action = Some(InspectorAction::SetScreenRegionBounds {
                    node_id: meta.id.clone(),
                    x,
                    y,
                    w,
                    h,
                });
            }
        }

        // Quick preset region buttons for one-click & keyboard-only selection.
        const REGION_PRESETS: [(&str, astarot_i18n::Key, (u64, u64, u64, u64)); 5] = [
            ("full", ng::settings::REGION_PRESET_FULL, (0, 0, 1000, 1000)),
            ("top", ng::settings::REGION_PRESET_TOP, (100, 50, 800, 300)),
            ("center", ng::settings::REGION_PRESET_CENTER, (200, 200, 600, 600)),
            ("bottom", ng::settings::REGION_PRESET_BOTTOM, (100, 650, 800, 300)),
            ("bottom-left", ng::settings::REGION_PRESET_BOTTOM_LEFT, (0, 550, 450, 450)),
        ];
        ui.flow().w_fill().py(theme.spacing.xsmall).gap(theme.spacing.xsmall).children(|ui| {
            for (id, label, (px, py, pw, ph)) in REGION_PRESETS {
                let selected = saved_bounds == (px, py, pw, ph);
                let btn = ui.key(("ng-region-preset", id), |ui| {
                    let mut b = ui.button(label.to_string()).small().disabled(!can_edit);
                    b = if selected { b.primary() } else { b.outline() };
                    b.response()
                });
                if btn.clicked() && can_edit {
                    *action = Some(InspectorAction::SetScreenRegionBounds {
                        node_id: meta.id.clone(),
                        x: px,
                        y: py,
                        w: pw,
                        h: ph,
                    });
                }
            }
        });
    });

    // 2. Permission status, OS capture guidance, revoke flow, and explicit single-shot trigger.
    rows.section(ui, &ng::settings::REGION_PERMISSION_SECTION.to_string(), |ui| {
        let (tone, msg) = if consented {
            (ReadoutTone::Active, ng::settings::REGION_PERMISSION_GRANTED)
        } else {
            (ReadoutTone::Warning, ng::settings::REGION_PERMISSION_REQUIRED)
        };
        segal_cpui::view!(ui, theme, {
            <col class="w-full py-xs">
                <status_readout tone={tone} message={&msg.to_string()} />
            </col>
        });

        rows.divider(ui);
        let status_val = if consented {
            ng::settings::REGION_PERMISSION_STATUS_GRANTED
        } else {
            ng::settings::REGION_PERMISSION_STATUS_PENDING
        };
        let perm_btn_label = if consented {
            ng::settings::REGION_PERMISSION_REVOKE_BTN
        } else {
            ng::settings::REGION_PERMISSION_GRANT_BTN
        };
        let perm_btn = rows.action_row(
            ui,
            "region-permission-action",
            &ng::settings::REGION_PERMISSION_STATUS_LABEL.to_string(),
            Some(&status_val.to_string()),
            &perm_btn_label.to_string(),
            None,
            !consented,
            !unlocked,
        );
        if perm_btn.clicked() && unlocked {
            *action = Some(if consented {
                InspectorAction::RevokeScreenRegionConsent(meta.id.clone())
            } else {
                InspectorAction::RequestScreenRegionConsent(meta.id.clone())
            });
        }

        rows.divider(ui);
        let can_capture = consented && meta.enabled && unlocked;
        let cap_btn = rows.action_row(
            ui,
            "region-capture-once",
            &ng::settings::REGION_CAPTURE_ONCE_LABEL.to_string(),
            Some(&ng::settings::REGION_CAPTURE_ONCE_DESC.to_string()),
            &ng::settings::REGION_CAPTURE_ONCE_BTN.to_string(),
            None,
            false,
            !can_capture,
        );
        if cap_btn.clicked() && can_capture {
            *action = Some(InspectorAction::TriggerScreenRegionOnce(meta.id.clone()));
        }

        rows.divider(ui);
        let os_note = screen_region_os_note();
        segal_cpui::view!(ui, theme, {
            <row class="w-full py-xs">
                {
                    ui.text(os_note.to_string())
                        .w_fill()
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.secondary_text);
                }
            </row>
        });
    });
}

fn screen_region_os_note() -> astarot_i18n::Key {
    #[cfg(windows)]
    {
        ng::settings::REGION_PERMISSION_OS_WINDOWS
    }
    #[cfg(target_os = "linux")]
    {
        if astarot_platform::hotkey_x11::this_hotkey_session()
            == astarot_platform::hotkey_x11::HotkeySession::WaylandPortal
        {
            ng::settings::REGION_PERMISSION_OS_WAYLAND
        } else {
            ng::settings::REGION_PERMISSION_OS_X11
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        ng::settings::REGION_PERMISSION_OS_X11
    }
}

/// Converts normalized canvas drag endpoints (`0.0..=1.0`) into valid permille `(x, y, w, h)` bounds.
pub(crate) fn normalized_drag_to_permille(a: [f32; 2], b: [f32; 2]) -> (u64, u64, u64, u64) {
    let x0 = (a[0].min(b[0]).clamp(0.0, 0.999) * 1000.0).round() as u64;
    let y0 = (a[1].min(b[1]).clamp(0.0, 0.999) * 1000.0).round() as u64;
    let x1 = (a[0].max(b[0]).clamp(0.0, 1.0) * 1000.0).round() as u64;
    let y1 = (a[1].max(b[1]).clamp(0.0, 1.0) * 1000.0).round() as u64;
    let x = x0.min(999);
    let y = y0.min(999);
    let w = x1.saturating_sub(x).clamp(20, 1000 - x);
    let h = y1.saturating_sub(y).clamp(20, 1000 - y);
    (x, y, w, h)
}

pub(super) struct DisconnectPress {
    plan: u64,
    node: String,
    at: std::time::Instant,
    rect: Rect,
}

impl DisconnectPress {
    fn blocks(&self, plan: u64, node: &str, now: std::time::Instant, (x, y): (f32, f32)) -> bool {
        self.plan == plan && self.node == node && self.rect.contains(x, y)
            && now.saturating_duration_since(self.at) < std::time::Duration::from_millis(400)
    }
}

/// Connected incoming wires for a node that accepts multiple inputs on at least one port.
/// Lists each upstream node with its icon, status mark, arbitration rule, and right-aligned
/// "Jump to input" and "Disconnect" buttons.
#[allow(clippy::too_many_arguments)]
fn connected_inputs_section(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    rows: &InspectorRowLayout<'_>,
    project: &Project,
    catalog: &[NodeMeta],
    meta: &NodeMeta,
    scale: f32,
    can_edit: bool,
    state: &mut super::node_settings::NodeSettings,
    hint_row: &mut Option<Rect>,
    action: &mut Option<InspectorAction>,
) {
    let (in_ports, _) = project
        .graph
        .nodes
        .iter()
        .find(|n| n.id == meta.id)
        .map_or_else(
            || astarot_core::controller::messages::plan::free_graph::ports_for_kind(&meta.kind),
            astarot_core::controller::messages::plan::free_graph::ports_for_node,
        );
    if !in_ports.iter().any(|p| p.allows_multiple_inputs()) {
        return;
    }
    let incoming: Vec<_> = project
        .graph
        .edges
        .iter()
        .filter(|e| e.to[0] == meta.id)
        .collect();
    let multi_port_node = in_ports.len() > 1;
    let jump_label = ng::multi_input::JUMP_TO_INPUT.to_string();
    let disconnect_label = ng::multi_input::DISCONNECT_INPUT.to_string();

    rows.section(ui, &ng::multi_input::SECTION_CONNECTED_INPUTS.to_string(), |ui| {
        if incoming.is_empty() {
            ui.text(ng::multi_input::NO_CONNECTED_INPUTS.to_string())
                .w_fill()
                .text_size(theme.typography.description)
                .text_color(theme.palette.description_text);
            if state.wiring_hint.offer(&meta.id) {
                // A plain text label has no tracked widget rectangle in CPUI.
                let (_, hint) = ui.column().w_fill().children_with_response(|ui| {
                    ui.text(ng::multi_input::FIRST_WIRE_HINT.to_string())
                        .w_fill()
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.description_text);
                });
                *hint_row = Some(hint.rect());
            }
            return;
        }
        let titles = super::search::distinct_titles(project, incoming.iter().map(|edge| edge.from[0].as_str()));
        let last_disconnect = &mut state.last_disconnect;
        for (index, edge) in incoming.iter().enumerate() {
            if index > 0 {
                rows.divider(ui);
            }
            let upstream_id = edge.from[0].as_str();
            let upstream_meta = catalog.iter().find(|m| m.id == upstream_id);
            let upstream_title = titles[upstream_id].as_str();
            let upstream_kind = upstream_meta.map_or("", |m| m.kind.as_str());
            let upstream_mark = upstream_meta.map_or(ItemMark::Off, |m| m.card_state.mark());
            let port_spec = in_ports.iter().find(|p| p.id == edge.to[1]);
            let port_suffix = if multi_port_node {
                port_spec.map(|p| port_display_label(&meta.kind, PortDirection::In, p.id, p.kind))
            } else {
                None
            };
            let edge_key = EdgeKey::from_edge(edge);
            let jump_aria = format!("{jump_label}: {upstream_title}");
            let disconnect_aria = format!("{disconnect_label}: {upstream_title}");

            ui.key(("ng-connected-input", upstream_id, edge.from[1].as_str(), edge.to[1].as_str()), |ui| {
                ui.row()
                    .w_fill()
                    .min_h(rows.row_min_height)
                    .py(theme.spacing.xsmall)
                    .gap(theme.spacing.small)
                    .items_center()
                    .children(|ui| {
                        if !upstream_kind.is_empty() {
                            kind_tile(ui, theme, upstream_kind, 24.0, scale);
                        }
                        let mark_color = upstream_mark.color(theme);
                        let mark_side = (12.0 * scale).round();
                        ui.canvas(mark_side, mark_side).pointer_events_none().paint(move |p| {
                            segal_cpui::paint_mark_in(p, upstream_mark, mark_color, (0.0, 0.0), mark_side, 0.0);
                        });
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full gap-[2.0]">
                                {
                                    let upstream_resp = ui.text(upstream_title)
                                        .w_fill()
                                        .text_size(theme.typography.body)
                                        .line_clamp(2)
                                        .response();
                                    segal_cpui::tooltip(ui, theme, &upstream_resp, upstream_title);
                                    if let Some(port_name) = &port_suffix {
                                        ui.text(port_name)
                                            .w_fill()
                                            .text_size(theme.typography.description)
                                            .text_color(theme.palette.secondary_text)
                                            .truncate();
                                    }
                                }
                            </col>
                            <row class="gap-xs items-center">
                                {
                                    let jump = ui
                                        .button(&jump_label)
                                        .small()
                                        .ghost()
                                        .aria_label(&jump_aria)
                                        .response();
                                    if jump.clicked() {
                                        *action = Some(InspectorAction::SelectNode(upstream_id.to_owned()));
                                    }
                                    let disc = ui
                                        .button(&disconnect_label)
                                        .small()
                                        .ghost()
                                        .disabled(!can_edit)
                                        .aria_label(&disconnect_aria)
                                        .response();
                                    if disc.clicked() && can_edit {
                                        let now = ui.input().time.unwrap_or_else(std::time::Instant::now);
                                        let pointer = ui.input().pointer.filter(|&(x, y)| disc.rect().contains(x, y));
                                        if let Some(point) = pointer {
                                            if last_disconnect.as_ref().is_some_and(|press| press.blocks(project.id, &meta.id, now, point)) {
                                                return;
                                            }
                                            *last_disconnect = Some(DisconnectPress {
                                                plan: project.id, node: meta.id.clone(), at: now, rect: disc.rect(),
                                            });
                                        }
                                        *action = Some(InspectorAction::DisconnectEdge(edge_key.clone()));
                                    }
                                }
                            </row>
                        });
                    });
            });
        }

        if let Some(rule) = multi_input_rule(&meta.kind) {
            rows.divider(ui);
            ui.text(rule.to_string())
                .w_fill()
                .text_size(theme.typography.description)
                .text_color(theme.palette.secondary_text);
        }
        if incoming.len() >= 2 {
            let mut summary = tr!(ng::multi_input::SETTINGS_APPLY_ALL, count = incoming.len()).to_string();
            if meta.kind == "core.translate" {
                summary = format!("{summary}\n{}", ng::multi_input::TRANSLATE_ADD_NODE_HINT);
            }
            ui.text(&summary)
                .w_fill()
                .text_size(theme.typography.description)
                .text_color(theme.palette.description_text);
        }
    });
}

/// Guidance and combination presets pairing `core.caption_delay` with `core.audio_delay`.
#[allow(clippy::too_many_arguments)]
fn delay_pairing_section(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    rows: &InspectorRowLayout<'_>,
    project: &Project,
    node: Option<&GraphNode>,
    meta: &NodeMeta,
    can_edit: bool,
    action: &mut Option<InspectorAction>,
) {
    if meta.kind == AUDIO_DELAY_KIND {
        let paired_caption = project.graph.nodes.iter().find(|n| n.kind == CAPTION_DELAY_KIND);
        let section_title = ng::settings::DELAY_PAIRING_SECTION.to_string();
        let guide = ng::settings::DELAY_PAIRING_AUDIO_GUIDE.to_string();
        rows.section_with_hint(ui, &section_title, &guide, |ui| {
            if let Some(cap) = paired_caption {
                let caption_secs = format!("{:.1}", cap.caption_delay_ms() as f64 / 1000.0);
                let audio_ms = node.map_or(0, GraphNode::audio_delay_ms);
                let summary = tr!(
                    ng::settings::DELAY_PAIRING_WITH_AUDIO,
                    caption = caption_secs.as_str(),
                    audio = audio_ms
                )
                .to_string();
                let btn = rows.action_row(
                    ui,
                    "delay-jump-caption",
                    &ng::settings::DELAY_PAIRING_CURRENT.to_string(),
                    Some(&summary),
                    &ng::settings::DELAY_PAIRING_JUMP_CAPTION.to_string(),
                    None,
                    false,
                    false,
                );
                if btn.clicked() {
                    *action = Some(InspectorAction::SelectNode(cap.id.clone()));
                }
            }
        });
        return;
    }

    if meta.kind != CAPTION_DELAY_KIND {
        return;
    }

    let current_caption_ms = node.map_or(0, GraphNode::caption_delay_ms);
    let paired_audio = project.graph.nodes.iter().find(|n| n.kind == AUDIO_DELAY_KIND);
    let current_audio_ms = paired_audio.map(GraphNode::audio_delay_ms);

    let section_title = ng::settings::DELAY_PAIRING_SECTION.to_string();
    let guide = ng::settings::DELAY_PAIRING_GUIDE.to_string();
    rows.section_with_hint(ui, &section_title, &guide, |ui| {
        let caption_secs = format!("{:.1}", current_caption_ms as f64 / 1000.0);
        if let Some(audio_node) = paired_audio {
            let summary = tr!(
                ng::settings::DELAY_PAIRING_WITH_AUDIO,
                caption = caption_secs.as_str(),
                audio = audio_node.audio_delay_ms()
            )
            .to_string();
            let jump = rows.action_row(
                ui,
                "delay-jump-audio",
                &ng::settings::DELAY_PAIRING_CURRENT.to_string(),
                Some(&summary),
                &ng::settings::DELAY_PAIRING_JUMP_AUDIO.to_string(),
                None,
                false,
                false,
            );
            if jump.clicked() {
                *action = Some(InspectorAction::SelectNode(audio_node.id.clone()));
            }
        } else {
            let summary = tr!(ng::settings::DELAY_PAIRING_NO_AUDIO, caption = caption_secs.as_str()).to_string();
            rows.info_row(ui, &ng::settings::DELAY_PAIRING_CURRENT.to_string(), &summary);
        }

        let apply_label = ng::settings::DELAY_PRESET_APPLY.to_string();
        let active_label = ng::settings::DELAY_PRESET_ACTIVE.to_string();
        for preset in DELAY_SYNC_PRESETS {
            rows.divider(ui);
            let title = preset.title.to_string();
            let desc = preset.description.to_string();
            let matches_audio = if preset.audio_delay_ms == 0 {
                current_audio_ms.unwrap_or(0) == 0
            } else {
                current_audio_ms == Some(preset.audio_delay_ms)
            };
            let is_active = current_caption_ms == preset.caption_delay_ms && matches_audio;
            let button_text = if is_active { &active_label } else { &apply_label };
            let aria = format!("{title}: {button_text}");
            let resp = rows.action_row(
                ui,
                preset.id,
                &title,
                Some(&desc),
                button_text,
                Some(&aria),
                false,
                !can_edit || is_active,
            );
            if resp.clicked() && can_edit && !is_active {
                *action = Some(InspectorAction::ApplyDelayPreset {
                    caption_node_id: meta.id.clone(),
                    caption_delay_ms: preset.caption_delay_ms,
                    audio_delay_ms: preset.audio_delay_ms,
                    ensure_audio_delay_node: preset.ensure_audio_delay_node,
                });
            }
        }

        rows.divider(ui);
        segal_cpui::view!(ui, theme, {
            <row class="w-full py-xs">
                {
                    ui.text(ng::settings::DELAY_PAIRING_NOTE_UNWIRED.to_string())
                        .w_fill()
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.secondary_text);
                }
            </row>
        });
    });
}

/// Where the node sends, and the switches of its route.
fn route_section(ui: &mut Ui<'_>, rows: &InspectorRowLayout<'_>, project: &Project, meta: &NodeMeta, can_edit: bool, action: &mut Option<InspectorAction>, peers: Option<&str>) {
    let shared = peers.map(|names| tr!(ng::multi_input::SHARED_SERVER_WITH, names = names).to_string());
    rows.section(ui, &ng::SECTION_ROUTE.to_string(), |ui| {
        rows.info_row(ui, &ng::DESTINATION_LABEL.to_string(), &meta.destination);
        if meta.kind == "core.translate" && let Some((names, full)) = peers.zip(shared.as_deref()) {
            rows.divider(ui);
            let theme = rows.theme;
            let label = ng::multi_input::SHARED_SERVER_LABEL.to_string();
            let summary = tr!(ng::multi_input::SERVER_PEERS, names = names).to_string();
            ui.row().w_fill().min_h(rows.row_min_height).items_center().gap(theme.spacing.small).flex_wrap().children(|ui| {
                ui.text(label).text_size(theme.typography.body);
                ui.column().w_fill().children(|_| {});
                let badge = ui.row().rounded(theme.radii.control).bg(theme.palette.surface_elevated)
                    .px(theme.spacing.small).py(2.0).children_with_response(|ui| {
                        ui.text(summary).aria_label(full).text_size(theme.typography.description).text_color(theme.palette.success);
                    }).1;
                segal_cpui::tooltip(ui, theme, &badge, full);
            });
        }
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
    if meta.kind != "core.translate" && let Some(words) = shared {
        status_readout(ui, rows.theme, ReadoutTone::Info, &words);
    }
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
        if let Some(node) = node.filter(|node| node.xy != default_xy(&node.id)) {
            let label = ng::POSITION_LABEL.to_string();
            let reset = rows.action_row(ui, "reset-pos", &label, None, &ng::RESET_POSITION.to_string(), None, false, !can_edit);
            if reset.clicked() && can_edit {
                *action = Some(InspectorAction::ResetNodePosition(node.id.clone()));
            }
            rows.divider(ui);
        }
        // The list of models has its own way to the catalog.
        if meta.kind != "core.chatbox" && !super::node_models::has_list(&meta.kind) {
            let catalog = ng::sidebar::CATALOG.to_string();
            let mut clicked = false;
            rows.control_row(ui, &catalog, None, |ui| {
                clicked = ui.key("open-catalog", |ui| {
                    crate::setting_rows::text_link_labeled(ui, rows.theme, &open, &catalog, None).clicked()
                });
            });
            if clicked {
                *action = Some(InspectorAction::Catalog);
            }
        }
        if let Some(page) = meta.settings_page {
            if meta.kind != "core.chatbox" && !super::node_models::has_list(&meta.kind) {
                rows.divider(ui);
            }
            let name = page.label().to_string();
            let spoken = tr!(ng::OPEN_IN_COMMON_SETTINGS, page = name.as_str()).to_string();
            let mut clicked = false;
            rows.control_row(ui, &ng::COMMON_SETTINGS.to_string(), Some(&name), |ui| {
                clicked = ui.key("open-common-page", |ui| {
                    crate::setting_rows::text_link_labeled(ui, rows.theme, &open, &spoken, None).clicked()
                });
            });
            if clicked {
                *action = Some(InspectorAction::OpenCommonSettingsPage(page));
            }
        }
    });
}

/// Footer icon-only commands on the node: Duplicate, Connect, and 2-step 5s inline Delete (Decision 692 #1).
fn commands(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    meta: &NodeMeta,
    unlocked: bool,
    delete_armed: &mut Option<(String, std::time::Instant)>,
    action: &mut Option<InspectorAction>,
) {
    let now = ui.input().time.unwrap_or_else(std::time::Instant::now);
    let armed = delete_armed.as_ref().and_then(|(id, since)| {
        if id == &meta.id && unlocked {
            crate::settings::stop_question::armed_progress(now, *since, theme.motion.reduced)
        } else {
            None
        }
    });
    if armed.is_none() && delete_armed.as_ref().is_some_and(|(id, _)| id == &meta.id || !unlocked) {
        *delete_armed = None;
    }
    if armed.is_some() && ui.input().preedit.is_empty() && ui.take_key(Key::Escape) {
        *delete_armed = None;
        ui.request_repaint();
    }
    if let Some(progress) = armed {
        ui.request_repaint_after(progress.next_repaint);
    }

    segal_cpui::view!(ui, theme, {
        <row class="w-full gap-sm items-center">
            {
                let duplicate = ng::stage2::INSPECTOR_DUPLICATE_NODE.to_string();
                let (icon_style, icon_side) = crate::icon_square(ui, true);
                let copy = ui.with_theme(icon_style, |ui| {
                    ui.button("").w(icon_side).icon(IconName::Copy).small().outline().disabled(!unlocked)
                        .aria_label(&duplicate).response()
                });
                segal_cpui::tooltip(ui, theme, &copy, &duplicate);
                if copy.clicked() && unlocked {
                    *delete_armed = None;
                    *action = Some(InspectorAction::DuplicateNode(meta.id.clone()));
                }
                let connect = ng::stage2::KEYBOARD_WIRE_BUTTON.to_string();
                let wire = ui.with_theme(icon_style, |ui| {
                    ui.button("").w(icon_side).icon(IconName::Link).small().outline().disabled(!unlocked)
                        .aria_label(&connect).response()
                });
                segal_cpui::tooltip(ui, theme, &wire, &connect);
                if wire.clicked() && unlocked {
                    *delete_armed = None;
                    *action = Some(InspectorAction::Connect(meta.id.clone()));
                }
                ui.column().w_fill().children(|_| {});
                let delete_label = ng::stage2::INSPECTOR_DELETE_NODE.to_string();
                if let Some(progress) = armed {
                    let hint = ng::stage2::INSPECTOR_DELETE_CONFIRM_HINT.to_string();
                    let confirm = crate::confirm::armed_button(ui, theme, &delete_label, Some(&hint), progress.remaining, true);
                    if confirm.clicked() && unlocked && progress.confirmable {
                        *delete_armed = None;
                        *action = Some(InspectorAction::DeleteNode(meta.id.clone()));
                    }
                } else {
                    let mut danger = danger_theme(&ui.theme(), theme);
                    let side = danger.control_height_sm;
                    danger.spacing = 0.0;
                    let delete = ui.with_theme(danger, |ui| {
                        ui.button("")
                            .w(side)
                            .icon(IconName::Trash)
                            .small()
                            .outline()
                            .disabled(!unlocked)
                            .aria_label(&delete_label)
                            .response()
                    });
                    segal_cpui::tooltip(ui, theme, &delete, &delete_label);
                    if delete.clicked() && unlocked {
                        *delete_armed = Some((meta.id.clone(), now));
                        ui.request_repaint();
                    }
                }
            }
        </row>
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

    #[test]
    fn wiring_help_waits_for_a_readable_row_and_stays_until_the_section_closes() {
        let mut hint = WiringHint::default();
        let area = Rect::new(0., 100., 300., 180.);
        assert!(hint.offer("tx.send"));
        for y in [60., 265., 400.] {
            hint.observe("tx.send", Rect::new(0., y, 280., 30.), area);
            hint.begin_frame();
            assert!(!hint.seen);
        }
        hint.observe("tx.send", Rect::new(0., 220., 280., 30.), area);
        hint.begin_frame();
        assert!(hint.seen);
        assert!(hint.offer("tx.send"));
        assert!(!hint.offer("tx.receive"));
        hint.begin_frame();
        assert!(!hint.offer("tx.send"));
    }

    #[test]
    fn a_repeat_press_only_blocks_the_same_node_in_the_same_workflow() {
        let at = std::time::Instant::now();
        let press = DisconnectPress { plan: 1, node: "tx.send".into(), at, rect: Rect::new(10., 20., 60., 30.) };
        let now = at + std::time::Duration::from_millis(180);
        let point = (40., 35.);
        assert!(press.blocks(1, "tx.send", now, point));
        assert!(!press.blocks(1, "tx.receive", now, point));
        assert!(!press.blocks(2, "tx.send", now, point));
    }

    #[test]
    fn shared_server_peers_and_connected_inputs_section_work_without_translate_switch() {
        use astarot_core::config::secrets::MemoryStore;
        use astarot_core::config::{Config, Environment, Platform as CorePlatform};

        let _lang = astarot_i18n::testing::use_language("ja");
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = Config::open_with(env, MemoryStore::new());
        let mut project = Project::from_config(&config).duplicate("editable".into());
        let catalog = super::super::search::build_node_catalog(&project);

        // Shared server peers: ASR mic & speaker share when asr_listening_apart == false; translate nodes share.
        assert!(!project.config_summary.asr_listening_apart);
        assert_eq!(shared_server_peers(&project, &catalog, "asr.mic").len(), 1);
        assert_eq!(shared_server_peers(&project, &catalog, "tx.send").len(), 1);
        project.config_summary.asr_listening_apart = true;
        assert!(shared_server_peers(&project, &catalog, "asr.mic").is_empty());
        project.config_summary.asr_listening_apart = false;

        // Render inspector for shared translate node `tx.send`:
        // - Lists both connected inputs (asr.mic and in.chat) with Jump & Disconnect buttons
        // - Shows shared-server notice and shared-settings note
        // - Does NOT render any per-node translation switch (decision set 547).
        struct DrawerHarness {
            height: f32,
            theme: SegalTheme,
            project: Project,
            catalog: Vec<NodeMeta>,
            plugins: super::super::plugin::Panel,
            settings: super::super::node_settings::NodeSettings,
            models: super::super::node_models::NodeModels,
            action: Option<InspectorAction>,
        }
        impl App for DrawerHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let meta = self.catalog.iter().find(|m| m.id == "tx.send").unwrap();
                let mut focus_first = false;
                let act = show_inspector(
                    ui,
                    &self.theme,
                    &Inspected {
                        project: &self.project,
                        catalog: &self.catalog,
                        meta,
                        panel: Rect::new(0.0, 0.0, 420.0, self.height),
                        is_editable_copy: true,
                        unlocked: true,
                        compact: false,
                        emergency_stopped: false,
                    },
                    &mut focus_first,
                    &mut self.plugins,
                    super::super::node_settings::CardSettings {
                        state: &mut self.settings,
                        can_edit: true,
                        unlocked: true,
                    },
                    &mut self.models,
                );
                if act.is_some() {
                    self.action = act;
                }
            }
        }

        let font_set = segal_cpui::FontConfig::default().to_cpui_font_set();
        let theme = SegalTheme::lilac();
        let mut target = Offscreen::with_fonts(420.0, 760.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut app = DrawerHarness {
            height: 760.,
            theme,
            project,
            catalog,
            plugins: Default::default(),
            settings: Default::default(),
            models: Default::default(),
            action: None,
        };
        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);

        let tree = ctx.accessibility();
        let texts: Vec<String> = tree
            .nodes
            .iter()
            .filter_map(|(_, n)| n.value().or(n.label()).map(str::to_owned))
            .collect();
        assert!(texts.iter().any(|t| t == "接続中の入力"), "missing connected inputs section: {texts:?}");
        assert!(texts.iter().any(|t| t == "受信用の翻訳と共有・追加メモリなし"), "missing shared server badge: {texts:?}");
        assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some("受信用の翻訳とサーバーを共有（追加メモリなし）")));
        assert!(texts.iter().any(|t| t == "安全ルール固定"));
        assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some("追加の指示")
            && n.description().is_some_and(|hint| hint.contains("安全ルールは固定で外せません"))));
        assert!(texts.iter().any(|t| t.contains("接続中の2件の入力すべて")), "missing shared settings note: {texts:?}");
        // Decision set 547: no route-translate switch on tx.send!
        let route_translate = ng::ROUTE_TRANSLATE.to_string();
        assert!(!texts.iter().any(|t| t == &route_translate), "tx.send must not show a translate switch");

        let jump_buttons: Vec<_> = tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("上流へ移動:")))
            .collect();
        let disconnect_buttons: Vec<_> = tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("切断:")))
            .collect();
        assert_eq!(jump_buttons.len(), 2, "expected 2 jump buttons for tx.send");
        assert_eq!(disconnect_buttons.len(), 2, "expected 2 disconnect buttons for tx.send");

        // Clicking Disconnect emits InspectorAction::DisconnectEdge for that exact upstream wire.
        let bounds = disconnect_buttons[0].1.bounds().expect("bounds");
        let (x, y) = (((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
        let start = std::time::Instant::now();
        let mut click = |app: &mut DrawerHarness, millis| {
            ctx.input.time = Some(start + std::time::Duration::from_millis(millis));
            ctx.input.pointer = Some((x, y));
            ctx.input.pressed = true;
            ctx.input.down = true;
            let _ = ctx.frame(&mut target, app);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            let _ = ctx.frame(&mut target, app);
            ctx.input.released = false;
            let _ = ctx.frame(&mut target, app);
            app.action.take()
        };
        let Some(InspectorAction::DisconnectEdge(first)) = click(&mut app, 0) else {
            panic!("expected a disconnect");
        };
        assert_eq!(first.to_node, "tx.send");
        app.project.graph.edges.retain(|e| EdgeKey::from_edge(e) != first);
        // The second input has moved into the first row. A double click must not remove it.
        assert!(click(&mut app, 180).is_none());
        assert!(matches!(click(&mut app, 450), Some(InspectorAction::DisconnectEdge(k)) if k != first && k.to_node == "tx.send"));

        app.project.graph.edges.retain(|edge| edge.to[0] != "tx.send");
        app.height = 1400.;
        let mut target = Offscreen::with_fonts(420., app.height, 1., &font_set).expect("tall drawer");
        let mut empty = |app: &mut DrawerHarness| {
            app.settings.begin();
            let _ = ctx.frame(&mut target, app);
            let tree = ctx.accessibility();
            let has = |text: &str| tree.nodes.iter().any(|(_, n)| n.value().or(n.label()) == Some(text));
            assert!(has("入力はまだつながっていません。"));
            has("出力からカード左の入力端子へ線を引きます")
        };
        assert!(empty(&mut app));
        assert!(empty(&mut app));
        assert!(app.settings.wiring_hint.seen, "the visible hint must be recorded");
        app.settings = Default::default();
        app.settings.wiring_hint.seen = true;
        assert!(!empty(&mut app));
    }

    #[test]
    fn caption_delay_inspector_shows_pairing_guidance_and_emits_preset_action() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let dir = tempfile::tempdir().unwrap();
        let env = astarot_core::config::Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: astarot_core::config::Platform::Linux,
            compute_devices: vec![astarot_core::config::Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = astarot_core::config::Config::open_with(env, astarot_core::config::secrets::MemoryStore::new());
        let mut project = Project::from_config(&config);
        let cap_id = project.graph.add_node(CAPTION_DELAY_KIND, [320, 200]).unwrap();
        let catalog = super::super::search::build_node_catalog(&project);

        struct DelayHarness {
            theme: SegalTheme,
            project: Project,
            catalog: Vec<NodeMeta>,
            node_id: String,
            plugins: super::super::plugin::Panel,
            settings: super::super::node_settings::NodeSettings,
            models: super::super::node_models::NodeModels,
            action: Option<InspectorAction>,
        }
        impl App for DelayHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let meta = self.catalog.iter().find(|m| m.id == self.node_id).unwrap();
                let mut focus_first = false;
                let act = show_inspector(
                    ui,
                    &self.theme,
                    &Inspected {
                        project: &self.project,
                        catalog: &self.catalog,
                        meta,
                        panel: Rect::new(0.0, 0.0, 420.0, 1200.0),
                        is_editable_copy: true,
                        unlocked: true,
                        compact: false,
                        emergency_stopped: false,
                    },
                    &mut focus_first,
                    &mut self.plugins,
                    super::super::node_settings::CardSettings {
                        state: &mut self.settings,
                        can_edit: true,
                        unlocked: true,
                    },
                    &mut self.models,
                );
                if act.is_some() {
                    self.action = act;
                }
            }
        }

        let font_set = segal_cpui::FontConfig::default().to_cpui_font_set();
        let theme = SegalTheme::lilac();
        let mut target = Offscreen::with_fonts(420.0, 1200.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut app = DelayHarness {
            theme,
            project,
            catalog,
            node_id: cap_id.clone(),
            plugins: Default::default(),
            settings: Default::default(),
            models: Default::default(),
            action: None,
        };
        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);

        let tree = ctx.accessibility();
        let texts: Vec<String> = tree
            .nodes
            .iter()
            .filter_map(|(_, n)| n.value().or(n.label()).map(str::to_owned))
            .collect();
        let descriptions: Vec<String> = tree
            .nodes
            .iter()
            .filter_map(|(_, n)| n.description().map(str::to_owned))
            .collect();
        assert!(texts.iter().any(|t| t == &ng::settings::DELAY_PAIRING_SECTION.to_string()), "missing pairing section: {texts:?}");
        assert!(
            descriptions.iter().any(|d| d == &ng::settings::DELAY_PAIRING_GUIDE.to_string()),
            "pairing guide should live in the section info tooltip: {descriptions:?}"
        );

        let target_label = format!(
            "{}: {}",
            ng::settings::DELAY_PRESET_CAPTIONS_FIRST_LIGHT_TITLE,
            ng::settings::DELAY_PRESET_APPLY
        );
        let btn = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(target_label.as_str()))
            .expect("captions-first preset apply button");
        let bounds = btn.1.bounds().expect("button bounds");
        let (x, y) = (((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
        ctx.input.pointer = Some((x, y));
        ctx.input.pressed = true;
        ctx.input.down = true;
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.released = false;
        let _ = ctx.frame(&mut target, &mut app);

        assert_eq!(
            app.action,
            Some(InspectorAction::ApplyDelayPreset {
                caption_node_id: cap_id.clone(),
                caption_delay_ms: 0,
                audio_delay_ms: 300,
                ensure_audio_delay_node: true,
            })
        );

        // First click on the Delete icon arms 5-second inline confirmation without deleting.
        app.action = None;
        let del_label = ng::stage2::INSPECTOR_DELETE_NODE.to_string();
        let del_btn = ctx
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(del_label.as_str()))
            .expect("delete icon button");
        let b = del_btn.1.bounds().expect("delete bounds");
        let (dx, dy) = (((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);
        let t0 = std::time::Instant::now();
        ctx.input.time = Some(t0);
        ctx.input.pointer = Some((dx, dy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.released = false;
        let _ = ctx.frame(&mut target, &mut app);
        assert_eq!(app.action, None, "first click must arm without deleting");
        assert!(app.settings.delete_armed.is_some(), "delete should now be armed");
        // Waiting past 5 seconds cancels without deleting.
        ctx.input.time = Some(t0 + std::time::Duration::from_secs(6));
        let _ = ctx.frame(&mut target, &mut app);
        assert_eq!(app.action, None);
        assert!(app.settings.delete_armed.is_none(), "armed delete must expire after 5 seconds");
    }

    #[test]
    fn screen_region_inspector_renders_picker_presets_and_permission_flow() {
        let _lang = astarot_i18n::testing::use_language("ja");
        assert_eq!(normalized_drag_to_permille([0.1, 0.2], [0.5, 0.7]), (100, 200, 400, 500));
        assert_eq!(normalized_drag_to_permille([0.6, 0.8], [0.2, 0.3]), (200, 300, 400, 500));

        let dir = tempfile::tempdir().unwrap();
        let env = astarot_core::config::Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: astarot_core::config::Platform::Linux,
            compute_devices: vec![astarot_core::config::Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = astarot_core::config::Config::open_with(env, astarot_core::config::secrets::MemoryStore::new());
        let mut project = Project::from_config(&config);
        let region_id = project.graph.add_node(SCREEN_REGION_KIND, [260, 200]).unwrap();
        let catalog = super::super::search::build_node_catalog(&project);

        struct RegionHarness {
            theme: SegalTheme,
            project: Project,
            catalog: Vec<NodeMeta>,
            node_id: String,
            plugins: super::super::plugin::Panel,
            settings: super::super::node_settings::NodeSettings,
            models: super::super::node_models::NodeModels,
            action: Option<InspectorAction>,
        }
        impl App for RegionHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let meta = self.catalog.iter().find(|m| m.id == self.node_id).unwrap();
                let mut focus_first = false;
                let act = show_inspector(
                    ui,
                    &self.theme,
                    &Inspected {
                        project: &self.project,
                        catalog: &self.catalog,
                        meta,
                        panel: Rect::new(0.0, 0.0, 420.0, 1400.0),
                        is_editable_copy: true,
                        unlocked: true,
                        compact: false,
                        emergency_stopped: false,
                    },
                    &mut focus_first,
                    &mut self.plugins,
                    super::super::node_settings::CardSettings {
                        state: &mut self.settings,
                        can_edit: true,
                        unlocked: true,
                    },
                    &mut self.models,
                );
                if act.is_some() {
                    self.action = act;
                }
            }
        }

        let font_set = segal_cpui::FontConfig::default().to_cpui_font_set();
        let theme = SegalTheme::lilac();
        let mut target = Offscreen::with_fonts(420.0, 1400.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut app = RegionHarness {
            theme,
            project,
            catalog,
            node_id: region_id.clone(),
            plugins: Default::default(),
            settings: Default::default(),
            models: Default::default(),
            action: None,
        };
        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);

        let tree = ctx.accessibility();
        let texts: Vec<String> = tree
            .nodes
            .iter()
            .filter_map(|(_, n)| n.value().or(n.label()).map(str::to_owned))
            .collect();
        assert!(texts.iter().any(|t| t == &ng::settings::REGION_PICKER_SECTION.to_string()), "missing picker section: {texts:?}");
        assert!(texts.iter().any(|t| t == &ng::settings::REGION_PERMISSION_SECTION.to_string()), "missing permission section: {texts:?}");
        assert!(texts.iter().any(|t| t == &ng::settings::REGION_PERMISSION_REQUIRED.to_string()), "missing consent prompt: {texts:?}");

        // The section heading info icon must sit immediately beside the section title.
        let picker_title = ng::settings::REGION_PICKER_SECTION.to_string();
        let heading_bounds = tree
            .nodes
            .iter()
            .find_map(|(_, n)| (n.role() == Role::Heading && n.label() == Some(picker_title.as_str())).then(|| n.bounds()).flatten())
            .expect("picker section heading bounds");
        let info_bounds = tree
            .nodes
            .iter()
            .find_map(|(_, n)| (n.role() == Role::Button && n.label() == Some(picker_title.as_str())).then(|| n.bounds()).flatten())
            .expect("picker section info bounds");
        let gap = info_bounds.x0 - heading_bounds.x1;
        assert!(
            (-1.0..=24.0).contains(&gap) && (info_bounds.y0 - heading_bounds.y0).abs() <= 20.0,
            "inspector section info icon must sit beside heading (heading={heading_bounds:?}, info={info_bounds:?}, gap={gap})"
        );

        // Click "下部" (Bottom) preset button -> emits SetScreenRegionBounds(100, 650, 800, 300).
        let bottom_label = ng::settings::REGION_PRESET_BOTTOM.to_string();
        let btn = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(bottom_label.as_str()))
            .expect("bottom preset button");
        let bounds = btn.1.bounds().expect("bounds");
        let (x, y) = (((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
        ctx.input.pointer = Some((x, y));
        ctx.input.pressed = true;
        ctx.input.down = true;
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.released = false;
        let _ = ctx.frame(&mut target, &mut app);
        assert_eq!(
            app.action.take(),
            Some(InspectorAction::SetScreenRegionBounds {
                node_id: region_id.clone(),
                x: 100,
                y: 650,
                w: 800,
                h: 300,
            })
        );

        // Click "権限を確認" (Confirm permission) -> emits RequestScreenRegionConsent.
        let grant_label = ng::settings::REGION_PERMISSION_GRANT_BTN.to_string();
        let btn = ctx
            .accessibility()
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(grant_label.as_str()))
            .map(|(_, n)| n.bounds().expect("bounds"))
            .expect("grant permission button");
        let (gx, gy) = (((btn.x0 + btn.x1) * 0.5) as f32, ((btn.y0 + btn.y1) * 0.5) as f32);
        ctx.input.pointer = Some((gx, gy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.released = false;
        let _ = ctx.frame(&mut target, &mut app);
        assert_eq!(
            app.action.take(),
            Some(InspectorAction::RequestScreenRegionConsent(region_id))
        );
    }
}
