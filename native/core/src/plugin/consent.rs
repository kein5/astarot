//! A grant lives only in the local state directory. A portable plan can name
//! a dependency, but cannot provide this capability.
use super::{Entry, registry};
use crate::controller::messages::plan::{
    Project,
    free_graph::{FreeGraph, PluginRequirement},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    io::{self, ErrorKind::PermissionDenied},
    path::Path,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    plan: u64,
    node: String,
    entry: Entry,
    source: String,
    target: String,
    sink: String,
    path: Vec<(String, String)>,
}
impl Grant {
    pub fn entry(&self) -> &Entry {
        &self.entry
    }
    pub fn destination(&self) -> &str {
        &self.target
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub(super) fn node(&self) -> &str {
        &self.node
    }
    pub(crate) fn plan(&self) -> u64 {
        self.plan
    }
    pub(super) fn sink(&self) -> &str {
        &self.sink
    }
    pub(crate) fn check(&self, root: &Path) -> io::Result<std::path::PathBuf> {
        if registry::entries(root)?.get(&self.entry.manifest.id) != Some(&self.entry)
            || !registry::load::<Vec<Self>>(&root.join("consent.json"))?
                .1
                .contains(self)
        {
            return Err(PermissionDenied.into());
        }
        self.entry.verify(root)
    }
    pub(super) fn store(&self, root: &Path) -> io::Result<()> {
        let file = root.join("consent.json");
        let (old, mut grants) = registry::load::<Vec<Self>>(&file)?;
        grants.retain(|g| g.plan != self.plan || g.node != self.node);
        grants.push(self.clone());
        registry::save(&file, old.as_ref(), &grants)
    }
    pub(crate) fn revoke_removed(
        root: &Path,
        old_plan: &Project,
        draft: &Project,
    ) -> io::Result<()> {
        let removed: Vec<_> = old_plan
            .graph
            .grants
            .iter()
            .filter(|(id, g)| draft.graph.grants.get(*id) != Some(*g))
            .map(|(_, g)| g)
            .collect();
        if removed.is_empty() {
            return Ok(());
        }
        let file = root.join("consent.json");
        let (old, mut grants) = registry::load::<Vec<Self>>(&file)?;
        grants.retain(|g| !removed.contains(&g));
        registry::save(&file, old.as_ref(), &grants)
    }
    pub(crate) fn matches(&self, g: &FreeGraph) -> bool {
        Self::for_graph(self.plan, g, &self.node, &self.entry).as_ref() == Some(self)
    }
    // Each recording worker owns one (source, format) slot. Never substitute
    // transformed text for a sibling or accept a sink with no executor.
    pub(super) fn for_graph(plan: u64, g: &FreeGraph, id: &str, entry: &Entry) -> Option<Self> {
        let node = |id: &str| g.nodes.iter().find(|n| n.id == id);
        let plugin = node(id)?;
        if plan == 0
            || plugin.kind != "core.plugin"
            || plugin.settings.get("pluginId")?.as_str()? != entry.manifest.id
            || plugin.settings.get("command")?.as_str()? != entry.manifest.program
            || !g.requires.plugins.contains(&entry.requirement())
        {
            return None;
        }
        let mut outputs = g.edges.iter().filter(|e| e.from[0] == id);
        let edge = outputs.next()?;
        let target = node(&edge.to[0])?;
        if outputs.next().is_some()
            || !edge.is_enabled()
            || !matches!(
                target.kind.as_str(),
                "core.file.srt" | "core.file.txt" | "core.file.translated_srt" | "core.chatbox"
            )
            || g.edges.iter().filter(|e| e.to[0] == target.id).count() != 1
            || (target.kind == "core.chatbox"
                && (!target.consent_confirmed()
                    || target.settings.get("guard")? != "confirm_and_filter"))
        {
            return None;
        }
        let mut path = Vec::new();
        let mut cursor = id;
        let source = loop {
            let mut inputs = g.edges.iter().filter(|e| e.to[0] == cursor);
            let input = inputs.next()?;
            if !input.is_enabled() || inputs.next().is_some() || path.len() >= g.nodes.len() {
                return None;
            }
            let prev = node(&input.from[0])?;
            path.push((prev.id.clone(), prev.kind.clone()));
            match prev.kind.as_str() {
                "core.chat" => break "chat",
                "core.mic" => break "mic",
                "core.speaker" if target.kind != "core.chatbox" => break "speaker",
                "core.ocr" if target.kind != "core.chatbox" => break "ocr",
                "core.translate" | "core.asr" | "core.glossary" => cursor = &prev.id,
                _ => return None,
            }
        };
        let source_kind = &path.last()?.1;
        if g.nodes
            .iter()
            .filter(|n| n.kind == target.kind && n.id != target.id)
            .any(|other| {
                g.nodes
                    .iter()
                    .any(|n| &n.kind == source_kind && g.is_reachable(&n.id, &other.id))
            })
        {
            return None;
        }
        Some(Self {
            plan,
            node: id.into(),
            entry: entry.clone(),
            source: source.into(),
            target: target.id.clone(),
            sink: target.kind.clone(),
            path,
        })
    }
}
impl Entry {
    fn requirement(&self) -> PluginRequirement {
        PluginRequirement {
            id: self.manifest.id.clone(),
            version: self.manifest.version.clone(),
            sha256: self.sha256.clone(),
            protocol_major: 1,
        }
    }
    pub fn bind(&self, p: &mut Project, id: &str) -> io::Result<()> {
        let n = p
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == id && n.kind == "core.plugin")
            .ok_or(PermissionDenied)?;
        n.settings
            .insert("pluginId".into(), json!(self.manifest.id));
        n.settings
            .insert("command".into(), json!(self.manifest.program));
        n.settings.insert("enabled".into(), json!(false));
        p.graph.grants.remove(id);
        p.graph
            .requires
            .plugins
            .retain(|r| r.id != self.manifest.id);
        p.graph.requires.plugins.push(self.requirement());
        p.graph.drop_stale_grants();
        p.sync_runtime_from_graph();
        Ok(())
    }
}
impl FreeGraph {
    pub(crate) fn drop_stale_grants(&mut self) {
        let stale: Vec<_> = self
            .grants
            .iter()
            .filter(|(_, g)| !g.matches(self))
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            self.grants.remove(&id);
            if let Some(n) = self
                .nodes
                .iter_mut()
                .find(|n| n.id == id && n.kind == "core.plugin")
            {
                n.settings.insert("enabled".into(), json!(false));
            }
        }
    }
    pub(crate) fn restore_plugins(&mut self, plan: u64, root: &Path) -> bool {
        let mut disabled = false;
        for i in 0..self.nodes.len() {
            let n = &self.nodes[i];
            if n.kind != "core.plugin" || n.explicit_enabled() != Some(true) {
                continue;
            }
            let grant = proposal(root, plan, self, &n.id)
                .ok()
                .filter(|g| g.check(root).is_ok());
            if let Some(grant) = grant {
                self.grants.insert(n.id.clone(), grant);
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
pub(super) fn proposal(root: &Path, plan: u64, g: &FreeGraph, id: &str) -> io::Result<Grant> {
    let key = g
        .nodes
        .iter()
        .find(|n| n.id == id)
        .and_then(|n| n.settings.get("pluginId"))
        .and_then(|v| v.as_str())
        .ok_or(PermissionDenied)?;
    let entry = registry::entries(root)?
        .remove(key)
        .ok_or(io::ErrorKind::NotFound)?;
    entry.verify(root)?;
    Grant::for_graph(plan, g, id, &entry).ok_or(PermissionDenied.into())
}
