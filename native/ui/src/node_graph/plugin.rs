use super::{
    GraphToast, NodeGraphViewState, NodeMeta, Projects, ReadoutTone,
    catalog::{NodeCardState, PendingConsent, PluginConsent, plugin_node_display_name},
    inspector::{InspectorAction, InspectorRowLayout},
    search::normalize_search,
};
use crate::plugins_page::PluginsEvent;
use crate::settings_frame::PageId;
use astarot_core::{
    controller::{Core, messages::plan::Project},
    plugin::{Entry, Fault, ParamKind, ParamSpec, Refusal, params as plugin_params},
};
use astarot_i18n::{keys::node_graph::{self as ng, stage2 as t}, tr};
use cpui::Key;
use segal_cpui::{SegalTheme, SwitchOptions, scaled_switch, status_readout};
use std::{
    collections::{BTreeSet, HashMap},
    io::ErrorKind,
    sync::{Arc, Weak},
    time::Duration,
};

const ENTRIES_RETRY_INTERVAL: Duration = Duration::from_secs(2);
const PARAM_NUMBER_REST: Duration = Duration::from_millis(300);

#[derive(Debug, Clone)]
enum ParamDraftValue {
    Text(String),
    Int(f64),
    Float(f64),
}

#[derive(Debug, Clone)]
struct ParamDraft {
    plan: u64,
    node: String,
    key: String,
    value: ParamDraftValue,
    at: Duration,
    problem: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Panel {
    pub(super) core: Weak<Core>,
    pub(super) entries: Option<Vec<Entry>>,
    entries_failed_at: Option<std::time::Instant>,
    command: Option<Command>,
    param_draft: Option<ParamDraft>,
    checked: Option<((u64, u64, u64), std::time::Instant)>,
    checking: Option<std::thread::JoinHandle<HashMap<String, ErrorKind>>>,
    unavailable: HashMap<String, String>,
    /// The nodes that a program both receives at and sends to VRChat from, and the visit they
    /// were found in.
    crossing: (u64, BTreeSet<String>),
}
#[derive(Debug)]
enum Command {
    Bind {
        entry: Entry,
        declared_node: Option<String>,
    },
    SetParam {
        entry: Entry,
        key: String,
        value: serde_json::Value,
    },
    ResetParams,
}

fn float_decimals(step: f64) -> usize {
    let s = format!("{step:.6}");
    let frac = s.split('.').nth(1).unwrap_or("").trim_end_matches('0');
    frac.len().clamp(1, 4)
}
/// Whether applying the workflow again is what a stopped plugin waits for.
fn restarts(fault: Option<Fault>) -> bool {
    fault.is_some_and(|fault| fault != Fault::Permission)
}
fn reason(f: Fault) -> String {
    match f {
        Fault::Permission => t::PLUGIN_INVALID_GRANT,
        Fault::Rewired => t::PLUGIN_REWIRED,
        Fault::Size => t::PLUGIN_SIZE,
        Fault::Timeout => t::PLUGIN_TIMEOUT,
        Fault::Exit => t::PLUGIN_EXIT,
        Fault::Output => t::PLUGIN_OUTPUT,
        Fault::Stopped => t::PLUGIN_STOPPED,
        Fault::Busy => t::PLUGIN_BUSY,
    }
    .to_string()
}
/// What to do about a plugin that cannot run.
fn refusal(why: &Refusal) -> astarot_i18n::Key {
    match why {
        Refusal::Missing => t::PLUGIN_UNAVAILABLE,
        Refusal::NotAllowed(_) => t::PLUGIN_MISSING,
        Refusal::Damaged => t::PLUGIN_DAMAGED,
        Refusal::Program => t::PLUGIN_CHANGED,
        Refusal::NoInput | Refusal::NoOutput | Refusal::ManyInputs | Refusal::ManyOutputs => t::PLUGIN_ONE_WIRE,
        Refusal::Input => t::PLUGIN_INPUT_KIND,
        Refusal::Output => t::PLUGIN_OUTPUT_KIND,
        Refusal::SharedOutput => t::PLUGIN_SHARED_OUTPUT,
        Refusal::SameOutput => t::PLUGIN_SAME_OUTPUT,
        Refusal::Chatbox => t::PLUGIN_CHATBOX_FIRST,
        Refusal::Received => t::PLUGIN_RECEIVED,
        Refusal::Off => t::PLUGIN_PATH_OFF,
    }
}
impl Panel {
    fn invalidate_entries(&mut self) {
        self.entries = None;
        self.entries_failed_at = None;
    }

