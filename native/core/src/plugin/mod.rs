//! Device-local final-text extensions.
pub mod params;
mod registry;
pub mod resident;
mod route;
mod text_runner;
use crate::controller::{Core, messages::plan::Project};
pub use params::{FiniteF64, ParamKind, ParamOption, ParamSpec};
pub use registry::{
    CORE_EVENT_TOPICS, Candidate, DeclaredAction, DeclaredFile, DeclaredNode, Entry, Installation,
    MAX_ACTIONS, MAX_BUNDLED_FILES, MAX_PACKAGE_BYTES, MAX_PROGRAM_BYTES, Manifest,
    NodeCategoryTag, PackageError, PluginCapability,
};
pub use resident::{NotifyLevel, PluginActionError, PluginActionInfo};
pub(crate) use resident::ResidentSignal;
pub(crate) use route::Route;
use std::{
    collections::{BTreeSet, HashMap},
    io,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
pub use text_runner::Fault;
pub(crate) use text_runner::{Branch, Host, StageCache};

/// Maximum number of plugins allowed in series along any single source-to-sink path (ADR-032).
pub const MAX_SERIAL_STAGES: usize = 4;
/// Per-stage execution timeout for a single final-text plugin invocation.
pub const STAGE_TIMEOUT: Duration = Duration::from_secs(2);
/// Cumulative timeout shared across all stages of a serial plugin chain (ADR-032).
pub const MAX_CHAIN_TIMEOUT: Duration = Duration::from_secs(6);

/// Resource forecast and execution-limit summary for plugins in a workflow (Issue #1925, ADR-032).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluginResourceSummary {
    /// Total `core.plugin` nodes placed in the workflow.
    pub total_nodes: usize,
    /// Enabled `core.plugin` nodes with a valid route in the workflow.
    pub active_nodes: usize,
    /// Enabled resident `protocol: 3` plugin nodes in the workflow (ADR-034).
    pub resident_nodes: usize,
    /// Longest serial plugin chain depth in the workflow.
    pub max_serial_depth: usize,
    /// Hard upper bound on serial plugin stages along one route ([`MAX_SERIAL_STAGES`]).
    pub serial_stage_limit: usize,
    /// Per-stage execution timeout in milliseconds ([`STAGE_TIMEOUT`]).
    pub stage_timeout_ms: u64,
    /// Cumulative timeout across a serial plugin chain in milliseconds ([`MAX_CHAIN_TIMEOUT`]).
    pub chain_timeout_ms: u64,
    /// External plugin memory and CPU usage are not measured.
    pub measured: bool,
}

impl Default for PluginResourceSummary {
    fn default() -> Self {
        Self {
            total_nodes: 0,
            active_nodes: 0,
            resident_nodes: 0,
            max_serial_depth: 0,
            serial_stage_limit: MAX_SERIAL_STAGES,
            stage_timeout_ms: STAGE_TIMEOUT.as_millis() as u64,
            chain_timeout_ms: MAX_CHAIN_TIMEOUT.as_millis() as u64,
            measured: false,
        }
    }
}

impl Project {
    /// Summarizes the plugin nodes and serial chain depth of this workflow for the Resources screen.
    pub fn plugin_resource_summary(&self) -> PluginResourceSummary {
        let total_nodes = self
            .graph
            .nodes
            .iter()
            .filter(|n| n.kind == "core.plugin")
            .count();
        let active_nodes = self.graph.plugin_routes().count();
        let resident_nodes = self
            .graph
            .plugin_routes()
            .filter(|r| r.is_resident())
            .count();
        let max_serial_depth = self.graph.max_plugin_chain_depth();
        PluginResourceSummary {
            total_nodes,
            active_nodes,
            resident_nodes,
            max_serial_depth,
            ..PluginResourceSummary::default()
        }
    }
}

/// An enabled output-only sink plugin branch resolved from the workflow graph.
pub(crate) struct SinkBranch {
    pub(crate) branch: Branch,
    pub(crate) after_translate: bool,
}

