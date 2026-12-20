use super::{
    GraphToast, NodeGraphViewState, NodeMeta, Projects, ReadoutTone, catalog::NodeCardState,
    inspector::InspectorRowLayout,
};
use astarot_core::{
    controller::{Core, messages::plan::Project},
    plugin::{Entry, Fault},
};
use astarot_i18n::keys::node_graph::stage2 as t;
use astarot_platform::{DialogKey, DialogOutcome, DialogService, PickKind, PickRequest};
use std::sync::{Arc, Weak};

#[derive(Debug, Default)]
pub(super) struct Panel {
    pub(super) core: Weak<Core>,
    entries: Option<Vec<Entry>>,
    command: Option<Command>,
    picker: Option<(u64, String, Option<Entry>)>,
    deleting: Option<Entry>,
    checked: Option<(u64, u64, std::time::Instant)>,
    invalid: Vec<String>,
    unavailable: std::collections::HashMap<String, String>,
}
#[derive(Debug)]
enum Command {
    Pick(Option<Entry>),
    Sample,
    Bind(Entry),
    Delete(Entry),
}
fn reason(f: Fault) -> String {
    match f {
        Fault::Permission => t::PLUGIN_INVALID_GRANT,
        Fault::Size => t::PLUGIN_SIZE,
        Fault::Timeout => t::PLUGIN_TIMEOUT,
        Fault::Exit => t::PLUGIN_EXIT,
        Fault::Output => t::PLUGIN_OUTPUT,
        Fault::Stopped => t::PLUGIN_STOPPED,
        Fault::Busy => t::PLUGIN_BUSY,
    }
    .to_string()
}
impl Panel {
    pub(super) fn decorate(&self, p: &Project, cards: &mut [NodeMeta]) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        for m in cards.iter_mut().filter(|m| m.kind == "core.plugin") {
            let cause = if let Some(message) = self.unavailable.get(&m.id) {
                m.enabled = false;
                Some(message.clone())
            } else if self.invalid.contains(&m.id)
                || core.plugin_fault(p.id, &m.id) == Some(Fault::Permission)
            {
                m.enabled = false;
                Some(t::PLUGIN_INVALID_GRANT.to_string())
            } else {
                core.plugin_fault(p.id, &m.id).map(reason).or_else(|| {
                    if m.enabled {
                        return None;
                    }
                    Some(
                        if m.summary == t::SUMMARY_PLUGIN_UNSET.to_string() {
                            t::PLUGIN_UNAVAILABLE
                        } else {
                            t::PLUGIN_MISSING
                        }
                        .to_string(),
                    )
                })
            };
            if let Some(cause) = cause {
                m.card_state = NodeCardState::SelfOff;
                m.status_line = format!("{cause} ・ {}", m.summary);
            }
        }
    }
    pub(super) fn show(
        &mut self,
        ui: &mut cpui::Ui<'_>,
        rows: &InspectorRowLayout<'_>,
        p: &Project,
        m: &NodeMeta,
        enabled: bool,
    ) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        let locked = !enabled || self.picker.is_some();
        let entries = self
            .entries
            .get_or_insert_with(|| core.plugins().unwrap_or_default());
        let selected = p
            .graph
            .nodes
            .iter()
            .find(|n| n.id == m.id)
            .and_then(|n| n.settings.get("pluginId"));
        rows.section(ui, &t::PLUGIN_RUN.to_string(), |ui| {
            rows.info_row(ui, &t::PLUGIN_COMMAND.to_string(), &m.summary);
            rows.info_row(
                ui,
                &t::PLUGIN_ACCESS.to_string(),
                &if m.enabled {
                    t::PLUGIN_READY
                } else {
                    t::PLUGIN_MISSING
                }
                .to_string(),
            );
            let log = core
                .plugin_fault(p.id, &m.id)
                .map(reason)
                .unwrap_or_else(|| t::PLUGIN_NONE.to_string());
            rows.info_row(ui, &t::PLUGIN_LOG.to_string(), &log);
            rows.divider(ui);
            let mut row = |id, label: &str, button: astarot_i18n::Key| {
                rows.action_row(
                    ui,
                    id,
                    label,
                    None,
                    &button.to_string(),
                    None,
                    false,
                    locked,
                )
                .clicked()
            };
            if row("register-plugin", "plugin.json", t::PLUGIN_CHOOSE) {
                self.command = Some(Command::Pick(None))
            }
            if !entries
                .iter()
                .any(|e| e.manifest.id == "org.astarot.prefix")
                && row(
                    "plugin-example",
                    &t::PLUGIN_EXAMPLE.to_string(),
                    t::PLUGIN_REGISTER,
                )
            {
                self.command = Some(Command::Sample)
            }
            for e in entries {
                ui.key(("plugin-entry", &e.manifest.id), |ui| {
                    rows.divider(ui);
                    let button =
                        |ui: &mut cpui::Ui<'_>, id, label: &str, action: astarot_i18n::Key| {
                            rows.action_row(
                                ui,
                                id,
                                label,
                                None,
                                &action.to_string(),
                                None,
                                false,
                                locked,
                            )
                            .clicked()
                        };
                    if button(ui, "bind", &e.manifest.id, t::PLUGIN_USE) {
                        self.command = Some(Command::Bind(e.clone()));
                    }
                    if selected.is_some_and(|s| s == &e.manifest.id) {
                        if e.manifest.id != "org.astarot.prefix"
                            && button(ui, "update", &e.manifest.version, t::PLUGIN_REPLACE)
                        {
                            self.command = Some(Command::Pick(Some(e.clone())))
                        }
                        let confirming = self.deleting.as_ref() == Some(e);
                        if button(
                            ui,
                            "delete",
                            &e.manifest.program,
                            if confirming {
                                t::PLUGIN_DELETE_CONFIRM
                            } else {
                                t::PLUGIN_REMOVE
                            },
                        ) {
                            if confirming {
                                self.command = Some(Command::Delete(e.clone()));
                                self.deleting = None
                            } else {
                                self.deleting = Some(e.clone())
                            }
                        }
                        if confirming && button(ui, "cancel", &e.manifest.id, t::CONSENT_CANCEL) {
                            self.deleting = None
                        }
                    }
                });
            }
        });
        if !m.enabled {
            ui.text(t::PLUGIN_WIRE).w_fill();
        }
    }
}
impl NodeGraphViewState {
    pub(super) fn plugin_warning(&mut self, message: String) {
        self.toast = Some(GraphToast {
            tone: ReadoutTone::Warning,
            message,
            can_undo: false,
            undo_target: None,
        });
    }
    pub(crate) fn plugin_frame(
        &mut self,
        core: &Arc<Core>,
        dialogs: &dyn DialogService,
        projects: &Projects,
    ) {
        self.plugins.core = Arc::downgrade(core);
        let seq = self
            .drafts
            .get(&self.current_plan_id)
            .map_or(0, |d| d.edit_seq);
        if self.plugins.checked.is_none_or(|(id, last, at)| {
            id != self.current_plan_id || seq != last || at.elapsed().as_secs() >= 1
        }) {
            self.plugins.checked = Some((self.current_plan_id, seq, std::time::Instant::now()));
            let project = self.current_project(projects);
            self.plugins.invalid = core.invalid_plugin_nodes(&project);
            self.plugins.unavailable.clear();
            for node in project.graph.nodes.iter().filter(|n| {
                n.kind == "core.plugin" && !project.graph.node_is_enabled_in_graph(&n.id)
            }) {
                if let Err(error) = core.plugin_proposal(&project, &node.id) {
                    let reason = match error.kind() {
                        std::io::ErrorKind::NotFound => t::PLUGIN_UNAVAILABLE,
                        std::io::ErrorKind::InvalidData => t::PLUGIN_HASH,
                        _ => continue,
                    };
                    self.plugins
                        .unavailable
                        .insert(node.id.clone(), reason.to_string());
                }
            }
        }
        let key = DialogKey::new("node-plugin");
        let Some(id) = self.selected_node.clone() else {
            self.plugins.command = None;
            return;
        };
        let result = if let Some(outcome) = dialogs.take_outcome(&key) {
            let Some((plan, node, replace)) = self.plugins.picker.take() else {
                return;
            };
            if plan != self.current_plan_id || node != id {
                return;
            }
            match outcome {
                DialogOutcome::Cancelled => return,
                DialogOutcome::Picked(paths) if paths.len() == 1 => core
                    .install_plugin(Some(&paths[0]), replace.as_ref())
                    .map(Some),
                _ => Err(std::io::ErrorKind::InvalidInput.into()),
            }
        } else {
            match self.plugins.command.take() {
                None => return,
                Some(Command::Pick(replace)) => {
                    if dialogs
                        .request(key, PickRequest::new(PickKind::Folder))
                        .is_ok()
                    {
                        self.plugins.picker = Some((self.current_plan_id, id, replace));
                    } else {
                        self.plugin_warning(t::PLUGIN_INVALID.to_string())
                    }
                    return;
                }
                Some(Command::Sample) => core.install_plugin(None, None).map(Some),
                Some(Command::Bind(e)) => Ok(Some(e)),
                Some(Command::Delete(e)) => core.remove_plugin(&e).map(|_| None),
            }
        };
        self.plugins.entries = None;
        self.plugins.checked = None;
        let mut p = self.current_project(projects);
        match result {
            Ok(Some(entry)) if entry.bind(&mut p, &id).is_ok() => {
                self.commit_candidate_edit(p, projects)
            }
            Ok(None) => {
                let _ = p.graph.set_node_enabled(&id, false);
                self.commit_candidate_edit(p, projects)
            }
            _ => self.plugin_warning(t::PLUGIN_INVALID.to_string()),
        }
    }
}
