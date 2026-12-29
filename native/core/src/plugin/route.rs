//! Where a plugin node stands in a workflow: what its text comes from and where it goes.
//! Permission belongs to the registered copy of the program ([`Entry::permitted`]). A workflow
//! file can name a program, but cannot provide the permission.
use super::{Entry, MAX_SERIAL_STAGES, Refusal, params, registry};
use crate::controller::messages::plan::{
    Project,
    free_graph::{FreeGraph, GraphNode, PluginRequirement},
    runtimes,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, ErrorKind::{InvalidData, PermissionDenied}},
    path::{Path, PathBuf},
};

/// Structural role of a resolved plugin node in the workflow graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PluginNodeRole {
    Transform,
    Sink,
    Input,
    EventSource,
    EventSink,
}

/// Virtual sink kind representing an output-only `text.sink` plugin node.
pub(crate) const PLUGIN_SINK_KIND: &str = "core.plugin.sink";
/// Virtual sink kind representing an `event.sink` plugin node.
pub(crate) const PLUGIN_EVENT_SINK_KIND: &str = "core.plugin.event_sink";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RouteDestination {
    pub(crate) target: String,
    pub(crate) sink: String,
    pub(crate) entering_node: String,
    pub(crate) reaches_public: bool,
    pub(crate) via_translate: bool,
    pub(crate) downstream_plugins: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    node: String,
    entry: Entry,
    declared_node: Option<String>,
    params: Option<BTreeMap<String, Value>>,
    role: PluginNodeRole,
    subscribed_events: Vec<String>,
    source: &'static str,
    destinations: Vec<RouteDestination>,
    upstream_path: Vec<String>,
    upstream_plugins: Vec<String>,
    /// Upstream plugins on the same side of `core.translate` as this node.
    stage_upstream_plugins: Vec<String>,
    after_translate: bool,
    feeds_translate: bool,
    max_chain_depth: usize,
}

fn is_file_sink(kind: &str) -> bool {
    matches!(
        kind,
        "core.file.srt" | "core.file.txt" | "core.file.translated_srt"
    )
}

fn plugin_node_role_in_graph(g: &FreeGraph, node: &GraphNode) -> PluginNodeRole {
    if let Some(entry) = g.programs.get(&node.id)
        && let Some(decl) = node
            .settings
            .get("pluginNodeId")
            .and_then(Value::as_str)
            .and_then(|nid| entry.manifest.declared_node(nid))
    {
        return match decl.kind.as_str() {
            "text.sink" => PluginNodeRole::Sink,
            "text.input" => PluginNodeRole::Input,
            "event.source" => PluginNodeRole::EventSource,
            "event.sink" => PluginNodeRole::EventSink,
            _ => PluginNodeRole::Transform,
        };
    }
    match node.settings.get("pluginRole").and_then(Value::as_str) {
        Some("sink") => PluginNodeRole::Sink,
        Some("input") => PluginNodeRole::Input,
        Some("event_source") => PluginNodeRole::EventSource,
        Some("event_sink") => PluginNodeRole::EventSink,
        _ => PluginNodeRole::Transform,
    }
}

impl Route {
    pub(crate) fn entry(&self) -> &Entry {
        &self.entry
    }
    pub(crate) fn declared_node(&self) -> Option<&str> {
        self.declared_node.as_deref()
    }
    pub(crate) fn params(&self) -> Option<&BTreeMap<String, Value>> {
        self.params.as_ref()
    }
    pub(crate) fn is_sink(&self) -> bool {
        self.role == PluginNodeRole::Sink
    }
    #[allow(dead_code)]
    pub(crate) fn is_input(&self) -> bool {
        self.role == PluginNodeRole::Input
    }
    #[allow(dead_code)]
    pub(crate) fn is_event_source(&self) -> bool {
        self.role == PluginNodeRole::EventSource
    }
    #[allow(dead_code)]
    pub(crate) fn is_event_sink(&self) -> bool {
        self.role == PluginNodeRole::EventSink
    }
    pub(crate) fn is_resident(&self) -> bool {
        self.entry.manifest.is_resident()
    }
    #[allow(dead_code)]
    pub(crate) fn subscribed_events(&self) -> &[String] {
        &self.subscribed_events
    }
    #[allow(dead_code)]
    pub(crate) fn event_targets(&self) -> Vec<String> {
        self.destinations
            .iter()
            .filter(|d| d.sink == PLUGIN_EVENT_SINK_KIND)
            .map(|d| d.target.clone())
            .collect()
    }
    /// Whether `self` and `other` have identical connections, destinations and program copy.
    /// Parameter value edits do not count as rewiring.
    pub(crate) fn same_wiring(&self, other: &Self) -> bool {
        self.node == other.node
            && self.entry == other.entry
            && self.declared_node == other.declared_node
            && self.role == other.role
            && self.subscribed_events == other.subscribed_events
            && self.source == other.source
            && self.destinations == other.destinations
            && self.upstream_path == other.upstream_path
            && self.upstream_plugins == other.upstream_plugins
            && self.stage_upstream_plugins == other.stage_upstream_plugins
            && self.after_translate == other.after_translate
            && self.feeds_translate == other.feeds_translate
    }
    // Public messages retain the receiver kind. Internal routing distinguishes each producer.
    fn matches_source(&self, source: &str) -> bool {
        if self.source == "plugin_input" {
            source.strip_prefix("plugin_input:") == self.upstream_path.last().map(String::as_str)
                && !self.upstream_path.is_empty()
        } else {
            self.source == source
        }
    }