/// An enabled plugin chain feeding `core.caption` resolved from the workflow graph.
pub(crate) struct CaptionBranch {
    pub(crate) branch: Branch,
    pub(crate) after_translate: bool,
}

/// An enabled plugin chain feeding `core.tts.*` resolved from the workflow graph.
pub(crate) struct TtsBranch {
    pub(crate) branch: Branch,
    pub(crate) after_translate: bool,
}

/// Why a plugin node cannot run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No registered program is chosen.
    Missing,
    /// The program was registered before registering asked for permission (0.10.0-beta.2).
    NotAllowed(Box<Entry>),
    /// The registered copy is gone or is not what was registered. It has to be registered again.
    Damaged,
    /// What the workflow says of the program is not what was registered.
    Program,
    NoInput,
    NoOutput,
    /// The node, or one before it, takes more than one input.
    ManyInputs,
    ManyOutputs,
    /// The text comes from a kind of node that gives no final text of a source.
    Input,
    /// The output goes to a kind of node that takes no text from a plugin.
    Output,
    /// The output takes text from another node too.
    SharedOutput,
    /// Another output of the same kind takes text from the same source.
    SameOutput,
    /// The chatbox still needs the user's confirmation.
    Chatbox,
    /// What the user hears or reads on the screen would go to VRChat (ADR-022).
    Received,
    /// A node or a connection on the way is off.
    Off,
    /// More than [`MAX_SERIAL_STAGES`] plugins are chained in series along one route (ADR-032).
    ChainLimit,
    /// The node requires a Stage 4 capability not declared by its manifest (ADR-034).
    Capability,
}