    /// Returns the cached list of registered plugins, loading it from the core on first call.
    /// A transient `core.plugins()` error is never cached as an empty list; retries are throttled
    /// by [`ENTRIES_RETRY_INTERVAL`] so open dialogs do not poll disk every frame.
    pub(super) fn cached_entries(&mut self) -> Vec<Entry> {
        if let Some(entries) = &self.entries {
            return entries.clone();
        }
        if self
            .entries_failed_at
            .is_some_and(|at| at.elapsed() < ENTRIES_RETRY_INTERVAL)
        {
            return Vec::new();
        }
        let Some(core) = self.core.upgrade() else {
            return Vec::new();
        };
        match core.plugins() {
            Ok(entries) => {
                self.entries_failed_at = None;
                self.entries = Some(entries.clone());
                entries
            }
            Err(_) => {
                self.entries_failed_at = Some(std::time::Instant::now());
                Vec::new()
            }
        }
    }
    /// Whether a plugin of the running workflow stopped after a failure. Applying the workflow
    /// again starts it. A copy or a permission that is gone has to be registered again instead.
    pub(super) fn failed(&self, p: &Project) -> bool {
        self.core.upgrade().is_some_and(|core| {
            p.graph.nodes.iter().filter(|n| n.kind == "core.plugin").any(|n| restarts(core.plugin_fault(p.id, &n.id)))
        })
    }
    /// Why the plugin of a node does not run, apart from the user having it off.
    fn cause(&self, core: &Core, p: &Project, m: &NodeMeta) -> Option<String> {
        let unset = || m.summary == t::SUMMARY_PLUGIN_UNSET.to_string();
        if let Some(message) = self.unavailable.get(&m.id) {
            Some(message.clone())
        } else if let Some(why) = p.plugin_refusal(&m.id) {
            Some(refusal(&why).to_string())
        } else if m.enabled {
            core.plugin_fault(p.id, &m.id).map(reason)
        } else {
            unset().then(|| t::PLUGIN_UNAVAILABLE.to_string())
        }
    }
    pub(super) fn decorate(&mut self, p: &Project, cards: &mut [NodeMeta]) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        let has_plugin_card = cards.iter().any(|m| m.kind == "core.plugin");
        let entries = has_plugin_card.then(|| self.cached_entries());
        for m in cards.iter_mut().filter(|m| m.kind == "core.plugin") {
            if let Some(node) = p.graph.nodes.iter().find(|n| n.id == m.id) {
                let has_custom_name = node
                    .settings
                    .get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.trim().is_empty());
                if !has_custom_name
                    && let Some(plugin_id) = node.settings.get("pluginId").and_then(|v| v.as_str())
                    && let Some(entry) = entries.as_deref().and_then(|list| list.iter().find(|e| e.manifest.id == plugin_id))
                {
                    let declared_node = node.settings.get("pluginNodeId").and_then(|v| v.as_str());
                    let display = plugin_node_display_name(&entry.manifest, declared_node);
                    m.title = display.clone();
                    m.kind_name = display.clone();
                    m.search_blob.push(' ');
                    m.search_blob.push_str(&normalize_search(&format!(
                        "{display} {plugin_id} {}",
                        declared_node.unwrap_or("")
                    )));
                }
            }
            let cause = self.cause(&core, p, m);
            // Its permission is kept on the device and not in the workflow.
            m.confirmed = m.summary != t::SUMMARY_PLUGIN_UNSET.to_string() && !self.unavailable.contains_key(&m.id);
            if let Some(cause) = cause {
                m.card_state = NodeCardState::SelfOff;
                m.attention = Some(cause.clone());
                m.status_line = format!("{cause} ・ {}", m.summary);
            } else if self.crossing.1.contains(&m.id) {
                let told = t::PLUGIN_CROSSING_CARD.to_string();
                m.status_line = format!("{told} ・ {}", m.summary);
                m.outlet = Some(told.clone());
                m.attention = Some(told);
            }
        }
    }
    /// Shows the plugin node inspector: declared parameter controls (stage 2), node selection
    /// from already registered plugins, runtime status, and a button to open Settings > Plugins.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(
        &mut self,
        ui: &mut cpui::Ui<'_>,
        theme: &SegalTheme,
        rows: &InspectorRowLayout<'_>,
        panel_width: f32,
        p: &Project,
        m: &NodeMeta,
        enabled: bool,
        action: &mut Option<InspectorAction>,
    ) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        let locked = !enabled;
        let cause = self.cause(&core, p, m);
        if self.crossing.1.contains(&m.id) {
            status_readout(ui, theme, ReadoutTone::Warning, &t::PLUGIN_CROSSING.to_string());
        }
        let entries = self.cached_entries();
        let node = p.graph.nodes.iter().find(|n| n.id == m.id);
        let selected_plugin = node
            .and_then(|n| n.settings.get("pluginId"))
            .and_then(|v| v.as_str());
        let selected_declared = node
            .and_then(|n| n.settings.get("pluginNodeId"))
            .and_then(|v| v.as_str());

        if let Some(entry) = selected_plugin
            .and_then(|pid| entries.iter().find(|e| e.manifest.id == pid))
            && let Some(decl_id) = selected_declared
            && let Some(decl) = entry.manifest.declared_node(decl_id)
            && !decl.params.is_empty()
        {
            self.show_params_section(
                ui,
                theme,
                rows,
                panel_width,
                p.id,
                &m.id,
                entry,
                &decl.params,
                node.and_then(|n| n.settings.get("pluginParams")),
                locked,
            );
        } else if self
            .param_draft
            .as_ref()
            .is_some_and(|d| d.plan == p.id && d.node == m.id)
        {
            self.param_draft = None;
        }

        rows.section(ui, &t::PLUGIN_RUN.to_string(), |ui| {
            rows.info_row(ui, &t::PLUGIN_COMMAND.to_string(), &m.summary);
            if let Some(declared_id) = selected_declared {
                let label = entries
                    .iter()
                    .find(|e| selected_plugin == Some(e.manifest.id.as_str()))
                    .and_then(|e| e.manifest.declared_node(declared_id))
                    .map_or(declared_id, |n| n.name.as_str());
                rows.info_row(ui, &t::PLUGIN_NODE_LABEL.to_string(), label);
            }
            let access = self.unavailable.get(&m.id).cloned().unwrap_or_else(|| {
                if m.confirmed { t::PLUGIN_READY } else { t::PLUGIN_UNAVAILABLE }.to_string()
            });
            rows.info_row(ui, &t::PLUGIN_ACCESS.to_string(), &access);
            let log = core
                .plugin_fault(p.id, &m.id)
                .map(reason)
                .unwrap_or_else(|| t::PLUGIN_NONE.to_string());
            rows.info_row(ui, &t::PLUGIN_LOG.to_string(), &log);
            if m.enabled && restarts(core.plugin_fault(p.id, &m.id)) {
                ui.text(tr!(t::PLUGIN_RESTART, apply = ng::APPLY_ROUTE.to_string()).to_string()).w_fill();
            }
            rows.divider(ui);

            if entries.is_empty() {
                ui.text(tr!(t::PLUGIN_MANAGE_IN_SETTINGS))
                    .w_fill()
                    .text_size(theme.typography.description)
                    .text_color(theme.palette.secondary_text);
            } else {
                for e in entries.iter() {
                    if e.manifest.protocol == 2 && !e.manifest.nodes.is_empty() {
                        for decl in &e.manifest.nodes {
                            ui.key(("plugin-entry", &e.manifest.id, &decl.id), |ui| {
                                let row_desc = if decl.description.trim().is_empty() {
                                    e.manifest.id.as_str()
                                } else {
                                    decl.description.as_str()
                                };
                                if rows
                                    .action_row(
                                        ui,
                                        "bind",
                                        &decl.name,
                                        Some(row_desc),
                                        &t::PLUGIN_USE.to_string(),
                                        None,
                                        false,
                                        locked,
                                    )
                                    .clicked()
                                {
                                    self.command = Some(Command::Bind {
                                        entry: e.clone(),
                                        declared_node: Some(decl.id.clone()),
                                    });
                                }
                            });
                        }
                    } else {
                        ui.key(("plugin-entry", &e.manifest.id), |ui| {
                            if rows
                                .action_row(
                                    ui,
                                    "bind",
                                    &e.manifest.id,
                                    None,
                                    &t::PLUGIN_USE.to_string(),
                                    None,
                                    false,
                                    locked,
                                )
                                .clicked()
                            {
                                self.command = Some(Command::Bind {
                                    entry: e.clone(),
                                    declared_node: None,
                                });
                            }
                        });
                    }
                }
            }

            rows.divider(ui);
            let open_label = ng::OPEN_ACTION.to_string();
            let manage_label = t::PLUGIN_OPEN_SETTINGS.to_string();
            if rows
                .action_row(
                    ui,
                    "manage-plugins-settings",
                    &manage_label,
                    None,
                    &open_label,
                    Some(&manage_label),
                    false,
                    false,
                )
                .clicked()
            {
                *action = Some(InspectorAction::OpenCommonSettingsPage(PageId::Plugins));
            }
        });
        if !m.enabled {
            let advice = cause.filter(|_| p.plugin_refusal(&m.id).is_some());
            ui.text(&advice.unwrap_or_else(|| t::PLUGIN_WIRE.to_string())).w_fill();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_params_section(
        &mut self,
        ui: &mut cpui::Ui<'_>,
        theme: &SegalTheme,
        rows: &InspectorRowLayout<'_>,
        panel_width: f32,
        plan_id: u64,
        node_id: &str,
        entry: &Entry,
        specs: &[ParamSpec],
        stored: Option<&serde_json::Value>,
        locked: bool,
    ) {
        if self
            .param_draft
            .as_ref()
            .is_some_and(|d| d.plan != plan_id || d.node != node_id)
        {
            self.param_draft = None;
        }
        let resolved = plugin_params::resolve_params(specs, stored);
        let has_overrides = stored
            .and_then(|v| v.as_object())
            .is_some_and(|obj| !obj.is_empty());
        let stacked = rows.stacks_in(panel_width);

        rows.section(ui, &t::PLUGIN_PARAMS_SECTION.to_string(), |ui| {
            for (idx, spec) in specs.iter().enumerate() {
                if idx > 0 {
                    rows.divider(ui);
                }
                let subtitle = (!spec.description.trim().is_empty())
                    .then_some(spec.description.as_str());
                let active_draft = self
                    .param_draft
                    .as_ref()
                    .filter(|d| d.plan == plan_id && d.node == node_id && d.key == spec.key)
                    .cloned();

                ui.key(("plugin-param", node_id, spec.key.as_str()), |ui| {
                    match &spec.kind {
                        ParamKind::Bool { .. } => {
                            let mut on = resolved
                                .get(&spec.key)
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            let (switch, row_resp) = rows.clickable_control_row(
                                ui,
                                &spec.label,
                                subtitle,
                                !locked,
                                |ui| {
                                    scaled_switch(
                                        ui,
                                        theme,
                                        &mut on,
                                        "",
                                        SwitchOptions {
                                            disabled: locked,
                                            name: Some(&spec.label),
                                            description: subtitle,
                                            at_row_end: true,
                                            ..SwitchOptions::default()
                                        },
                                    )
                                },
                            );
                            let row_toggled = !locked && row_resp.clicked() && !switch.clicked();
                            if row_toggled {
                                on = !on;
                                ui.focus(&switch);
                            }
                            if !locked && (switch.changed() || row_toggled) {
                                self.command = Some(Command::SetParam {
                                    entry: entry.clone(),
                                    key: spec.key.clone(),
                                    value: serde_json::Value::Bool(on),
                                });
                                ui.request_repaint();
                            }
                        }
                        ParamKind::Select { options, .. } => {
                            let saved = resolved
                                .get(&spec.key)
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_owned();
                            let mut chosen = saved.clone();
                            let choices: Vec<(String, String)> = options
                                .iter()
                                .map(|o| (o.value.clone(), o.label.clone()))
                                .collect();
                            let render = |ui: &mut cpui::Ui<'_>| {
                                let mut sel = ui
                                    .select(&mut chosen, &choices)
                                    .small()
                                    .w_fill()
                                    .disabled(locked)
                                    .aria_label(&spec.label);
                                if let Some(desc) = subtitle {
                                    sel = sel.aria_description(desc);
                                }
                                let _ = sel.response();
                            };
                            if stacked {
                                rows.stacked_row(ui, &spec.label, subtitle, |ui| {
                                    ui.column().w_fill().children(render);
                                });
                            } else {
                                rows.control_row(ui, &spec.label, subtitle, |ui| {
                                    ui.column().w(rows.control_col_width).children(render);
                                });
                            }
                            if !locked && chosen != saved {
                                self.command = Some(Command::SetParam {
                                    entry: entry.clone(),
                                    key: spec.key.clone(),
                                    value: serde_json::Value::String(chosen),
                                });
                                ui.request_repaint();
                            }
                        }
                        ParamKind::Int { min, max, step, .. } => {
                            let saved = resolved
                                .get(&spec.key)
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0);
                            let lo = min.unwrap_or(-1_000_000) as f64;
                            let hi = max.unwrap_or(1_000_000) as f64;
                            let step_f = step.unwrap_or(1) as f64;
                            let mut num = match &active_draft {
                                Some(ParamDraft {
                                    value: ParamDraftValue::Int(v),
                                    ..
                                }) => *v,
                                _ => saved as f64,
                            };
                            let mut resp = None;
                            let render = |ui: &mut cpui::Ui<'_>| {
                                let mut input = ui
                                    .number_input(&mut num, lo..=hi)
                                    .step(step_f)
                                    .decimals(0)
                                    .steppers_around()
                                    .small()
                                    .w_fill()
                                    .disabled(locked)
                                    .aria_label(&spec.label);
                                if let Some(desc) = subtitle {
                                    input = input.aria_description(desc);
                                }
                                resp = Some(input.response());
                            };
                            if stacked {
                                rows.stacked_row(ui, &spec.label, subtitle, |ui| {
                                    ui.column().w_fill().children(render);
                                });
                            } else {
                                rows.control_row(ui, &spec.label, subtitle, |ui| {
                                    ui.column().w(rows.control_col_width).children(render);
                                });
                            }
                            let resp = resp.expect("int input rendered");
                            if !locked && resp.changed() {
                                self.param_draft = Some(ParamDraft {
                                    plan: plan_id,
                                    node: node_id.to_owned(),
                                    key: spec.key.clone(),
                                    value: ParamDraftValue::Int(num),
                                    at: ui.elapsed(),
                                    problem: None,
                                });
                            }
                            if let Some(draft) = self.param_draft.as_ref().filter(|d| {
                                d.plan == plan_id && d.node == node_id && d.key == spec.key
                            }) {
                                if (resp.focused() || resp.lost_focus())
                                    && ui.key_pressed(Key::Escape)
                                {
                                    ui.take_key(Key::Escape);
                                    self.param_draft = None;
                                    ui.request_repaint();
                                } else {
                                    let rested = ui.elapsed().saturating_sub(draft.at);
                                    let left = !resp.focused() && !ui.input().down;
                                    let commit = left
                                        || resp.submitted()
                                        || (rested >= PARAM_NUMBER_REST && !ui.input().down);
                                    if commit {
                                        if let ParamDraftValue::Int(v) = draft.value {
                                            let mut rounded = v.round() as i64;
                                            if let Some(m_lo) = min {
                                                rounded = rounded.max(*m_lo);
                                            }
                                            if let Some(m_hi) = max {
                                                rounded = rounded.min(*m_hi);
                                            }
                                            self.param_draft = None;
                                            if !locked && rounded != saved {
                                                self.command = Some(Command::SetParam {
                                                    entry: entry.clone(),
                                                    key: spec.key.clone(),
                                                    value: serde_json::json!(rounded),
                                                });
                                                ui.request_repaint();
                                            }
                                        }
                                    } else {
                                        ui.request_repaint_after(
                                            PARAM_NUMBER_REST
                                                .saturating_sub(rested)
                                                .max(Duration::from_millis(16)),
                                        );
                                    }
                                }
                            }
                        }
                        ParamKind::Float { min, max, step, .. } => {
                            let saved = resolved
                                .get(&spec.key)
                                .and_then(|v| v.as_f64())
                                .unwrap_or(0.0);
                            let lo = min.map_or(-1_000_000.0, |v| v.get());
                            let hi = max.map_or(1_000_000.0, |v| v.get());
                            let step_f = step.map_or(0.1, |v| v.get());
                            let decimals = float_decimals(step_f);
                            let mut num = match &active_draft {
                                Some(ParamDraft {
                                    value: ParamDraftValue::Float(v),
                                    ..
                                }) => *v,
                                _ => saved,
                            };
                            let mut resp = None;
                            let render = |ui: &mut cpui::Ui<'_>| {
                                let mut input = ui
                                    .number_input(&mut num, lo..=hi)
                                    .step(step_f)
                                    .decimals(decimals)
                                    .steppers_around()
                                    .small()
                                    .w_fill()
                                    .disabled(locked)
                                    .aria_label(&spec.label);
                                if let Some(desc) = subtitle {
                                    input = input.aria_description(desc);
                                }
                                resp = Some(input.response());
                            };
                            if stacked {
                                rows.stacked_row(ui, &spec.label, subtitle, |ui| {
                                    ui.column().w_fill().children(render);
                                });
                            } else {
                                rows.control_row(ui, &spec.label, subtitle, |ui| {
                                    ui.column().w(rows.control_col_width).children(render);
                                });
                            }
                            let resp = resp.expect("float input rendered");
                            if !locked && resp.changed() {
                                self.param_draft = Some(ParamDraft {
                                    plan: plan_id,
                                    node: node_id.to_owned(),
                                    key: spec.key.clone(),
                                    value: ParamDraftValue::Float(num),
                                    at: ui.elapsed(),
                                    problem: None,
                                });
                            }
                            if let Some(draft) = self.param_draft.as_ref().filter(|d| {
                                d.plan == plan_id && d.node == node_id && d.key == spec.key
                            }) {
                                if (resp.focused() || resp.lost_focus())
                                    && ui.key_pressed(Key::Escape)
                                {
                                    ui.take_key(Key::Escape);
                                    self.param_draft = None;
                                    ui.request_repaint();
                                } else {
                                    let rested = ui.elapsed().saturating_sub(draft.at);
                                    let left = !resp.focused() && !ui.input().down;
                                    let commit = left
                                        || resp.submitted()
                                        || (rested >= PARAM_NUMBER_REST && !ui.input().down);
                                    if commit {
                                        if let ParamDraftValue::Float(v) = draft.value {
                                            let clamped = v.clamp(lo, hi);
                                            let normalized =
                                                if clamped == 0.0 { 0.0 } else { clamped };
                                            self.param_draft = None;
                                            if !locked
                                                && normalized.is_finite()
                                                && normalized.to_bits() != saved.to_bits()
                                                && let Some(json_num) =
                                                    serde_json::Number::from_f64(normalized)
                                            {
                                                self.command = Some(Command::SetParam {
                                                    entry: entry.clone(),
                                                    key: spec.key.clone(),
                                                    value: serde_json::Value::Number(json_num),
                                                });
                                                ui.request_repaint();
                                            }
                                        }
                                    } else {
                                        ui.request_repaint_after(
                                            PARAM_NUMBER_REST
                                                .saturating_sub(rested)
                                                .max(Duration::from_millis(16)),
                                        );
                                    }
                                }
                            }
                        }
                        ParamKind::String {
                            max_length,
                            placeholder,
                            ..
                        } => {
                            let saved = resolved
                                .get(&spec.key)
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_owned();
                            let effective_max =
                                max_length.unwrap_or(plugin_params::MAX_PARAM_STRING_CHARS);
                            let mut text = match &active_draft {
                                Some(ParamDraft {
                                    value: ParamDraftValue::Text(s),
                                    ..
                                }) => s.clone(),
                                _ => saved.clone(),
                            };
                            let mut resp = None;
                            let render = |ui: &mut cpui::Ui<'_>| {
                                let mut input = ui
                                    .text_input(&mut text)
                                    .small()
                                    .w_fill()
                                    .placeholder(placeholder)
                                    .disabled(locked)
                                    .aria_label(&spec.label);
                                if let Some(desc) = subtitle {
                                    input = input.aria_description(desc);
                                }
                                resp = Some(input.response());
                            };
                            if stacked {
                                rows.stacked_row(ui, &spec.label, subtitle, |ui| {
                                    ui.column().w_fill().children(render);
                                });
                            } else {
                                rows.control_row(ui, &spec.label, subtitle, |ui| {
                                    ui.column().w(rows.control_col_width).children(render);
                                });
                            }
                            let resp = resp.expect("string input rendered");
                            if !locked && resp.changed() {
                                self.param_draft = Some(ParamDraft {
                                    plan: plan_id,
                                    node: node_id.to_owned(),
                                    key: spec.key.clone(),
                                    value: ParamDraftValue::Text(text),
                                    at: ui.elapsed(),
                                    problem: None,
                                });
                            }
                            if let Some(draft) = self.param_draft.as_mut().filter(|d| {
                                d.plan == plan_id && d.node == node_id && d.key == spec.key
                            }) {
                                if (resp.focused() || resp.lost_focus())
                                    && ui.key_pressed(Key::Escape)
                                {
                                    ui.take_key(Key::Escape);
                                    self.param_draft = None;
                                    ui.request_repaint();
                                } else {
                                    let composing = !ui.input().preedit.is_empty();
                                    let left = !resp.focused() && !ui.input().down;
                                    if !composing
                                        && (left || resp.submitted())
                                        && draft.problem.is_none()
                                        && let ParamDraftValue::Text(typed) = draft.value.clone()
                                    {
                                        match spec
                                            .normalize_value(&serde_json::Value::String(typed))
                                        {
                                            Some(normalized) => {
                                                self.param_draft = None;
                                                if !locked
                                                    && normalized.as_str() != Some(saved.as_str())
                                                {
                                                    self.command = Some(Command::SetParam {
                                                        entry: entry.clone(),
                                                        key: spec.key.clone(),
                                                        value: normalized,
                                                    });
                                                    ui.request_repaint();
                                                }
                                            }
                                            None => {
                                                draft.problem = Some(
                                                    tr!(
                                                        t::PLUGIN_PARAMS_INVALID_LENGTH,
                                                        max = effective_max
                                                    )
                                                    .to_string(),
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(problem) = self
                                .param_draft
                                .as_ref()
                                .filter(|d| {
                                    d.plan == plan_id && d.node == node_id && d.key == spec.key
                                })
                                .and_then(|d| d.problem.as_deref())
                            {
                                status_readout(ui, theme, ReadoutTone::Failed, problem);
                            }
                        }
                    }
                });
            }

            if has_overrides {
                rows.divider(ui);
                let hint = t::PLUGIN_PARAMS_RESET_HINT.to_string();
                let btn = t::PLUGIN_PARAMS_RESET.to_string();
                let mut reset_clicked = false;
                let render_btn = |ui: &mut cpui::Ui<'_>| {
                    reset_clicked = ui
                        .button(&btn)
                        .small()
                        .outline()
                        .disabled(locked)
                        .clicked();
                };
                if stacked {
                    rows.stacked_row(ui, &btn, Some(&hint), render_btn);
                } else {
                    rows.control_row(ui, &btn, Some(&hint), render_btn);
                }
                if !locked && reset_clicked {
                    self.param_draft = None;
                    self.command = Some(Command::ResetParams);
                    ui.request_repaint();
                }
            }
        });
    }
}
impl NodeGraphViewState {
    pub(super) fn plugin_warning(&mut self, message: String) {
        self.tell(GraphToast {
            tone: ReadoutTone::Warning,
            message,
            can_undo: false,
            undo_target: None,
        });
    }
    pub(crate) fn plugin_frame(&mut self, core: &Arc<Core>, projects: &Projects) {
        self.plugins.core = Arc::downgrade(core);
        let (revision, seq) = self
            .session
            .as_ref()
            .map_or((projects.default.revision, 0), |open| (open.project.revision, open.edit_seq()));
        // Two new workflows share an ID and a revision. The visit tells them apart.
        let version = (self.visit, revision, seq);
        if self.plugins.checked.is_none_or(|(last, _)| last != version) {
            self.follow_plugin_crossing(projects);
        }
        if self
            .plugins
            .checked
            .is_some_and(|(last, _)| last != version)
        {
            self.plugins.checked = None;
            self.plugins.unavailable.clear();
        }
        // Keep at most one scan in flight. Discard results from a previous edit.
        if self
            .plugins
            .checking
            .as_ref()
            .is_some_and(|job| job.is_finished())
        {
            let result = self.plugins.checking.take().unwrap().join();
            if self.plugins.checked.is_some()
                && let Ok(unavailable) = result
            {
                let label = |kind| match kind {
                    ErrorKind::InvalidData => t::PLUGIN_HASH,
                    ErrorKind::PermissionDenied => t::PLUGIN_MISSING,
                    ErrorKind::NotFound => t::PLUGIN_UNAVAILABLE,
                    _ => t::PLUGIN_INVALID_GRANT,
                };
                self.plugins.unavailable =
                    unavailable.into_iter().map(|(id, kind)| (id, label(kind).to_string())).collect();
            }
        }
        if self.plugins.checking.is_none()
            && self
                .plugins
                .checked
                .is_none_or(|(_, at)| at.elapsed().as_secs() >= 1)
        {
            self.plugins.checked = Some((version, std::time::Instant::now()));
            let project = self.current_project(projects);
            if project.graph.nodes.iter().any(|n| n.kind == "core.plugin") {
                let core = Arc::clone(core);
                self.plugins.checking = std::thread::Builder::new()
                    .spawn(move || core.plugin_status(&project))
                    .ok();
            } else {
                self.plugins.unavailable.clear();
            }
        }
        let Some(id) = self.selected_node.clone() else {
            self.plugins.command = None;
            return;
        };
        match self.plugins.command.take() {
            Some(Command::Bind { entry, declared_node }) => match core.check_plugin(&entry) {
                Err(Refusal::NotAllowed(entry)) => {
                    let asked = PluginConsent::Allow {
                        entry: *entry,
                        turn_on: false,
                        declared_node,
                    };
                    self.ask_about_plugin(&id, asked, &self.current_project(projects));
                }
                checked => {
                    self.bind_plugin_node(&id, &entry, declared_node.as_deref(), projects);
                    if let Err(why) = checked {
                        self.plugin_warning(refusal(&why).to_string());
                    }
                }
            },
            Some(Command::SetParam { entry, key, value }) => {
                let mut p = self.current_project(projects);
                if p.set_plugin_param(&id, &entry, &key, value).is_ok_and(|changed| changed) {
                    self.commit_candidate_edit(p, projects);
                }
            }
            Some(Command::ResetParams) => {
                let mut p = self.current_project(projects);
                if p.reset_plugin_params(&id) {
                    self.commit_candidate_edit(p, projects);
                }
            }
            None => {}
        }
    }

