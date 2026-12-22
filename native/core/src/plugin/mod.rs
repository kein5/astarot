//! Device-local final-text extensions.
mod consent;
mod registry;
mod text_runner;
use crate::controller::{Core, messages::plan::Project};
pub use consent::Grant;
pub use registry::{Entry, Installation, Manifest};
use std::{
    io,
    path::{Path, PathBuf},
};
pub use text_runner::Fault;
pub(crate) use text_runner::{Branch, Host};

#[derive(Debug, Default)]
pub struct PluginStatus {
    pub invalid: Vec<String>,
    pub unavailable: std::collections::HashMap<String, io::ErrorKind>,
}

impl Core {
    pub(crate) fn plugin_root(&self) -> PathBuf {
        self.config().environment().state_dir.join("plugins")
    }
    pub fn plugins(&self) -> io::Result<Vec<Entry>> {
        let _edit = self.plugins.registry.lock().unwrap();
        registry::list(&self.plugin_root())
    }
    pub fn install_plugin(
        &self,
        folder: Option<&Path>,
        replace: Option<&Entry>,
    ) -> io::Result<Entry> {
        Ok(self.install_plugin_with_status(folder, replace)?.entry)
    }
    pub fn install_plugin_with_status(
        &self,
        folder: Option<&Path>,
        replace: Option<&Entry>,
    ) -> io::Result<Installation> {
        let _edit = self.plugins.registry.lock().unwrap();
        registry::install(&self.plugin_root(), folder, replace, &self.plugins)
    }
    pub fn remove_plugin(&self, entry: &Entry) -> io::Result<()> {
        let _edit = self.plugins.registry.lock().unwrap();
        registry::remove(&self.plugin_root(), entry, &self.plugins)
    }
    pub fn plugin_proposal(&self, p: &Project, node: &str) -> io::Result<Grant> {
        if p.revision == 0 || !p.unresolved.is_empty() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        consent::proposal(&self.plugin_root(), p.id, &p.graph, node)
    }
    pub fn approve_plugin(&self, p: &mut Project, shown: &Grant) -> io::Result<()> {
        let id = shown.node();
        if &self.plugin_proposal(p, id)? != shown {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut candidate = p.clone();
        candidate.graph.grants.insert(id.into(), shown.clone());
        candidate
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .unwrap()
            .settings
            .insert("enabled".into(), true.into());
        candidate.sync_runtime_from_graph();
        candidate
            .graph
            .validate()
            .map_err(|_| io::ErrorKind::InvalidData)?;
        // Only a successful save may replace the running workflow's permission.
        candidate.graph.pending_plugins.insert(id.into());
        *p = candidate;
        Ok(())
    }
    /// Display-only check. Admission always verifies the copy and the grant again.
    pub fn plugin_status(&self, p: &Project) -> PluginStatus {
        let root = self.plugin_root();
        let entries = registry::entries(&root).unwrap_or_default();
        let stored = registry::load::<Vec<Grant>>(&root.join("consent.json"))
            .map(|(_, grants)| grants)
            .unwrap_or_default();
        let mut status = PluginStatus::default();
        let mut copies = std::collections::HashMap::new();
        for node in p.graph.nodes.iter().filter(|n| n.kind == "core.plugin") {
            let Some(key) = node.settings.get("pluginId").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(entry) = entries.get(key) else {
                status
                    .unavailable
                    .insert(node.id.clone(), io::ErrorKind::NotFound);
                continue;
            };
            let checked = copies
                .entry(key)
                .or_insert_with(|| entry.verify(&root).map_err(|e| e.kind()));
            if let Err(kind) = checked {
                status.unavailable.insert(node.id.clone(), *kind);
            } else if let Some(grant) = p.graph.grants.get(&node.id)
                && (grant.plan() != p.id
                    || grant.entry() != entry
                    || !grant.matches(&p.graph)
                    || !(p.graph.pending_plugins.contains(&node.id) || stored.contains(grant)))
            {
                status.invalid.push(node.id.clone());
            }
        }
        status
    }
    pub fn stop_plugins(&self) {
        self.plugins.reset_if(true, || true);
    }
    pub fn plugin_fault(&self, plan: u64, node: &str) -> Option<Fault> {
        self.plugins.fault(plan, node)
    }
    pub(crate) fn plugin_branch(&self, p: &Project, source: &str, sink: &str) -> Option<Branch> {
        let grant = p.graph.grants.values().find(|g| {
            g.source() == source
                && g.sink() == sink
                && p.graph.node_is_enabled_in_graph(g.node())
                && p.graph.node_is_enabled_in_graph(g.destination())
        })?;
        Some(self.plugins.branch(
            self.plugin_root(),
            grant.clone(),
            self.log().clone(),
            self.config().clone(),
        ))
    }
}
