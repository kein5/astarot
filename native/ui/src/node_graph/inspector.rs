//! Node detail inspector for the C-plan node graph canvas.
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

use astarot_core::config::TABS;
use astarot_core::controller::messages::plan::free_graph::{default_xy, is_safety_guarded_kind};
use astarot_core::controller::messages::plan::{Project, files};
use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::keys::vr_panel::language as preset_text;
use astarot_i18n::tr;
use cpui::{FontWeight, Key, Response, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, SwitchOptions, danger_theme, scaled_switch, status_readout};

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

    /// Single-line toggle row with the switch flush to the right control column.
    pub fn toggle_row(
        &self,
        ui: &mut Ui<'_>,
        id: &'static str,
        label: &str,
        subtitle: Option<&str>,
        value: &mut bool,
        disabled: bool,
    ) -> Response {
        ui.key(("ng-insp-toggle", id), |ui| {
            let mut resp = None;
            self.control_row(ui, label, subtitle, |ui| {
                resp = Some(scaled_switch(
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
                ));
            });
            resp.expect("toggle row renders switch")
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

/// Actions emitted from the node detail inspector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectorAction {
    Close,
    DuplicateToEdit,
    ToggleNodeEnabled { id: String, on: bool },
    DuplicateNode(String),
    DeleteNode(String),
    SetRouteOn { route: &'static str, on: bool },
    SetRouteTranslate { route: &'static str, translate: bool },
    SetLanguageTab(String),
    SetFileBit { source_index: usize, bit: u8, on: bool },
    ResetNodePosition(String),
    OpenCommonSettingsPage(PageId),
    Catalog,
}

/// Renders the node detail inspector in the right or bottom detail drawer.
/// Order follows Report C §2: heading, safety/output summary, grouped Winc setting cards.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_inspector(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    project: &Project,
    meta: &NodeMeta,
    panel_width: f32,
    is_editable_copy: bool,
    unlocked: bool,
    compact: bool,
    emergency_stopped: bool,
    focus_first: &mut bool,
    plugins: &mut super::plugin::Panel,
    settings: super::node_settings::CardSettings<'_>,
) -> Option<InspectorAction> {
    let mut action = None;
    let rows = InspectorRowLayout::new(theme, compact);
    let node = project.graph.nodes.iter().find(|n| n.id == meta.id);
    let custom = node.is_some_and(|n| n.custom_name().is_some());
    // Reserve the switch and close button before placing a single-line heading.
    // Use the scrollable body for arbitrary names and narrow panels.
    let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
    let in_body = custom || (meta.title.chars().count() + 3) as f32 * theme.typography.subheading
        + 146. * scale > panel_width;
    let heading_name = if in_body {
        super::catalog::short_card_name(&meta.kind).unwrap_or_else(|| meta.kind_name.clone())
    } else {
        meta.title.clone()
    };

    ui.column()
        .fill()
        .p(theme.spacing.small)
        .gap(theme.spacing.small)
        .bg(theme.palette.surface_elevated)
        .children(|ui| {
            // 1. Heading row: title + kind/description subtitle + toggle + Close button (flush right).
            ui.row()
                .w_fill()
                .items_center()
                .gap(theme.spacing.small)
                .children(|ui| {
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
                            disabled: !unlocked || !project.unresolved.is_empty(),
                            name: Some(&meta.title),
                            at_row_end: true,
                            ..SwitchOptions::default()
                        },
                    );
                    if toggle_resp.changed() && unlocked && project.unresolved.is_empty() {
                        action = Some(InspectorAction::ToggleNodeEnabled {
                            id: meta.id.clone(),
                            on: node_on,
                        });
                    }
                    let close = ui
                        .button(tr!(ng::INSPECTOR_CLOSE))
                        .small()
                        .outline()
                        .response();
                    if std::mem::take(focus_first) {
                        ui.focus(&close);
                    }
                    if close.clicked() || (close.focused() && ui.take_key(Key::Escape)) {
                        action = Some(InspectorAction::Close);
                    }
                });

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
                                if in_body {
                                    ui.text(&meta.title).w_fill().text_size(theme.typography.body);
                                }
                                // 2. Status band (Emergency stop / Safe mode / Disconnected / Active) + always-visible safety notices right at top.
                                if emergency_stopped && !matches!(meta.card_state,
                                    NodeCardState::ConsentRequired | NodeCardState::StoppedBySafeMode
                                ) {
                                    status_readout(
                                        ui,
                                        theme,
                                        ReadoutTone::Info,
                                        &ng::EMERGENCY_STOPPED_INSPECTOR.to_string(),
                                    );
                                } else {
                                    match meta.card_state {
                                        NodeCardState::ConsentRequired => {
                                            status_readout(ui, theme, ReadoutTone::Warning, &ng::RESTORE_CONSENT.to_string());
                                        }
                                        NodeCardState::InputDisconnected => {
                                            status_readout(
                                                ui,
                                                theme,
                                                ReadoutTone::Warning,
                                                &ng::stage2::INSPECTOR_STATUS_DISCONNECTED.to_string(),
                                            );
                                        }
                                        NodeCardState::EmergencyStopped => {
                                            status_readout(
                                                ui,
                                                theme,
                                                ReadoutTone::Failed,
                                                &ng::EMERGENCY_STOPPED_INSPECTOR.to_string(),
                                            );
                                        }
                                        NodeCardState::StoppedBySafeMode => {
                                            status_readout(
                                                ui,
                                                theme,
                                                ReadoutTone::Warning,
                                                &ng::stage2::INSPECTOR_STATUS_SAFE_MODE.to_string(),
                                            );
                                        }
                                        NodeCardState::Running => {
                                            status_readout(ui, theme, ReadoutTone::Active, &meta.status_line);
                                        }
                                        NodeCardState::StoppedByWorkflow | NodeCardState::SelfOff => {
                                            status_readout(ui, theme, ReadoutTone::Info, &meta.status_line);
                                        }
                                    }
                                }
                                if let Some(n) = node {
                                    if n.kind == "core.chatbox" {
                                        status_readout(
                                            ui,
                                            theme,
                                            ReadoutTone::Info,
                                            &ng::GUARD_CHATBOX_NOTICE.to_string(),
                                        );
                                    } else if n.kind == "core.output" {
                                        status_readout(
                                            ui,
                                            theme,
                                            ReadoutTone::Warning,
                                            &ng::GUARD_OUTPUT_VIRTUAL_MIC_NOTICE.to_string(),
                                        );
                                    } else if n.kind == "core.ocr" || is_safety_guarded_kind(&n.kind) {
                                        status_readout(
                                            ui,
                                            theme,
                                            ReadoutTone::Info,
                                            &ng::GUARD_PRIVACY_NOTICE.to_string(),
                                        );
                                    }
                                }

                                if meta.kind == "core.plugin" {
                                    plugins.show(ui, &rows, project, meta, unlocked && is_editable_copy);
                                }
                                // Overview card: destination + read-only/duplicate guidance.
                                rows.section(ui, &ng::SECTION_OVERVIEW.to_string(), |ui| {
                                    rows.info_row(
                                        ui,
                                        &ng::DESTINATION_LABEL.to_string(),
                                        &meta.destination,
                                    );
                                    if !project.unresolved.is_empty() {
                                        rows.divider(ui);
                                        let kinds = project.unresolved.join(", ");
                                        status_readout(
                                            ui,
                                            theme,
                                            ReadoutTone::Warning,
                                            &tr!(ng::UNRESOLVED_NOTICE, kinds = kinds).to_string(),
                                        );
                                    } else if !is_editable_copy {
                                        rows.divider(ui);
                                        let dup = rows.action_row(
                                            ui,
                                            "duplicate-to-edit",
                                            &ng::DUPLICATE_ROW_TITLE.to_string(),
                                            Some(&ng::EDIT_NEEDS_DUPLICATE.to_string()),
                                            &ng::DUPLICATE_PLAN.to_string(),
                                            None,
                                            true,
                                            !unlocked,
                                        );
                                        if dup.clicked() {
                                            action = Some(InspectorAction::DuplicateToEdit);
                                        }
                                    }
                                });

                                if !project.unresolved.is_empty() {
                                    return;
                                }

                                let can_edit = is_editable_copy && unlocked;

                                // 3. Route & behavior section card (single right-aligned control column).
                                if let Some(route_id) = meta.route_id {
                                    let route = project.routes.get(route_id);
                                    rows.section(ui, &ng::SECTION_ROUTE.to_string(), |ui| {
                                        let mut route_on = route.on;
                                        let resp_on = rows.toggle_row(
                                            ui,
                                            "route-on",
                                            &ng::ROUTE_ENABLED.to_string(),
                                            None,
                                            &mut route_on,
                                            !can_edit,
                                        );
                                        if resp_on.changed() && can_edit {
                                            action = Some(InspectorAction::SetRouteOn {
                                                route: route_id,
                                                on: route_on,
                                            });
                                        }

                                        if node.is_some_and(|n| n.kind == "core.translate") {
                                            rows.divider(ui);
                                            let mut translate_on = route.translate;
                                            let resp_tx = rows.toggle_row(
                                                ui,
                                                "route-translate",
                                                &ng::ROUTE_TRANSLATE.to_string(),
                                                None,
                                                &mut translate_on,
                                                !can_edit || !route.on,
                                            );
                                            if resp_tx.changed() && can_edit && route.on {
                                                action = Some(InspectorAction::SetRouteTranslate {
                                                    route: route_id,
                                                    translate: translate_on,
                                                });
                                            }

                                            rows.divider(ui);
                                            // Language preset segmented group flush right.
                                            let lang_summary =
                                                format!("{} · {}", project.languages(), project.active_engine());
                                            rows.control_row(
                                                ui,
                                                &ng::LANGUAGE_TAB.to_string(),
                                                Some(&lang_summary),
                                                |ui| {
                                                    ui.row().gap(4.0).items_center().children(|ui| {
                                                        for tab in TABS {
                                                            let mut active = project.tab == tab;
                                                            let resp = ui.key(("ng-tab", tab), |ui| {
                                                                ui.toggle(&mut active, tab)
                                                                    .small()
                                                                    .outline()
                                                                    .disabled(!can_edit)
                                                                    .aria_label(tr!(
                                                                        preset_text::PRESET_NUMBER,
                                                                        n = tab
                                                                    ))
                                                                    .response()
                                                            });
                                                            if resp.changed() && active && can_edit {
                                                                action = Some(InspectorAction::SetLanguageTab(
                                                                    tab.to_owned(),
                                                                ));
                                                            }
                                                        }
                                                    });
                                                },
                                            );
                                        }
                                    });
                                }

                                // The rows of the card that are the node's own: the card and this panel
                                // show one value of each.
                                let own = settings.state.of(meta, project, can_edit, settings.unlocked);
                                settings.state.show_in_panel(ui, theme, &rows, panel_width, meta, &own, settings.unlocked);

                                // 4. File output branches as uniform single-line toggle rows.
                                if let Some(source_index) = source_index_for_node(&meta.id) {
                                    rows.section(ui, &ng::SECTION_FILES.to_string(), |ui| {
                                        let items: &[(&'static str, u8, astarot_i18n::Key)] = if source_index < 2 {
                                            &[
                                                ("file-txt", files::TXT, flow_text::FILE_TXT),
                                                ("file-srt", files::SRT, flow_text::FILE_SRT),
                                                ("file-tr", files::TRANSLATED, flow_text::FILE_TRANSLATION),
                                                ("file-wav", files::WAV, flow_text::FILE_WAV),
                                            ]
                                        } else {
                                            &[
                                                ("file-txt", files::TXT, flow_text::FILE_TXT),
                                                ("file-srt", files::SRT, flow_text::FILE_SRT),
                                                ("file-tr", files::TRANSLATED, flow_text::FILE_TRANSLATION),
                                            ]
                                        };
                                        for (i, &(row_id, bit, label)) in items.iter().enumerate() {
                                            if i > 0 {
                                                rows.divider(ui);
                                            }
                                            let mut on = project.files[source_index] & bit != 0;
                                            let resp = rows.toggle_row(
                                                ui,
                                                row_id,
                                                &label.to_string(),
                                                None,
                                                &mut on,
                                                !can_edit,
                                            );
                                            if resp.changed() && can_edit {
                                                action = Some(InspectorAction::SetFileBit {
                                                    source_index,
                                                    bit,
                                                    on,
                                                });
                                            }
                                        }
                                    });
                                }

                                // 5. Layout & Common Settings section card.
                                if node.is_some() || meta.settings_page.is_some() {
                                    rows.section(ui, &ng::SECTION_LAYOUT.to_string(), |ui| {
                                        let mut has_prev = false;
                                        if let Some(n) = node {
                                            // i18n-exempt: coordinate pair
                                            let coords = format!("X {} · Y {}", n.xy[0], n.xy[1]);
                                            let moved = n.xy != default_xy(&n.id);
                                            if moved {
                                                let reset = rows.action_row(
                                                    ui,
                                                    "reset-pos",
                                                    &ng::POSITION_LABEL.to_string(),
                                                    Some(&coords),
                                                    &ng::RESET_POSITION.to_string(),
                                                    None,
                                                    false,
                                                    !can_edit,
                                                );
                                                if reset.clicked() && can_edit {
                                                    action =
                                                        Some(InspectorAction::ResetNodePosition(n.id.clone()));
                                                }
                                            } else {
                                                rows.info_row(
                                                    ui,
                                                    &ng::POSITION_LABEL.to_string(),
                                                    &coords,
                                                );
                                            }
                                            has_prev = true;
                                        }

                                        if ui.button(tr!(ng::sidebar::CATALOG)).small().outline().clicked() {
                                            action = Some(InspectorAction::Catalog);
                                        }

                                        if let Some(page) = meta.settings_page {
                                            if has_prev {
                                                rows.divider(ui);
                                            }
                                            let page_name = page.label().to_string();
                                            let full_aria = tr!(
                                                ng::OPEN_IN_COMMON_SETTINGS,
                                                page = page_name.as_str()
                                            )
                                            .to_string();
                                            let open_btn = rows.action_row(
                                                ui,
                                                "open-common-page",
                                                &ng::COMMON_SETTINGS.to_string(),
                                                Some(&page_name),
                                                &ng::OPEN_ACTION.to_string(),
                                                Some(&full_aria),
                                                false,
                                                false,
                                            );
                                            if open_btn.clicked() {
                                                action = Some(InspectorAction::OpenCommonSettingsPage(page));
                                            }
                                        }
                                    });
                                }

                                // 6. Footer actions: Duplicate (+36 px, starts off) and Delete (danger).
                                ui.row()
                                    .w_fill()
                                    .gap(theme.spacing.small)
                                    .items_center()
                                    .children(|ui| {
                                        let dup_node = ui
                                            .button(tr!(ng::stage2::INSPECTOR_DUPLICATE_NODE))
                                            .small()
                                            .outline()
                                            .disabled(!unlocked)
                                            .response();
                                        if dup_node.clicked() && unlocked {
                                            action = Some(InspectorAction::DuplicateNode(meta.id.clone()));
                                        }
                                        ui.column().w_fill().children(|_| {});
                                        let del_node = ui.with_theme(danger_theme(&ui.theme(), theme), |ui| {
                                            ui.button(tr!(ng::stage2::INSPECTOR_DELETE_NODE))
                                                .small()
                                                .outline()
                                                .disabled(!unlocked)
                                                .response()
                                        });
                                        if del_node.clicked() && unlocked {
                                            action = Some(InspectorAction::DeleteNode(meta.id.clone()));
                                        }
                                    });
                            });
                    });
            });
        });

    action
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
