//! Device-local final-text extensions.
mod consent;
mod registry;
mod text_runner;
use crate::controller::{Core, messages::plan::Project};
pub use consent::Grant;
pub use registry::{Entry, Manifest};
use std::{
    io,
    path::{Path, PathBuf},
};
pub use text_runner::Fault;
pub(crate) use text_runner::{Branch, Host};

impl Core {
    pub(crate) fn plugin_root(&self) -> PathBuf {
        self.config().environment().state_dir.join("plugins")
    }
    pub fn plugins(&self) -> io::Result<Vec<Entry>> {
        Ok(registry::entries(&self.plugin_root())?
            .into_values()
            .collect())
    }
    pub fn install_plugin(
        &self,
        folder: Option<&Path>,
        replace: Option<&Entry>,
    ) -> io::Result<Entry> {
        let entry = registry::install(&self.plugin_root(), folder, replace)?;
        if let Some(old) = replace {
            self.plugins.cancel_installation(&old.installation)
        }
        Ok(entry)
    }
    pub fn remove_plugin(&self, entry: &Entry) -> io::Result<()> {
        self.plugins.cancel_installation(&entry.installation);
        registry::remove(&self.plugin_root(), entry)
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
        shown.store(&self.plugin_root())?;
        *p = candidate;
        Ok(())
    }
    /// Display-only check. Admission always verifies the copy and the grant again.
    pub fn invalid_plugin_nodes(&self, p: &Project) -> Vec<String> {
        p.graph
            .grants
            .values()
            .filter(|g| {
                g.plan() != p.id || !g.matches(&p.graph) || g.check(&self.plugin_root()).is_err()
            })
            .map(|g| g.node().to_owned())
            .collect()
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
        Some(
            self.plugins
                .branch(self.plugin_root(), grant.clone(), self.log().clone()),
        )
    }
}