impl Core {
    pub(crate) fn plugin_root(&self) -> PathBuf {
        self.config().environment().state_dir.join("plugins")
    }
    pub fn plugins(&self) -> io::Result<Vec<Entry>> {
        let _edit = self.plugins.registry.lock().unwrap();
        registry::list(&self.plugin_root())
    }
    /// Registers a program that the user was shown and allowed. Refuses `protocol: 3` plugins that
    /// declare Stage 4 capabilities unless acknowledged via [`Self::install_plugin_with_consent`].
    pub fn install_plugin(
        &self,
        program: &Candidate,
        replace: Option<&Entry>,
    ) -> io::Result<Installation> {
        self.install_plugin_with_consent(program, replace, &BTreeSet::new())
    }
    /// Registers a program after the user explicitly acknowledged every declared Stage 4 capability
    /// (ADR-034, Decision 4). Refuses with `PermissionDenied` if any required capability is missing.
    pub fn install_plugin_with_consent(
        &self,
        program: &Candidate,
        replace: Option<&Entry>,
        acknowledged: &BTreeSet<PluginCapability>,
    ) -> io::Result<Installation> {
        let _edit = self.plugins.registry.lock().unwrap();
        registry::install_with_consent(
            &self.plugin_root(),
            program,
            replace,
            acknowledged,
            &self.plugins,
        )
    }
    /// The user's permission for a program registered before registering asked for it.
    pub fn allow_plugin(&self, entry: &Entry) -> io::Result<()> {
        self.allow_plugin_with_consent(entry, &BTreeSet::new())
    }
    /// Records permission for an existing copy after acknowledging every declared Stage 4 capability.
    pub fn allow_plugin_with_consent(
        &self,
        entry: &Entry,
        acknowledged: &BTreeSet<PluginCapability>,
    ) -> io::Result<()> {
        let _edit = self.plugins.registry.lock().unwrap();
        entry.allow_with_consent(&self.plugin_root(), acknowledged)
    }
    /// Whether a registered program can run on this device.
    pub fn check_plugin(&self, entry: &Entry) -> Result<(), Refusal> {
        entry.check(&self.plugin_root())
    }
    pub fn remove_plugin(&self, entry: &Entry) -> io::Result<()> {
        let _edit = self.plugins.registry.lock().unwrap();
        registry::remove(&self.plugin_root(), entry, &self.plugins)
    }
    /// Turns a plugin node on in a draft.
    pub fn enable_plugin(&self, p: &mut Project, node: &str) -> Result<(), Refusal> {
        p.enable_plugin(&self.plugin_root(), node)
    }
    /// The plugin nodes whose program cannot run on this device, and why. For display only:
    /// each launch checks the copy and its permission again.
    pub fn plugin_status(&self, p: &Project) -> HashMap<String, io::ErrorKind> {
        let root = self.plugin_root();
        let entries = registry::entries(&root).unwrap_or_default();
        let mut copies = HashMap::new();
        let nodes = p.graph.nodes.iter().filter(|n| n.kind == "core.plugin");
        nodes
            .filter_map(|node| {
                let key = node.settings.get("pluginId")?.as_str()?;
                let checked = copies.entry(key).or_insert_with(|| {
                    let entry = entries.get(key).ok_or(io::ErrorKind::NotFound)?;
                    entry.permitted(&root).map(drop).map_err(|e| e.kind())
                });
                Some((node.id.clone(), checked.err()?))
            })
            .collect()
    }
    pub fn stop_plugins(&self) {
        self.plugins.reset_if(true, || true);
    }
    pub fn plugin_fault(&self, plan: u64, node: &str) -> Option<Fault> {
        self.plugins.fault(plan, node)
    }
    /// Lists safe actions declared by currently active, non-faulted resident plugin nodes in the
    /// applied workflow (ADR-034, Issue #2793).
    pub fn active_plugin_actions(&self) -> Vec<PluginActionInfo> {
        let Some(project) = self.active_project() else {
            return Vec::new();
        };
        self.plugins.active_actions(project.id)
    }
    /// Triggers one declared safe action on an active resident plugin node within
    /// [`STAGE_TIMEOUT`].
    pub fn trigger_plugin_action(
        &self,
        node_id: &str,
        action_id: &str,
    ) -> Result<Option<String>, PluginActionError> {
        let Some(project) = self.active_project() else {
            return Err(PluginActionError::NotActive);
        };
        self.plugins.trigger_action(
            &self.plugin_root(),
            project.id,
            node_id,
            action_id,
            self.log(),
        )
    }
    /// Starts all enabled resident plugin nodes in `project` (called when a workflow is applied).
    pub(crate) fn start_resident_plugins(&self, project: &Project) {
        let routes = project.graph.resident_plugin_routes();
        if routes.is_empty() {
            return;
        }
        self.plugins.start_resident_workflow(
            &self.plugin_root(),
            project.id,
            routes,
            self.log().clone(),
        );
    }
    /// Wires asynchronous signals from resident plugin processes (`input`, `event`, `notify`,
    /// `fault`) into the core message pipeline, event bus, and notification channel (ADR-034).
    pub(crate) fn install_resident_signal_router(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.plugins.set_resident_callback(Some(Arc::new(move |signal| {
            let Some(core) = weak.upgrade() else { return };
            match signal {
                ResidentSignal::Input { plan, node, text } => {
                    // Dispatch off the resident reader thread so slow translation/sinks never
                    // block heartbeats, actions, or stop handling.
                    let _ = std::thread::Builder::new()
                        .name(format!("plugin-input-{node}"))
                        .spawn(move || {
                            core.deliver_plugin_input(plan, &node, &text);
                        });
                }
                ResidentSignal::Event {
                    plan,
                    node,
                    event,
                    payload,
                } => {
                    core.route_plugin_event(plan, &node, &event, payload);
                }
                ResidentSignal::Notify {
                    plan,
                    node,
                    plugin_id,
                    level,
                    message,
                } => {
                    core.notify(
                        "plugin_notice",
                        serde_json::json!({
                            "plan": plan,
                            "node": node,
                            "plugin_id": plugin_id,
                            "level": level,
                            "message": message,
                        }),
                    );
                }
                ResidentSignal::Fault {
                    plan,
                    node,
                    plugin_id,
                    fault,
                } => {
                    core.notify(
                        "plugin_fault",
                        serde_json::json!({
                            "plan": plan,
                            "node": node,
                            "plugin_id": plugin_id,
                            "reason": format!("{fault:?}"),
                        }),
                    );
                }
            }
        })));
    }
    /// Emits a core lifecycle event (`CORE_EVENT_TOPICS`) to every subscribed `event.sink` resident
    /// plugin node in the active workflow.
    pub(crate) fn emit_core_plugin_event(&self, topic: &str, payload: serde_json::Value) {
        let Some(project) = self.active_project() else {
            return;
        };
        for route in project.graph.resident_plugin_routes() {
            if route.is_event_sink() && route.subscribed_events().iter().any(|t| t == topic) {
                let _ = self.plugins.send_resident_event(
                    project.id,
                    route.node(),
                    topic,
                    "core",
                    None,
                    &payload,
                );
            }
        }
    }
    /// Routes a plugin-originated event from an enabled `event.source` node along its wired
    /// `PortKind::Event` edges to enabled `event.sink` nodes. Always tags `source = "plugin"` so
    /// plugin events can never spoof core lifecycle events.
    pub(crate) fn route_plugin_event(
        &self,
        plan: u64,
        from_node: &str,
        event: &str,
        payload: serde_json::Value,
    ) {
        let Some(project) = self.active_project() else {
            return;
        };
        if project.id != plan {
            return;
        }
        let Some(Ok(route)) = project.graph.plugin_route(from_node) else {
            return;
        };
        if !route.is_event_source() {
            return;
        }
        for target_id in route.event_targets() {
            if project
                .graph
                .plugin_route(&target_id)
                .is_some_and(|res| res.is_ok_and(|r| r.is_event_sink()))
            {
                let _ = self.plugins.send_resident_event(
                    plan,
                    &target_id,
                    event,
                    "plugin",
                    Some(from_node),
                    &payload,
                );
            }
        }
    }
    /// Summarizes active plugins and serial execution limits for the active workflow.
    pub fn plugin_resource_summary(&self) -> PluginResourceSummary {
        self.active_project()
            .map(|p| p.plugin_resource_summary())
            .unwrap_or_default()
    }
    fn make_branch(&self, p: &Project, chain: Vec<Route>) -> Branch {
        let guard_routes = p.graph.stage_guard_routes(&chain);
        self.plugins
            .branch(
                self.plugin_root(),
                p.id,
                chain,
                self.log().clone(),
                self.config().clone(),
            )
            .with_guard_routes(guard_routes)
    }
    pub(crate) fn plugin_branch(&self, p: &Project, source: &str, sink: &str) -> Option<Branch> {
        let chain = p.graph.plugin_chain_for_sink(source, sink)?;
        Some(self.make_branch(p, chain))
    }
    pub(crate) fn plugin_sinks(&self, p: &Project, source: &str) -> Vec<SinkBranch> {
        p.graph
            .plugin_sink_chains(source)
            .into_iter()
            .map(|(chain, after_translate)| SinkBranch {
                branch: self.make_branch(p, chain),
                after_translate,
            })
            .collect()
    }
    pub(crate) fn plugin_caption_branch(&self, p: &Project, source: &str) -> Option<CaptionBranch> {
        let (chain, after_translate) = p.graph.plugin_caption_chain(source)?;
        Some(CaptionBranch {
            branch: self.make_branch(p, chain),
            after_translate,
        })
    }
    pub(crate) fn plugin_pre_translate_branch(&self, p: &Project, source: &str) -> Option<Branch> {
        let chain = p.graph.plugin_pre_translate_chain(source)?;
        Some(self.make_branch(p, chain))
    }
    pub(crate) fn plugin_tts_branch(&self, p: &Project, source: &str) -> Option<TtsBranch> {
        let (chain, after_translate) = p.graph.plugin_tts_chain(source)?;
        Some(TtsBranch {
            branch: self.make_branch(p, chain),
            after_translate,
        })
    }
}
