//! Where a plugin node stands in a workflow: what its text comes from and where it goes.
//! Permission belongs to the registered copy of the program ([`Entry::permitted`]). A workflow
//! file can name a program, but cannot provide the permission.
use super::{Entry, Refusal, params, registry};
use crate::controller::messages::plan::{
    runtimes,
    Project,
    free_graph::{FreeGraph, PluginRequirement},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, ErrorKind::{InvalidData, PermissionDenied}},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    node: String,
    entry: Entry,
    declared_node: Option<String>,
    params: Option<BTreeMap<String, Value>>,
    source: &'static str,
    target: String,
    sink: String,
    path: Vec<String>,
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
    /// Whether `self` and `other` have identical connections, destination and program copy.
    /// Parameter value edits do not count as rewiring.
    pub(crate) fn same_wiring(&self, other: &Self) -> bool {
        self.node == other.node
            && self.entry == other.entry
            && self.declared_node == other.declared_node
            && self.source == other.source
            && self.target == other.target
            && self.sink == other.sink
            && self.path == other.path
    }
    pub(crate) fn source(&self) -> &str {
        self.source
    }
    pub(crate) fn destination(&self) -> &str {
        &self.target
    }
    pub(crate) fn recording_nodes(&self) -> BTreeSet<String> {
        self.path
            .iter()
            .chain([&self.node, &self.target])
            .cloned()
            .collect()
    }
    /// Whether this and `other` let one program both receive what the user hears or reads on
    /// the screen and send to VRChat. What came from others must not reach VRChat (ADR-022), and
    /// the app cannot see what a program carries from one of its nodes to the other.
    fn crosses(&self, other: &Self) -> bool {
        let sends = |r: &Self| r.sink == "core.chatbox";
        (self.entry.manifest.id == other.entry.manifest.id
            || self.entry.sha256 == other.entry.sha256)
            && ((self.receives() && sends(other)) || (sends(self) && other.receives()))
    }
    /// Whether its text is what the user hears or reads on the screen.
    fn receives(&self) -> bool {
        matches!(self.source, "speaker" | "ocr")
    }
    pub(crate) fn node(&self) -> &str {
        &self.node
    }
    pub(super) fn sink(&self) -> &str {
        &self.sink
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
        let (declared_node, resolved_params) = match entry.manifest.protocol {
            1 => {
                if plugin.settings.contains_key("pluginNodeId") {
                    return Err(Refusal::Program);
                }
                (None, None)
            }
            2 => {
                let node_id = plugin
                    .settings
                    .get("pluginNodeId")
                    .and_then(|v| v.as_str())
                    .ok_or(Refusal::Program)?;
                let decl = entry
                    .manifest
                    .declared_node(node_id)
                    .ok_or(Refusal::Program)?;
                let resolved = if decl.params.is_empty() {
                    None
                } else {
                    Some(params::resolve_params(
                        &decl.params,
                        plugin.settings.get("pluginParams"),
                    ))
                };
                (Some(node_id.to_owned()), resolved)
            }
            _ => return Err(Refusal::Program),
        };
        let mut outputs = g.edges.iter().filter(|e| e.from[0] == id);
        let edge = outputs.next().ok_or(Refusal::NoOutput)?;
        let target = node(&edge.to[0]).ok_or(Refusal::NoOutput)?;
        if outputs.next().is_some() {
            return Err(Refusal::ManyOutputs);
        }
        if !matches!(
            target.kind.as_str(),
            "core.file.srt" | "core.file.txt" | "core.file.translated_srt" | "core.chatbox"
        ) {
            return Err(Refusal::Output);
        }
        if !edge.is_enabled() {
            return Err(Refusal::Off);
        }
        if g.edges.iter().filter(|e| e.to[0] == target.id).count() != 1 {
            return Err(Refusal::SharedOutput);
        }
        if target.kind == "core.chatbox"
            && (!target.consent_confirmed()
                || target.settings.get("guard").is_none_or(|v| v != "confirm_and_filter"))
        {
            return Err(Refusal::Chatbox);
        }
        let mut path = Vec::new();
        let mut cursor = id;
        let source = loop {
            let mut inputs = g.edges.iter().filter(|e| e.to[0] == cursor);
            let input = inputs.next().ok_or(Refusal::NoInput)?;
            if inputs.next().is_some() || path.len() >= g.nodes.len() {
                return Err(Refusal::ManyInputs);
            }
            let prev = node(&input.from[0]).ok_or(Refusal::NoInput)?;
            if prev.explicit_enabled() == Some(false)
                || (!input.is_enabled()
                    && (target.kind == "core.chatbox" || !input.is_recording_upstream()))
            {
                return Err(Refusal::Off);
            }
            path.push(prev.id.clone());
            match runtimes::feature_of(&prev.kind) {
                "core.chat" => break "chat",
                "core.mic" => break "mic",
                "core.speaker" if target.kind != "core.chatbox" => break "speaker",
                "core.ocr" if target.kind != "core.chatbox" => break "ocr",
                "core.speaker" | "core.ocr" => return Err(Refusal::Received),
                "core.translate" | runtimes::RECOGNITION | "core.glossary" => cursor = &prev.id,
                _ => return Err(Refusal::Input),
            }
        };
        let source_kind = path.last().and_then(|id| node(id)).map_or("", |n| &n.kind);
        if g.nodes
            .iter()
            .filter(|n| n.kind == target.kind && n.id != target.id)
            .any(|other| {
                g.nodes
                    .iter()
                    .any(|n| n.kind == source_kind && g.is_reachable(&n.id, &other.id))
            })
        {
            return Err(Refusal::SameOutput);
        }
        Ok(Self {
            node: id.into(),
            entry: entry.clone(),
            declared_node,
            params: resolved_params,
            source,
            target: target.id.clone(),
            sink: target.kind.clone(),
            path,
        })
    }
}
impl Entry {
    /// Whether the program can run on this device, apart from the workflow that uses it.
    pub(super) fn check(&self, root: &Path) -> Result<(), Refusal> {
        match self.permitted(root) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == PermissionDenied => Err(Refusal::NotAllowed(Box::new(self.clone()))),
            Err(_) => Err(Refusal::Damaged),
        }
    }
    fn requirement(&self) -> PluginRequirement {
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
        match self.manifest.protocol {
            1 => {
                if declared_node.is_some() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
            2 => {
                let Some(node_id) = declared_node else {
                    return Err(io::ErrorKind::InvalidData.into());
                };
                if self.manifest.declared_node(node_id).is_none() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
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
                .filter(|e| Route::for_graph(self, &n.id, e).is_ok());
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
        Route::for_graph(&self.graph, id, &entry)?;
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