    /// Synchronizes open workflow plugin nodes after a change committed on `PageId::Plugins`.
    pub(crate) fn sync_plugin_event(&mut self, event: &PluginsEvent, projects: &Projects) {
        self.plugins.invalidate_entries();
        self.plugins.checked = None;
        match event {
            PluginsEvent::Registered(_) | PluginsEvent::Allowed(_) => {}
            PluginsEvent::Updated { entry, cleanup_error } => {
                let mut p = self.current_project(projects);
                let users: Vec<_> = p
                    .graph
                    .nodes
                    .iter()
                    .filter(|n| {
                        n.kind == "core.plugin"
                            && n.settings.get("pluginId").is_some_and(|v| *v == entry.manifest.id)
                    })
                    .map(|n| {
                        (
                            n.id.clone(),
                            n.explicit_enabled() == Some(true),
                            n.settings
                                .get("pluginNodeId")
                                .and_then(|v| v.as_str())
                                .map(str::to_owned),
                        )
                    })
                    .collect();
                if users.is_empty() {
                    if cleanup_error.is_some() {
                        self.plugin_warning(t::PLUGIN_CLEANUP_PENDING.to_string());
                    }
                    return;
                }
                let mut refused = None;
                for (node, on, existing_declared) in users {
                    let target_declared = if entry.manifest.protocol == 2 {
                        existing_declared
                            .as_deref()
                            .filter(|d| entry.manifest.declared_node(d).is_some())
                    } else {
                        None
                    };
                    let bound = entry.bind_node(&mut p, &node, target_declared).is_ok();
                    if !bound {
                        let _ = p.graph.set_node_enabled(&node, false);
                        refused = Some(Refusal::Program);
                    } else if on
                        && let Some(core) = self.plugins.core.upgrade()
                        && let Err(why) = core.enable_plugin(&mut p, &node)
                    {
                        refused = Some(why);
                    }
                }
                self.commit_candidate_edit(p, projects);
                if let Some(why) = refused {
                    self.plugin_warning(refusal(&why).to_string());
                } else if cleanup_error.is_some() {
                    self.plugin_warning(t::PLUGIN_CLEANUP_PENDING.to_string());
                }
            }
            PluginsEvent::Removed(entry) => {
                let mut p = self.current_project(projects);
                let mut changed = false;
                let affected: Vec<String> = p
                    .graph
                    .nodes
                    .iter()
                    .filter(|n| {
                        n.kind == "core.plugin"
                            && n.settings.get("pluginId").is_some_and(|v| *v == entry.manifest.id)
                            && n.explicit_enabled() == Some(true)
                    })
                    .map(|n| n.id.clone())
                    .collect();
                for node in affected {
                    if p.graph.set_node_enabled(&node, false).is_ok() {
                        changed = true;
                    }
                }
                if changed {
                    self.commit_candidate_edit(p, projects);
                }
            }
        }
    }