    pub(crate) fn enabled_destinations<'a>(&'a self, graph: &'a FreeGraph) -> impl Iterator<Item = &'a RouteDestination> {
        self.destinations.iter().filter(|dest| {
            graph.node_is_enabled_in_graph(&dest.target)
                && dest.downstream_plugins.iter().all(|id| graph.node_is_enabled_in_graph(id))
        })
    }

    pub(crate) fn source(&self) -> &str {
        self.source
    }
    /// Whether every reachable destination of this route is a file recording sink.
    pub(crate) fn is_recording_only(&self) -> bool {
        !self.destinations.is_empty()
            && self.destinations.iter().all(|d| is_file_sink(&d.sink))
    }
    /// Whether any reachable destination sends to other people in VRChat (chatbox or virtual mic).
    pub(crate) fn reaches_public(&self) -> bool {
        self.destinations.iter().any(|d| d.reaches_public)
    }
    pub(crate) fn recording_nodes_for(&self, target: &str) -> Option<BTreeSet<String>> {
        let dest = self
            .destinations
            .iter()
            .find(|d| d.target == target && d.downstream_plugins.is_empty())?;
        let mut nodes: BTreeSet<String> = self.upstream_path.iter().cloned().collect();
        nodes.insert(self.node.clone());
        nodes.insert(dest.target.clone());
        Some(nodes)
    }
    /// Whether this and `other` let one program both receive what the user hears or reads on
    /// the screen and send to VRChat. What came from others must not reach VRChat (ADR-022), and
    /// the app cannot see what a program carries from one of its nodes to the other.
    fn crosses(&self, other: &Self) -> bool {
        (self.entry.manifest.id == other.entry.manifest.id
            || self.entry.sha256 == other.entry.sha256)
            && ((self.receives() && other.reaches_public())
                || (self.reaches_public() && other.receives()))
    }
    /// Whether its text or events come from external / receiving sources (`speaker`, `ocr`,
    /// `plugin_input`, `plugin_event`).
    fn receives(&self) -> bool {
        matches!(self.source, "speaker" | "ocr" | "plugin_input" | "plugin_event")
    }
    pub(crate) fn node(&self) -> &str {
        &self.node
    }
    /// The folder the program runs in, one for each node of each workflow: what it keeps at one
    /// node does not mix with another's. A new node can get the ID of a deleted one, and a node can
    /// get another input, so what came from others is apart from what the user said and typed. A
    /// node's ID can come from a file, so it is not used as a name.
    pub(crate) fn work(&self, root: &Path, plan: u64) -> PathBuf {
        let node = &registry::digest(self.node.as_bytes())[..16];
        let side = if self.receives() { "received" } else { "own" };
        root.join(&self.entry.installation)
            .join("work")
            .join(format!("{plan}-{node}-{side}"))
    }

    fn collect_downstream(
        g: &FreeGraph,
        current_id: &str,
        via_translate: bool,
        downstream_plugins: &mut Vec<String>,
        visiting: &mut BTreeSet<String>,
        out: &mut Vec<RouteDestination>,
    ) -> Result<(), Refusal> {
        let node = |id: &str| g.nodes.iter().find(|n| n.id == id);
        let edges: Vec<_> = g.edges.iter().filter(|e| e.from[0] == current_id).collect();
        if edges.is_empty() {
            return Err(Refusal::NoOutput);
        }
        let before = out.len();
        let mut saw_off = false;
        for edge in edges {
            if !edge.is_enabled() {
                saw_off = true;
                continue;
            }
            let target = node(&edge.to[0]).ok_or(Refusal::NoOutput)?;
            if !visiting.insert(target.id.clone()) {
                return Err(Refusal::Output);
            }
            let res = match target.kind.as_str() {
                kind if is_file_sink(kind) || kind == "core.caption" => {
                    out.push(RouteDestination {
                        target: target.id.clone(),
                        sink: target.kind.clone(),
                        entering_node: current_id.to_owned(),
                        reaches_public: false,
                        via_translate,
                        downstream_plugins: downstream_plugins.clone(),
                    });
                    Ok(())
                }
                kind if runtimes::is_speech(kind) => {
                    let reaches_virtual_mic = g
                        .nodes
                        .iter()
                        .any(|n| n.kind == "core.output" && g.is_reachable(&target.id, &n.id));
                    out.push(RouteDestination {
                        target: target.id.clone(),
                        sink: target.kind.clone(),
                        entering_node: current_id.to_owned(),
                        reaches_public: reaches_virtual_mic,
                        via_translate,
                        downstream_plugins: downstream_plugins.clone(),
                    });
                    Ok(())
                }
                "core.chatbox" => {
                    if !target.consent_confirmed()
                        || target
                            .settings
                            .get("guard")
                            .is_none_or(|v| v != "confirm_and_filter")
                    {
                        Err(Refusal::Chatbox)
                    } else {
                        out.push(RouteDestination {
                            target: target.id.clone(),
                            sink: target.kind.clone(),
                            entering_node: current_id.to_owned(),
                            reaches_public: true,
                            via_translate,
                            downstream_plugins: downstream_plugins.clone(),
                        });
                        Ok(())
                    }
                }
                "core.translate" => {
                    if via_translate {
                        Err(Refusal::Output)
                    } else if target.explicit_enabled() == Some(false) {
                        Err(Refusal::Off)
                    } else {
                        Self::collect_downstream(
                            g,
                            &target.id,
                            true,
                            downstream_plugins,
                            visiting,
                            out,
                        )
                    }
                }
                kind if crate::controller::messages::plan::free_graph::is_text_utility_kind(kind) => {
                    if target.explicit_enabled() == Some(false) {
                        Err(Refusal::Off)
                    } else {
                        Self::collect_downstream(
                            g,
                            &target.id,
                            via_translate,
                            downstream_plugins,
                            visiting,
                            out,
                        )
                    }
                }
                "core.plugin" => {
                    let bound = target
                        .settings
                        .get("pluginId")
                        .and_then(Value::as_str)
                        .is_some();
                    let target_role = plugin_node_role_in_graph(g, target);
                    if !bound
                        || matches!(
                            target_role,
                            PluginNodeRole::Input
                                | PluginNodeRole::EventSource
                                | PluginNodeRole::EventSink
                        )
                    {
                        Err(Refusal::Output)
                    } else {
                        downstream_plugins.push(target.id.clone());
                        let r = if target_role == PluginNodeRole::Sink {
                            if g.edges.iter().any(|e| e.from[0] == target.id) {
                                Err(Refusal::Output)
                            } else {
                                out.push(RouteDestination {
                                    target: target.id.clone(),
                                    sink: PLUGIN_SINK_KIND.to_owned(),
                                    entering_node: current_id.to_owned(),
                                    reaches_public: false,
                                    via_translate,
                                    downstream_plugins: downstream_plugins.clone(),
                                });
                                Ok(())
                            }
                        } else {
                            Self::collect_downstream(
                                g,
                                &target.id,
                                via_translate,
                                downstream_plugins,
                                visiting,
                                out,
                            )
                        };
                        downstream_plugins.pop();
                        r
                    }
                }
                _ => Err(Refusal::Output),
            };
            visiting.remove(&target.id);
            match res {
                Ok(()) => {}
                Err(Refusal::Off) => saw_off = true,
                Err(err) => return Err(err),
            }
        }
        if out.len() == before && saw_off {
            return Err(Refusal::Off);
        }
        Ok(())
    }

