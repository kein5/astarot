use super::{
    GraphToast, NodeGraphViewState, NodeMeta, Projects, ReadoutTone,
    catalog::{NodeCardState, PendingConsent, PluginConsent},
    inspector::InspectorRowLayout,
};
use astarot_core::{
    controller::{Core, messages::plan::Project},
    plugin::{Candidate, Entry, Fault, Installation, Refusal},
};
use astarot_i18n::{keys::node_graph::{self as ng, stage2 as t}, tr};
use astarot_platform::{DialogKey, DialogOutcome, DialogService, PickKind, PickRequest};
use segal_cpui::{SegalTheme, status_readout};
use std::{
    collections::{BTreeSet, HashMap},
    io::ErrorKind,
    sync::{Arc, Weak},
};

#[derive(Debug, Default)]
pub(super) struct Panel {
    pub(super) core: Weak<Core>,
    entries: Option<Vec<Entry>>,
    command: Option<Command>,
    picker: Option<(u64, String, Option<Entry>)>,
    deleting: Option<Entry>,
    checked: Option<((u64, u64, u64), std::time::Instant)>,
    checking: Option<std::thread::JoinHandle<HashMap<String, ErrorKind>>>,
    unavailable: HashMap<String, String>,
    /// The nodes that a program both receives at and sends to VRChat from, and the visit they
    /// were found in.
    crossing: (u64, BTreeSet<String>),
}
#[derive(Debug)]
enum Command {
    Pick(Option<Entry>),
    Sample,
    Bind(Entry),
    Delete(Entry),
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
    pub(super) fn decorate(&self, p: &Project, cards: &mut [NodeMeta]) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        for m in cards.iter_mut().filter(|m| m.kind == "core.plugin") {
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
    pub(super) fn show(
        &mut self,
        ui: &mut cpui::Ui<'_>,
        theme: &SegalTheme,
        rows: &InspectorRowLayout<'_>,
        p: &Project,
        m: &NodeMeta,
        enabled: bool,
    ) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        let locked = !enabled || self.picker.is_some();
        let cause = self.cause(&core, p, m);
        if self.crossing.1.contains(&m.id) {
            status_readout(ui, theme, ReadoutTone::Warning, &t::PLUGIN_CROSSING.to_string());
        }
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
            let advice = cause.filter(|_| p.plugin_refusal(&m.id).is_some());
            ui.text(&advice.unwrap_or_else(|| t::PLUGIN_WIRE.to_string())).w_fill();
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
        let key = DialogKey::new("node-plugin");
        let outcome = dialogs.take_outcome(&key);
        if outcome.is_some()
            && self.plugins.picker.as_ref().is_some_and(|(visit, node, _)| {
                *visit != self.visit || self.selected_node.as_ref() != Some(node)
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
        if let Some(outcome) = outcome {
            let Some((_, _, replace)) = self.plugins.picker.take() else {
                return;
            };
            let program = match outcome {
                DialogOutcome::Cancelled => return,
                DialogOutcome::Picked(paths) if paths.len() == 1 => Candidate::read(&paths[0]).ok(),
                _ => None,
            };
            match program {
                Some(program) => self.ask_about_plugin(&id, PluginConsent::Register { program, replace }, &self.current_project(projects)),
                None => self.plugin_warning(t::PLUGIN_INVALID.to_string()),
            }
            return;
        }
        match self.plugins.command.take() {
            None => {}
            Some(Command::Pick(replace)) => {
                if dialogs
                    .request(key, PickRequest::new(PickKind::Folder))
                    .is_ok()
                {
                    self.plugins.picker = Some((self.visit, id, replace));
                } else {
                    self.plugin_warning(t::PLUGIN_INVALID.to_string())
                }
            }
            Some(Command::Sample) => {
                let asked = PluginConsent::Register { program: Candidate::example(), replace: None };
                self.ask_about_plugin(&id, asked, &self.current_project(projects));
            }
            Some(Command::Bind(entry)) => match core.check_plugin(&entry) {
                Err(Refusal::NotAllowed(entry)) => {
                    let asked = PluginConsent::Allow { entry: *entry, turn_on: false };
                    self.ask_about_plugin(&id, asked, &self.current_project(projects));
                }
                checked => {
                    self.finish_plugin_command(&id, projects, Ok(Some(Installation { entry, cleanup_error: None })));
                    // The panel offers to remove a copy only at the node it is chosen for.
                    if let Err(why) = checked {
                        self.plugin_warning(refusal(&why).to_string());
                    }
                }
            },
            Some(Command::Delete(e)) => {
                self.finish_plugin_command(&id, projects, core.remove_plugin(&e).map(|_| None));
            }
        }
    }

    /// Asks once about a program, before it is registered.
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
                let result = core.install_plugin(&program, replace.as_ref());
                self.finish_plugin_command(id, projects, result.map(Some));
            }
            PluginConsent::Allow { entry, turn_on } => match core.allow_plugin(&entry) {
                Ok(()) if turn_on => {
                    self.plugins.checked = None;
                    let mut candidate = self.current_project(projects);
                    if self.turn_plugin_on(&mut candidate, id) {
                        self.commit_candidate_edit(candidate, projects);
                    }
                }
                Ok(()) => {
                    let allowed = Installation { entry, cleanup_error: None };
                    self.finish_plugin_command(id, projects, Ok(Some(allowed)));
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
                self.ask_about_plugin(id, PluginConsent::Allow { entry: *entry, turn_on: true }, candidate);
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
            Ok(Some(installed)) => {
                let entry = &installed.entry;
                let users: Vec<_> = p.graph.nodes.iter()
                    .filter(|n| n.settings.get("pluginId").is_some_and(|v| *v == entry.manifest.id))
                    .map(|n| (n.id.clone(), n.explicit_enabled() == Some(true)))
                    .collect();
                if entry.bind(&mut p, id).is_err() {
                    self.plugin_warning(t::PLUGIN_INVALID.to_string());
                    return;
                }
                // An update leaves the nodes of this workflow that ran the program on. Each of its
                // nodes names the program's file, which the update can change.
                let mut refused = None;
                for (node, on) in users {
                    let bound = entry.bind(&mut p, &node).is_ok();
                    if on && bound && let Some(core) = self.plugins.core.upgrade()
                        && let Err(why) = core.enable_plugin(&mut p, &node)
                    {
                        refused = Some(why);
                    }
                }
                self.commit_candidate_edit(p, projects);
                if let Some(why) = refused {
                    self.plugin_warning(refusal(&why).to_string());
                } else if installed.cleanup_error.is_some() {
                    self.plugin_warning(t::PLUGIN_CLEANUP_PENDING.to_string());
                }
            }
            Ok(None) => {
                let _ = p.graph.set_node_enabled(id, false);
                self.commit_candidate_edit(p, projects)
            }
            Err(_) => self.plugin_warning(t::PLUGIN_INVALID.to_string()),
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
        let id = p.graph.add_node("core.plugin", [300, 400]).unwrap();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let installed = Installation {
            entry,
            cleanup_error: Some(std::io::ErrorKind::PermissionDenied),
        };
        view.open_plan(1, &projects);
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
        let (p, id, panel) = running_plugin(&link);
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
        let dialogs = QueuedDialogs::new();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let mut projects = super::super::tests::sample_projects();
        let ids = both_sides(&entry, &mut projects.saved[0]);
        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.plugin_frame(core, &dialogs, &projects);
        for id in &ids {
            assert_eq!(view.toast, None);
            view.toggle_node_with_consent(id, Some(true), &projects);
            assert!(view.pending_consent.is_none(), "the program was allowed when it was registered");
            assert!(view.current_project(&projects).graph.node_is_enabled_in_graph(id));
            view.plugin_frame(core, &dialogs, &projects);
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
        view.plugin_frame(core, &dialogs, &projects);
        assert_eq!(view.toast, None);
        view.toggle_node_with_consent(&ids[1], Some(false), &projects);
        view.plugin_frame(core, &dialogs, &projects);
        assert!(view.plugins.crossing.1.is_empty() && view.toast.is_none());
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn an_update_leaves_the_nodes_that_ran_the_program_on() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let core = link.backend().core();
        let dialogs = QueuedDialogs::new();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let mut projects = super::super::tests::sample_projects();
        let ids = both_sides(&entry, &mut projects.saved[0]);
        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.plugin_frame(core, &dialogs, &projects);
        view.toggle_node_with_consent(&ids[0], Some(true), &projects);
        // The new version's file has another name, which every node of the program names.
        let mut program = Candidate::example();
        program.manifest.version = "2".into();
        program.manifest.program = "renamed.exe".into();
        view.toast = None;
        view.allow_plugin(&ids[1], PluginConsent::Register { program, replace: Some(entry) }, &projects);
        let updated = core.plugins().unwrap().remove(0);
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
        let asked = PluginConsent::Register { program: Candidate::example(), replace: Some(updated) };
        view.allow_plugin(&ids[1], asked, &projects);
        assert_eq!(view.toast.as_ref().unwrap().message, t::PLUGIN_ONE_WIRE.to_string());
        let p = view.current_project(&projects);
        let node = p.graph.nodes.iter().find(|n| n.id == ids[0]).unwrap();
        assert_eq!(node.explicit_enabled(), Some(false));
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn a_damaged_copy_is_chosen_without_a_question_and_can_be_removed() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (dir, link) = setup();
        let core = link.backend().core();
        let dialogs = QueuedDialogs::new();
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
        view.plugins.command = Some(Command::Bind(entry.clone()));
        view.plugin_frame(core, &dialogs, &projects);
        assert!(view.pending_consent.is_none());
        assert_eq!(view.toast.as_ref().unwrap().message, t::PLUGIN_DAMAGED.to_string());
        let p = view.current_project(&projects);
        let node = p.graph.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(node.settings["pluginId"], "org.astarot.prefix");
        assert_eq!(node.explicit_enabled(), Some(false));

        view.plugins.command = Some(Command::Delete(entry));
        view.plugin_frame(core, &dialogs, &projects);
        assert!(core.plugins().unwrap().is_empty());
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn a_program_registered_before_permission_was_asked_for_asks_once() {
        let (dir, link) = setup();
        let core = link.backend().core();
        let dialogs = QueuedDialogs::new();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        for folder in std::fs::read_dir(dir.path().join("plugins")).unwrap().flatten() {
            let _ = std::fs::remove_file(folder.path().join("allowed"));
        }
        let mut projects = super::super::tests::sample_projects();
        let ids = both_sides(&entry, &mut projects.saved[0]);
        let mut view = super::super::NodeGraphView::new();
        view.open_plan(1, &projects);
        view.plugin_frame(core, &dialogs, &projects);
        view.toggle_node_with_consent(&ids[0], Some(true), &projects);
        let asked = view.pending_consent.take().expect("the question").plugin.unwrap();
        assert_eq!(asked, PluginConsent::Allow { entry: entry.clone(), turn_on: true });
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
        let dialogs = QueuedDialogs::new();
        let mut projects = super::super::tests::sample_projects();
        let mut view = super::super::NodeGraphView::new();
        let p = &mut projects.saved[0];
        let id = p.graph.add_node("core.plugin", [300, 400]).unwrap();
        let n = p.graph.nodes.iter_mut().find(|n| n.id == id).unwrap();
        n.settings.insert("pluginId".into(), "missing".into());
        view.open_plan(1, &projects);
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