    fn bind_plugin_node(
        &mut self,
        id: &str,
        entry: &Entry,
        declared_node: Option<&str>,
        projects: &Projects,
    ) {
        self.plugins.invalidate_entries();
        self.plugins.checked = None;
        let mut p = self.current_project(projects);
        let result = if entry.manifest.protocol == 2 && declared_node.is_none() {
            entry.bind(&mut p, id)
        } else {
            entry.bind_node(&mut p, id, declared_node)
        };
        if result.is_err() {
            self.plugin_warning(t::PLUGIN_INVALID.to_string());
            return;
        }
        self.commit_candidate_edit(p, projects);
    }

    /// Asks once about a legacy (0.10.0-beta.2) program that was registered before permission
    /// was requested at registration time.
    fn ask_about_plugin(&mut self, id: &str, asked: PluginConsent, project: &Project) {
        let Some(node) = project.graph.nodes.iter().find(|n| n.id == id) else { return };
        self.pending_consent = Some(PendingConsent {
            plugin: Some(asked),
            route: None,
            node_id: id.into(),
            node_kind: node.kind.clone(),
            node_name: super::search::node_title(node),
            plan_name: project.name.clone(),
            checks: Vec::new(),
        });
    }

    /// The user agreed to what [`Self::ask_about_plugin`] showed.
    pub(super) fn allow_plugin(&mut self, id: &str, asked: PluginConsent, projects: &Projects) {
        let Some(core) = self.plugins.core.upgrade() else { return };
        match asked {
            PluginConsent::Register { program, replace } => {
                let is_update = replace.is_some();
                match core.install_plugin(&program, replace.as_ref()) {
                    Ok(installed) => {
                        let event = if is_update {
                            PluginsEvent::Updated {
                                entry: installed.entry.clone(),
                                cleanup_error: installed.cleanup_error,
                            }
                        } else {
                            PluginsEvent::Registered(installed.entry.clone())
                        };
                        self.bind_plugin_node(id, &installed.entry, None, projects);
                        self.sync_plugin_event(&event, projects);
                    }
                    Err(_) => self.plugin_warning(t::PLUGIN_INVALID.to_string()),
                }
            }
            PluginConsent::Allow {
                entry,
                turn_on,
                declared_node,
            } => match core.allow_plugin(&entry) {
                Ok(()) if turn_on => {
                    self.plugins.checked = None;
                    let mut candidate = self.current_project(projects);
                    if self.turn_plugin_on(&mut candidate, id) {
                        self.commit_candidate_edit(candidate, projects);
                    }
                }
                Ok(()) => {
                    self.bind_plugin_node(id, &entry, declared_node.as_deref(), projects);
                }
                Err(_) => self.plugin_warning(t::PLUGIN_DAMAGED.to_string()),
            },
        }
    }