    // Each recording worker owns one (source, format) slot. Never substitute
    // transformed text for a sibling or accept a sink with no executor.
    fn for_graph(g: &FreeGraph, id: &str, entry: &Entry) -> Result<Self, Refusal> {
        let node = |id: &str| g.nodes.iter().find(|n| n.id == id);
        let plugin = node(id).ok_or(Refusal::Program)?;
        let set = |key: &str, value: &str| {
            plugin.settings.get(key).and_then(|v| v.as_str()) == Some(value)
        };
        if plugin.kind != "core.plugin"
            || !set("pluginId", &entry.manifest.id)
            || !set("command", &entry.manifest.program)
            || !g.requires.plugins.contains(&entry.requirement())
        {
            return Err(Refusal::Program);
        }
        if entry.manifest.kind == "media" { return Err(Refusal::Program); }
        let (declared_node, resolved_params, role, subscribed_events) = match entry.manifest.protocol
        {
            1 => {
                if plugin.settings.contains_key("pluginNodeId") {
                    return Err(Refusal::Program);
                }
                (None, None, PluginNodeRole::Transform, Vec::new())
            }
            2 | 3 => {
                let node_id = plugin
                    .settings
                    .get("pluginNodeId")
                    .and_then(|v| v.as_str())
                    .ok_or(Refusal::Program)?;
                let decl = entry
                    .manifest
                    .declared_node(node_id)
                    .ok_or(Refusal::Program)?;
                let role = match decl.kind.as_str() {
                    "text.sink" => PluginNodeRole::Sink,
                    "text.input" => {
                        if !entry.manifest.is_resident()
                            || !entry.manifest.has_capability(super::PluginCapability::Input)
                        {
                            return Err(Refusal::Capability);
                        }
                        PluginNodeRole::Input
                    }
                    "event.source" => {
                        if !entry.manifest.is_resident()
                            || !entry.manifest.has_capability(super::PluginCapability::Event)
                        {
                            return Err(Refusal::Capability);
                        }
                        PluginNodeRole::EventSource
                    }
                    "event.sink" => {
                        if !entry.manifest.is_resident()
                            || !entry.manifest.has_capability(super::PluginCapability::Event)
                        {
                            return Err(Refusal::Capability);
                        }
                        PluginNodeRole::EventSink
                    }
                    _ => PluginNodeRole::Transform,
                };
                let resolved = if decl.params.is_empty() {
                    None
                } else {
                    Some(params::resolve_params(
                        &decl.params,
                        plugin.settings.get("pluginParams"),
                    ))
                };
                (Some(node_id.to_owned()), resolved, role, decl.events.clone())
            }
            _ => return Err(Refusal::Program),
        };

        // Handle Stage 4 event roles directly: they use `PortKind::Event` wires and/or core event
        // subscriptions, never text paths.
        if role == PluginNodeRole::EventSource {
            if g.edges.iter().any(|e| e.to[0] == id) {
                return Err(Refusal::Input);
            }
            let out_edges: Vec<_> = g.edges.iter().filter(|e| e.from[0] == id).collect();
            if out_edges.is_empty() {
                return Err(Refusal::NoOutput);
            }
            let mut destinations = Vec::new();
            let mut saw_off = false;
            for edge in out_edges {
                if !edge.is_enabled() {
                    saw_off = true;
                    continue;
                }
                if edge.from[1] != "event" || edge.to[1] != "event" {
                    return Err(Refusal::Output);
                }
                let target = node(&edge.to[0]).ok_or(Refusal::NoOutput)?;
                if target.kind != "core.plugin"
                    || plugin_node_role_in_graph(g, target) != PluginNodeRole::EventSink
                {
                    return Err(Refusal::Output);
                }
                destinations.push(RouteDestination {
                    target: target.id.clone(),
                    sink: PLUGIN_EVENT_SINK_KIND.to_owned(),
                    entering_node: id.to_owned(),
                    reaches_public: false,
                    via_translate: false,
                    downstream_plugins: Vec::new(),
                });
            }
            if destinations.is_empty() && saw_off {
                return Err(Refusal::Off);
            }
            destinations.sort();
            destinations.dedup();
            return Ok(Self {
                node: id.into(),
                entry: entry.clone(),
                declared_node,
                params: resolved_params,
                role,
                subscribed_events,
                source: "plugin_event",
                destinations,
                upstream_path: Vec::new(),
                upstream_plugins: Vec::new(),
                stage_upstream_plugins: Vec::new(),
                after_translate: false,
                feeds_translate: false,
                max_chain_depth: 1,
            });
        }

        if role == PluginNodeRole::EventSink {
            if g.edges.iter().any(|e| e.from[0] == id) {
                return Err(Refusal::Output);
            }
            let in_edges: Vec<_> = g.edges.iter().filter(|e| e.to[0] == id).collect();
            let mut enabled_sources = 0usize;
            for edge in &in_edges {
                if edge.from[1] != "event" || edge.to[1] != "event" {
                    return Err(Refusal::Input);
                }
                let src = node(&edge.from[0]).ok_or(Refusal::NoInput)?;
                if src.kind != "core.plugin"
                    || plugin_node_role_in_graph(g, src) != PluginNodeRole::EventSource
                {
                    return Err(Refusal::Input);
                }
                if edge.is_enabled() {
                    enabled_sources += 1;
                }
            }
            if enabled_sources == 0 && subscribed_events.is_empty() {
                return Err(if in_edges.is_empty() {
                    Refusal::NoInput
                } else {
                    Refusal::Off
                });
            }
            return Ok(Self {
                node: id.into(),
                entry: entry.clone(),
                declared_node,
                params: resolved_params,
                role,
                subscribed_events,
                source: "plugin_event",
                destinations: vec![RouteDestination {
                    target: id.to_owned(),
                    sink: PLUGIN_EVENT_SINK_KIND.to_owned(),
                    entering_node: id.to_owned(),
                    reaches_public: false,
                    via_translate: false,
                    downstream_plugins: Vec::new(),
                }],
                upstream_path: Vec::new(),
                upstream_plugins: Vec::new(),
                stage_upstream_plugins: Vec::new(),
                after_translate: false,
                feeds_translate: false,
                max_chain_depth: 1,
            });
        }

        // Resolve downstream destinations first so upstream validation knows
        // whether any destination is public or non-file.
        let is_sink = role == PluginNodeRole::Sink;
        let is_input = role == PluginNodeRole::Input;
        let mut destinations = Vec::new();
        if is_sink {
            if g.edges.iter().any(|e| e.from[0] == id) {
                return Err(Refusal::Output);
            }
            destinations.push(RouteDestination {
                target: id.to_owned(),
                sink: PLUGIN_SINK_KIND.to_owned(),
                entering_node: id.to_owned(),
                reaches_public: false,
                via_translate: false,
                downstream_plugins: Vec::new(),
            });
        } else {
            let mut downstream_plugins = Vec::new();
            let mut visiting = BTreeSet::from([id.to_owned()]);
            Self::collect_downstream(
                g,
                id,
                false,
                &mut downstream_plugins,
                &mut visiting,
                &mut destinations,
            )?;
            destinations.sort();
            destinations.dedup();
        }

        let feeds_translate = !is_sink
            && g.edges.iter().any(|e| {
                e.from[0] == id
                    && e.is_enabled()
                    && node(&e.to[0]).is_some_and(|n| n.kind == "core.translate")
            });

        let all_files = !destinations.is_empty()
            && destinations.iter().all(|d| is_file_sink(&d.sink));
        let reaches_public = destinations.iter().any(|d| d.reaches_public);
        let reaches_speech = destinations.iter().any(|d| runtimes::is_speech(&d.sink));
        let blocks_received = reaches_public || reaches_speech;

        if is_input {
            if g.edges.iter().any(|e| e.to[0] == id) {
                return Err(Refusal::Input);
            }
            // Decision 9 (ADR-034): active text input nodes are treated as receiver-side by
            // default and may never reach VRChat chatbox, speech synthesis or the virtual mic.
            if blocks_received {
                return Err(Refusal::Received);
            }
            let mut max_chain_depth = 0usize;
            for dest in &destinations {
                let depth = 1 + dest.downstream_plugins.len();
                if depth > MAX_SERIAL_STAGES {
                    return Err(Refusal::ChainLimit);
                }
                max_chain_depth = max_chain_depth.max(depth);
            }
            return Ok(Self {
                node: id.into(),
                entry: entry.clone(),
                declared_node,
                params: resolved_params,
                role,
                subscribed_events,
                source: "plugin_input",
                destinations,
                upstream_path: Vec::new(),
                upstream_plugins: Vec::new(),
                stage_upstream_plugins: Vec::new(),
                after_translate: false,
                feeds_translate,
                max_chain_depth,
            });
        }

        // Walk upstream to find the single source and any upstream plugins.
        let mut upstream_path = Vec::new();
        let mut upstream_plugins = Vec::new();
        let mut stage_upstream_plugins = Vec::new();
        let mut after_translate = false;
        let mut cursor = id;
        let source = loop {
            let mut inputs = g.edges.iter().filter(|e| e.to[0] == cursor);
            let input = inputs.next().ok_or(Refusal::NoInput)?;
            if inputs.next().is_some() || upstream_path.len() >= g.nodes.len() {
                return Err(Refusal::ManyInputs);
            }
            let prev = node(&input.from[0]).ok_or(Refusal::NoInput)?;
            if (prev.kind != "core.plugin" && prev.explicit_enabled() == Some(false))
                || (!input.is_enabled() && (!all_files || !input.is_recording_upstream()))
            {
                return Err(Refusal::Off);
            }
            upstream_path.push(prev.id.clone());
            match runtimes::feature_of(&prev.kind) {
                "core.chat" => break "chat",
                "core.mic" => break "mic",
                "core.speaker" if !blocks_received => break "speaker",
                "core.ocr" if !blocks_received => break "ocr",
                "core.speaker" | "core.ocr" => return Err(Refusal::Received),
                "core.translate" => {
                    after_translate = true;
                    cursor = &prev.id;
                }
                runtimes::RECOGNITION | "core.glossary" => cursor = &prev.id,
                kind if crate::controller::messages::plan::free_graph::is_text_utility_kind(kind) => {
                    cursor = &prev.id;
                }
                "core.plugin" => {
                    let bound = prev
                        .settings
                        .get("pluginId")
                        .and_then(Value::as_str)
                        .is_some();
                    let prev_role = plugin_node_role_in_graph(g, prev);
                    if !bound
                        || matches!(
                            prev_role,
                            PluginNodeRole::Sink
                                | PluginNodeRole::EventSource
                                | PluginNodeRole::EventSink
                        )
                    {
                        return Err(Refusal::Input);
                    }
                    if prev_role == PluginNodeRole::Input {
                        if blocks_received {
                            return Err(Refusal::Received);
                        }
                        break "plugin_input";
                    }
                    upstream_plugins.push(prev.id.clone());
                    if !after_translate {
                        stage_upstream_plugins.push(prev.id.clone());
                    }
                    cursor = &prev.id;
                }
                _ => return Err(Refusal::Input),
            }
        };
        upstream_plugins.reverse();
        stage_upstream_plugins.reverse();

        if after_translate && destinations.iter().any(|d| d.via_translate) {
            return Err(Refusal::Output);
        }

        // Enforce serial stage depth cap across every path through this node.
        let mut max_chain_depth = 0usize;
        for dest in &destinations {
            let depth = upstream_plugins.len() + 1 + dest.downstream_plugins.len();
            if depth > MAX_SERIAL_STAGES {
                return Err(Refusal::ChainLimit);
            }
            max_chain_depth = max_chain_depth.max(depth);
        }

        // Check ambiguous shared inputs and duplicate same-kind outputs for non-sink destinations.
        let source_kind = upstream_path
            .last()
            .and_then(|nid| node(nid))
            .map_or("", |n| n.kind.as_str());
        let same_origin = |n: &GraphNode| {
            n.kind == source_kind && (source != "plugin_input" || upstream_path.last() == Some(&n.id))
        };
        if feeds_translate {
            for edge in g.edges.iter().filter(|e| e.from[0] == id && e.is_enabled()) {
                if let Some(tx) = node(&edge.to[0]).filter(|n| n.kind == "core.translate") {
                    let same_source_competes = g
                        .edges
                        .iter()
                        .filter(|e| e.to[0] == tx.id && e.from[0] != id)
                        .any(|e| {
                            g.nodes.iter().any(|n| {
                                same_origin(n) && g.is_reachable(&n.id, &e.from[0])
                            })
                        });
                    if same_source_competes {
                        return Err(Refusal::SharedOutput);
                    }
                    // The pipeline carries one pre-translation text per source into `core.translate`.
                    // Reject graphs where another `core.translate` node also takes text from the
                    // same source, whether via another pre-translate plugin or directly.
                    let other_translate_for_source = g
                        .nodes
                        .iter()
                        .filter(|n| n.kind == "core.translate" && n.id != tx.id)
                        .any(|other| {
                            g.nodes.iter().any(|src| {
                                same_origin(src) && g.is_reachable(&src.id, &other.id)
                            })
                        });
                    if other_translate_for_source {
                        return Err(Refusal::SameOutput);
                    }
                }
            }
        }
        for dest in &destinations {
            if dest.sink == PLUGIN_SINK_KIND {
                continue;
            }
            let other_inputs = g.edges.iter().filter(|e| {
                e.to[0] == dest.target
                    && e.from[0] != dest.entering_node
                    && ((dest.sink != "core.caption" && !runtimes::is_speech(&dest.sink))
                        || e.is_enabled())
            });
            if matches!(dest.sink.as_str(), "core.chatbox" | "core.caption")
                || runtimes::is_speech(&dest.sink)
            {
                let same_source_competes = other_inputs.into_iter().any(|e| {
                    g.nodes
                        .iter()
                        .any(|n| same_origin(n) && g.is_reachable(&n.id, &e.from[0]))
                });
                if same_source_competes {
                    return Err(Refusal::SharedOutput);
                }
            } else if other_inputs.count() > 0 {
                return Err(Refusal::SharedOutput);
            }
            if g.nodes
                .iter()
                .filter(|n| n.kind == dest.sink && n.id != dest.target)
                .any(|other| {
                    g.nodes
                        .iter()
                        .any(|n| same_origin(n) && g.is_reachable(&n.id, &other.id))
                })
            {
                return Err(Refusal::SameOutput);
            }
        }

        Ok(Self {
            node: id.into(),
            entry: entry.clone(),
            declared_node,
            params: resolved_params,
            role,
            subscribed_events,
            source,
            destinations,
            upstream_path,
            upstream_plugins,
            stage_upstream_plugins,
            after_translate,
            feeds_translate,
            max_chain_depth,
        })
    }
}

