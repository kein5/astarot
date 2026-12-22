use super::{
    GraphToast, NodeGraphViewState, NodeMeta, Projects, ReadoutTone, catalog::NodeCardState,
    inspector::InspectorRowLayout,
};
use astarot_core::{
    controller::{Core, messages::plan::Project},
    plugin::{Entry, Fault, Installation, PluginStatus},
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
    checked: Option<((u64, u64, u64), std::time::Instant)>,
    checking: Option<std::thread::JoinHandle<PluginStatus>>,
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
                Some(message.clone())
            } else if self.invalid.contains(&m.id)
                || core.plugin_fault(p.id, &m.id) == Some(Fault::Permission)
            {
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
            // Its permission is kept on the device and not in the workflow.
            m.confirmed = cause.is_none();
            if let Some(cause) = cause {
                m.card_state = NodeCardState::SelfOff;
                m.attention = Some(cause.clone());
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
            let access = if let Some(cause) = self.unavailable.get(&m.id) {
                cause.clone()
            } else if self.invalid.contains(&m.id) {
                t::PLUGIN_INVALID_GRANT.to_string()
            } else if let Some(fault) = core.plugin_fault(p.id, &m.id) {
                reason(fault)
            } else if m.enabled {
                t::PLUGIN_READY.to_string()
            } else {
                t::PLUGIN_MISSING.to_string()
            };
            rows.info_row(ui, &t::PLUGIN_ACCESS.to_string(), &access);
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
        self.tell(GraphToast {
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
        let revision = self
            .drafts
            .get(&self.current_plan_id)
            .map(|d| d.project.revision)
            .or_else(|| {
                projects
                    .saved
                    .iter()
                    .find(|p| p.id == self.current_plan_id)
                    .map(|p| p.revision)
            })
            .unwrap_or(projects.default.revision);
        let version = (self.current_plan_id, revision, seq);
        if self
            .plugins
            .checked
            .is_some_and(|(last, _)| last != version)
        {
            self.plugins.checked = None;
            self.plugins.invalid.clear();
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
                && let Ok(status) = result
            {
                self.plugins.invalid = status.invalid;
                self.plugins.unavailable = status
                    .unavailable
                    .into_iter()
                    .map(|(id, kind)| {
                        let label = if kind == std::io::ErrorKind::InvalidData {
                            t::PLUGIN_HASH
                        } else {
                            t::PLUGIN_UNAVAILABLE
                        };
                        (id, label.to_string())
                    })
                    .collect();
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
                self.plugins.invalid.clear();
                self.plugins.unavailable.clear();
            }
        }
        let key = DialogKey::new("node-plugin");
        let outcome = dialogs.take_outcome(&key);
        if outcome.is_some()
            && self.plugins.picker.as_ref().is_some_and(|(plan, node, _)| {
                *plan != self.current_plan_id || self.selected_node.as_ref() != Some(node)
            })
        {
            self.plugins.picker = None;
            self.plugins.command = None;
            if !matches!(outcome, Some(DialogOutcome::Cancelled)) {
                self.plugin_warning(t::PLUGIN_SELECTION_CHANGED.to_string());
            }
            return;
        }
        let Some(id) = self.selected_node.clone() else {
            self.plugins.command = None;
            return;
        };
        let result = if let Some(outcome) = outcome {
            let Some((_, _, replace)) = self.plugins.picker.take() else {
                return;
            };
            match outcome {
                DialogOutcome::Cancelled => return,
                DialogOutcome::Picked(paths) if paths.len() == 1 => core
                    .install_plugin_with_status(Some(&paths[0]), replace.as_ref())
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
                Some(Command::Sample) => core.install_plugin_with_status(None, None).map(Some),
                Some(Command::Bind(entry)) => Ok(Some(Installation {
                    entry,
                    cleanup_error: None,
                })),
                Some(Command::Delete(e)) => core.remove_plugin(&e).map(|_| None),
            }
        };
        self.finish_plugin_command(&id, projects, result);
    }

    fn finish_plugin_command(
        &mut self,
        id: &str,
        projects: &Projects,
        result: std::io::Result<Option<Installation>>,
    ) {
        self.plugins.entries = None;
        self.plugins.checked = None;
        let mut p = self.current_project(projects);
        match result {
            Ok(Some(installed)) if installed.entry.bind(&mut p, id).is_ok() => {
                self.commit_candidate_edit(p, projects);
                if installed.cleanup_error.is_some() {
                    self.plugin_warning(t::PLUGIN_CLEANUP_PENDING.to_string());
                }
            }
            Ok(None) => {
                let _ = p.graph.set_node_enabled(id, false);
                self.commit_candidate_edit(p, projects)
            }
            _ => self.plugin_warning(t::PLUGIN_INVALID.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_link::{CoreLink, Hooks};
    use astarot_core::config::{Environment, Platform};
    use astarot_platform::{MAIN_WINDOW_SCOPE, QueuedDialogs};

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
        view.current_plan_id = p.id;
        let id = p.graph.add_node("core.plugin", [300, 400]).unwrap();
        let entry = core.install_plugin(None, None).unwrap();
        let installed = Installation {
            entry,
            cleanup_error: Some(std::io::ErrorKind::PermissionDenied),
        };
        view.ensure_draft(&projects);
        view.finish_plugin_command(&id, &projects, Ok(Some(installed)));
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

    fn approved_plugin(link: &CoreLink) -> (Project, String, Panel) {
        let core = link.backend().core();
        let entry = core.install_plugin(None, None).unwrap();
        let mut p = core.default_project().duplicate("Saved".into());
        let id = p.graph.add_node("core.plugin", [300, 400]).unwrap();
        let out = p.graph.add_node("core.file.srt", [600, 400]).unwrap();
        p.graph
            .connect_ports("in.chat", "text", &id, "text")
            .unwrap();
        p.graph.connect_ports(&id, "text", &out, "text").unwrap();
        entry.bind(&mut p, &id).unwrap();
        let mut p = core.save_project(p).unwrap();
        let shown = core.plugin_proposal(&p, &id).unwrap();
        core.approve_plugin(&mut p, &shown).unwrap();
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
        let (p, id, panel) = approved_plugin(&link);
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
            assert_eq!(card.face(true), (segal_cpui::ItemMark::Off, card.status_line.as_str()));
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
        let (mut p, id, mut panel) = approved_plugin(&link);
        panel.unavailable.insert(id.clone(), "missing".into());
        for _ in 0..2 {
            let mut cards = super::super::search::build_node_catalog(&p);
            panel.decorate(&p, &mut cards);
            let card = cards.iter().find(|m| m.id == id).unwrap();
            assert!(card.enabled);
            assert!(matches!(card.card_state, NodeCardState::SelfOff));
            let expected = panel.unavailable.get(&id).cloned().unwrap_or_else(|| t::PLUGIN_INVALID_GRANT.to_string());
            assert_eq!(card.attention.as_ref(), Some(&expected));
            assert!(card.status_line.starts_with(&expected));
            panel.unavailable.clear();
            panel.invalid.push(id.clone());
        }
        p.graph.set_node_enabled(&id, false).unwrap();
        assert!(!p.graph.node_is_enabled_in_graph(&id));
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn plugin_display_defers_copy_checks_until_a_later_frame() {
        let (_dir, link) = setup();
        let dialogs = QueuedDialogs::new();
        let mut projects = super::super::tests::sample_projects();
        let mut view = super::super::NodeGraphView::new();
        let p = &mut projects.saved[0];
        view.current_plan_id = p.id;
        let id = p.graph.add_node("core.plugin", [300, 400]).unwrap();
        let n = p.graph.nodes.iter_mut().find(|n| n.id == id).unwrap();
        n.settings.insert("pluginId".into(), "missing".into());
        let core = link.backend().core();
        view.plugin_frame(core, &dialogs, &projects);
        assert!(view.plugins.unavailable.is_empty(), "copy checked inline");
        let start = std::time::Instant::now();
        while !view.plugins.unavailable.contains_key(&id) {
            assert!(start.elapsed().as_secs() < 2);
            view.plugin_frame(core, &dialogs, &projects);
            std::thread::yield_now();
        }
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn plugin_picker_reports_a_changed_selection_and_releases_the_dialog() {
        let _language = astarot_i18n::testing::use_language("ja");
        let (dir, link) = setup();
        let dialogs = QueuedDialogs::new();
        let projects = super::super::tests::sample_projects();
        let mut view = super::super::NodeGraphView::new();
        let core = link.backend().core();
        view.selected_node = Some("plugin".into());
        view.plugins.command = Some(Command::Pick(None));
        view.plugin_frame(core, &dialogs, &projects);
        let (key, _) = dialogs.next_request(MAIN_WINDOW_SCOPE).unwrap();
        view.selected_node = None;
        dialogs.finish(&key, DialogOutcome::Picked(vec![dir.path().to_owned()]));
        view.plugin_frame(core, &dialogs, &projects);
        assert!(view.plugins.picker.is_none());
        assert_eq!(
            view.toast.as_ref().unwrap().message,
            t::PLUGIN_SELECTION_CHANGED.to_string()
        );
        assert!(core.plugins().unwrap().is_empty());
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }
}