    /// Turns a plugin node on in `candidate`. Nothing is asked for a program the user allowed when
    /// registering it. Otherwise says what is in the way, or asks.
    pub(super) fn turn_plugin_on(&mut self, candidate: &mut Project, id: &str) -> bool {
        let Some(core) = self.plugins.core.upgrade() else { return false };
        match core.enable_plugin(candidate, id) {
            Ok(()) => return true,
            Err(Refusal::NotAllowed(entry)) => {
                self.ask_about_plugin(
                    id,
                    PluginConsent::Allow {
                        entry: *entry,
                        turn_on: true,
                        declared_node: None,
                    },
                    candidate,
                );
            }
            Err(why) => self.plugin_warning(refusal(&why).to_string()),
        }
        false
    }

    /// Tells the user when an edit lets one program both receive and send to VRChat. The edit
    /// stands, since they allowed the program, and the notice can undo it.
    fn follow_plugin_crossing(&mut self, projects: &Projects) {
        let now = self.current_project(projects).plugin_crossings();
        let (visit, before) = std::mem::replace(&mut self.plugins.crossing, (self.visit, now));
        if visit == self.visit && !self.plugins.crossing.1.is_subset(&before) {
            self.set_undo_toast(ReadoutTone::Warning, t::PLUGIN_CROSSING.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_link::{CoreLink, Hooks};
    use astarot_core::config::{Environment, Platform};
    use astarot_core::plugin::Candidate;

    fn setup() -> (tempfile::TempDir, Arc<CoreLink>) {
        let dir = tempfile::tempdir().unwrap();
        let mut options = astarot_core::backend::Options::new(Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().into(),
            data_dir: dir.path().into(),
            app_dir: dir.path().into(),
            platform: Platform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        let link = CoreLink::start(options, Hooks::default());
        (dir, link)
    }

    #[test]
    fn plugin_cleanup_warning_keeps_new_binding_disabled() {
        let _language = astarot_i18n::testing::use_language("ja");
        let (_dir, link) = setup();
        let core = link.backend().core();
        let mut projects = super::super::tests::sample_projects();
        let mut view = super::super::NodeGraphView::new();
        let p = &mut projects.saved[0];
        let id = p.graph.add_node("core.plugin", [300, 400]).unwrap();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        view.open_plan(1, &projects);
        view.plugin_frame(core, &projects);
        view.bind_plugin_node(&id, &entry, None, &projects);
        view.sync_plugin_event(
            &PluginsEvent::Updated {
                entry,
                cleanup_error: Some(std::io::ErrorKind::PermissionDenied),
            },
            &projects,
        );
        let updated = view.current_project(&projects);
        let node = updated.graph.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(node.settings["pluginId"], "org.astarot.prefix");
        assert_eq!(node.settings["enabled"], false);
        assert_eq!(
            view.toast.as_ref().unwrap().message,
            t::PLUGIN_CLEANUP_PENDING.to_string()
        );
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    fn running_plugin(link: &CoreLink) -> (Project, String, Panel) {
        let core = link.backend().core();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let mut p = core.default_project().duplicate("Saved".into());
        let id = p.graph.add_node("core.plugin", [300, 400]).unwrap();
        let out = p.graph.add_node("core.file.srt", [600, 400]).unwrap();
        p.graph
            .connect_ports("in.chat", "text", &id, "text")
            .unwrap();
        p.graph.connect_ports(&id, "text", &out, "text").unwrap();
        entry.bind(&mut p, &id).unwrap();
        let mut p = core.save_project(p).unwrap();
        core.enable_plugin(&mut p, &id).unwrap();
        let panel = Panel {
            core: Arc::downgrade(core),
            ..Default::default()
        };
        (p, id, panel)
    }

    #[test]
    fn approved_plugin_keeps_its_stop_reason_without_a_consent_warning() {
        use super::super::search::build_node_catalog_with_state;
        let _language = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let (p, id, mut panel) = running_plugin(&link);
        let empty = Default::default();
        for (emergency, expected) in [
            (false, NodeCardState::StoppedByWorkflow),
            (true, NodeCardState::EmergencyStopped),
        ] {
            let mut cards = build_node_catalog_with_state(&p, &p.config_summary, emergency, &empty, &empty);
            panel.decorate(&p, &mut cards);
            let card = cards.iter().find(|m| m.id == id).unwrap();
            assert!(card.enabled);
            assert_eq!(card.card_state, expected);
            assert_eq!(card.attention, None);
            assert_eq!(card.face(), (segal_cpui::ItemMark::Off, String::new()));
            let stopped = format!("{} ・ {}", t::STATUS_PREFIX_STOPPED, card.summary);
            assert_eq!(card.status_line, stopped);
            assert!(super::super::canvas::node_aria_label(card, false).contains(&stopped));
        }
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn plugin_unavailable_keeps_configured_switch_on_until_user_disables_it() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let (mut p, id, mut panel) = running_plugin(&link);
        for message in [t::PLUGIN_UNAVAILABLE, t::PLUGIN_MISSING].map(|key| key.to_string()) {
            panel.unavailable.insert(id.clone(), message.clone());
            let mut cards = super::super::search::build_node_catalog(&p);
            panel.decorate(&p, &mut cards);
            let card = cards.iter().find(|m| m.id == id).unwrap();
            assert!(card.enabled && !card.confirmed);
            assert!(matches!(card.card_state, NodeCardState::SelfOff));
            assert_eq!(card.attention.as_ref(), Some(&message));
            assert!(card.status_line.starts_with(&message));
        }
        p.graph.set_node_enabled(&id, false).unwrap();
        assert!(!p.graph.node_is_enabled_in_graph(&id));
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    /// A workflow of the example at two nodes, chat reading to a file and typed text to VRChat,
    /// both off. Answers the plugin nodes.
    fn both_sides(entry: &Entry, p: &mut Project) -> [String; 2] {
        p.graph = Default::default();
        [("core.ocr", "core.file.srt"), ("core.chat", "core.chatbox")].map(|(from, to)| {
            let ids = [from, "core.plugin", to].map(|kind| p.graph.add_node(kind, [0, 0]).unwrap());
            p.graph.connect_ports(&ids[0], "text", &ids[1], "text").unwrap();
            p.graph.connect_ports(&ids[1], "text", &ids[2], "text").unwrap();
            if to == "core.chatbox" {
                p.graph.nodes.iter_mut().find(|n| n.id == ids[2]).unwrap().confirm_consent();
                p.graph.set_node_enabled(&ids[2], true).unwrap();
            }
            entry.bind(p, &ids[1]).unwrap();
            ids[1].clone()
        })
    }

    #[test]
    fn a_program_on_both_sides_is_told_without_a_question_and_can_be_undone() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let core = link.backend().core();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let mut projects = super::super::tests::sample_projects();
        let ids = both_sides(&entry, &mut projects.saved[0]);
        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.plugin_frame(core, &projects);
        for id in &ids {
            assert_eq!(view.toast, None);
            view.toggle_node_with_consent(id, Some(true), &projects);
            assert!(view.pending_consent.is_none(), "the program was allowed when it was registered");
            assert!(view.current_project(&projects).graph.node_is_enabled_in_graph(id));
            view.plugin_frame(core, &projects);
        }
        let toast = view.toast.clone().expect("the notice");
        assert_eq!(toast.message, t::PLUGIN_CROSSING.to_string());
        assert!(toast.can_undo);
        let p = view.current_project(&projects);
        let mut cards = super::super::search::build_node_catalog(&p);
        view.plugins.decorate(&p, &mut cards);
        for card in cards.iter().filter(|m| ids.contains(&m.id)) {
            assert_eq!(card.attention, Some(t::PLUGIN_CROSSING_CARD.to_string()));
            assert!(card.enabled && card.confirmed);
        }

        // An edit that changes nothing about it, and opening the workflow again, tell nothing new.
        view.toast = None;
        let mut moved = view.current_project(&projects);
        moved.graph.set_node_xy(&ids[0], [500, 500]);
        view.commit_candidate_edit(moved, &projects);
        view.plugin_frame(core, &projects);
        assert_eq!(view.toast, None);
        view.toggle_node_with_consent(&ids[1], Some(false), &projects);
        view.plugin_frame(core, &projects);
        assert!(view.plugins.crossing.1.is_empty() && view.toast.is_none());
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn an_update_from_settings_leaves_the_nodes_that_ran_the_program_on() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let core = link.backend().core();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let mut projects = super::super::tests::sample_projects();
        let ids = both_sides(&entry, &mut projects.saved[0]);
        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.plugin_frame(core, &projects);
        view.toggle_node_with_consent(&ids[0], Some(true), &projects);
        // The new version's file has another name, which every node of the program names.
        let mut program = Candidate::example();
        program.manifest.version = "2".into();
        program.manifest.program = "renamed.exe".into();
        let updated = core.install_plugin(&program, Some(&entry)).unwrap().entry;
        view.toast = None;
        view.sync_plugin_event(&PluginsEvent::Updated { entry: updated.clone(), cleanup_error: None }, &projects);
        assert_eq!(updated.manifest.version, "2");
        assert_eq!(view.toast, None);
        let p = view.current_project(&projects);
        assert!(p.graph.node_is_enabled_in_graph(&ids[0]));
        assert!(!p.graph.node_is_enabled_in_graph(&ids[1]), "it was off");
        assert!(core.plugin_status(&p).is_empty());
        for id in &ids {
            let node = p.graph.nodes.iter().find(|n| n.id == *id).unwrap();
            assert_eq!(node.settings["command"], "renamed.exe");
        }

        // One that can't go on is off afterwards, and the user hears why.
        let mut unwired = p;
        unwired.graph.edges.retain(|edge| edge.from[0] != ids[0]);
        view.commit_candidate_edit(unwired, &projects);
        let reverted = core.install_plugin(&Candidate::example(), Some(&updated)).unwrap().entry;
        view.sync_plugin_event(&PluginsEvent::Updated { entry: reverted, cleanup_error: None }, &projects);
        assert_eq!(view.toast.as_ref().unwrap().message, t::PLUGIN_ONE_WIRE.to_string());
        let p = view.current_project(&projects);
        let node = p.graph.nodes.iter().find(|n| n.id == ids[0]).unwrap();
        assert_eq!(node.explicit_enabled(), Some(false));
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn a_damaged_copy_is_chosen_without_a_question_and_warns() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (dir, link) = setup();
        let core = link.backend().core();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let registry = dir.path().join("plugins/registry.json");
        let text = std::fs::read_to_string(&registry).unwrap();
        std::fs::write(&registry, text.replace(&entry.sha256, "")).unwrap();
        let entry = core.plugins().unwrap().remove(0);
        assert_eq!(entry.sha256, "");

        let mut projects = super::super::tests::sample_projects();
        let id = projects.saved[0].graph.add_node("core.plugin", [300, 400]).unwrap();
        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.selected_node = Some(id.clone());
        view.plugins.command = Some(Command::Bind { entry: entry.clone(), declared_node: None });
        view.plugin_frame(core, &projects);
        assert!(view.pending_consent.is_none());
        assert_eq!(view.toast.as_ref().unwrap().message, t::PLUGIN_DAMAGED.to_string());
        let p = view.current_project(&projects);
        let node = p.graph.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(node.settings["pluginId"], "org.astarot.prefix");
        assert_eq!(node.explicit_enabled(), Some(false));

        core.remove_plugin(&entry).unwrap();
        view.sync_plugin_event(&PluginsEvent::Removed(entry), &projects);
        assert!(core.plugins().unwrap().is_empty());
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn a_program_registered_before_permission_was_asked_for_asks_once() {
        let (dir, link) = setup();
        let core = link.backend().core();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        for folder in std::fs::read_dir(dir.path().join("plugins")).unwrap().flatten() {
            let _ = std::fs::remove_file(folder.path().join("allowed"));
        }
        let mut projects = super::super::tests::sample_projects();
        let ids = both_sides(&entry, &mut projects.saved[0]);
        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.plugin_frame(core, &projects);
        view.toggle_node_with_consent(&ids[0], Some(true), &projects);
        let asked = view.pending_consent.take().expect("the question").plugin.unwrap();
        assert_eq!(
            asked,
            PluginConsent::Allow {
                entry: entry.clone(),
                turn_on: true,
                declared_node: None,
            }
        );
        assert!(!view.current_project(&projects).graph.node_is_enabled_in_graph(&ids[0]));
        view.allow_plugin(&ids[0], asked, &projects);
        view.toggle_node_with_consent(&ids[1], Some(true), &projects);
        assert!(view.pending_consent.is_none());
        let p = view.current_project(&projects);
        assert!(ids.iter().all(|id| p.graph.node_is_enabled_in_graph(id)));
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn plugin_display_defers_copy_checks_until_a_later_frame() {
        let (_dir, link) = setup();
        let mut projects = super::super::tests::sample_projects();
        let mut view = super::super::NodeGraphView::new();
        let p = &mut projects.saved[0];
        let id = p.graph.add_node("core.plugin", [300, 400]).unwrap();
        let n = p.graph.nodes.iter_mut().find(|n| n.id == id).unwrap();
        n.settings.insert("pluginId".into(), "missing".into());
        view.open_plan(1, &projects);
        let core = link.backend().core();
        view.plugin_frame(core, &projects);
        assert!(view.plugins.unavailable.is_empty(), "copy checked inline");
        let start = std::time::Instant::now();
        while !view.plugins.unavailable.contains_key(&id) {
            assert!(start.elapsed().as_secs() < 2);
            view.plugin_frame(core, &projects);
            std::thread::yield_now();
        }
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn reconsent_preserves_selected_v2_declared_node() {
        let (dir, link) = setup();
        let core = link.backend().core();
        let src = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "v2.exe" } else { "v2" };
        let manifest = serde_json::json!({
            "id": "org.example.v2reconsent",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [
                {"id": "first", "name": "Node A", "description": "", "category": "transform", "kind": "text.final"},
                {"id": "second", "name": "Node B", "description": "", "category": "extension", "kind": "text.final"}
            ]
        });
        std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(src.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
        let entry = core
            .install_plugin(&Candidate::read(src.path()).unwrap(), None)
            .unwrap()
            .entry;
        // Simulate missing permission so selecting Node B requires re-consent.
        for folder in std::fs::read_dir(dir.path().join("plugins")).unwrap().flatten() {
            let _ = std::fs::remove_file(folder.path().join("allowed"));
        }

        let mut projects = super::super::tests::sample_projects();
        let id = projects.saved[0].graph.add_node("core.plugin", [300, 400]).unwrap();
        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.selected_node = Some(id.clone());
        view.plugins.command = Some(Command::Bind {
            entry: entry.clone(),
            declared_node: Some("second".into()),
        });
        view.plugin_frame(core, &projects);

        let asked = view
            .pending_consent
            .take()
            .expect("re-consent question")
            .plugin
            .unwrap();
        assert_eq!(
            asked,
            PluginConsent::Allow {
                entry,
                turn_on: false,
                declared_node: Some("second".into()),
            }
        );
        view.allow_plugin(&id, asked, &projects);

        let p = view.current_project(&projects);
        let node = p.graph.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(node.settings["pluginId"], "org.example.v2reconsent");
        assert_eq!(node.settings["pluginNodeId"], "second");
        assert_eq!(node.explicit_enabled(), Some(false));
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn choosing_a_registered_plugin_from_add_dialog_places_prebound_node_off_with_adr028_title() {
        use super::super::card_frame::PortDirection;
        use super::super::catalog::{AddDialogAction, AddDialogMode, LinkReleaseFilter, PluginNodeChoice};
        use astarot_core::controller::messages::plan::free_graph::PortKind;
        let _lang = astarot_i18n::testing::use_language("ja");
        let (_dir, link) = setup();
        let core = link.backend().core();
        let src = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "multi.exe" } else { "multi" };
        let manifest = serde_json::json!({
            "id": "org.example.direct",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [
                {"id": "clean", "name": "整形ツール", "description": "文を整える", "category": "transform", "kind": "text.final"}
            ]
        });
        std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(src.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
        let entry = core.install_plugin(&Candidate::read(src.path()).unwrap(), None).unwrap().entry;

        let projects = super::super::tests::sample_projects();
        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.plugin_frame(core, &projects);
        let choice = PluginNodeChoice {
            entry: entry.clone(),
            declared_node: Some("clean".into()),
        };

        // 1. DirectPlace places a pre-bound, OFF node with ADR-028 card title.
        view.apply_add_dialog_action(
            AddDialogAction::ChoosePlugin {
                choice: choice.clone(),
                mode: AddDialogMode::DirectPlace([320, 240]),
            },
            &projects,
            false,
            true,
        );
        let placed_id = view.selected_node.clone().expect("placed node selected");
        let p = view.current_project(&projects);
        let node = p.graph.nodes.iter().find(|n| n.id == placed_id).unwrap();
        assert_eq!(node.kind, "core.plugin");
        assert_eq!(node.settings["pluginId"], "org.example.direct");
        assert_eq!(node.settings["pluginNodeId"], "clean");
        assert_eq!(node.explicit_enabled(), Some(false));
        let mut cards = super::super::search::build_node_catalog(&p);
        view.plugins.decorate(&p, &mut cards);
        let card = cards.iter().find(|m| m.id == placed_id).unwrap();
        assert_eq!(card.title, "文の変換（整形ツール）");

        // 2. LinkRelease places a pre-bound node and wires it automatically while staying OFF.
        view.apply_add_dialog_action(
            AddDialogAction::ChoosePlugin {
                choice,
                mode: AddDialogMode::LinkRelease(LinkReleaseFilter {
                    from_node: "in.chat".into(),
                    from_port: "text".into(),
                    dragged_from: PortDirection::Out,
                    port_kind: PortKind::Text,
                    drop_graph_xy: [500, 240],
                }),
            },
            &projects,
            false,
            true,
        );
        let wired_id = view.selected_node.clone().expect("wired node selected");
        assert_ne!(wired_id, placed_id);
        let p2 = view.current_project(&projects);
        let wired = p2.graph.nodes.iter().find(|n| n.id == wired_id).unwrap();
        assert_eq!(wired.settings["pluginId"], "org.example.direct");
        assert_eq!(wired.settings["pluginNodeId"], "clean");
        assert_eq!(wired.explicit_enabled(), Some(false));
        assert!(
            p2.graph
                .edges
                .iter()
                .any(|e| e.from == ["in.chat", "text"] && e.to == [wired_id.as_str(), "text"])
        );
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn transient_plugin_list_error_is_not_cached_as_empty_and_recovers() {
        let (dir, link) = setup();
        let core = link.backend().core();
        let _entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let reg_path = dir.path().join("plugins/registry.json");
        let backup_path = dir.path().join("plugins/registry.json.bak");
        std::fs::rename(&reg_path, &backup_path).unwrap();
        std::fs::create_dir(&reg_path).unwrap();

        let mut panel = Panel {
            core: Arc::downgrade(core),
            ..Default::default()
        };
        assert!(panel.cached_entries().is_empty());
        assert!(panel.entries.is_none(), "load error must not be cached as Some([])");
        assert!(panel.entries_failed_at.is_some());

        // Restore registry.json; after cooldown elapses, cached_entries() recovers.
        std::fs::remove_dir(&reg_path).unwrap();
        std::fs::rename(&backup_path, &reg_path).unwrap();
        panel.entries_failed_at = Some(
            std::time::Instant::now()
                .checked_sub(ENTRIES_RETRY_INTERVAL + std::time::Duration::from_millis(10))
                .unwrap_or_else(std::time::Instant::now),
        );
        let recovered = panel.cached_entries();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].manifest.id, "org.astarot.prefix");
        assert!(panel.entries.is_some());
        assert!(panel.entries_failed_at.is_none());

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn decorate_resolves_plugin_card_title_on_startup_and_after_sync_invalidation() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let (_dir, link) = setup();
        let core = link.backend().core();
        let src = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "startup.exe" } else { "startup" };
        let manifest = serde_json::json!({
            "id": "org.example.startup",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [
                {"id": "polish", "name": "整形ツール", "description": "文を整える", "category": "transform", "kind": "text.final"}
            ]
        });
        std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(src.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
        let entry = core.install_plugin(&Candidate::read(src.path()).unwrap(), None).unwrap().entry;

        let mut projects = super::super::tests::sample_projects();
        let id = projects.saved[0].graph.add_node("core.plugin", [240, 240]).unwrap();
        entry.bind_node(&mut projects.saved[0], &id, Some("polish")).unwrap();

        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.plugin_frame(core, &projects);
        // Without ever opening the Add Node dialog or inspector, decorate resolves the card title.
        let p = view.current_project(&projects);
        let mut cards = super::super::search::build_node_catalog(&p);
        view.plugins.decorate(&p, &mut cards);
        let card = cards.iter().find(|m| m.id == id).unwrap();
        assert_eq!(card.title, "文の変換（整形ツール）");
        assert!(card.search_blob.contains("整形ツール"));

        // After sync_plugin_event invalidates the cache, decorate reloads and keeps the title.
        view.sync_plugin_event(&PluginsEvent::Allowed(entry), &projects);
        assert!(view.plugins.entries.is_none());
        let mut cards_after = super::super::search::build_node_catalog(&p);
        view.plugins.decorate(&p, &mut cards_after);
        let card_after = cards_after.iter().find(|m| m.id == id).unwrap();
        assert_eq!(card_after.title, "文の変換（整形ツール）");
        assert!(card_after.search_blob.contains("整形ツール"));

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn example_plugin_inspector_edits_save_per_workflow_and_pass_to_runtime_without_reconsent() {
        use cpui::{Context, Offscreen, accesskit::Role};
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let core = link.backend().core().clone();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;

        // Build two separate saved workflows using the bundled example plugin.
        let make_wired = |name: &str| {
            let mut p = core.default_project().duplicate(name.into());
            let pid = p.graph.add_node("core.plugin", [300, 400]).unwrap();
            let out = p.graph.add_node("core.file.srt", [600, 400]).unwrap();
            p.graph.connect_ports("in.chat", "text", &pid, "text").unwrap();
            p.graph.connect_ports(&pid, "text", &out, "text").unwrap();
            entry.bind(&mut p, &pid).unwrap();
            let mut p = core.save_project(p).unwrap();
            core.enable_plugin(&mut p, &pid).unwrap();
            let p = core.save_project(p).unwrap();
            (p, pid)
        };
        let (p1, id1) = make_wired("Flow One");
        let (p2, id2) = make_wired("Flow Two");
        let mut projects = super::super::tests::sample_projects();
        projects.default = core.default_project();
        projects.saved = vec![p1.clone(), p2.clone()];
        projects.active = Some(p1.clone());

        let mut view = super::super::NodeGraphView::new();
        view.open_plan(p1.id, &projects);
        view.selected_node = Some(id1.clone());
        view.plugin_frame(&core, &projects);

        // Render the plugin inspector offscreen (both wide and narrow) and verify all declared controls exist.
        struct InspectorHarness {
            panel: Panel,
            project: Project,
            meta: NodeMeta,
            theme: SegalTheme,
            width: f32,
        }
        impl cpui::App for InspectorHarness {
            fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
                let rows = InspectorRowLayout::new(&self.theme, self.width < 400.0);
                let mut action = None;
                self.panel.show(ui, &self.theme, &rows, self.width, &self.project, &self.meta, true, &mut action);
            }
        }
        let cards = super::super::search::build_node_catalog(&p1);
        let meta1 = cards.into_iter().find(|c| c.id == id1).unwrap();
        let mut harness = InspectorHarness {
            panel: Panel {
                core: Arc::downgrade(&core),
                ..Default::default()
            },
            project: p1.clone(),
            meta: meta1,
            theme: SegalTheme::lilac(),
            width: 480.0,
        };
        let mut ctx = Context::new(harness.theme.to_cpui_theme());
        let mut wide = Offscreen::new(520.0, 900.0, 1.0).unwrap();
        let _ = ctx.frame(&mut wide, &mut harness);
        let labels: Vec<(Role, String)> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| Some((n.role(), n.label()?.to_owned())))
            .collect();
        assert!(labels.iter().any(|(r, l)| *r == Role::TextInput && l == "Prefix text"), "{labels:?}");
        assert!(labels.iter().any(|(_, l)| l == "Repeat count"), "{labels:?}");
        assert!(labels.iter().any(|(r, l)| *r == Role::Switch && l == "Uppercase"), "{labels:?}");
        assert!(labels.iter().any(|(_, l)| l == "Placement"), "{labels:?}");

        // Narrow window layout stacks cleanly without panicking.
        harness.width = 280.0;
        let mut narrow = Offscreen::new(300.0, 900.0, 1.0).unwrap();
        let _ = ctx.frame(&mut narrow, &mut harness);

        // Toggle the "Uppercase" switch via UI click -> emits Command::SetParam with no consent modal.
        harness.width = 480.0;
        let _ = ctx.frame(&mut wide, &mut harness);
        let switch_bounds = ctx
            .accessibility()
            .nodes
            .iter()
            .find_map(|(_, n)| (n.role() == Role::Switch && n.label() == Some("Uppercase")).then(|| n.bounds()).flatten())
            .expect("Uppercase switch bounds");
        let pos = (((switch_bounds.x0 + switch_bounds.x1) * 0.5) as f32, ((switch_bounds.y0 + switch_bounds.y1) * 0.5) as f32);
        ctx.input.pointer = Some(pos);
        let _ = ctx.frame(&mut wide, &mut harness);
        ctx.input.pressed = true;
        ctx.input.down = true;
        let _ = ctx.frame(&mut wide, &mut harness);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        let _ = ctx.frame(&mut wide, &mut harness);
        ctx.input.released = false;
        let _ = ctx.frame(&mut wide, &mut harness);
        assert!(matches!(
            harness.panel.command,
            Some(Command::SetParam { ref key, ref value, .. }) if key == "uppercase" && *value == serde_json::json!(true)
        ));

        // Feed the UI commands through NodeGraphViewState::plugin_frame -> save -> run in core!
        view.plugins.command = harness.panel.command.take();
        view.plugin_frame(&core, &projects);
        assert!(view.pending_consent.is_none(), "param edit must not ask for re-consent");
        view.plugins.command = Some(Command::SetParam {
            entry: entry.clone(),
            key: "prefix".into(),
            value: serde_json::json!("[UI-1] "),
        });
        view.plugin_frame(&core, &projects);
        view.plugins.command = Some(Command::SetParam {
            entry: entry.clone(),
            key: "repeat".into(),
            value: serde_json::json!(2),
        });
        view.plugin_frame(&core, &projects);
        let run_chat_srt = |plan: &Project, input: &str, expected: &str| -> String {
            let out_dir = tempfile::tempdir().unwrap();
            assert!(core.select_project(plan.clone(), core.delivery_epoch()));
            core.start_files(plan, out_dir.path(), core.delivery_epoch()).unwrap();
            core.process_message(
                &astarot_core::controller::messages::CHAT,
                input,
                None,
                None,
                None,
                None,
            );
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let content = loop {
                core.stop_files();
                if let Some(srt_path) = std::fs::read_dir(out_dir.path())
                    .unwrap()
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| p.to_string_lossy().ends_with("chat.srt"))
                    && let Ok(text) = std::fs::read_to_string(&srt_path)
                    && text.contains(expected)
                {
                    break text;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for chat.srt containing '{expected}'"
                );
                std::thread::sleep(Duration::from_millis(20));
            };
            content
        };

        let saved_p1 = core.save_project(view.current_project(&projects)).unwrap();
        projects.saved[0] = saved_p1.clone();
        assert!(run_chat_srt(&saved_p1, "hello", "[UI-1] [UI-1] HELLO").contains("[UI-1] [UI-1] HELLO"));

        // Workflow 2 remains completely independent with its own parameter values.
        view.open_plan(p2.id, &projects);
        view.selected_node = Some(id2.clone());
        view.plugins.command = Some(Command::SetParam {
            entry: entry.clone(),
            key: "prefix".into(),
            value: serde_json::json!(" [END]"),
        });
        view.plugin_frame(&core, &projects);
        view.plugins.command = Some(Command::SetParam {
            entry,
            key: "position".into(),
            value: serde_json::json!("end"),
        });
        view.plugin_frame(&core, &projects);
        assert!(view.pending_consent.is_none());
        let saved_p2 = core.save_project(view.current_project(&projects)).unwrap();
        assert!(run_chat_srt(&saved_p2, "hello", "hello [END]").contains("hello [END]"));

        // Reset command restores defaults on workflow 2.
        projects.saved[1] = saved_p2;
        view.session = None;
        view.open_plan(p2.id, &projects);
        view.selected_node = Some(id2);
        view.plugins.command = Some(Command::ResetParams);
        view.plugin_frame(&core, &projects);
        let reset_p2 = core.save_project(view.current_project(&projects)).unwrap();
        assert!(run_chat_srt(&reset_p2, "hello", "[ASTAROT] hello").contains("[ASTAROT] hello"));

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn inspector_renders_all_five_param_types_including_float_and_consent_lists_bundled_files() {
        use cpui::{Context, Offscreen, accesskit::Role};

        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let core = link.backend().core().clone();
        let src = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "five.exe" } else { "five" };
        let dict = b"alpha\tbeta\n";
        let dict_hash = "1778ba8613711587f5da4d0db683e4d5b32e2cfe45f520ac755e5fc0866edb22";
        std::fs::create_dir_all(src.path().join("data")).unwrap();
        std::fs::write(src.path().join("data/dict.tsv"), dict).unwrap();
        std::fs::write(src.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
        let manifest = serde_json::json!({
            "id": "org.example.allfive",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [{
                "id": "n1",
                "name": "AllFive",
                "kind": "text.final",
                "params": [
                    {"key": "s", "label": "Text Param", "type": "string", "default": "abc", "max_length": 16},
                    {"key": "i", "label": "Int Param", "type": "int", "default": 3, "min": 0, "max": 10, "step": 1},
                    {"key": "f", "label": "Float Param", "type": "float", "default": 0.25, "min": 0.0, "max": 1.0, "step": 0.25},
                    {"key": "b", "label": "Bool Param", "type": "bool", "default": false},
                    {"key": "c", "label": "Select Param", "type": "select", "default": "x", "options": [{"value": "x", "label": "X"}, {"value": "y", "label": "Y"}]}
                ]
            }],
            "files": [{"path": "data/dict.tsv", "sha256": dict_hash}]
        });
        std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
        let candidate = Candidate::read(src.path()).unwrap();

        // Consent body lists both declared nodes and bundled files.
        struct ConsentHarness {
            consent: PluginConsent,
            checks: Vec<bool>,
            theme: SegalTheme,
        }
        impl cpui::App for ConsentHarness {
            fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
                let _ = super::super::catalog::show_plugin_consent_body(
                    ui,
                    &self.theme,
                    None,
                    &self.consent,
                    &mut self.checks,
                );
            }
        }
        let mut consent_app = ConsentHarness {
            consent: PluginConsent::Register {
                program: candidate.clone(),
                replace: None,
            },
            checks: Vec::new(),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(consent_app.theme.to_cpui_theme());
        let mut screen = Offscreen::new(540.0, 900.0, 1.0).unwrap();
        let _ = ctx.frame(&mut screen, &mut consent_app);
        let consent_texts: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(consent_texts.iter().any(|s| s.contains("Bundled files")), "{consent_texts:?}");
        assert!(consent_texts.iter().any(|s| s.contains("data/dict.tsv")), "{consent_texts:?}");

        // Install and render all 5 parameter types in the inspector.
        let entry = core.install_plugin(&candidate, None).unwrap().entry;
        let mut p = core.default_project().duplicate("AllFivePlan".into());
        let nid = p.graph.add_node("core.plugin", [200, 200]).unwrap();
        entry.bind_node(&mut p, &nid, Some("n1")).unwrap();
        let cards = super::super::search::build_node_catalog(&p);
        let meta = cards.into_iter().find(|c| c.id == nid).unwrap();

        struct FiveHarness {
            panel: Panel,
            project: Project,
            meta: NodeMeta,
            theme: SegalTheme,
        }
        impl cpui::App for FiveHarness {
            fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
                let rows = InspectorRowLayout::new(&self.theme, false);
                let mut action = None;
                self.panel.show(ui, &self.theme, &rows, 480.0, &self.project, &self.meta, true, &mut action);
            }
        }
        let mut five_app = FiveHarness {
            panel: Panel {
                core: Arc::downgrade(&core),
                ..Default::default()
            },
            project: p,
            meta,
            theme: SegalTheme::lilac(),
        };
        let mut ctx2 = Context::new(five_app.theme.to_cpui_theme());
        let _ = ctx2.frame(&mut screen, &mut five_app);
        let labels: Vec<(Role, String)> = ctx2
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| Some((n.role(), n.label()?.to_owned())))
            .collect();
        for expected in ["Text Param", "Int Param", "Float Param", "Bool Param", "Select Param"] {
            assert!(
                labels.iter().any(|(_, l)| l == expected),
                "missing control '{expected}' in {labels:?}"
            );
        }
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }
}