impl Entry {
    /// Whether the program can run on this device, apart from the workflow that uses it.
    pub(super) fn check(&self, root: &Path) -> Result<(), Refusal> {
        if let Some(reason) = self.revocation_reason(root) {
            return Err(Refusal::Revoked(reason));
        }
        match self.permitted(root) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == PermissionDenied => Err(Refusal::NotAllowed(Box::new(self.clone()))),
            Err(_) => Err(Refusal::Damaged),
        }
    }
    pub(super) fn requirement(&self) -> PluginRequirement {
        PluginRequirement {
            id: self.manifest.id.clone(),
            version: self.manifest.version.clone(),
            sha256: self.sha256.clone(),
            protocol_major: self.manifest.protocol,
        }
    }
    pub fn bind(&self, p: &mut Project, id: &str) -> io::Result<()> {
        let default_node = self.manifest.nodes.first().map(|node| node.id.as_str());
        self.bind_node(p, id, default_node)
    }
    pub fn bind_node(&self, p: &mut Project, id: &str, declared_node: Option<&str>) -> io::Result<()> {
        let plugin_role = match self.manifest.protocol {
            1 => {
                if declared_node.is_some() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                None
            }
            2 | 3 => {
                let Some(node_id) = declared_node else {
                    return Err(io::ErrorKind::InvalidData.into());
                };
                let Some(decl) = self.manifest.declared_node(node_id) else {
                    return Err(io::ErrorKind::InvalidData.into());
                };
                decl.plugin_role()
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        };
        let n = p
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == id && n.kind == "core.plugin")
            .ok_or(PermissionDenied)?;
        let prev_plugin = n.settings.get("pluginId").and_then(Value::as_str).map(str::to_owned);
        let prev_node = n
            .settings
            .get("pluginNodeId")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let keep_params = prev_plugin.is_none()
            || (prev_plugin.as_deref() == Some(self.manifest.id.as_str())
                && prev_node.as_deref() == declared_node);
        n.settings
            .insert("pluginId".into(), json!(self.manifest.id));
        n.settings
            .insert("command".into(), json!(self.manifest.program));
        match declared_node {
            Some(node_id) => {
                n.settings.insert("pluginNodeId".into(), json!(node_id));
            }
            None => {
                n.settings.remove("pluginNodeId");
            }
        }
        match plugin_role {
            Some(role) => {
                n.settings.insert("pluginRole".into(), json!(role));
            }
            None => {
                n.settings.remove("pluginRole");
            }
        }
        if keep_params
            && let Some(decl) = declared_node.and_then(|nid| self.manifest.declared_node(nid))
            && !decl.params.is_empty()
        {
            let filtered = params::filter_valid_stored_params(
                &decl.params,
                n.settings.get("pluginParams"),
            );
            if filtered.is_empty() {
                n.settings.remove("pluginParams");
            } else {
                n.settings.insert(
                    "pluginParams".into(),
                    Value::Object(filtered.into_iter().collect()),
                );
            }
        } else {
            n.settings.remove("pluginParams");
        }
        n.settings.insert("enabled".into(), json!(false));
        p.graph.programs.remove(id);
        p.graph
            .requires
            .plugins
            .retain(|r| r.id != self.manifest.id);
        p.graph.requires.plugins.push(self.requirement());
        p.sync_runtime_from_graph();
        Ok(())
    }
}

impl FreeGraph {
    /// The route of a plugin node the user turned on, or why its connections do not let it run.
    /// Worked out from the graph each time, so that it follows every edit.
    pub(crate) fn plugin_route(&self, id: &str) -> Option<Result<Route, Refusal>> {
        let node = self.nodes.iter().find(|n| n.id == id)?;
        let entry = self.programs.get(id)?;
        (node.explicit_enabled() == Some(true)).then(|| Route::for_graph(self, id, entry))
    }
    pub(crate) fn plugin_routes(&self) -> impl Iterator<Item = Route> {
        self.programs
            .keys()
            .filter_map(|id| self.plugin_route(id)?.ok())
    }
    /// Resolves the ordered chain of enabled plugin [`Route`]s feeding a built-in sink
    /// (`core.chatbox` or `core.file.*`) directly (not through `core.translate`) from `source`.
    /// Every plugin stage on the chain and the destination node itself must be enabled.
    pub(crate) fn plugin_chain_for_sink(&self, source: &str, sink: &str) -> Option<Vec<Route>> {
        // Find the terminal transform plugin directly feeding the enabled sink node.
        let leaf = self.plugin_routes().find(|r| {
            r.role == PluginNodeRole::Transform
                && r.matches_source(source)
                && r.destinations.iter().any(|d| {
                    d.sink == sink
                        && !d.via_translate
                        && d.downstream_plugins.is_empty()
                        && self.node_is_enabled_in_graph(&d.target)
                })
        })?;
        self.assemble_stage_chain(leaf)
    }
    /// Resolves the ordered chain of enabled plugin [`Route`]s feeding `core.caption` directly
    /// (not through `core.translate`) from `source`, along with whether the chain sits after
    /// `core.translate`.
    pub(crate) fn plugin_caption_chain(&self, source: &str) -> Option<(Vec<Route>, bool)> {
        let leaf = self.plugin_routes().find(|r| {
            r.role == PluginNodeRole::Transform
                && r.matches_source(source)
                && r.destinations.iter().any(|d| {
                    d.sink == "core.caption"
                        && !d.via_translate
                        && d.downstream_plugins.is_empty()
                        && self.node_is_enabled_in_graph(&d.target)
                })
        })?;
        let after_translate = leaf.after_translate;
        let chain = self.assemble_stage_chain(leaf)?;
        Some((chain, after_translate))
    }
    /// Resolves the ordered chain of enabled plugin [`Route`]s feeding `core.tts.*` directly
    /// (not through `core.translate`) from `source`, along with whether the chain sits after
    /// `core.translate`.
    pub(crate) fn plugin_tts_chain(&self, source: &str) -> Option<(Vec<Route>, bool)> {
        let leaf = self.plugin_routes().find(|r| {
            r.role == PluginNodeRole::Transform
                && r.matches_source(source)
                && r.destinations.iter().any(|d| {
                    runtimes::is_speech(&d.sink)
                        && !d.via_translate
                        && d.downstream_plugins.is_empty()
                        && self.node_is_enabled_in_graph(&d.target)
                })
        })?;
        let after_translate = leaf.after_translate;
        let chain = self.assemble_stage_chain(leaf)?;
        Some((chain, after_translate))
    }
    /// Resolves the ordered chain of enabled plugin [`Route`]s sitting immediately before
    /// `core.translate` for `source`.
    pub(crate) fn plugin_pre_translate_chain(&self, source: &str) -> Option<Vec<Route>> {
        let leaf = self.plugin_routes().find(|r| {
            r.role == PluginNodeRole::Transform
                && r.matches_source(source)
                && r.feeds_translate
                && !r.after_translate
        })?;
        self.assemble_stage_chain(leaf)
    }
    /// Resolves all enabled output-only sink plugin chains reachable from `source`,
    /// returning `(ordered_routes, after_translate)` for each sink node.
    pub(crate) fn plugin_sink_chains(&self, source: &str) -> Vec<(Vec<Route>, bool)> {
        let mut leaves: Vec<Route> = self
            .plugin_routes()
            .filter(|r| r.matches_source(source) && r.is_sink())
            .collect();
        leaves.sort_by(|a, b| a.node.cmp(&b.node));
        leaves
            .into_iter()
            .filter_map(|leaf| {
                let after_translate = leaf.after_translate;
                let chain = self.assemble_stage_chain(leaf)?;
                Some((chain, after_translate))
            })
            .collect()
    }
    /// All enabled resident plugin routes in this workflow graph (ADR-034).
    #[allow(dead_code)]
    pub(crate) fn resident_plugin_routes(&self) -> Vec<Route> {
        let mut routes: Vec<Route> = self
            .plugin_routes()
            .filter(|r| r.is_resident())
            .collect();
        // Start downstream consumers (`event.sink`, `text.sink`, `text.final`) before active
        // producers (`text.input`, `event.source`) so immediate startup events or inputs from a
        // producer are never dropped while its wired sink is still handshaking.
        let startup_rank = |r: &Route| match r.role {
            PluginNodeRole::EventSink => 0u8,
            PluginNodeRole::Sink => 1,
            PluginNodeRole::Transform => 2,
            PluginNodeRole::Input => 3,
            PluginNodeRole::EventSource => 4,
        };
        routes.sort_by(|a, b| startup_rank(a).cmp(&startup_rank(b)).then_with(|| a.node.cmp(&b.node)));
        routes
    }
    pub(crate) fn assemble_stage_chain(&self, leaf: Route) -> Option<Vec<Route>> {
        // Verify every upstream plugin across the whole path is enabled (so an off pre-translate
        // plugin never lets a post-translate chain run with untransformed text).
        for up_id in &leaf.upstream_plugins {
            self.plugin_route(up_id)?.ok()?;
        }
        let mut chain = Vec::with_capacity(leaf.stage_upstream_plugins.len() + 1);
        for up_id in &leaf.stage_upstream_plugins {
            let up_route = self.plugin_route(up_id)?.ok()?;
            chain.push(up_route);
        }
        chain.push(leaf);
        Some(chain)
    }
    /// Resolves upstream plugin dependencies that ran before a `core.translate` boundary (so a
    /// post-translate [`crate::plugin::Branch`] checks their authorization/revocation at delivery
    /// time without re-executing them).
    pub(crate) fn stage_guard_routes(&self, chain: &[Route]) -> Vec<Route> {
        let Some(leaf) = chain.last() else {
            return Vec::new();
        };
        let mut guards = Vec::new();
        for up_id in &leaf.upstream_plugins {
            if !leaf.stage_upstream_plugins.iter().any(|s| s == up_id)
                && let Some(Ok(route)) = self.plugin_route(up_id)
            {
                guards.push(route);
            }
        }
        guards
    }
    /// Whether every enabled path from `source` to `core.caption` goes through `core.translate`
    /// (at least one translated caption path exists and no direct untranslated caption path exists).
    pub(crate) fn caption_only_via_translate(&self, source: &str) -> bool {
        if let Some(node) = source.strip_prefix("plugin_input:") {
            let Some(Ok(input)) = self.plugin_route(node) else { return false };
            let mut captions = input.enabled_destinations(self).filter(|d| d.sink == "core.caption").peekable();
            return captions.peek().is_some() && captions.all(|d| d.via_translate);
        }
        let source_kind = match source {
            "chat" => "core.chat",
            "mic" => "core.mic",
            "speaker" => "core.speaker",
            "ocr" => "core.ocr",
            _ => return false,
        };
        let node = |id: &str| self.nodes.iter().find(|n| n.id == id);
        let mut stack: Vec<(&str, bool)> = self
            .nodes
            .iter()
            .filter(|n| {
                runtimes::feature_of(&n.kind) == source_kind
                    && n.explicit_enabled() != Some(false)
            })
            .map(|n| (n.id.as_str(), false))
            .collect();
        let mut visited: Vec<(&str, bool)> = Vec::new();
        let mut via_translate = false;
        let mut direct_caption = false;
        while let Some((cur, seen_tx)) = stack.pop() {
            if visited.contains(&(cur, seen_tx)) {
                continue;
            }
            visited.push((cur, seen_tx));
            for edge in self.edges.iter().filter(|e| e.from[0] == cur && e.is_enabled()) {
                let Some(next) = node(&edge.to[0]) else { continue };
                if next.explicit_enabled() == Some(false) {
                    continue;
                }
                match runtimes::feature_of(&next.kind) {
                    "core.caption" => {
                        if seen_tx {
                            via_translate = true;
                        } else {
                            direct_caption = true;
                        }
                    }
                    "core.translate" => stack.push((next.id.as_str(), true)),
                    _ => stack.push((next.id.as_str(), seen_tx)),
                }
            }
        }
        via_translate && !direct_caption
    }
    /// Longest serial plugin chain depth among all enabled plugin routes in this graph.
    pub fn max_plugin_chain_depth(&self) -> usize {
        self.plugin_routes()
            .map(|r| r.max_chain_depth)
            .max()
            .unwrap_or(0)
    }
    /// Reads the registration of each plugin node that a workflow file has on. One whose program
    /// has no permission here, or cannot run where it is, comes back off.
    pub(crate) fn restore_plugins(&mut self, root: &Path) -> bool {
        let mut disabled = false;
        for i in 0..self.nodes.len() {
            let n = &self.nodes[i];
            if n.kind != "core.plugin" || n.explicit_enabled() != Some(true) {
                continue;
            }
            let entry = registered(root, self, &n.id)
                .ok()
                .filter(|e| if e.manifest.kind == "media" { super::stream::route(self, &n.id, e).is_ok() } else { Route::for_graph(self, &n.id, e).is_ok() });
            if let Some(entry) = entry {
                self.programs.insert(n.id.clone(), entry);
            } else {
                self.nodes[i]
                    .settings
                    .insert("enabled".into(), json!(false));
                disabled = true;
            }
        }
        disabled
    }
}

impl Project {
    /// Turns a plugin node on. It asks nothing: the user allowed the program when registering it.
    pub(super) fn enable_plugin(&mut self, root: &Path, id: &str) -> Result<(), Refusal> {
        let entry = registered(root, &self.graph, id)?;
        if entry.manifest.kind == "media" {
            super::stream::route(&self.graph, id, &entry)?;
        } else {
            Route::for_graph(&self.graph, id, &entry)?;
        }
        self.graph.programs.insert(id.into(), entry);
        let node = self.graph.nodes.iter_mut().find(|n| n.id == id);
        node.ok_or(Refusal::Missing)?
            .settings
            .insert("enabled".into(), json!(true));
        self.sync_runtime_from_graph();
        Ok(())
    }
    /// Updates one declared non-secret parameter on a plugin node without requiring re-permission
    /// (ADR-023, decision note of 2026-12-26). Returns `Ok(true)` if the stored value changed.
    pub fn set_plugin_param(
        &mut self,
        node_id: &str,
        entry: &Entry,
        key: &str,
        value: Value,
    ) -> io::Result<bool> {
        let node = self
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == node_id && n.kind == "core.plugin")
            .ok_or(InvalidData)?;
        if node.settings.get("pluginId").and_then(Value::as_str) != Some(entry.manifest.id.as_str())
        {
            return Err(InvalidData.into());
        }
        let decl_id = node
            .settings
            .get("pluginNodeId")
            .and_then(Value::as_str)
            .ok_or(InvalidData)?;
        let decl = entry
            .manifest
            .declared_node(decl_id)
            .ok_or(InvalidData)?;
        let spec = decl
            .params
            .iter()
            .find(|p| p.key == key)
            .ok_or(InvalidData)?;
        let normalized = spec.normalize_value(&value).ok_or(InvalidData)?;
        let mut map = params::filter_valid_stored_params(
            &decl.params,
            node.settings.get("pluginParams"),
        );
        let prev = map.get(key).cloned();
        let effective_prev = prev.unwrap_or_else(|| spec.default_value());
        if normalized == spec.default_value() {
            map.remove(key);
        } else {
            map.insert(key.to_owned(), normalized.clone());
        }
        if map.is_empty() {
            node.settings.remove("pluginParams");
        } else {
            node.settings
                .insert("pluginParams".into(), Value::Object(map.into_iter().collect()));
        }
        Ok(effective_prev != normalized)
    }

    /// Resets all declared parameter overrides on a plugin node back to their defaults.
    pub fn reset_plugin_params(&mut self, node_id: &str) -> bool {
        let Some(node) = self
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == node_id && n.kind == "core.plugin")
        else {
            return false;
        };
        node.settings.remove("pluginParams").is_some()
    }

    /// Why a plugin node that was turned on does not run with the connections it has now.
    pub fn plugin_refusal(&self, id: &str) -> Option<Refusal> {
        if let Some(entry) = self.graph.programs.get(id)
            && entry.manifest.kind == "media"
        {
            return super::stream::route(&self.graph, id, entry).err();
        }
        self.graph.plugin_route(id)?.err()
    }
    /// The plugin nodes whose program both receives speech from others or text from the screen,
    /// and sends to VRChat, in this workflow.
    pub fn plugin_crossings(&self) -> BTreeSet<String> {
        let routes: Vec<_> = self.graph.plugin_routes().collect();
        routes
            .iter()
            .filter(|route| routes.iter().any(|other| route.crosses(other)))
            .map(|route| route.node.clone())
            .collect()
    }
}

/// The program chosen for a node, if the user allowed it and its copy is the one that was allowed.
fn registered(root: &Path, g: &FreeGraph, id: &str) -> Result<Entry, Refusal> {
    let entry = g
        .nodes
        .iter()
        .find(|n| n.id == id)
        .and_then(|n| n.settings.get("pluginId"))
        .and_then(|v| v.as_str())
        .and_then(|key| registry::entries(root).ok()?.remove(key))
        .ok_or(Refusal::Missing)?;
    entry.check(root)?;
    Ok(entry)
}
