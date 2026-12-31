//! Built-in routes for final messages and session-scoped Talk AI answers.
//! Partials have no route past the caption view.
//! Resolve from the admission snapshot, without opening devices or reading settings
//! again. The executors still check revocation and live output switches at each sink.

pub mod conversation;
pub mod files;
pub mod free_graph;
pub mod graph;
pub mod node_values;
pub mod runtimes;
#[cfg(test)]
mod plugin_tests;
mod share;
pub mod view_state;
pub mod workflow;

use super::{CHAT, MIC, OCR, REALTIME_MIC, REALTIME_SPEAKER, SPEAKER, Setting, Snapshot, Source, Spec};

#[derive(Clone, Copy, Debug)]
pub(super) enum Input {
    Recorder,
    Listening,
    RealtimeMic,
    RealtimeSpeaker,
    ChatReading,
    Typed,
}

impl Input {
    pub(super) fn recognized(source: Source) -> Self {
        match source {
            Source::Mic => Self::Recorder,
            Source::Speaker => Self::Listening,
            Source::Ocr => Self::ChatReading,
        }
    }

    pub(super) fn spec(self) -> Spec {
        match self {
            Self::Recorder => MIC,
            Self::Listening => SPEAKER,
            Self::RealtimeMic => REALTIME_MIC,
            Self::RealtimeSpeaker => REALTIME_SPEAKER,
            Self::ChatReading => OCR,
            Self::Typed => CHAT,
        }
    }

    pub(super) fn from_spec(spec: &Spec) -> Option<Self> {
        match (spec.kind, spec.realtime) {
            ("mic", false) => Some(Self::Recorder),
            ("speaker", false) => Some(Self::Listening),
            ("mic", true) => Some(Self::RealtimeMic),
            ("speaker", true) => Some(Self::RealtimeSpeaker),
            ("ocr", false) => Some(Self::ChatReading),
            ("chat", false) => Some(Self::Typed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Plan {
    pub confirm: bool,
    pub history_source: &'static str,
    pub translate: bool,
    pub speech: bool,
    pub chatbox: Option<Setting<bool>>,
}

impl Plan {
    pub(super) fn resolve(spec: &Spec, snapshot: &Snapshot) -> Option<Self> {
        let input = Input::from_spec(spec)?;
        Some(Self {
            confirm: matches!(input, Input::Recorder) && spec.push.is_some(),
            history_source: input.spec().kind,
            translate: snapshot.translation_enabled,
            speech: matches!(input, Input::Typed | Input::Recorder | Input::RealtimeMic),
            chatbox: spec.chatbox,
        })
    }
}

use crate::config::{LOCAL_ENGINE, RouteSwitches, SettingValue, TABS, TabEngines, TabSlots, TargetLanguages, YourLanguages};
use crate::controller::Core;
use node_values::TextSource;
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex, RwLock,
    atomic::{AtomicU64, Ordering},
};

/// Workflow files have their own version. CLI snapshots and graph exports stay at 3.
const WORKFLOW_SCHEMA: u64 = 4;
const PREVIOUS_WORKFLOW_SCHEMA: u64 = 3;

/// The most characters the name of a workflow can have.
pub const MAX_NAME_CHARS: usize = 64;

/// The editable edges target built-in text, speech and file outputs. No provider,
/// executable or permission is resolved from a project file. A device is: the one a node holds
/// ([`node_values`]) is opened when the workflow runs and the user starts its capture or speech.
#[derive(Clone, Debug, Eq)]
pub struct Project {
    pub id: u64,
    pub revision: u64,
    pub name: String,
    pub tab: String,
    pub routes: RouteSwitches,
    own: YourLanguages,
    targets: TargetLanguages,
    engines: TabEngines,
    /// Per source (mic, chat, speaker, OCR): original TXT, original SRT, synthesized WAV, translated SRT.
    pub files: [u8; 4],
    /// Free-placement node graph (schema 3). Determines active routes and file outputs.
    pub graph: free_graph::FreeGraph,
    pub unresolved: Vec<String>,
    /// Live runtime snapshot of ASTAROT config values for card status summaries (never serialized).
    pub config_summary: Box<free_graph::NodeConfigSummary>,
}

impl PartialEq for Project {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.revision == other.revision
            && self.name == other.name
            && self.tab == other.tab
            && self.routes == other.routes
            && self.own == other.own
            && self.targets == other.targets
            && self.engines == other.engines
            && self.files == other.files
            && self.graph == other.graph
            && self.unresolved == other.unresolved
    }
}

impl Project {
    pub fn from_config(config: &crate::config::Config) -> Project {
        let (routes, tab, own, targets, engines) = config.delivery_settings();
        let mut graph = free_graph::FreeGraph::canonical(&routes, &tab, [0; 4], &std::collections::HashMap::new());
        graph.follow_settings(&runtimes::SettingsEngines::read(config));
        let config_summary = Box::new(free_graph::NodeConfigSummary::from_config(config));
        Project {
            id: 0,
            revision: 0,
            name: String::new(),
            routes,
            tab,
            own,
            targets,
            engines,
            files: [0; 4],
            graph,
            unresolved: vec![],
            config_summary,
        }
    }

    const ROUTE_IDS: [&'static str; 4] = ["mic_chatbox", "chat_chatbox", "speaker_caption", "ocr_caption"];

    fn routes_for_canonical_edge(edge: &free_graph::GraphEdge) -> &'static [&'static str] {
        match (edge.from[0].as_str(), edge.to[0].as_str()) {
            ("in.mic", "asr.mic")
            | ("asr.mic", "tx.send")
            | ("asr.mic", "out.chatbox")
            | ("asr.mic", "tts.self")
            | ("asr.mic", "tx.mic")
            | ("tx.mic", "out.chatbox")
            | ("tx.mic", "tts.self") => &["mic_chatbox"],
            ("in.chat", "tx.send")
            | ("in.chat", "out.chatbox")
            | ("in.chat", "tts.self")
            | ("in.chat", "tx.chat")
            | ("tx.chat", "out.chatbox")
            | ("tx.chat", "tts.self") => &["chat_chatbox"],
            ("tx.send", "out.chatbox") | ("tx.send", "tts.self") => &["mic_chatbox", "chat_chatbox"],
            ("in.speaker", "asr.speaker")
            | ("asr.speaker", "tx.receive")
            | ("asr.speaker", "out.caption")
            | ("asr.speaker", "tx.speaker")
            | ("tx.speaker", "out.caption") => &["speaker_caption"],
            ("in.ocr", "tx.receive")
            | ("in.ocr", "out.caption")
            | ("in.ocr", "tx.ocr")
            | ("tx.ocr", "out.caption") => &["ocr_caption"],
            ("tx.receive", "out.caption") => &["speaker_caption", "ocr_caption"],
            _ => &[],
        }
    }

    fn has_canonical_route_nodes(&self, route_id: &str) -> bool {
        let has = |id: &str| self.graph.nodes.iter().any(|n| n.id == id);
        match route_id {
            "mic_chatbox" => has("in.mic") && has("out.chatbox") && (has("tx.send") || has("tx.mic")),
            "chat_chatbox" => has("in.chat") && has("out.chatbox") && (has("tx.send") || has("tx.chat")),
            "speaker_caption" => has("in.speaker") && has("out.caption") && (has("tx.receive") || has("tx.speaker")),
            "ocr_caption" => has("in.ocr") && has("out.caption") && (has("tx.receive") || has("tx.ocr")),
            _ => false,
        }
    }

    fn route_kinds(route_id: &str) -> Option<(&'static str, &'static str)> {
        match route_id {
            "mic_chatbox" => Some(("core.mic", "core.chatbox")),
            "chat_chatbox" => Some(("core.chat", "core.chatbox")),
            "speaker_caption" => Some(("core.speaker", "core.caption")),
            "ocr_caption" => Some(("core.ocr", "core.caption")),
            _ => None,
        }
    }

    /// Single owner for projecting this project's `FreeGraph` into runtime `routes` and `files`.
    pub fn sync_runtime_from_graph(&mut self) {
        let (routes, files, _tab) = self.graph.derive_runtime_state(&self.routes);
        self.routes = routes;
        self.files = files;
    }

    /// Returns true if `self.routes`, `self.files`, and `self.tab` agree with what
    /// [`free_graph::FreeGraph::derive_runtime_state`] derives from `self.graph`.
    pub fn is_runtime_in_sync_with_graph(&self) -> bool {
        let (g_routes, g_files, g_tab) = self.graph.derive_runtime_state(&self.routes);
        g_routes == self.routes
            && g_files == self.files
            && g_tab.as_deref().is_none_or(|gt| gt == self.tab)
    }

    /// Synchronizes runtime route/tab/file fields into the free-placement graph while preserving
    /// node coordinates, user-added nodes, custom names, custom edges, intentionally empty graphs,
    /// `requires` declarations, `templateOrigin` metadata, and non-destructive Stage 2 toggles.
    ///
    /// When the graph already derives the same `routes`, `files`, and `tab` as `self`, this method
    /// is a lossless no-op (never overwriting edges when a node is disabled and never deleting
    /// paused or disconnected file cards). Non-canonical file nodes (such as `tpl.srt` in the
    /// Streaming template) project their active state into `self.files` without spawning duplicate
    /// `out.file.*` nodes.
    pub fn sync_graph(&mut self) {
        if self.graph.nodes.is_empty() {
            for rid in Self::ROUTE_IDS {
                if let Some(r) = self.routes.get_mut(rid) {
                    r.on = false;
                }
            }
            if self.files == [0; 4] {
                return;
            }
            // Empty workflow with explicit file outputs added (e.g. via CLI `graph add ... file.srt`):
            // materialize only the requested canonical file output nodes without reviving the 15 defaults,
            // and mark them `standalone: true` so adding unrelated nodes later keeps them active.
            let canonical =
                free_graph::FreeGraph::canonical(&self.routes, &self.tab, self.files, &self.graph.coordinates());
            for mut cn in canonical.nodes {
                if cn.id.starts_with("out.file.") {
                    cn.settings.insert("standalone".into(), json!(true));
                    self.graph.nodes.push(cn);
                }
            }
            return;
        }
        let (derived_routes, derived_files, _) = self.graph.derive_runtime_state(&self.routes);
        let is_legacy_four_tx = self.graph.has_legacy_four_tx_nodes();
        let canonical = if is_legacy_four_tx {
            free_graph::FreeGraph::canonical_legacy_four_tx(&self.routes, &self.tab, self.files, &self.graph.coordinates())
        } else {
            free_graph::FreeGraph::canonical(&self.routes, &self.tab, self.files, &self.graph.coordinates())
        };
        let mut added_file_nodes = std::collections::BTreeSet::new();
        let mut remove_file_nodes = std::collections::BTreeSet::new();

        // Update settings on existing canonical translation/route nodes without discarding custom edits.
        for cn in &canonical.nodes {
            if let Some(existing) = self.graph.nodes.iter_mut().find(|n| n.id == cn.id) {
                for key in ["tab", "route"] {
                    if let Some(val) = cn.settings.get(key) {
                        existing.settings.insert(key.to_owned(), val.clone());
                    }
                }
            }
        }
        // Keep `tab` synchronized on ALL `core.translate` nodes (including templates like `tpl.tx`
        // and user-added translation nodes) so CLI/Inspector tab edits never leave `tab` diverged.
        for node in &mut self.graph.nodes {
            if node.kind == "core.translate" {
                node.settings.insert("tab".into(), json!(self.tab));
            }
        }
        // Follow the same translator selection as derive_runtime_state. A detached
        // canonical translator retains its own setting while a custom path is active.
        if is_legacy_four_tx {
            for rid in Self::ROUTE_IDS {
                let Some((src_kind, sink_kind)) = Self::route_kinds(rid) else {
                    continue;
                };
                let canonical_tx = match rid {
                    "mic_chatbox" => "tx.mic",
                    "chat_chatbox" => "tx.chat",
                    "speaker_caption" => "tx.speaker",
                    _ => "tx.ocr",
                };
                let active = derived_routes.get(rid).on;
                let route_nodes = self.graph.nodes_between_kinds(&[src_kind], &[sink_kind], active);
                let want_translate = self.routes.get(rid).translate;
                if (!active || route_nodes.contains(canonical_tx))
                    && let Some(node) = self.graph.nodes.iter_mut().find(|n| n.id == canonical_tx)
                {
                    node.settings.insert("translate".into(), json!(want_translate));
                    continue;
                }
                for node in &mut self.graph.nodes {
                    if node.kind == "core.translate" && route_nodes.contains(&node.id) {
                        node.settings.insert("translate".into(), json!(want_translate));
                    }
                }
            }
        } else {
            let sync_custom_tx = |graph: &mut free_graph::FreeGraph,
                                      rid: &str,
                                      exclude_id: Option<&str>,
                                      want_translate: bool| -> bool {
                let Some((src_kind, sink_kind)) = Self::route_kinds(rid) else {
                    return false;
                };
                let active = derived_routes.get(rid).on;
                let route_nodes = graph.nodes_between_kinds(&[src_kind], &[sink_kind], active);
                let mut updated = false;
                for node in &mut graph.nodes {
                    if node.kind == "core.translate"
                        && exclude_id != Some(node.id.as_str())
                        && route_nodes.contains(&node.id)
                    {
                        node.settings.insert("translate".into(), json!(want_translate));
                        updated = true;
                    }
                }
                updated
            };
            const LANES: [(&str, [&str; 2]); 2] = [
                ("tx.send", ["mic_chatbox", "chat_chatbox"]),
                ("tx.receive", ["speaker_caption", "ocr_caption"]),
            ];
            for (lane_tx, lane_routes) in LANES {
                let has_lane_tx = self.graph.nodes.iter().any(|n| n.id == lane_tx);
                if !has_lane_tx {
                    for rid in lane_routes {
                        sync_custom_tx(&mut self.graph, rid, None, self.routes.get(rid).translate);
                    }
                    continue;
                }
                let mut needs_canonical_lane_sync = false;
                for rid in lane_routes {
                    if derived_routes.get(rid).translate != self.routes.get(rid).translate {
                        let updated_custom = sync_custom_tx(
                            &mut self.graph,
                            rid,
                            Some(lane_tx),
                            self.routes.get(rid).translate,
                        );
                        if !updated_custom {
                            needs_canonical_lane_sync = true;
                        }
                    }
                }
                if needs_canonical_lane_sync {
                    let lane_split = self.routes.get(lane_routes[0]).translate
                        != self.routes.get(lane_routes[1]).translate;
                    let had_direct_chatbox = lane_tx == "tx.send"
                        && self.graph.edges.iter().any(|e| {
                            matches!(e.from[0].as_str(), "asr.mic" | "in.chat" | "tx.send")
                                && e.to[0] == "out.chatbox"
                        });
                    let had_direct_tts = lane_tx == "tx.send"
                        && self.graph.edges.iter().any(|e| {
                            matches!(e.from[0].as_str(), "asr.mic" | "in.chat" | "tx.send")
                                && e.to[0] == "tts.self"
                        });
                    if lane_tx == "tx.send" && lane_split && !had_direct_chatbox {
                        // A split translate bypass cannot be spliced into `out.chatbox` when the
                        // direct canonical wire was replaced by a custom or guarded path.
                        continue;
                    }
                    let mut candidate_graph = self.graph.clone();
                    if let Some(cn) = canonical.nodes.iter().find(|n| n.id == lane_tx)
                        && let Some(val) = cn.settings.get("translate")
                        && let Some(existing) = candidate_graph.nodes.iter_mut().find(|n| n.id == lane_tx)
                    {
                        existing.settings.insert("translate".into(), val.clone());
                    }
                    let is_lane_route_edge = |e: &free_graph::GraphEdge| -> bool {
                        if lane_tx == "tx.send" {
                            matches!(
                                (e.from[0].as_str(), e.to[0].as_str()),
                                ("asr.mic" | "in.chat", "tx.send" | "out.chatbox" | "tts.self")
                                    | ("tx.send", "out.chatbox" | "tts.self")
                            )
                        } else {
                            matches!(
                                (e.from[0].as_str(), e.to[0].as_str(), e.to[1].as_str()),
                                ("asr.speaker" | "in.ocr", "tx.receive", "text")
                                    | ("tx.receive", "out.caption", "translated")
                            )
                        }
                    };
                    let insert_at = candidate_graph
                        .edges
                        .iter()
                        .position(is_lane_route_edge)
                        .unwrap_or(candidate_graph.edges.len());
                    candidate_graph.edges.retain(|e| !is_lane_route_edge(e));
                    let replacement: Vec<_> = canonical
                        .edges
                        .iter()
                        .filter(|ce| {
                            is_lane_route_edge(ce)
                                && (lane_tx != "tx.send" || had_direct_chatbox || ce.to[0] != "out.chatbox")
                                && (lane_tx != "tx.send" || had_direct_tts || ce.to[0] != "tts.self")
                                && candidate_graph.nodes.iter().any(|n| n.id == ce.from[0])
                                && candidate_graph.nodes.iter().any(|n| n.id == ce.to[0])
                        })
                        .cloned()
                        .collect();
                    let insert_at = insert_at.min(candidate_graph.edges.len());
                    candidate_graph.edges.splice(insert_at..insert_at, replacement);

                    // Re-point existing canonical text-file edges in this lane (including disabled
                    // cards whose `self.files` bit is currently 0) in place instead of dropping them.
                    let lane_file_specs: [(&str, &str, bool); 2] = if lane_tx == "tx.send" {
                        let mic_tx = !lane_split || self.routes.get("mic_chatbox").translate;
                        let chat_tx = !lane_split || self.routes.get("chat_chatbox").translate;
                        [("out.file.mic.", "asr.mic", mic_tx), ("out.file.chat.", "in.chat", chat_tx)]
                    } else {
                        let spk_tx = !lane_split || self.routes.get("speaker_caption").translate;
                        let ocr_tx = !lane_split || self.routes.get("ocr_caption").translate;
                        [("out.file.speaker.", "asr.speaker", spk_tx), ("out.file.ocr.", "in.ocr", ocr_tx)]
                    };
                    let existing_nodes: std::collections::BTreeSet<String> =
                        candidate_graph.nodes.iter().map(|n| n.id.clone()).collect();
                    for edge in &mut candidate_graph.edges {
                        if edge.to[0].ends_with(".wav") {
                            continue;
                        }
                        for (prefix, direct_up, uses_tx) in lane_file_specs {
                            if edge.to[0].starts_with(prefix)
                                && (edge.from[0] == lane_tx || edge.from[0] == direct_up)
                            {
                                let next_up = if uses_tx { lane_tx } else { direct_up };
                                if existing_nodes.contains(next_up) {
                                    edge.from[0] = next_up.to_owned();
                                }
                            }
                        }
                    }

                    if !candidate_graph.has_public_sink_guard_bypass() {
                        self.graph = candidate_graph;
                    }
                }
            }
        }

        // Reconcile file outputs only where `self.files` and `derived_files` disagree.
        for (src_idx, source) in files::SOURCES.iter().enumerate() {
            for (fmt, bit, _) in Self::FILE_FORMAT_BITS {
                let want = self.files[src_idx] & bit != 0;
                let have = derived_files[src_idx] & bit != 0;
                if want == have {
                    continue;
                }
                let node_id = format!("out.file.{source}.{fmt}");
                if want && !have {
                    if !self.graph.nodes.iter().any(|n| n.id == node_id)
                        && let Some(cn) = canonical.nodes.iter().find(|n| n.id == node_id)
                    {
                        let mut node_to_add = cn.clone();
                        let has_upstream = self
                            .graph
                            .canonical_file_upstream_in_graph(&node_id)
                            .is_some_and(|(_, up)| self.graph.nodes.iter().any(|n| n.id == up));
                        if !has_upstream {
                            node_to_add.settings.insert("standalone".into(), json!(true));
                        }
                        added_file_nodes.insert(node_id);
                        self.graph.nodes.push(node_to_add);
                    }
                } else if !want && have {
                    if self.graph.has_active_non_canonical_file(src_idx, bit) {
                        self.files[src_idx] |= bit;
                    } else if self.graph.nodes.iter().any(|n| n.id == node_id) {
                        remove_file_nodes.insert(node_id);
                    }
                }
            }
        }

        if !remove_file_nodes.is_empty() {
            self.graph.nodes.retain(|n| !remove_file_nodes.contains(&n.id));
            self.graph
                .edges
                .retain(|e| self.graph.nodes.iter().any(|n| n.id == e.from[0]) && self.graph.nodes.iter().any(|n| n.id == e.to[0]));
        }

        // Routes without canonical nodes (e.g. templates or custom graphs) always derive from the graph.
        let mut route_edge_sync_needed = std::collections::BTreeSet::new();
        for rid in Self::ROUTE_IDS {
            let derived_on = derived_routes.get(rid).on;
            let current_on = self.routes.get(rid).on;
            if derived_on != current_on {
                if self.has_canonical_route_nodes(rid) {
                    route_edge_sync_needed.insert(rid);
                } else if let Some(r) = self.routes.get_mut(rid) {
                    r.on = derived_on;
                }
            }
        }

        // Update enabled flags ONLY on canonical route edges whose route actually diverged from
        // `derived_routes` (preserving intact edges when a node is toggled off), and add edges
        // ONLY for newly created canonical file nodes whose endpoints both exist.
        for ce in &canonical.edges {
            let matching_edge = self.graph.edges.iter_mut().find(|e| {
                (e.from == ce.from && e.to == ce.to)
                    || (ce.from[0] == "tx.ocr"
                        && ce.to[0] == "out.caption"
                        && e.from == ce.from
                        && e.to[0] == "out.caption"
                        && e.to[1] == "text")
            });
            if let Some(existing) = matching_edge {
                if Self::routes_for_canonical_edge(ce)
                    .iter()
                    .any(|rid| route_edge_sync_needed.contains(rid))
                    && existing.is_enabled() != ce.is_enabled()
                {
                    existing.enabled = ce.enabled;
                }
            } else if added_file_nodes.contains(ce.to[0].as_str())
                && self.graph.nodes.iter().any(|n| n.id == ce.from[0])
                && self.graph.nodes.iter().any(|n| n.id == ce.to[0])
            {
                self.graph.edges.push(ce.clone());
            }
        }
    }

    const FILE_FORMAT_BITS: [(&'static str, u8, bool); 4] = [
        ("txt", files::TXT, false),
        ("srt", files::SRT, false),
        ("translated_srt", files::TRANSLATED, false),
        ("wav", files::WAV, true),
    ];

    /// Atomically toggles a file output slot from the Inspector while keeping the graph card and
    /// `Project.files` bit strictly consistent. Refuses with [`free_graph::GraphEditError::UpstreamUnavailable`]
    /// if the upstream node or connection is disabled or missing instead of writing an inconsistent bit.
    pub fn set_file_output_enabled(
        &mut self,
        source_index: usize,
        bit: u8,
        on: bool,
    ) -> Result<bool, free_graph::GraphEditError> {
        if source_index >= files::SOURCES.len() {
            return Err(free_graph::GraphEditError::UpstreamUnavailable);
        }
        let Some(&(fmt, _, is_audio)) = Self::FILE_FORMAT_BITS.iter().find(|(_, b, _)| *b == bit) else {
            return Err(free_graph::GraphEditError::UpstreamUnavailable);
        };
        if is_audio && source_index >= 2 {
            return Err(free_graph::GraphEditError::UpstreamUnavailable);
        }
        let source = files::SOURCES[source_index];
        let node_id = format!("out.file.{source}.{fmt}");
        let mut candidate = self.clone();

        if on {
            if candidate.graph.nodes.iter().any(|n| n.id == node_id) {
                candidate.graph.set_node_enabled(&node_id, true)?;
            } else {
                candidate.files[source_index] |= bit;
                candidate.sync_graph();
            }
            candidate.sync_runtime_from_graph();
            if candidate.files[source_index] & bit == 0 {
                return Err(free_graph::GraphEditError::UpstreamUnavailable);
            }
        } else {
            if candidate.graph.nodes.iter().any(|n| n.id == node_id) {
                candidate.graph.remove_node(&node_id)?;
            }
            // Only disable non-canonical file nodes (`!id.starts_with("out.file.")`) feeding this
            // slot so sibling canonical cards sharing `tts.self` (e.g. `out.file.chat.wav` when
            // turning off `out.file.mic.wav`) are never collaterally disabled.
            let target_kind = format!("core.file.{fmt}");
            if let Some(src_kind) = free_graph::source_kind_for_index(source_index) {
                let to_disable: Vec<String> = candidate
                    .graph
                    .nodes
                    .iter()
                    .filter(|n| {
                        !n.id.starts_with("out.file.")
                            && n.kind == target_kind
                            && candidate.graph.node_is_enabled_in_graph(&n.id)
                            && candidate.graph.nodes.iter().any(|m| {
                                m.kind == src_kind
                                    && candidate.graph.has_enabled_path_in_graph(&m.id, &n.id)
                            })
                    })
                    .map(|n| n.id.clone())
                    .collect();
                for nid in to_disable {
                    candidate.graph.set_node_enabled(&nid, false)?;
                }
            }
            candidate.sync_runtime_from_graph();
            if candidate.files[source_index] & bit != 0 {
                return Err(free_graph::GraphEditError::UpstreamUnavailable);
            }
        }

        // A single custom card can supply several sources. Do not drop a sibling
        // recording when this graph cannot represent a per-source switch.
        let mut expected = self.files;
        if on {
            expected[source_index] |= bit;
        } else {
            expected[source_index] &= !bit;
        }
        if candidate.files != expected {
            return Err(free_graph::GraphEditError::SharedFileOutput);
        }
        let changed = candidate != *self;
        if changed {
            *self = candidate;
        }
        Ok(changed)
    }

    /// Whether switching this route on must first prompt for Chatbox consent.
    pub fn needs_chatbox_consent(&self, route_id: &str) -> bool {
        matches!(route_id, "mic_chatbox" | "chat_chatbox")
            && !self.routes.get(route_id).on
            && self.graph.nodes.iter().any(|n| n.id == "out.chatbox" && !n.consent_confirmed())
    }

    /// Atomically toggles a route from the Inspector while keeping graph nodes, edges, and
    /// `Project.routes` strictly consistent (for both canonical and custom wiring). Never bypasses
    /// consent on an unconfirmed `core.chatbox` node, and refuses with
    /// [`free_graph::GraphEditError::UpstreamUnavailable`] whenever the resulting derived route
    /// state cannot match the requested `on` value without breaking sibling routes.
    pub fn set_route_enabled(
        &mut self,
        route_id: &str,
        on: bool,
    ) -> Result<bool, free_graph::GraphEditError> {
        let Some((src_kind, sink_kind)) = Self::route_kinds(route_id) else {
            return Err(free_graph::GraphEditError::UpstreamUnavailable);
        };
        let mut candidate = self.clone();
        if candidate.routes.get_mut(route_id).is_none() {
            return Err(free_graph::GraphEditError::UpstreamUnavailable);
        }
        let sibling_nodes = |g: &free_graph::FreeGraph, want_on: bool, enabled_only: bool| {
            let mut set = std::collections::BTreeSet::new();
            for other_id in Self::ROUTE_IDS {
                if other_id != route_id
                    && self.routes.get(other_id).on == want_on
                    && let Some((osrc, osink)) = Self::route_kinds(other_id)
                {
                    set.extend(g.nodes_between_kinds(&[osrc], &[osink], enabled_only));
                }
            }
            set
        };
        let set_exclusive_edges = |cand: &mut Project,
                                       protected: &std::collections::BTreeSet<String>,
                                       enable: bool,
                                       sink_only: bool| {
            let target_sub = cand.graph.nodes_between_kinds(&[src_kind], &[sink_kind], !enable);
            let sink_ids: std::collections::BTreeSet<String> = if sink_only {
                cand.graph.nodes.iter().filter(|n| n.kind == sink_kind).map(|n| n.id.clone()).collect()
            } else {
                std::collections::BTreeSet::new()
            };
            for e in &mut cand.graph.edges {
                let in_target = target_sub.contains(&e.from[0]) && target_sub.contains(&e.to[0]);
                let shared = protected.contains(&e.from[0]) && protected.contains(&e.to[0]);
                if e.is_enabled() != enable && in_target && !shared && (!sink_only || sink_ids.contains(&e.to[0])) {
                    e.enabled = if enable { None } else { Some(false) };
                }
            }
            cand.sync_runtime_from_graph();
        };
        if on {
            let chain: &[&str] = match route_id {
                "mic_chatbox" => &["in.mic", "asr.mic", "tx.send", "tx.mic", "out.chatbox"],
                "chat_chatbox" => &["in.chat", "tx.send", "tx.chat", "out.chatbox"],
                "speaker_caption" => &["in.speaker", "asr.speaker", "tx.receive", "tx.speaker", "out.caption"],
                "ocr_caption" => &["in.ocr", "tx.receive", "tx.ocr", "out.caption"],
                _ => return Err(free_graph::GraphEditError::UpstreamUnavailable),
            };
            if self.needs_chatbox_consent(route_id) {
                return Err(free_graph::GraphEditError::SafetyGuardBypass(
                    "chatbox_consent_required".into(),
                ));
            }
            for nid in chain {
                if let Some(node) = candidate.graph.nodes.iter().find(|n| n.id == *nid)
                    && node.explicit_enabled() == Some(false)
                {
                    candidate.graph.set_node_enabled(nid, true)?;
                }
            }
            if let Some(r) = candidate.routes.get_mut(route_id) {
                r.on = true;
            }
            candidate.sync_graph();
            candidate.sync_runtime_from_graph();
            // For custom paths (e.g. `in.mic -> new_asr -> out.chatbox`) previously disabled by
            // `set_route_enabled(..., false)`, re-enable disabled edges exclusively on this route's
            // structural subgraph (never enabling unconfirmed consent nodes or sibling routes).
            if !candidate.routes.get(route_id).on {
                let protected = sibling_nodes(&candidate.graph, false, false);
                set_exclusive_edges(&mut candidate, &protected, true, false);
                if sink_kind == "core.caption" && !candidate.routes.get(route_id).on {
                    // A shared edge can be restored safely if an off sibling is
                    // still blocked at its source. Check every sibling below.
                    set_exclusive_edges(&mut candidate, &Default::default(), true, false);
                }
            }
        } else {
            if let Some(r) = candidate.routes.get_mut(route_id) {
                r.on = false;
            }
            candidate.sync_graph();
            candidate.sync_runtime_from_graph();
            // For custom wiring (e.g. `in.mic -> new_asr -> out.chatbox`), disable enabled edges
            // entering the sink first (then exclusive upstream edges if sink edge is shared),
            // without collaterally breaking any sibling currently-ON route.
            if candidate.routes.get(route_id).on {
                let other_on_nodes = sibling_nodes(&candidate.graph, true, true);
                set_exclusive_edges(&mut candidate, &other_on_nodes, false, true);
                if candidate.routes.get(route_id).on {
                    set_exclusive_edges(&mut candidate, &other_on_nodes, false, false);
                }
            }
        }
        let changed_sibling = Self::ROUTE_IDS
            .iter()
            .any(|&other| other != route_id && candidate.routes.get(other).on != self.routes.get(other).on);
        if candidate.routes.get(route_id).on != on || changed_sibling {
            return Err(free_graph::GraphEditError::UpstreamUnavailable);
        }
        let changed = candidate != *self;
        if changed {
            *self = candidate;
        }
        Ok(changed)
    }

    /// Updates a node's logical canvas coordinates on the draft graph.
    pub fn set_node_xy(&mut self, id: &str, xy: [i32; 2]) -> bool {
        self.graph.set_node_xy(id, xy)
    }

    pub(in crate::controller) fn change_run_languages(&mut self, next: bool) -> Option<()> {
        use crate::controller::languages::{next_tab, swap_first};
        if !next {
            for tab in self.presets_in_use() {
                swap_first(&mut self.own, &mut self.targets, tab)?;
            }
            return Some(());
        }
        let ids: Vec<_> = TextSource::ALL.into_iter()
            .filter_map(|source| self.graph.translation_of(source))
            .map(|node| node.id.clone())
            .collect();
        for node in &mut self.graph.nodes {
            if ids.contains(&node.id) && let Some(tab) = node.own_languages() {
                let value = node_values::NodeValue::Languages(next_tab(tab)?.into());
                if !node.set_own(&value) { return None }
            }
        }
        self.tab = next_tab(&self.tab)?.into();
        Some(())
    }

    /// Translation engine configured for the language preset `tab`.
    pub fn engine_of(&self, tab: &str) -> &str {
        self.engines.engine(tab)
    }

    /// A new plan with the same contents, and with what needs consent off.
    pub fn duplicate(&self, name: String) -> Self {
        let mut copy = Self { name, id: 0, revision: 0, ..self.clone() };
        copy.enforce_consent(true);
        copy
    }

    /// Run after loading the graph. Wiring alone does not grant consent.
    fn enforce_consent(&mut self, reset: bool) {
        let mut changed = false;
        if reset {
            self.graph.programs.clear();
        } else {
            // Turned on, but with connections it cannot run with: it is off in the file.
            let running: Vec<_> = self.graph.programs.keys().filter(|id| self.graph.node_is_enabled_in_graph(id)).cloned().collect();
            self.graph.programs.retain(|id, _| running.contains(id));
        }
        for node in &mut self.graph.nodes {
            let confirmed = if node.kind == "core.plugin" {
                self.graph.programs.contains_key(&node.id)
            } else {
                node.consent_confirmed()
            };
            if (reset && matches!(node.kind.as_str(), free_graph::TRIMASEL_INPUT_KIND | free_graph::FOCUSED_TEXT_INPUT_KIND))
                || (free_graph::requires_consent_kind(&node.kind) && (reset || !confirmed)) {
                node.settings.remove("consentConfirmed");
                node.settings.remove("consentVersion");
                node.settings.insert("enabled".into(), json!(false));
                changed = true;
            }
        }
        if changed {
            self.sync_runtime_from_graph();
        }
    }

    /// Whether this is what runs once `item` is turned on. The default workflow runs with what
    /// waits for consent off, and in the languages and with the translators that the settings have
    /// at the time ([`Core::delivery_inputs`]). Neither makes another version of it.
    pub fn is_run_of(&self, item: &Self) -> bool {
        self == item || (item.id == 0 && {
            let mut started = item.clone();
            started.tab.clone_from(&self.tab);
            started.take_languages_of(self);
            started.engines.clone_from(&self.engines);
            started.sync_graph();
            started.enforce_consent(false);
            *self == started
        })
    }

    /// Whether the presets this workflow uses have the translators the settings give them now.
    pub fn provider_matches(&self, default: &Self) -> bool {
        self.presets_in_use().into_iter().all(|tab| self.engines.engine(tab) == default.engines.engine(tab))
    }

    /// Include disabled slots in the preview because they are exported too.
    pub fn shared_preset(&self, tab: &str) -> (&crate::config::TabSlots, &crate::config::TabSlots, &str) {
        (self.own.tab(tab), self.targets.tab(tab), self.engines.engine(tab))
    }

    /// The languages of the presets this workflow uses.
    pub fn languages(&self) -> String {
        self.presets_in_use().into_iter().map(|tab| self.languages_of(tab)).collect::<Vec<_>>().join(" / ")
    }

    /// The languages of the language preset `tab`, whether or not it is in use.
    pub fn languages_of(&self, tab: &str) -> String {
        let (yours, theirs) = self.sides_of(tab);
        format!("{yours} → {theirs}")
    }

    /// Whether each preset uses the same languages here as in `other`.
    pub fn has_languages_of(&self, other: &Self) -> bool {
        TABS.iter().all(|tab| {
            self.own.tab(tab) == other.own.tab(tab) && self.targets.tab(tab).enabled().eq(other.targets.tab(tab).enabled())
        })
    }

    /// Takes the languages of every preset from `other`. The translators stay.
    pub fn take_languages_of(&mut self, other: &Self) {
        self.own.clone_from(&other.own);
        self.targets.clone_from(&other.targets);
    }

    /// Your language and the others' languages in the language preset `tab`.
    fn sides_of(&self, tab: &str) -> (&str, String) {
        let yours = self.own.tab(tab).first().map_or("", |v| v.language.as_str());
        let theirs = self.targets.tab(tab).enabled().map(|(_, v)| v.language.as_str()).collect::<Vec<_>>();
        (yours, theirs.join(", "))
    }

    fn valid_name(&self) -> bool {
        !self.name.trim().is_empty() && self.name.chars().count() <= MAX_NAME_CHARS && !self.name.chars().any(char::is_control)
    }

    pub fn has_files(&self) -> bool {
        self.files != [0; 4] || self.plugin_recordings().next().is_some()
    }
    fn valid_files(&self) -> bool {
        let text = files::TXT | files::SRT | files::TRANSLATED;
        self.files.iter().zip([text | files::WAV, text | files::WAV, text, text]).all(|(bits, allowed)| bits & !allowed == 0)
    }

    pub(crate) fn routes_dto(&self) -> std::collections::BTreeMap<String, crate::controller::live::protocol::RouteSwitchDto> {
        Self::ROUTE_IDS
            .iter()
            .map(|id| {
                let route = self.routes.get(id);
                (
                    (*id).to_owned(),
                    crate::controller::live::protocol::RouteSwitchDto {
                        on: route.on,
                        translate: route.translate,
                    },
                )
            })
            .collect()
    }

    pub(crate) fn own_dto(
        &self,
    ) -> std::collections::BTreeMap<String, std::collections::BTreeMap<String, crate::controller::live::protocol::LanguageSlotDto>> {
        self.own
            .tabs()
            .map(|(tab, slots)| {
                (
                    tab.to_owned(),
                    slots
                        .iter()
                        .map(|(slot, choice)| {
                            (
                                slot.to_owned(),
                                crate::controller::live::protocol::LanguageSlotDto {
                                    language: choice.language.clone(),
                                    country: choice.country.clone(),
                                    enable: choice.enable,
                                },
                            )
                        })
                        .collect(),
                )
            })
            .collect()
    }

    pub(crate) fn targets_dto(
        &self,
    ) -> std::collections::BTreeMap<String, std::collections::BTreeMap<String, crate::controller::live::protocol::LanguageSlotDto>> {
        self.targets
            .tabs()
            .map(|(tab, slots)| {
                (
                    tab.to_owned(),
                    slots
                        .iter()
                        .map(|(slot, choice)| {
                            (
                                slot.to_owned(),
                                crate::controller::live::protocol::LanguageSlotDto {
                                    language: choice.language.clone(),
                                    country: choice.country.clone(),
                                    enable: choice.enable,
                                },
                            )
                        })
                        .collect(),
                )
            })
            .collect()
    }

    pub(crate) fn engines_dto(&self) -> std::collections::BTreeMap<String, String> {
        self.engines
            .iter()
            .map(|(tab, engine)| (tab.to_owned(), engine.to_owned()))
            .collect()
    }

    pub(crate) fn encode_document(&self) -> crate::controller::live::protocol::ProjectDocument {
        crate::controller::live::protocol::ProjectDocument {
            schema: free_graph::FREE_GRAPH_SCHEMA,
            project_id: self.id,
            revision: self.revision,
            name: self.name.clone(),
            nodes: self.graph.nodes.clone(),
            edges: self.graph.edges.clone(),
            requires: self.graph.requires.clone(),
            tab: self.tab.clone(),
            routes: self.routes_dto(),
            own: self.own_dto(),
            targets: self.targets_dto(),
            engines: self.engines_dto(),
            files: self.files,
            template_origin: self.graph.template_origin.clone(),
        }
    }

    fn workflow_defaults(&self) -> Value {
        let translate = Self::ROUTE_IDS.map(|id| (id, self.routes.get(id).translate));
        json!({
            "tab": self.tab,
            "translate": std::collections::BTreeMap::from(translate),
            "own": self.own.to_stored(),
            "targets": self.targets.to_stored(),
            "engines": self.engines.to_stored(),
        })
    }

    fn encode(&self) -> Value {
        let mut doc = json!({
            "schema": WORKFLOW_SCHEMA,
            "projectId": self.id,
            "revision": self.revision,
            "name": self.name,
            "nodes": self.graph.nodes,
            "edges": self.graph.edges,
            "requires": self.graph.requires,
            "defaults": self.workflow_defaults(),
        });
        if let Some(origin) = &self.graph.template_origin {
            doc["templateOrigin"] = json!(origin);
        }
        doc
    }

    fn unresolved_stub(data: &Value, unresolved: Vec<String>) -> Option<Self> {
        Some(Self {
            id: data["projectId"].as_u64()?,
            revision: data["revision"].as_u64()?,
            name: data["name"].as_str()?.to_owned(),
            files: [0; 4],
            graph: free_graph::FreeGraph::default(),
            unresolved,
            routes: RouteSwitches::default(),
            tab: String::new(),
            own: Default::default(),
            targets: Default::default(),
            engines: Default::default(),
            config_summary: Box::default(),
        })
    }

    fn decode(data: &Value) -> Option<Self> {
        Self::decode_local(data, None)
    }

    /// One-way upgrade of the old file format. Only Schema 3 gave edits to
    /// the flat fields precedence on a canonical graph. A custom graph with
    /// ambiguous edits stays read-only, as it did in the Schema 3 reader.
    fn migrate_schema3(&mut self, data: &Value, disabled: bool) -> bool {
        let Ok(files) = serde_json::from_value(data["files"].clone()) else { return false };
        self.files = files;
        if !self.valid_files() || data["own"] != self.own.to_stored()
            || data["targets"] != self.targets.to_stored() || data["engines"] != self.engines.to_stored()
        {
            return false;
        }
        // Older file-only plans had no standalone marker. Recover only outputs
        // explicitly on in the co-written bits, once at load, never during editing.
        if self.graph.edges.is_empty()
            && self.graph.nodes.iter().all(|n| free_graph::canonical_file_upstream(&n.id).is_some())
        {
            for node in &mut self.graph.nodes {
                let Some((source, _)) = free_graph::canonical_file_upstream(&node.id) else { continue };
                if let Some(slot) = files::SOURCES.iter().position(|s| *s == source)
                    && Self::FILE_FORMAT_BITS.iter().any(|(fmt, bit, _)| {
                        node.id == format!("out.file.{source}.{fmt}") && self.files[slot] & bit != 0
                    })
                {
                    node.settings.entry("standalone".into()).or_insert(json!(true));
                }
            }
        }
        if disabled {
            // Removing plugin permissions must never activate another output.
            let (routes, active, _) = self.graph.derive_runtime_state(&self.routes);
            return Self::ROUTE_IDS.iter().all(|id| !routes.get(id).on || self.routes.get(id).on)
                && active.iter().zip(files).all(|(now, old)| now & !old == 0);
        }
        if self.is_runtime_in_sync_with_graph() {
            return true;
        }
        if !self.graph.matches_canonical_structure() {
            return false;
        }
        let build = if self.graph.has_legacy_four_tx_nodes() {
            free_graph::FreeGraph::canonical_legacy_four_tx
        } else {
            free_graph::FreeGraph::canonical
        };
        let mut graph = build(&self.routes, &self.tab, files, &self.graph.coordinates());
        graph.keep_runtimes(&self.graph.nodes);
        graph.requires = std::mem::take(&mut self.graph.requires);
        graph.template_origin = self.graph.template_origin.take();
        self.graph = graph;
        true
    }

    fn decode_local(data: &Value, root: Option<&std::path::Path>) -> Option<Self> {
        let schema = data["schema"].as_u64();
        let collect_node_kinds = || {
            let mut kinds = data["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|node| node["kind"].as_str().map(str::to_owned))
                .collect::<Vec<_>>();
            if kinds.is_empty() {
                kinds.push(data["schema"].to_string());
            }
            kinds
        };

        if let Some(version @ (PREVIOUS_WORKFLOW_SCHEMA | WORKFLOW_SCHEMA)) = schema {
            const ALLOWED_KEYS: &[&str] = &[
                "schema",
                "projectId",
                "revision",
                "name",
                "nodes",
                "edges",
                "requires",
                "templateOrigin",
            ];
            let obj = data.as_object()?;
            let unknown_kinds: Vec<String> = data["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|node| node["kind"].as_str())
                .filter(|kind| !free_graph::is_known_kind(kind))
                .map(str::to_owned)
                .collect();
            if !unknown_kinds.is_empty() {
                return Self::unresolved_stub(data, unknown_kinds);
            }
            let migrate = version == PREVIOUS_WORKFLOW_SCHEMA;
            let keys: &[&str] = if migrate {
                &["tab", "routes", "own", "targets", "engines", "files"]
            } else {
                &["defaults"]
            };
            if obj.keys().any(|k| !ALLOWED_KEYS.contains(&k.as_str()) && !keys.contains(&k.as_str())) {
                return Self::unresolved_stub(data, collect_node_kinds());
            }
            let mut raw_graph_val = json!({
                "nodes": data.get("nodes").cloned().unwrap_or(Value::Null),
                "edges": data.get("edges").cloned().unwrap_or(Value::Null),
                "requires": data.get("requires").cloned().unwrap_or_else(|| json!({})),
            });
            if let Some(origin_val) = data.get("templateOrigin") {
                if !origin_val.is_object() {
                    return Self::unresolved_stub(data, vec![version.to_string()]);
                }
                raw_graph_val["templateOrigin"] = origin_val.clone();
            }
            let mut parsed_graph: free_graph::FreeGraph = match serde_json::from_value(raw_graph_val) {
                Ok(g) => g,
                Err(_) => return Self::unresolved_stub(data, collect_node_kinds()),
            };
            let disabled = root.is_some_and(|root| parsed_graph.restore_plugins(root));
            match parsed_graph.validate() {
                Ok(()) => {}
                Err(free_graph::GraphValidationError::UnknownKinds(kinds)) => {
                    return Self::unresolved_stub(data, kinds);
                }
                Err(free_graph::GraphValidationError::Invalid(_)) => {
                    return Self::unresolved_stub(data, vec![version.to_string()]);
                }
            }
            let defaults = if migrate { data } else { &data["defaults"] };
            let tab = defaults["tab"].as_str().unwrap_or_default();
            let mut routes = RouteSwitches::default();
            if migrate {
                if !RouteSwitches::holds(&data["routes"]) {
                    return Self::unresolved_stub(data, collect_node_kinds());
                }
                routes = RouteSwitches::from_stored(&data["routes"]);
            } else {
                for id in Self::ROUTE_IDS {
                    let Some(translate) = defaults["translate"][id].as_bool() else {
                        return Self::unresolved_stub(data, collect_node_kinds());
                    };
                    routes.get_mut(id)?.translate = translate;
                }
            }
            let mut project = Self {
                id: data["projectId"].as_u64()?,
                revision: data["revision"].as_u64()?,
                name: data["name"].as_str()?.to_owned(),
                tab: tab.to_owned(),
                routes,
                own: YourLanguages::from_stored(&defaults["own"]),
                targets: TargetLanguages::from_stored(&defaults["targets"]),
                engines: TabEngines::from_stored(&defaults["engines"]),
                files: [0; 4],
                graph: parsed_graph,
                unresolved: Vec::new(),
                config_summary: Box::default(),
            };
            if !TABS.contains(&tab) || !project.valid_name() {
                return Self::unresolved_stub(data, collect_node_kinds());
            }
            if migrate {
                if !project.migrate_schema3(data, disabled) {
                    return Self::unresolved_stub(data, collect_node_kinds());
                }
            } else if *defaults != project.workflow_defaults() {
                return Self::unresolved_stub(data, collect_node_kinds());
            }
            let (routes, files, graph_tab) = project.graph.derive_runtime_state(&project.routes);
            project.routes = routes;
            project.files = files;
            if let Some(tab) = graph_tab {
                project.tab = tab;
            }
            // Refuse edits that a later save would silently discard.
            let mut check = project.clone();
            check.sync_graph();
            if check.graph != project.graph || !project.valid_files() || !TABS.contains(&project.tab.as_str()) {
                project.unresolved.push(version.to_string());
            }
            project.enforce_consent(false);
            return Some(project);
        }

        // Unsupported schema: keep original file read-only.
        Self::unresolved_stub(data, collect_node_kinds())
    }
}

pub(crate) struct DeliveryInputs {
    pub epoch: u64,
    pub routes: RouteSwitches,
    pub tab: String,
    pub your: TabSlots,
    pub target: TabSlots,
    pub engine: String,
    pub available: bool,
    /// Per-node custom translation instructions override from `core.translate`, or `None` to
    /// inherit `LLM_TRANSLATION_INSTRUCTIONS`.
    pub custom_instructions: Option<String>,
}

#[derive(Default)]
pub(crate) struct Delivery {
    files: files::Recorder,
    /// Serializes workflow save, apply, and delete so active/revision checks stay atomic across disk I/O.
    workflow_op: Mutex<()>,
    selected: RwLock<Option<Project>>,
    deleted: Mutex<Option<(u64, Value)>>,
    epoch: AtomicU64,
    lifecycle: Mutex<Lifecycle>,
}

// Start admission and the plan commit take this lock last. No device, model,
// session or settings lock is taken while holding it.
#[derive(Default)]
struct Lifecycle {
    // A shortcut changes delivery and recognition, never the editor or the saved plan.
    languages: Option<Arc<Project>>,
    running: bool,
    generation: u64,
    starting: usize,
}

pub(in crate::controller) struct FeatureStart<'a>(&'a Mutex<Lifecycle>);

impl Drop for FeatureStart<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().starting -= 1;
    }
}

impl Delivery {
    /// Count the attempt until its running state is visible or the start fails.
    /// Even a start that finishes during the stop check invalidates that check.
    pub(in crate::controller) fn begin_start(&self) -> FeatureStart<'_> {
        let mut state = self.lifecycle.lock().unwrap();
        state.generation = state.generation.wrapping_add(1);
        state.starting += 1;
        FeatureStart(&self.lifecycle)
    }

    pub(super) fn current(&self, epoch: u64) -> bool {
        self.epoch.load(Ordering::Acquire) == epoch
    }
}

/// The applied workflow when it holds a preset, languages and translators of its own. The built-in
/// one is the settings themselves, also where they change after it was applied: only its routes stay
/// as they were then.
fn saved(selected: &Option<Project>) -> Option<&Project> {
    selected.as_ref().filter(|project| project.id != 0)
}

/// What the nodes of a workflow change as it is made the running one.
struct Changed {
    /// The sources whose device they change.
    devices: Vec<super::super::audio_devices::Source>,
    /// Whether they change how text is read aloud or how the voice is converted.
    voice: bool,
}

/// Possible destinations of typed text. A preview cannot promise delivery.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct TypedDestinations {
    pub chatbox: bool,
    pub translation: Option<String>,
    pub speech: bool,
    pub virtual_mic: bool,
    pub speakers: bool,
    pub captions: bool,
    pub vr_log: bool,
    pub broadcast: bool,
    pub log: bool,
    pub files: bool,
    pub append: bool,
}

impl Core {
    /// Read the same route limits and translator as message admission. Do not reserve a
    /// sequence, start a workflow or open a log just to display a preview.
    pub fn typed_destinations(&self) -> TypedDestinations {
        use crate::config::keys;
        let config = self.config();
        let input = self.delivery_inputs(TextSource::Chat);
        let overlay = config.overlay();
        let captions = self.captions_take(TextSource::Chat);
        let (mic, speakers) = self.voice_output_routes();
        let tts = self.running_features()[4];
        let saving = self.saving_files();
        let selected = self.delivery.selected.read().unwrap();
        let speech = tts && selected.as_ref().is_none_or(|p| {
            p.graph.node_in_use(runtimes::SPEECH).is_some_and(|n| p.graph.speech_input("core.chat", &n.id) != "off")
        });
        TypedDestinations {
            chatbox: config.read(keys::SEND_MESSAGE_TO_VRC) && input.routes.get("chat_chatbox").on,
            translation: (config.read(keys::ENABLE_TRANSLATION) && input.available).then_some(input.engine),
            speech,
            virtual_mic: speech && mic,
            speakers: speech && speakers,
            captions: captions && overlay.desktop,
            vr_log: overlay.large_log,
            broadcast: config.read(keys::WEBSOCKET_SERVER) || config.read(keys::OBS_BROWSER_SOURCE),
            log: config.read(keys::LOGGER_FEATURE),
            files: saving && selected.as_ref().is_some_and(|p| p.files[1] != 0),
            append: selected.as_ref().is_some_and(|p| p.graph.nodes.iter().any(|n| {
                n.kind == free_graph::FILE_APPEND_KIND && p.graph.nodes.iter().any(|src| {
                    src.kind == "core.chat" && p.graph.has_enabled_path_in_graph(&src.id, &n.id)
                })
            })),
        }
    }

    pub fn default_project(&self) -> Project {
        Project::from_config(self.config())
    }

    pub fn active_project(&self) -> Option<Project> {
        saved(&self.delivery.selected.read().unwrap()).cloned()
    }

    /// The effective saved languages, including changes made for this run.
    pub fn language_project(&self) -> Option<Project> {
        let selected = self.delivery.selected.read().unwrap();
        let live = self.delivery.lifecycle.lock().unwrap().languages.clone();
        live.as_deref().or_else(|| saved(&selected)).cloned()
    }

    pub fn language_hotkey_context(&self) -> Value {
        let tab = self.config().read(crate::config::keys::SELECTED_TAB_NO);
        let epoch = self.delivery_epoch();
        let generation = self.delivery.lifecycle.lock().unwrap().generation;
        // Features can resume on the retained plan after a stop.
        json!({"tab": tab, "epoch": epoch, "generation": generation, "running": self.running_workflow().is_some()})
    }

    pub(in crate::controller) fn apply_run_languages(&self, epoch: u64, generation: u64, project: Project) -> bool {
        let mut state = self.delivery.lifecycle.lock().unwrap();
        if state.generation != generation || !self.delivery.current(epoch) {
            return false;
        }
        state.languages = Some(Arc::new(project));
        true
    }

    pub fn revoke_delivery(&self) -> u64 {
        let epoch = self.delivery.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.write_obs_text(String::new(), || true);
        self.live.bump_stop_generation();
        let trimasel = self.take_trimasel_receiver_for_stop();
        self.translation.siwc.stop_with(&self.translation.stop_generation);
        self.translation.cli.stop_with(&self.translation.stop_generation);
        self.stop_plugins();
        self.stop_files();
        self.stop_utilities();
        if let Some(server) = trimasel {
            server.stop();
        }
        epoch
    }

    /// As [`Self::revoke_delivery`], but only while nothing was started or stopped since `epoch`.
    /// What an answer allowed to stop is what ran then, not what another screen started meanwhile.
    pub fn revoke_delivery_since(&self, epoch: u64) -> Option<u64> {
        let next = epoch.wrapping_add(1);
        self.delivery.epoch.compare_exchange(epoch, next, Ordering::AcqRel, Ordering::Acquire).ok()?;
        self.write_obs_text(String::new(), || true);
        self.live.bump_stop_generation();
        let trimasel = self.take_trimasel_receiver_for_stop();
        self.translation.siwc.stop_with(&self.translation.stop_generation);
        self.translation.cli.stop_with(&self.translation.stop_generation);
        self.stop_plugins();
        self.stop_files();
        self.stop_utilities();
        if let Some(server) = trimasel {
            server.stop();
        }
        Some(next)
    }

    pub fn delivery_epoch(&self) -> u64 {
        self.delivery.epoch.load(Ordering::Acquire)
    }

    pub(crate) fn project_path(&self, id: u64) -> std::path::PathBuf {
        self.config().path().with_file_name(format!("{id}.astarot-graph.json"))
    }

    pub(crate) fn read_project_raw(&self, id: u64) -> Option<(Project, Value)> {
        let data = crate::config::project_file::read(&self.project_path(id)).ok()?;
        let mut item = Project::decode_local(&data, Some(&self.plugin_root())).filter(|item| item.id == id && id != 0 && item.revision > 0)?;
        item.follow_settings(self.config());
        Some((item, data))
    }

    pub(crate) fn read_project(&self, id: u64) -> Option<Project> {
        self.read_project_raw(id).map(|(item, _)| item)
    }

    /// Reads the local-only node graph revisit view state (`graph-view-state.json`).
    pub fn graph_view_state(&self) -> view_state::GraphViewState {
        view_state::GraphViewState::load(&self.config().environment().state_dir)
    }

    /// Enumerate once so a failed directory read is distinguishable from an empty library.
    /// Keep valid files even if another entry cannot be decoded or enumerated.
    pub fn workflow_library(&self) -> (Vec<Project>, Vec<u64>, Option<std::io::ErrorKind>) {
        let mut projects = Vec::new();
        let mut broken = Vec::new();
        let mut error = None;
        let entries = match std::fs::read_dir(&self.config().environment().state_dir) {
            Ok(entries) => entries,
            Err(e) => return (projects, broken, Some(e.kind())),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => {
                    error = Some(e.kind());
                    continue;
                }
            };
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".astarot-graph.json"))
                .and_then(|s| s.parse().ok()) else { continue };
            match self.read_project(id) {
                Some(project) => projects.push(project),
                None => broken.push(id),
            }
        }
        workflow::sort(self, &mut projects);
        (projects, broken, error)
    }

    pub fn broken_plans(&self) -> Vec<u64> {
        self.workflow_library().1
    }

    pub fn saved_projects(&self) -> Vec<Project> {
        self.workflow_library().0
    }

    pub(crate) fn lock_workflow_op(&self) -> std::sync::MutexGuard<'_, ()> {
        self.delivery
            .workflow_op
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn save_project(&self, mut draft: Project) -> std::io::Result<Project> {
        use std::io::ErrorKind;
        let _workflow_op = self.lock_workflow_op();
        draft.name = draft.name.trim().to_owned();
        if !draft.valid_files() || !draft.valid_name() || !draft.unresolved.is_empty() || !TABS.contains(&draft.tab.as_str()) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let mut previous = None;
        let expected = if draft.revision == 0 {
            draft.id = self.saved_projects().iter().map(|p| p.id).max().unwrap_or(0).max(workflow::reserved(self)?).checked_add(1).ok_or(ErrorKind::InvalidData)?;
            while self.project_path(draft.id).try_exists()? {
                draft.id = draft.id.checked_add(1).ok_or(ErrorKind::InvalidData)?;
            }
            None
        } else {
            let (saved, saved_raw) = self.read_project_raw(draft.id).ok_or(ErrorKind::InvalidData)?;
            if saved.revision != draft.revision || !saved.unresolved.is_empty() {
                return Err(ErrorKind::AlreadyExists.into());
            }
            previous = Some(saved);
            Some(saved_raw)
        };
        draft.sync_graph();
        let engines = runtimes::SettingsEngines::read(self.config());
        draft.graph.follow_settings(&engines);
        draft.graph.own_runtimes(&engines);
        // A plugin removed since its node was turned on leaves the node off.
        draft.graph.programs.retain(|_, program| self.check_plugin(program).is_ok());
        draft.enforce_consent(false);
        if draft.graph.validate().is_err() || !draft.is_runtime_in_sync_with_graph() {
            return Err(ErrorKind::InvalidInput.into());
        }
        draft.revision = draft.revision.checked_add(1).ok_or(ErrorKind::InvalidData)?;
        let data = draft.encode();
        if crate::config::to_python_json(&data).len() as u64 > crate::config::project_file::LIMIT {
            return Err(ErrorKind::FileTooLarge.into());
        }
        let path = self.project_path(draft.id);
        let write = || crate::config::write_project(&path, expected.as_ref(), &data);
        // Around the plugins too: a stop waits for the locks that they hold for the write.
        crate::config::retry_held_open(&path, || match &previous {
            Some(saved) => self.plugins.save_routes(saved, &draft, write),
            None => write(),
        })?;
        Ok(draft)
    }

    pub fn can_select_project(&self, candidate: &Project) -> bool {
        if candidate.id == 0 {
            return candidate == &self.default_project();
        }
        candidate.unresolved.is_empty()
            && TABS.contains(&candidate.tab.as_str())
            && candidate.provider_matches(&self.default_project())
            && self.read_project(candidate.id).as_ref() == Some(candidate)
    }

    /// Called after the existing controls have acknowledged the stops.
    /// A concurrent stop, edit or start invalidates the switch.
    pub fn select_project(&self, candidate: Project, epoch: u64) -> bool {
        self.commit_project(candidate, epoch, false)
    }

    /// Workflow activation also restricts the built-in row. The legacy settings
    /// action still returns to the live configuration without a saved selection.
    pub fn activate_workflow(&self, candidate: Project, epoch: u64) -> bool {
        self.commit_project(candidate, epoch, true)
    }

    fn commit_project(&self, candidate: Project, epoch: u64, workflow: bool) -> bool {
        let Some(Changed { devices, voice }) = self.switch_project(candidate, epoch, workflow) else { return false };
        self.stop_utilities();
        // The new values count from the switch on. What follows them asks the system for its
        // devices, and so waits for the locks of the switch to go.
        self.audio_devices().follow_node_choices(&devices);
        if voice && let Some(voice) = self.voice() {
            voice.apply_nodes();
        }
        if let Some(active) = self.active_project() {
            self.start_resident_plugins(&active);
            self.start_workflow_triggers(&active);
            self.sync_trimasel_receiver_for(&active, epoch.wrapping_add(1));
            self.emit_core_plugin_event(
                "workflow.applied",
                json!({ "plan": active.id, "name": active.name }),
            );
        }
        self.readiness_watch().poke();
        true
    }

    /// Both UI and live activation must reopen OSC after Stop all, including a workflow
    /// with avatar controls but no chatbox route.
    fn commit_with_osc(&self, chatbox: bool, avatar: bool, commit: impl FnOnce() -> bool) -> bool {
        let needs_osc = chatbox || (avatar && self.config().experimental().features.is_on(super::super::avatar::FEATURE_ID));
        match self.adapters().filter(|_| needs_osc) {
            Some(adapters) => adapters.with_workflow_osc(commit),
            None => commit(),
        }
    }

    /// Makes `candidate` the running workflow. Answers what its nodes change, or `None` when it was
    /// refused.
    fn switch_project(&self, mut candidate: Project, epoch: u64, workflow: bool) -> Option<Changed> {
        let _workflow_op = self.lock_workflow_op();
        let generation = {
            let state = self.delivery.lifecycle.lock().unwrap();
            if state.starting != 0 {
                return None;
            }
            state.generation
        };
        if self.shutdown_requested()
            || !self.delivery.current(epoch)
            || self.recording_phrase()
            || !self.can_select_project(&candidate)
            || self.active_features().contains(&true)
            || !self.voice_target_idle("rvc")
            || self.talk_ai_active()
        {
            return None;
        }
        let _languages = self.language_lock.lock().unwrap();
        let mut selected = self.delivery.selected.write().unwrap();
        let default = self.default_project();
        if !candidate.provider_matches(&default) || (candidate.id == 0 && candidate != default) {
            return None;
        }
        let avatar = candidate.graph.allows_avatar_link();
        let send = workflow && candidate.id != 0 && self.config().read(crate::config::keys::SEND_MESSAGE_TO_VRC)
            && ["mic_chatbox", "chat_chatbox"].iter().any(|id| candidate.routes.get(id).on);
        if workflow && candidate.id == 0 {
            candidate.enforce_consent(false);
        }
        let mut changed = None;
        // Acquire the lifecycle lock last, including when installing a new sender.
        let commit = || {
            let mut state = self.delivery.lifecycle.lock().unwrap();
            if state.generation != generation
                || self.delivery.epoch.compare_exchange(epoch, epoch.wrapping_add(1), Ordering::AcqRel, Ordering::Acquire).is_err()
            {
                return false;
            }
            self.stop_files();
            if !self.plugins.reset_if(false, || self.delivery.current(epoch.wrapping_add(1))) {
                return false;
            }
            let values = if workflow || candidate.id != 0 { candidate.runtime_values() } else { candidate.node_values() };
            let devices = self.audio_devices().set_node_choices([values.mic.clone(), values.speaker.clone()], values.speaker_app.clone());
            let voice = self.voice().is_some_and(|voice| voice.set_nodes(&values));
            let _ = self.transcription().set_node_engines(values.recognition);
            if let Some(adapters) = self.adapters() {
                adapters.avatar.allow(avatar, candidate.graph.has_avatar_link());
            }
            *selected = (workflow || candidate.id != 0).then_some(candidate);
            state.languages = None;
            state.running = true;
            changed = Some(Changed { devices, voice });
            true
        };
        let done = self.commit_with_osc(send, avatar, commit);
        changed.filter(|_| done)
    }

    /// Collects all active busy reasons that prevent a live standby workflow switch (D4).
    ///
    /// Note that `lifecycle.running == true` (applied standby) is NOT a busy reason when every
    /// feature, RVC, Talk AI, file saving/finalizing/stopping, phrase recording, and pending start
    /// are off.
    pub fn live_busy_reasons(&self) -> Vec<String> {
        let mut reasons = Vec::new();
        const NAMES: [&str; 6] = [
            "translation",
            "mic_input",
            "listening",
            "ocr",
            "tts",
            "rvc",
        ];
        for (active, name) in self.active_features().into_iter().zip(NAMES) {
            if active {
                reasons.push(name.to_owned());
            }
        }
        if !self.voice_target_idle("rvc") && !reasons.iter().any(|r| r == "rvc") {
            reasons.push("rvc".to_owned());
        }
        if self.talk_ai_active() {
            reasons.push("talk_ai".to_owned());
        }
        let file_status = self.file_status();
        if self.saving_files() {
            reasons.push("saving_files".to_owned());
        }
        if !file_status.finalizing.is_empty() {
            reasons.push("finalizing_files".to_owned());
        }
        if file_status.stopping {
            reasons.push("stopping_files".to_owned());
        }
        if self.recording_phrase() {
            reasons.push("recording_phrase".to_owned());
        }
        if self.delivery.lifecycle.lock().unwrap().starting != 0 {
            reasons.push("feature_starting".to_owned());
        }
        reasons
    }

    /// Switches the applied workflow in standby ONLY when every feature, RVC, Talk AI, file
    /// saving/finalizing/stopping, phrase recording, and start transition are completely idle.
    ///
    /// Never calls `stop_files()` or stops any running feature (D4). Rejects with `WorkflowBusy`
    /// (exit 5) when busy, and `EditorDirty` (exit 4) when the target workflow is being edited
    /// with unsaved changes in the UI (D5).
    pub fn activate_workflow_if_idle(
        &self,
        id: u64,
        expected_rev: Option<u64>,
    ) -> Result<Project, graph::PlanError> {
        use graph::PlanError::*;
        if self.shutdown_requested() {
            return Err(LiveUnavailable);
        }
        let _workflow_op = self.lock_workflow_op();
        let reasons = self.live_busy_reasons();
        if !reasons.is_empty() {
            return Err(WorkflowBusy(reasons));
        }
        if self.live.editor_snapshot().is_dirty_or_unsynced_for(id) {
            return Err(EditorDirty);
        }

        let mut candidate = if id == 0 {
            if expected_rev.is_some_and(|r| r != 0) {
                return Err(RevisionConflict);
            }
            self.default_project()
        } else {
            let Some(project) = self.read_project(id) else {
                return Err(NotFound);
            };
            if !project.unresolved.is_empty() {
                return Err(UnresolvedNodes);
            }
            if expected_rev.is_some_and(|r| r != project.revision) {
                return Err(RevisionConflict);
            }
            project
        };

        let default = self.default_project();
        if !candidate.provider_matches(&default) {
            return Err(ValidationFailed(vec![
                "translation engine on the workflow's selected tab does not match the app".into(),
            ]));
        }

        let epoch = self.delivery_epoch();
        let generation = {
            let state = self.delivery.lifecycle.lock().unwrap();
            if state.starting != 0 {
                return Err(WorkflowBusy(vec!["feature_starting".into()]));
            }
            state.generation
        };
        // Check Talk AI after capturing `generation` and before acquiring `language_lock`
        // (lock_order.rs forbids taking TalkSession while Language is held): any Talk AI
        // start that begins after `generation` was captured increments `state.generation`
        // via `begin_start`, causing the commit guard below to reject cleanly.
        if self.talk_ai_active() {
            return Err(WorkflowBusy(vec!["talk_ai".into()]));
        }

        let _languages = self.language_lock.lock().unwrap();
        let mut selected = self.delivery.selected.write().unwrap();
        // Hold the editor read guard across commit so UI edits cannot mark the target dirty mid-switch.
        let editor_guard = self.live.editor_read_guard();
        if editor_guard.is_dirty_or_unsynced_for(id) {
            return Err(EditorDirty);
        }
        if !self.delivery.current(epoch) || !self.can_select_project(&candidate) {
            return Err(RevisionConflict);
        }
        let avatar = candidate.graph.allows_avatar_link();
        let send = candidate.id != 0
            && self.config().read(crate::config::keys::SEND_MESSAGE_TO_VRC)
            && ["mic_chatbox", "chat_chatbox"]
                .iter()
                .any(|rid| candidate.routes.get(rid).on);
        if candidate.id == 0 {
            candidate.enforce_consent(false);
        }

        let mut changed = None;
        let committed_project = candidate.clone();
        let commit = || {
            let mut state = self.delivery.lifecycle.lock().unwrap();
            if state.generation != generation
                || state.starting != 0
                || self.saving_files()
                || !self.file_status().finalizing.is_empty()
                || self.file_status().stopping
                || self.active_features_without_selected().contains(&true)
                || !self.voice_target_idle("rvc")
                || self.recording_phrase()
                || self
                    .delivery
                    .epoch
                    .compare_exchange(epoch, epoch.wrapping_add(1), Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
            {
                return false;
            }
            if !self
                .plugins
                .reset_if(false, || self.delivery.current(epoch.wrapping_add(1)))
            {
                return false;
            }
            let values = candidate.runtime_values();
            let devices = self
                .audio_devices()
                .set_node_choices([values.mic.clone(), values.speaker.clone()], values.speaker_app.clone());
            let voice = self.voice().is_some_and(|voice| voice.set_nodes(&values));
            let _ = self.transcription().set_node_engines(values.recognition);
            if let Some(adapters) = self.adapters() {
                adapters.avatar.allow(avatar, candidate.graph.has_avatar_link());
            }
            *selected = Some(candidate);
            state.languages = None;
            state.running = true;
            changed = Some(Changed { devices, voice });
            true
        };
        let done = self.commit_with_osc(send, avatar, commit);
        drop(editor_guard);
        drop(selected);
        drop(_languages);
        drop(_workflow_op);
        let Some(Changed { devices, voice }) = changed.filter(|_| done) else {
            let reasons = self.live_busy_reasons();
            if !reasons.is_empty() {
                return Err(WorkflowBusy(reasons));
            }
            return Err(RevisionConflict);
        };
        self.stop_utilities();
        self.audio_devices().follow_node_choices(&devices);
        if voice && let Some(voice) = self.voice() {
            voice.apply_nodes();
        }
        self.start_resident_plugins(&committed_project);
        self.start_workflow_triggers(&committed_project);
        self.sync_trimasel_receiver_for(&committed_project, epoch.wrapping_add(1));
        self.emit_core_plugin_event("workflow.applied", json!({
            "plan": committed_project.id, "name": committed_project.name,
        }));
        self.readiness_watch().poke();
        Ok(committed_project)
    }

    pub fn talk_ai_active(&self) -> bool {
        matches!(self.talk_ai_status()["phase"].as_str(), Some("connecting" | "ready"))
    }

    /// A live device switch can open during translation, but cannot widen the selected plan.
    pub(crate) fn output_route(&self, route: Option<&str>) -> crate::config::RouteSwitch {
        let Some(id) = route else { return Default::default() };
        let selected = self.delivery.selected.read().unwrap();
        let mut routes = self.config().read(crate::config::keys::ROUTE_SWITCHES);
        if let Some(project) = selected.as_ref() {
            routes.limit_to(&project.routes);
        }
        routes.get(id)
    }

    /// Whether the lines of `source` go to the captions on the desktop: the workflow that runs, or
    /// the built-in one while none does, leads their text there. What is heard and what is read in
    /// the chat also follow the live switch of their route, as on the logs inside VR.
    pub fn captions_take(&self, source: TextSource) -> bool {
        match source {
            TextSource::Speaker => self.output_route(Some("speaker_caption")).on,
            TextSource::Ocr => self.output_route(Some("ocr_caption")).on,
            TextSource::Mic | TextSource::Chat => self.running_graph_leads_to_captions(source.node_kind()),
        }
    }

    /// As [`Self::captions_take`], for the answers of Talk AI.
    pub(crate) fn captions_take_answers(&self) -> bool {
        self.running_graph_leads_to_captions("core.talk_ai")
    }

    /// Asked for every line. The built-in workflow, which holds while none runs, leads only what is
    /// heard and what is read in the chat to the captions, so it is not built to answer this.
    fn running_graph_leads_to_captions(&self, kind: &str) -> bool {
        self.delivery.selected.read().unwrap().as_ref().is_some_and(|project| project.graph.text_reaches_captions(kind))
    }

    /// What a message of `source` is admitted with. Its languages and its translator are those of
    /// the preset that the applied workflow gives the source.
    pub(crate) fn delivery_inputs(&self, source: TextSource) -> DeliveryInputs {
        self.delivery_inputs_for(source, None)
    }

    pub(in crate::controller) fn delivery_inputs_for(&self, source: TextSource, input: Option<&str>) -> DeliveryInputs {
        let selected = self.delivery.selected.read().unwrap();
        let live = self.delivery.lifecycle.lock().unwrap().languages.clone();
        let epoch = self.delivery_epoch();
        let (mut routes, mut tab, mut own, mut targets, engines) = self.config().delivery_settings();
        if let Some(project) = selected.as_ref() {
            // A copy cannot override a live revocation on the device.
            routes.limit_to(&project.routes);
        }
        let saved = live.as_deref().or_else(|| saved(&selected));
        let translation = saved.and_then(|project| match input {
            Some(id) => project.graph.plugin_translation(id),
            None => project.graph.translation_of(source),
        });
        if let Some(project) = saved {
            translation.map_or(project.tab.as_str(), |node| project.preset_of_node(node)).clone_into(&mut tab);
            own.clone_from(&project.own);
            targets.clone_from(&project.targets);
        }
        let engine = engines.engine(&tab).to_owned();
        let available = (input.is_none() || translation.is_some())
            && saved.is_none_or(|project| self.translates_with(project, &tab, &engine));
        let custom_instructions = translation.and_then(|node| node.own_translation_instructions()).map(str::to_owned);
        DeliveryInputs { epoch, routes, your: own.tab(&tab).clone(), target: targets.tab(&tab).clone(), tab, engine, available, custom_instructions }
    }

    /// Whether the applied workflow goes on with the local translator that the core put in the
    /// place of its own, and no preset it uses is stopped.
    pub fn local_stands_in(&self) -> bool {
        let selected = self.delivery.selected.read().unwrap();
        let live = self.delivery.lifecycle.lock().unwrap().languages.clone();
        let engines = self.config().read(crate::config::keys::SELECTED_TRANSLATION_ENGINES);
        live.as_deref().or_else(|| saved(&selected)).is_some_and(|project| {
            let tabs = project.presets_in_use();
            tabs.iter().any(|tab| engines.engine(tab) != project.engines.engine(tab))
                && tabs.iter().all(|tab| self.translates_with(project, tab, engines.engine(tab)))
        })
    }

    /// Whether `engine`, the translator the settings give `tab` now, translates for a workflow: the
    /// one it was saved with, or the local one that the core put in its place. Another choice of
    /// the user's does not.
    fn translates_with(&self, project: &Project, tab: &str, engine: &str) -> bool {
        let own = project.engines.engine(tab);
        engine == own || engine == LOCAL_ENGINE && self.local_in_place_of(tab, own)
    }

    /// The translators of the presets in use: of the applied workflow's, or of the chosen one.
    pub(crate) fn translators_in_use(&self) -> Vec<String> {
        let selected = self.delivery.selected.read().unwrap();
        let live = self.delivery.lifecycle.lock().unwrap().languages.clone();
        let (_, tab, _, _, engines) = self.config().delivery_settings();
        match live.as_deref().or_else(|| saved(&selected)) {
            Some(project) => project.presets_in_use().into_iter().map(|tab| engines.engine(tab).to_owned()).collect(),
            None => vec![engines.engine(&tab).to_owned()],
        }
    }

    /// The languages a source is heard in: your languages for the microphone and the targets for
    /// what others say, of the preset the source is translated by.
    pub(crate) fn heard_languages(&self, source: TextSource) -> TabSlots {
        let selected = self.delivery.selected.read().unwrap();
        let live = self.delivery.lifecycle.lock().unwrap().languages.clone();
        let (_, tab, own, targets, _) = self.config().delivery_settings();
        let (tab, own, targets) = match live.as_deref().or_else(|| saved(&selected)) {
            Some(project) => (project.preset_of(source), &project.own, &project.targets),
            None => (tab.as_str(), &own, &targets),
        };
        if matches!(source, TextSource::Mic | TextSource::Chat) { own.tab(tab) } else { targets.tab(tab) }.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Services, test_support::core};

    fn legacy_plan(core: &Core, name: &str) -> Project {
        Project { name: name.into(), ..core.default_project() }
    }

    // These cases exercise live routes after the user approves Chatbox.
    fn approved(core: &Core, name: &str) -> Project {
        let mut project = core.default_project();
        project.name = name.into();
        project.graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap().confirm_consent();
        project
    }

    #[test]
    fn language_hotkeys_change_each_effective_preset_once_for_this_run_only() {
        use crate::config::keys;
        use crate::controller::languages::language_hotkey;
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut project = approved(&core, "conversation");
        for tab in TABS { project.engines.set(tab, "DeepL_API"); }
        core.config().write(keys::SELECTED_TRANSLATION_ENGINES, project.engines.clone()).unwrap();
        core.set_engine_status("DeepL_API", true);
        let receive = project.graph.nodes.iter_mut().find(|node| node.id == "tx.receive").unwrap();
        assert!(receive.set_own(&node_values::NodeValue::Languages("2".into())));
        let saved = core.save_project(project).unwrap();
        let stale = core.language_hotkey_context();
        assert!(core.select_project(saved.clone(), core.delivery_epoch()));
        let before = core.config().delivery_settings();
        assert_ne!(language_hotkey(&core, true, crate::protocol::input::FromRequest::from_request(&stale)).status, 200);
        let request = core.language_hotkey_context();
        let press = |next| language_hotkey(&core, next, crate::protocol::input::FromRequest::from_request(&request));
        let reply = press(false);
        assert_eq!(reply.status, 200);
        assert_eq!(reply.result["presets"].as_array().unwrap().len(), 2);
        for source in [TextSource::Mic, TextSource::Chat, TextSource::Speaker] {
            let input = core.delivery_inputs(source);
            assert_eq!(input.your.first(), saved.targets.tab(&input.tab).first());
            assert_eq!(input.target.first(), saved.own.tab(&input.tab).first());
            assert_eq!(core.heard_languages(source), if source == TextSource::Speaker { input.target } else { input.your });
        }
        let mut engines = saved.engines.clone();
        engines.set("3", LOCAL_ENGINE);
        core.config().write(keys::SELECTED_TRANSLATION_ENGINES, engines).unwrap();
        assert_ne!(press(true).status, 200);
        assert_eq!(core.delivery_inputs(TextSource::Mic).tab, "1");
        assert_eq!(core.delivery_inputs(TextSource::Speaker).tab, "2");
        core.config().write(keys::SELECTED_TRANSLATION_ENGINES, saved.engines.clone()).unwrap();
        assert_eq!(press(true).status, 200);
        assert_eq!(core.delivery_inputs(TextSource::Mic).tab, "2");
        assert_eq!(core.delivery_inputs(TextSource::Speaker).tab, "3");
        assert_eq!(core.running_workflow(), Some(saved.clone()));
        assert_eq!(core.read_project(saved.id), Some(saved.clone()));
        assert_eq!(core.config().delivery_settings(), before);
        assert!(core.finish_workflow_stop(core.delivery_epoch()));
        assert_ne!(press(true).status, 200);
        assert_eq!(core.language_project(), Some(saved.clone()));
        assert!(core.select_project(saved.clone(), core.delivery_epoch()));
        assert_eq!(core.language_project(), Some(saved.clone()));
        assert_eq!(language_hotkey(&core, true, crate::protocol::input::FromRequest::from_request(&core.language_hotkey_context())).status, 200);
        assert!(core.select_project(saved.clone(), core.delivery_epoch()));
        assert_eq!(core.language_project(), Some(saved));
    }

    #[test]
    fn the_captions_take_what_the_running_workflow_leads_there() {
        use free_graph::WorkflowTemplate;
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        // [microphone, typed, heard, read in the chat], and the answers of Talk AI.
        let taken = || (TextSource::ALL.map(|source| core.captions_take(source)), core.captions_take_answers());
        let (mic, heard) = ([true, false, false, false], [false, false, true, false]);
        // No workflow runs: the built-in one says it.
        assert_eq!(taken(), ([false, false, true, true], false));
        let built_in = core.default_project().graph;
        assert_eq!(
            TextSource::ALL.map(|source| built_in.text_reaches_captions(source.node_kind())),
            [false, false, true, true],
        );
        assert!(!built_in.text_reaches_captions("core.talk_ai"));
        core.config().set("ROUTE_SWITCHES", json!({ "speaker_caption": { "on": false } })).unwrap();
        assert_eq!(taken(), ([false, false, false, true], false));
        core.config().set("ROUTE_SWITCHES", json!({ "speaker_caption": { "on": true } })).unwrap();

        let run = |template: WorkflowTemplate, off: &[&str]| {
            let mut project = core.default_project().duplicate("Captions".into());
            project.id = 7;
            project.graph = template.build_graph("1");
            for node in project.graph.nodes.iter_mut().filter(|node| node.kind == "core.talk_ai") {
                node.confirm_consent();
            }
            let ids: Vec<_> = project.graph.nodes.iter().map(|node| node.id.clone()).collect();
            for id in ids {
                project.graph.set_node_enabled(&id, !off.contains(&id.as_str())).unwrap();
            }
            project.sync_runtime_from_graph();
            *core.delivery.selected.write().unwrap() = Some(project);
            taken()
        };
        assert_eq!(run(WorkflowTemplate::CaptionOnly, &[]), (mic, false));
        assert_eq!(run(WorkflowTemplate::Listening, &[]), (heard, false));
        // Without the translation the recognized words still arrive.
        assert_eq!(run(WorkflowTemplate::CaptionOnly, &["tpl.tx"]), (mic, false));
        for off in ["tpl.mic", "tpl.asr", "tpl.caption"] {
            assert_eq!(run(WorkflowTemplate::CaptionOnly, &[off]), ([false; 4], false), "{off} is off");
        }
        // Talk AI gives on its answer, and not what the microphone hears.
        assert_eq!(run(WorkflowTemplate::TalkAi, &[]), ([false; 4], true));
        // The live switch of the route holds for a saved workflow too.
        core.config().set("ROUTE_SWITCHES", json!({ "speaker_caption": { "on": false } })).unwrap();
        assert_eq!(run(WorkflowTemplate::Listening, &[]), ([false; 4], false));
    }

    #[test]
    fn a_plan_waits_for_every_start_even_before_a_switch_reports_it() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let epoch = core.delivery_epoch();
        let first = core.delivery.begin_start();
        let second = core.delivery.begin_start();
        assert!(!core.active_features().contains(&true));
        assert!(!core.select_project(core.default_project(), epoch));
        drop(first);
        assert!(!core.select_project(core.default_project(), epoch));
        drop(second);
        assert!(core.select_project(core.default_project(), epoch));
    }

    #[test]
    fn duplicate_project_keys_are_broken_before_selection_or_save() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let saved = core.save_project(core.default_project().duplicate("Demo".into())).unwrap();
        let path = core.project_path(saved.id);
        let duplicate = saved.encode().to_string().replacen('{', r#"{"revision":1,"#, 1);
        std::fs::write(&path, &duplicate).unwrap();
        assert!(core.saved_projects().is_empty());
        assert_eq!(core.broken_plans(), [saved.id]);
        assert!(!core.can_select_project(&saved));
        assert_eq!(std::fs::read_to_string(path).unwrap(), duplicate);
    }

    #[test]
    fn a_saved_plan_only_changes_admission_after_apply_and_rejects_stale_writers() {
        for planned in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut services = Services::default();
            services.transcription.caption_plan = planned;
            let core = core(dir.path(), services);
            let original = core.default_project();
            let mut copy = approved(&core, "会話");
            copy.routes.get_mut("chat_chatbox").unwrap().on = false;
            copy.tab = "2".into();
            let saved = core.save_project(copy).unwrap();
            let previous = core.admit_message(&CHAT, None, true);
            assert!(core.output_route(Some("chat_chatbox")).on);
            assert_eq!(previous.plan.is_some(), planned);
            assert!(core.select_project(saved.clone(), core.delivery_epoch()));
            assert!(!core.delivery.current(previous.snapshot.delivery_epoch));
            let admitted = core.admit_message(&CHAT, None, true);
            assert!(!core.output_route(Some("chat_chatbox")).on);
            assert_eq!(admitted.snapshot.tab, "2");
            assert!(core.output_route(Some("mic_chatbox")).on);
            assert_eq!(core.default_project(), original);
            let mut targets = original.targets.clone();
            *targets.tab_mut("3").unwrap().get_mut("1").unwrap() = crate::config::LanguageChoice::new("French", "France", true);
            core.config().write(crate::config::keys::SELECTED_TARGET_LANGUAGES, targets).unwrap();
            assert_ne!(core.default_project().targets, original.targets);
            assert_eq!(saved.targets, original.targets);
            core.config().write(crate::config::keys::SELECTED_TARGET_LANGUAGES, original.targets.clone()).unwrap();
            let mut changed = saved.clone();
            changed.routes.get_mut("chat_chatbox").unwrap().on = true;
            let next = core.save_project(changed).unwrap();
            assert!(core.save_project(saved.clone()).is_err());
            assert!(!core.can_select_project(&saved));
            assert_eq!(core.active_project(), Some(saved));
            let old = core.delivery_epoch();
            core.revoke_delivery();
            assert!(!core.select_project(next.clone(), old));
            assert!(core.select_project(original, core.delivery_epoch()));
            assert_eq!(core.active_project(), None);
            assert_eq!(core.saved_projects(), [next]);
            assert!(core.output_route(Some("chat_chatbox")).on);
        }
    }

    #[test]
    fn each_source_is_admitted_and_heard_with_the_languages_and_the_translator_of_its_translation() {
        use super::super::{MIC, OCR, SPEAKER};
        use crate::config::{LanguageChoice, keys};
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let config = core.config();
        let (mut own, mut targets, mut engines) =
            (config.read(keys::SELECTED_YOUR_LANGUAGES), config.read(keys::SELECTED_TARGET_LANGUAGES), config.read(keys::SELECTED_TRANSLATION_ENGINES));
        for (tab, mine, theirs, engine) in [("1", "Japanese", "English", "CTranslate2"), ("2", "English", "Korean", "DeepL_API")] {
            let country = |language: &str| match language { "Japanese" => "Japan", "English" => "United States", _ => "South Korea" };
            *own.tab_mut(tab).unwrap().first_mut().unwrap() = LanguageChoice::new(mine, country(mine), true);
            *targets.tab_mut(tab).unwrap().first_mut().unwrap() = LanguageChoice::new(theirs, country(theirs), true);
            engines.set(tab, engine);
        }
        config.write(keys::SELECTED_YOUR_LANGUAGES, own).unwrap();
        config.write(keys::SELECTED_TARGET_LANGUAGES, targets).unwrap();
        config.store_computed(keys::SELECTED_TRANSLATION_ENGINES, engines.clone());

        let mut plan = core.default_project().duplicate("Two languages".into());
        let receive = plan.graph.nodes.iter_mut().find(|node| node.id == "tx.receive").unwrap();
        assert!(receive.set_own(&node_values::NodeValue::Languages("2".into())));
        let saved = core.save_project(plan).unwrap();
        let first = |slots: &TabSlots| slots.first().unwrap().language.clone();
        let admitted = |spec: &Spec| {
            let snapshot = core.admit_message(spec, None, true).snapshot;
            (snapshot.tab.clone(), first(&snapshot.your), first(&snapshot.target), snapshot.engine.clone())
        };
        let of = |tab: &str, mine: &str, theirs: &str, engine: &str| (tab.to_owned(), mine.to_owned(), theirs.to_owned(), engine.to_owned());
        let (one, two) = (of("1", "Japanese", "English", "CTranslate2"), of("2", "English", "Korean", "DeepL_API"));
        assert_eq!([MIC, CHAT, SPEAKER, OCR].map(|spec| admitted(&spec)), [one.clone(), one.clone(), one.clone(), one.clone()]);
        assert_eq!(core.translators_in_use(), ["CTranslate2"]);
        assert!(core.select_project(saved.clone(), core.delivery_epoch()));
        assert_eq!([MIC, CHAT, SPEAKER, OCR].map(|spec| admitted(&spec)), [one.clone(), one.clone(), two.clone(), two]);
        assert_eq!(core.translators_in_use(), ["CTranslate2", "DeepL_API"]);
        // The microphone is heard in your language, and the others in the languages they speak.
        let heard = |source| first(&core.heard_languages(source));
        assert_eq!([TextSource::Mic, TextSource::Speaker].map(heard), ["Japanese", "Korean"]);

        // The settings change the translator of a preset that only a node uses: nothing goes to
        // another one than the workflow was saved with, and it is not applied again.
        let translates = || ([TextSource::Mic, TextSource::Speaker].map(|source| core.delivery_inputs(source).available), core.local_stands_in());
        engines.set("2", "CTranslate2");
        config.store_computed(keys::SELECTED_TRANSLATION_ENGINES, engines.clone());
        assert!(!saved.provider_matches(&core.default_project()) && !core.can_select_project(&saved));
        assert_eq!(translates(), ([true, false], false));

        // The core puts the local translator there itself, and then the user changes the other preset.
        engines.set("2", "DeepL_API");
        config.store_computed(keys::SELECTED_TRANSLATION_ENGINES, engines);
        core.put_local_in_place("2");
        assert_eq!(translates(), ([true, true], true));
        let mut engines = config.read(keys::SELECTED_TRANSLATION_ENGINES);
        engines.set("1", "DeepL_API");
        config.store_computed(keys::SELECTED_TRANSLATION_ENGINES, engines);
        assert_eq!(translates(), ([false, true], false));
    }

    #[test]
    fn the_built_in_workflow_listens_for_the_languages_the_settings_have_now() {
        use crate::config::{LanguageChoice, keys};
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        assert!(core.activate_workflow(core.default_project(), core.revoke_delivery()));
        let mut targets = core.config().read(keys::SELECTED_TARGET_LANGUAGES);
        *targets.tab_mut("1").unwrap().first_mut().unwrap() = LanguageChoice::new("French", "France", true);
        core.config().write(keys::SELECTED_TARGET_LANGUAGES, targets).unwrap();
        assert_eq!(core.heard_languages(TextSource::Speaker).first().unwrap().language, "French");
    }

    #[test]
    fn third_party_declarations_are_visible_and_cannot_be_applied_or_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let saved = core.save_project(core.default_project().duplicate("Test".into())).unwrap();
        let mut document = saved.encode();
        document["nodes"] = json!([{"kind":"external.demo"}]);
        let path = core.project_path(saved.id);
        std::fs::write(&path, document.to_string()).unwrap();
        let copy = core.saved_projects().pop().unwrap();
        assert_eq!(copy.unresolved, ["external.demo"]);
        assert!(!core.can_select_project(&copy));
        assert!(core.save_project(copy).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), document.to_string());
    }

    #[test]
    fn schema4_preserves_moved_node_coordinates_without_duplicate_runtime_fields() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut draft = core.default_project().duplicate("Moved".into());
        assert!(draft.set_node_xy("tx.send", [640, 120]));
        assert!(draft.set_node_xy("out.caption", [920, 480]));
        let saved = core.save_project(draft).unwrap();
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(core.project_path(saved.id)).unwrap()).unwrap();
        assert_eq!(raw["schema"], 4);
        assert!(raw["nodes"].is_array() && raw["edges"].is_array() && raw["requires"].is_object());
        assert_eq!(raw["defaults"], saved.workflow_defaults());
        for key in ["routes", "tab", "files", "own", "targets", "engines"] {
            assert!(raw.get(key).is_none(), "{key}");
        }
        let reloaded = core.saved_projects().pop().unwrap();
        assert_eq!(reloaded, saved);
        assert_eq!(reloaded.graph.coordinates().get("tx.send"), Some(&[640, 120]));
        assert_eq!(reloaded.graph.coordinates().get("out.caption"), Some(&[920, 480]));
    }

    #[test]
    fn schema1_and_2_are_read_only_and_never_activated() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        for schema in [1, 2] {
            let mut doc = serde_json::to_value(core.default_project().encode_document()).unwrap();
            doc["schema"] = json!(schema);
            doc["projectId"] = json!(1);
            doc["revision"] = json!(1);
            for key in ["nodes", "edges", "requires", "templateOrigin"] {
                doc.as_object_mut().unwrap().remove(key);
            }
            if schema == 1 {
                doc.as_object_mut().unwrap().remove("files");
            }
            let path = core.project_path(1);
            std::fs::write(&path, doc.to_string()).unwrap();
            let loaded = core.saved_projects().pop().unwrap();
            assert!(!core.can_select_project(&loaded));
            assert!(core.save_project(loaded).is_err());
            assert_eq!(std::fs::read_to_string(path).unwrap(), doc.to_string());
        }
    }

    #[test]
    fn disconnected_workflow_keeps_defaults_and_rejects_invalid_values() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut draft = core.default_project().duplicate("Empty".into());
        draft.graph = free_graph::WorkflowTemplate::Empty.build_graph("2");
        draft.tab = "2".into();
        draft.routes.get_mut("mic_chatbox").unwrap().translate = false;
        draft.sync_runtime_from_graph();
        let saved = core.save_project(draft).unwrap();
        let loaded = core.saved_projects().pop().unwrap();
        assert_eq!(loaded, saved);
        assert_eq!(loaded.tab, "2");
        assert!(!loaded.routes.get("mic_chatbox").translate);
        let mut old = serde_json::to_value(saved.encode_document()).unwrap();
        let migrated = Project::decode(&old).unwrap();
        assert_eq!(migrated.encode(), saved.encode());
        // On an empty graph an old route switch alone cannot safely create a path.
        old["routes"]["mic_chatbox"]["on"] = json!(true);
        assert!(!Project::decode(&old).unwrap().unresolved.is_empty());
        let mut doc = saved.encode();
        doc["defaults"]["translate"]["mic_chatbox"] = json!("false");
        assert!(!Project::decode(&doc).unwrap().unresolved.is_empty());
    }

    #[test]
    fn schema3_migrates_in_memory_and_saves_only_schema4() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut draft = approved(&core, "Compat");
        assert!(draft.set_node_xy("tx.send", [700, 90]));
        let saved = core.save_project(draft).unwrap();
        let path = core.project_path(saved.id);
        let mut doc = serde_json::to_value(saved.encode_document()).unwrap();
        assert_eq!(doc["schema"], 3);
        std::fs::write(&path, doc.to_string()).unwrap();
        let loaded = core.read_project(saved.id).unwrap();
        assert_eq!(loaded, saved);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), doc.to_string());

        // The old reader honored these edits without moving the nodes.
        doc["routes"]["mic_chatbox"]["on"] = json!(false);
        doc["routes"]["mic_chatbox"]["translate"] = json!(false);
        doc["tab"] = json!("2");
        std::fs::write(&path, doc.to_string()).unwrap();
        let loaded = core.read_project(saved.id).unwrap();
        assert!(loaded.unresolved.is_empty());
        assert!(!loaded.routes.get("mic_chatbox").on);
        assert!(!loaded.routes.get("mic_chatbox").translate);
        assert_eq!(loaded.tab, "2");
        assert_eq!(loaded.graph.coordinates().get("tx.send"), Some(&[700, 90]));
        let saved = core.save_project(loaded).unwrap();
        let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["schema"], 4);
        assert_eq!(raw["defaults"]["tab"], "2");
        assert!(raw.get("routes").is_none() && raw.get("files").is_none());
        assert_eq!(core.read_project(saved.id).unwrap(), saved);
    }

    #[test]
    fn schema_version_controls_the_layout_and_unknown_versions_stay_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let path = core.project_path(1);
        let saved = core.save_project(approved(&core, "Future")).unwrap();
        let mut flat = serde_json::to_value(saved.encode_document()).unwrap();
        flat["schema"] = json!(4);
        assert!(!Project::decode(&flat).unwrap().unresolved.is_empty());
        let mut doc = saved.encode();
        doc["schema"] = json!(3);
        assert!(!Project::decode(&doc).unwrap().unresolved.is_empty());
        doc["schema"] = json!(5);
        let future = doc.to_string();
        std::fs::write(&path, &future).unwrap();
        let copy = core.saved_projects().pop().unwrap();
        assert!(!copy.unresolved.is_empty());
        assert!(!core.can_select_project(&copy));
        assert!(core.save_project(copy).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), future);
    }

    #[test]
    fn schema4_persists_added_renamed_and_rewired_nodes_and_rejects_unsafe_saves() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut draft = core.default_project().duplicate("Custom Graph".into());
        let glossary = draft.graph.add_node("core.glossary", [520, 120]).unwrap();
        draft.graph.rename_node(&glossary, "VRChat用語集").unwrap();
        let srt = draft.graph.add_node("core.file.srt", [860, 120]).unwrap();
        draft.graph.connect_ports("tx.send", "text", &glossary, "text").unwrap();
        draft.graph.connect_ports(&glossary, "text", &srt, "text").unwrap();

        let saved = core.save_project(draft).unwrap();
        let reloaded = core.saved_projects().pop().unwrap();
        assert_eq!(reloaded, saved);
        let reloaded_glossary = reloaded.graph.nodes.iter().find(|n| n.id == glossary).unwrap();
        assert_eq!(reloaded_glossary.custom_name(), Some("VRChat用語集"));
        assert!(reloaded.graph.edges.iter().any(|e| e.from[0] == glossary && e.to[0] == srt));

        // Direct private-to-public edge injected into draft must fail save_project validation.
        let mut unsafe_draft = reloaded.clone();
        unsafe_draft.graph.edges.push(free_graph::GraphEdge {
            from: ["in.speaker".into(), "audio".into()],
            to: ["out.audio".into(), "audio".into()],
            enabled: None,
        });
        assert!(core.save_project(unsafe_draft).is_err());
    }

    #[test]
    fn enabled_template_nodes_cannot_send_without_consent() {
        use free_graph::WorkflowTemplate;
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        for (template, id) in [
            (WorkflowTemplate::CaptionAndSpeech, "tpl.chatbox"),
            (WorkflowTemplate::TalkAi, "tpl.talk_ai"),
        ] {
            let mut draft = core.default_project().duplicate(format!("{template:?}"));
            draft.graph = template.build_graph(&draft.tab);
            draft.sync_runtime_from_graph();
            let node = draft.graph.nodes.iter().find(|n| n.id == id).unwrap();
            assert_eq!(node.explicit_enabled(), Some(true));
            assert!(!node.consent_confirmed());
            // Draft routes describe wiring. Delivery also requires consent.
            assert!(!draft.graph.chatbox_route_for_node("tpl.mic").on);
            let saved = core.save_project(draft.clone()).unwrap();
            let blocked = saved.graph.nodes.iter().find(|n| n.id == id).unwrap();
            assert_eq!(blocked.explicit_enabled(), Some(false));
            assert!(!blocked.consent_confirmed());
            assert!(!saved.routes.get("mic_chatbox").on);
            assert!(core.activate_workflow(saved, core.revoke_delivery()));
            assert!(!core.output_route(Some("mic_chatbox")).on);
            assert!(!core.running_workflow().unwrap().graph.node_is_enabled_in_graph(id));

            if template == WorkflowTemplate::CaptionAndSpeech {
                draft.graph.nodes.iter_mut().find(|n| n.id == id).unwrap().confirm_consent();
                draft.sync_runtime_from_graph();
                assert!(draft.graph.chatbox_route_for_node("tpl.mic").on);
                assert!(draft.routes.get("mic_chatbox").on);
            }
        }
    }

    #[test]
    fn schema4_template_origin_round_trips_for_bundled_empty_existing_and_share_export() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());

        // 1. All 5 bundled templates persist templateOrigin { id, version } across save/reload
        //    without auto-overwriting user edits even if version differs from current bundled version.
        for (idx, tpl) in [
            free_graph::WorkflowTemplate::CaptionOnly,
            free_graph::WorkflowTemplate::CaptionAndSpeech,
            free_graph::WorkflowTemplate::Listening,
            free_graph::WorkflowTemplate::Streaming,
            free_graph::WorkflowTemplate::TalkAi,
        ]
        .into_iter()
        .enumerate()
        {
            let mut draft = core.default_project().duplicate(format!("Tpl {idx}"));
            draft.graph = tpl.build_graph(&draft.tab);
            let expected_origin = tpl.origin().unwrap();
            let mut shared = draft.share();
            let first = &mut draft.graph.nodes[0];
            assert_eq!(first.card_width(), 284);
            first.set_card_width(520);
            shared["nodes"][0]["settings"]["cardWidth"] = json!(520);
            assert_eq!(draft.share(), shared);
            assert_eq!(draft.duplicate("Layout".into()).graph.nodes[0].card_width(), 520);
            let saved = core.save_project(draft).unwrap();
            assert_eq!(saved.graph.template_origin.as_ref(), Some(&expected_origin));

            let raw: Value = serde_json::from_str(&std::fs::read_to_string(core.project_path(saved.id)).unwrap()).unwrap();
            assert_eq!(raw["templateOrigin"]["id"], expected_origin.id);
            assert_eq!(raw["templateOrigin"]["version"], expected_origin.version);

            let reloaded = core.saved_projects().into_iter().find(|p| p.id == saved.id).unwrap();
            assert!(reloaded.unresolved.is_empty());
            assert_eq!(reloaded.graph.template_origin.as_ref(), Some(&expected_origin));
            let mut first = reloaded.graph.nodes[0].clone();
            assert_eq!(first.card_width(), 520);
            first.set_card_width(284);
            assert!(!first.settings.contains_key("cardWidth"));
        }

        // 2. Empty workflow omits templateOrigin and stays empty across save/reload.
        let mut empty_draft = core.default_project().duplicate("Empty".into());
        empty_draft.graph = free_graph::WorkflowTemplate::Empty.build_graph(&empty_draft.tab);
        let saved_empty = core.save_project(empty_draft).unwrap();
        let raw_empty: Value =
            serde_json::from_str(&std::fs::read_to_string(core.project_path(saved_empty.id)).unwrap()).unwrap();
        assert!(raw_empty.get("templateOrigin").is_none());
        let reloaded_empty = core.saved_projects().into_iter().find(|p| p.id == saved_empty.id).unwrap();
        assert!(reloaded_empty.unresolved.is_empty());
        assert!(reloaded_empty.graph.nodes.is_empty());
        assert_eq!(reloaded_empty.graph.template_origin, None);

        // 3. Existing schema 4 file without templateOrigin reads cleanly as template_origin = None.
        let mut existing = core.default_project().duplicate("Existing No Origin".into());
        existing.graph.template_origin = None;
        let saved_existing = core.save_project(existing).unwrap();
        let raw_existing: Value =
            serde_json::from_str(&std::fs::read_to_string(core.project_path(saved_existing.id)).unwrap()).unwrap();
        assert!(raw_existing.get("templateOrigin").is_none());
        let reloaded_existing = core.saved_projects().into_iter().find(|p| p.id == saved_existing.id).unwrap();
        assert!(reloaded_existing.unresolved.is_empty());
        assert_eq!(reloaded_existing.graph.template_origin, None);

        // 4. Copied workflow with custom edits and an older/different templateOrigin.version is
        //    preserved verbatim on reload (no auto-update or overwrite of user copy).
        let mut edited = core.saved_projects().into_iter().find(|p| p.name == "Tpl 0").unwrap();
        let edited_path = core.project_path(edited.id);
        let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&edited_path).unwrap()).unwrap();
        doc["templateOrigin"]["version"] = json!(99);
        doc["nodes"][0]["xy"] = json!([123, 456]);
        std::fs::write(&edited_path, doc.to_string()).unwrap();
        edited = core.saved_projects().into_iter().find(|p| p.id == edited.id).unwrap();
        assert!(edited.unresolved.is_empty());
        assert_eq!(
            edited.graph.template_origin,
            Some(free_graph::TemplateOrigin {
                id: "builtin.caption_only".into(),
                version: 99,
            })
        );
        assert_eq!(edited.graph.nodes[0].xy, [123, 456]);

        // 5. A shared file has the nodes and leaves out templateOrigin.
        let shared = core.shared_plan(&edited).unwrap();
        let shared_val: Value = serde_json::from_str(&shared).unwrap();
        assert_eq!(shared_val["format"], "astarot-workflow-1");
        assert!(shared_val.get("templateOrigin").is_none());
        let share_file = dir.path().join("shared.json");
        core.export_plan(&edited, &shared, &share_file).unwrap();
        let imported = core.import_plan(&share_file, "Imported From Share".into()).unwrap();
        assert!(imported.unresolved.is_empty());
        assert_eq!(imported.graph.template_origin, None);

        // 6. Malformed templateOrigin (empty id, version 0, extra field, null) stays read-only unresolved.
        for bad_origin in [
            json!(null),
            json!("builtin.caption_only"),
            json!({"id": "", "version": 1}),
            json!({"id": "builtin.caption_only", "version": 0}),
            json!({"id": "builtin.caption_only", "version": 1, "extra": true}),
        ] {
            let mut bad_doc = doc.clone();
            bad_doc["templateOrigin"] = bad_origin;
            let decoded = Project::decode(&bad_doc).unwrap();
            assert!(!decoded.unresolved.is_empty(), "malformed templateOrigin must be unresolved: {bad_doc}");
        }
    }

    #[test]
    fn schema4_preserves_requires_and_custom_edges_and_rejects_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let draft = approved(&core, "WithRequires");
        let saved = core.save_project(draft).unwrap();
        let path = core.project_path(saved.id);
        let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        doc["requires"]["models"] = json!([{
            "ref": "asr.primary",
            "catalogId": "whisper-small",
            "version": "1.0.0"
        }]);
        std::fs::write(&path, doc.to_string()).unwrap();

        // 1. Valid requires.models is preserved through decode, rename and save.
        let mut loaded = core.saved_projects().pop().unwrap();
        assert!(loaded.unresolved.is_empty());
        assert_eq!(loaded.graph.requires.models.len(), 1);
        loaded.name = "RenamedWithRequires".into();
        let resaved = core.save_project(loaded).unwrap();
        assert_eq!(resaved.graph.requires.models.len(), 1);
        let reloaded = core.saved_projects().pop().unwrap();
        assert_eq!(reloaded.graph.requires.models[0].catalog_id, "whisper-small");

        // 2. Preserve custom edges and refuse documents with conflicting formats.
        let mut doc2: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        doc2["edges"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from": ["asr.mic", "text"], "to": ["out.chatbox", "text"]}));
        std::fs::write(&path, doc2.to_string()).unwrap();
        let mut custom_edge_loaded = core.saved_projects().pop().unwrap();
        assert!(custom_edge_loaded.unresolved.is_empty());
        assert!(custom_edge_loaded.graph.edges.iter().any(|e| e.from[0] == "asr.mic" && e.to[0] == "out.chatbox"));
        custom_edge_loaded.name = "RenamedCustomEdge".into();
        let saved_custom = core.save_project(custom_edge_loaded).unwrap();
        assert!(saved_custom.graph.edges.iter().any(|e| e.from[0] == "asr.mic" && e.to[0] == "out.chatbox"));

        // 2a. Mixed flat and grouped fields -> read-only.
        let mut doc_diverged: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        doc_diverged["routes"]["mic_chatbox"]["on"] = json!(true);
        let raw_diverged = doc_diverged.to_string();
        std::fs::write(&path, &raw_diverged).unwrap();
        let diverged_loaded = core.saved_projects().pop().unwrap();
        assert!(!diverged_loaded.unresolved.is_empty(), "mixed formats must be read-only");
        assert!(core.save_project(diverged_loaded).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), raw_diverged);

        // 2b. Disabling an upstream edge turns the route off without rebuilding it.
        let mut disconnected = doc.clone();
        disconnected["edges"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|e| e["from"][0] == "in.mic" && e["to"][0] == "asr.mic")
            .unwrap()["enabled"] = json!(false);
        std::fs::write(&path, disconnected.to_string()).unwrap();
        let loaded = core.saved_projects().pop().unwrap();
        assert!(loaded.unresolved.is_empty());
        assert!(!loaded.routes.get("mic_chatbox").on);
        core.save_project(loaded).unwrap();
        let reloaded = core.saved_projects().pop().unwrap();
        assert!(!reloaded.routes.get("mic_chatbox").on);
        assert_eq!(reloaded.encode()["edges"], disconnected["edges"]);

        // 2c. Unknown extra field on an edge -> read-only.
        let mut doc_unknown_edge = doc;
        doc_unknown_edge["edges"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from": ["in.mic", "audio"], "to": ["out.audio", "audio"], "weight": 0.5}));
        let raw_unknown_edge = doc_unknown_edge.to_string();
        std::fs::write(&path, &raw_unknown_edge).unwrap();
        let unknown_edge_loaded = core.saved_projects().pop().unwrap();
        assert!(!unknown_edge_loaded.unresolved.is_empty(), "unknown edge field must be read-only");
        assert!(core.save_project(unknown_edge_loaded).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), raw_unknown_edge);
    }

    #[test]
    fn shared_wav_cannot_drop_a_sibling_recording() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Shared".into());
        let wav = plan.graph.add_node("core.file.wav", [0, 0]).unwrap();
        plan.graph.connect_ports("tts.self", "audio", &wav, "audio").unwrap();
        plan.sync_runtime_from_graph();
        assert_eq!(plan.files, [files::WAV, files::WAV, 0, 0]);
        let before = plan.clone();
        for slot in [0, 1] {
            assert!(plan.set_file_output_enabled(slot, files::WAV, false).is_err());
            assert_eq!(plan, before);
        }
    }

    #[test]
    fn restoring_shared_caption_edge_leaves_disabled_ocr_off() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Captions".into());
        let asr = plan.graph.add_node("core.asr", [0, 0]).unwrap();
        let gl = plan.graph.add_node("core.glossary", [0, 0]).unwrap();
        plan.graph.set_node_enabled("in.ocr", false).unwrap();
        plan.graph.connect_ports("in.speaker", "audio", &asr, "audio").unwrap();
        plan.graph.connect_ports(&asr, "text", &gl, "text").unwrap();
        plan.graph.connect_ports(&gl, "text", "out.caption", "text").unwrap();
        // A saved graph can have multiple inputs, unlike interactive single-input replacement.
        plan.graph.edges.push(free_graph::GraphEdge {
            from: ["in.ocr".into(), "text".into()],
            to: [gl, "text".into()],
            enabled: None,
        });
        plan.graph.validate().unwrap();
        plan.sync_runtime_from_graph();
        assert!(plan.routes.get("speaker_caption").on);
        assert!(plan.set_route_enabled("speaker_caption", false).unwrap());
        assert!(plan.set_route_enabled("speaker_caption", true).unwrap());
        assert!(plan.routes.get("speaker_caption").on);
        assert!(!plan.routes.get("ocr_caption").on);
    }

    #[test]
    fn active_translation_takes_precedence_over_a_detached_canonical_node() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Translation".into());
        plan.routes.get_mut("speaker_caption").unwrap().translate = false;
        plan.routes.get_mut("ocr_caption").unwrap().translate = false;
        plan.sync_graph();
        plan.graph.disconnect_edge("asr.speaker", "text", "tx.receive", "text").unwrap();
        let tx = plan.graph.add_node("core.translate", [0, 0]).unwrap();
        plan.graph.nodes.iter_mut().find(|n| n.id == tx).unwrap().settings.insert("translate".into(), json!(true));
        plan.graph.connect_ports("asr.speaker", "text", &tx, "text").unwrap();
        plan.graph.connect_ports(&tx, "text", "out.caption", "translated").unwrap();
        plan.sync_runtime_from_graph();
        assert!(plan.routes.get("speaker_caption").translate);
        let saved = core.save_project(plan).unwrap();
        let mut loaded = core.saved_projects().pop().unwrap();
        assert_eq!(saved, loaded);
        let detached = loaded.graph.nodes.iter().find(|n| n.id == "tx.receive").unwrap();
        assert_eq!(detached.settings["translate"], false);
        assert!(core.select_project(loaded.clone(), core.delivery_epoch()));
        assert!(core.output_route(Some("speaker_caption")).translate);
        loaded.routes.get_mut("speaker_caption").unwrap().translate = false;
        loaded.sync_graph();
        assert!(loaded.is_runtime_in_sync_with_graph());
    }

    #[test]
    fn cli_cannot_claim_to_remove_a_still_active_template_file() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Streaming".into());
        plan.graph = free_graph::WorkflowTemplate::Streaming.build_graph("1");
        for id in ["tpl.mic", "tpl.asr", "tpl.tx", "tpl.srt"] {
            plan.graph.set_node_enabled(id, true).unwrap();
        }
        plan.sync_runtime_from_graph();
        assert_eq!(plan.files[0], files::SRT);
        let saved = core.save_project(plan).unwrap();
        let before = std::fs::read(core.project_path(saved.id)).unwrap();
        for op in [
            graph::GraphOp::RemoveNode { id: "out.file.mic.srt".into(), splice: false },
            graph::GraphOp::Disconnect { from: "in.mic:text".into(), to: "out.file.mic.srt:text".into() },
        ] {
            let result = graph::Library { directory: dir.path() }.execute(
                graph::Request::MutateGraph { id: saved.id, ops: vec![op] },
                Some(saved.revision),
                false,
            );
            assert!(matches!(result, Err(graph::PlanError::GraphEditError(_))), "{result:?}");
            assert_eq!(std::fs::read(core.project_path(saved.id)).unwrap(), before);
        }
    }

    #[test]
    fn duplicate_legacy_chatbox_stays_off() {
        check_new_chatbox_plan(false);
    }

    #[test]
    fn import_preset_chatbox_stays_off() {
        check_new_chatbox_plan(true);
    }

    fn check_new_chatbox_plan(import: bool) {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut legacy = core.default_project();
        legacy.id = 1;
        legacy.revision = 1;
        legacy.name = "Legacy".into();
        legacy.routes.get_mut("mic_chatbox").unwrap().translate = false;
        for id in ["mic_chatbox", "chat_chatbox"] {
            legacy.routes.get_mut(id).unwrap().on = true;
        }
        legacy.sync_graph();
        let original = legacy.encode().to_string();
        std::fs::write(core.project_path(1), &original).unwrap();
        let reopened = core.saved_projects().pop().unwrap();
        assert!(reopened.unresolved.is_empty());
        assert!(!reopened.graph.node_is_enabled_in_graph("out.chatbox"));
        assert!(!reopened.routes.get("chat_chatbox").on && !reopened.routes.get("mic_chatbox").on);
        assert_eq!(reopened.graph.edges, legacy.graph.edges);

        // Exercise each boundary with the original ON bits, before loading can clear them.
        let source = legacy;
        assert!(!source.graph.nodes.iter().find(|n| n.id == "out.chatbox").unwrap().consent_confirmed());
        assert!(source.graph.node_is_enabled_in_graph("out.chatbox"));
        assert!(source.routes.get("chat_chatbox").on && source.routes.get("mic_chatbox").on);
        let saved = if import {
            let path = dir.path().join("preset.json");
            let preset = core.shared_plan(&source).unwrap();
            let decoded = share::decode_preset(
                &serde_json::from_str(&preset).unwrap(), "Preview".into(),
                &core.config().get("SELECTABLE_TRANSLATION_ENGINE_LIST"),
            ).unwrap();
            assert!(!decoded.routes.get("mic_chatbox").on && !decoded.routes.get("chat_chatbox").on);
            std::fs::write(&path, preset).unwrap();
            core.import_plan(&path, "Imported".into()).unwrap()
        } else {
            let copy = source.duplicate("Copy".into());
            assert!(!copy.routes.get("mic_chatbox").on);
            core.save_project(copy).unwrap()
        };
        let loaded = core.saved_projects().into_iter().find(|p| p.id == saved.id).unwrap();
        for plan in [&saved, &loaded] {
            let node = plan.graph.nodes.iter().find(|n| n.id == "out.chatbox").unwrap();
            assert_eq!(node.explicit_enabled(), Some(false));
            assert!(!node.consent_confirmed());
            assert_eq!(node.settings["guard"], "confirm_and_filter");
            assert_eq!(plan.graph.edges, source.graph.edges);
            assert!(!plan.routes.get("mic_chatbox").translate);
            assert!(plan.is_runtime_in_sync_with_graph());
            assert!(core.select_project(plan.clone(), core.delivery_epoch()));
            for id in ["mic_chatbox", "chat_chatbox"] {
                assert!(!plan.routes.get(id).on);
                assert!(!core.output_route(Some(id)).on);
            }
        }

        assert_eq!(std::fs::read_to_string(core.project_path(1)).unwrap(), original);
        let mut approved = loaded;
        assert!(approved.graph.set_node_enabled("out.chatbox", true).is_err());
        approved.graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap()
            .confirm_consent();
        approved.graph.set_node_enabled("out.chatbox", true).unwrap();
        approved.sync_runtime_from_graph();
        let approved = core.save_project(approved).unwrap();
        assert!(core.select_project(approved, core.delivery_epoch()));
        assert!(core.output_route(Some("mic_chatbox")).on);
        assert!(core.output_route(Some("chat_chatbox")).on);
    }

    #[test]
    fn copying_and_sharing_preserve_only_the_source_chatbox_approval() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = legacy_plan(&core, "Approved");
        plan.routes.get_mut("mic_chatbox").unwrap().translate = false;
        plan.routes.get_mut("chat_chatbox").unwrap().translate = true;
        plan.sync_graph();
        plan.graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap()
            .confirm_consent();
        plan.graph.set_node_enabled("out.chatbox", true).unwrap();
        let source = core.save_project(plan).unwrap();
        assert!(core.select_project(source.clone(), core.delivery_epoch()));
        let original = std::fs::read(core.project_path(source.id)).unwrap();

        let copy = source.duplicate("Copy".into());
        let saved = core.save_project(copy.clone()).unwrap();
        let path = dir.path().join("approved.json");
        let preset = core.shared_plan(&source).unwrap();
        assert!(!preset.contains("consentConfirmed"));
        assert!(!preset.contains("consentVersion"));
        std::fs::write(&path, preset).unwrap();
        let imported = core.import_plan(&path, "Imported".into()).unwrap();
        for new_plan in [&copy, &saved, &imported] {
            let node = new_plan.graph.nodes.iter().find(|n| n.id == "out.chatbox").unwrap();
            assert!(!node.settings.contains_key("consentConfirmed"));
            assert!(!node.settings.contains_key("consentVersion"));
            assert_eq!(node.explicit_enabled(), Some(false));
            assert_eq!(node.settings["guard"], "confirm_and_filter");
            assert_eq!(new_plan.graph.edges, source.graph.edges);
            for id in ["mic_chatbox", "chat_chatbox"] {
                assert!(!new_plan.routes.get(id).on);
                assert_eq!(new_plan.routes.get(id).translate, source.routes.get(id).translate);
            }
        }

        let restored = core.saved_projects().into_iter().find(|p| p.id == source.id).unwrap();
        assert_eq!(std::fs::read(core.project_path(source.id)).unwrap(), original);
        assert_eq!(restored, source);
        assert!(restored.graph.nodes.iter().find(|n| n.id == "out.chatbox").unwrap().consent_confirmed());
        assert_eq!(core.active_project(), Some(source));
        assert!(core.output_route(Some("mic_chatbox")).on);
        assert!(core.output_route(Some("chat_chatbox")).on);
    }

    #[test]
    fn offline_edits_cannot_enable_unconfirmed_chatbox() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = legacy_plan(&core, "Offline");
        plan.routes.get_mut("chat_chatbox").unwrap().on = false;
        let saved = core.save_project(plan).unwrap();
        let before = std::fs::read(core.project_path(saved.id)).unwrap();
        let store = graph::Library { directory: dir.path() };
        for op in [
            graph::GraphOp::SetNodeEnabled { id: "out.chatbox".into(), enabled: true },
            graph::GraphOp::SetNodeSetting { id: "out.chatbox".into(), key: "consentConfirmed".into(), value: "true".into() },
        ] {
            let result = store.execute(
                graph::Request::MutateGraph { id: saved.id, ops: vec![op] },
                Some(saved.revision),
                false,
            );
            assert!(matches!(result, Err(graph::PlanError::ConsentRequired(_))), "{result:?}");
            assert_eq!(std::fs::read(core.project_path(saved.id)).unwrap(), before);
        }
    }

    #[test]
    fn wiring_unconfirmed_chatbox_stays_off_through_save_reload_and_apply() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        for direct in [true, false] {
            let mut plan = legacy_plan(&core, &format!("Consent {direct}"));
            for id in ["chat_chatbox", "mic_chatbox"] {
                plan.routes.get_mut(id).unwrap().on = false;
            }
            plan.sync_graph();
            let cb = plan.graph.nodes.iter().find(|n| n.id == "out.chatbox").unwrap();
            assert!(!cb.settings.contains_key("consentConfirmed"));
            assert_eq!(cb.explicit_enabled(), None);
            if direct {
                plan.graph.connect_ports("in.chat", "text", "out.chatbox", "text").unwrap();
            } else {
                plan.graph.connect_ports("tx.send", "text", "out.chatbox", "text").unwrap();
                plan.graph.connect_ports("in.chat", "text", "tx.send", "text").unwrap();
            }
            assert_eq!(plan.graph.nodes.iter().find(|n| n.id == "out.chatbox").unwrap().explicit_enabled(), Some(false));
            plan.sync_runtime_from_graph();
            let saved = core.save_project(plan).unwrap();
            let mut loaded = core.saved_projects().into_iter().find(|p| p.id == saved.id).unwrap();
            assert!(loaded.unresolved.is_empty());
            assert!(core.select_project(loaded.clone(), core.delivery_epoch()));
            assert!(!core.output_route(Some("chat_chatbox")).on);
            assert!(!core.output_route(Some("mic_chatbox")).on);
            assert!(loaded.set_route_enabled("chat_chatbox", true).is_err());
            let cb = loaded.graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap();
            cb.confirm_consent();
            loaded.graph.set_node_enabled("out.chatbox", true).unwrap();
            loaded.sync_runtime_from_graph();
            let approved = core.save_project(loaded).unwrap();
            let mut restored = core.saved_projects().into_iter().find(|p| p.id == approved.id).unwrap();
            assert!(core.select_project(restored.clone(), core.delivery_epoch()));
            assert!(core.output_route(Some("chat_chatbox")).on);
            let copy = restored.graph.duplicate_node("out.chatbox", [0, 100]).unwrap();
            let node = restored.graph.nodes.iter().find(|n| n.id == copy).unwrap();
            assert!(!node.settings.contains_key("consentConfirmed"));
            assert!(!restored.graph.node_is_enabled_in_graph(&copy));
            let copy = restored.duplicate("Copy".into());
            assert!(!copy.routes.get("chat_chatbox").on);
            assert!(!copy.graph.nodes.iter().any(|n| n.settings.contains_key("consentConfirmed")));
        }
    }

    #[test]
    fn disconnected_chat_srt_stays_off_after_source_removal_and_glossary() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Srt".into());
        plan.graph = free_graph::WorkflowTemplate::Empty.build_graph("1");
        plan.files = [0, files::SRT, 0, 0];
        plan.sync_graph();
        let src = plan.graph.add_node("core.chat", [10, 10]).unwrap();
        plan.graph.connect_ports(&src, "text", "out.file.chat.srt", "text").unwrap();
        plan.sync_runtime_from_graph();
        assert_eq!(plan.files[1], files::SRT);
        plan.graph.disconnect_edge(&src, "text", "out.file.chat.srt", "text").unwrap();
        plan.sync_runtime_from_graph();
        assert_eq!(plan.files[1], 0);
        plan.graph.remove_node(&src).unwrap();
        plan.sync_runtime_from_graph();
        let before = plan.files[1];
        plan.graph.add_node("core.glossary", [20, 20]).unwrap();
        plan.sync_runtime_from_graph();
        assert_eq!((before, plan.files[1]), (0, 0));
    }

    #[test]
    fn schema3_file_only_bits_become_explicit_standalone_markers() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("File".into());
        plan.graph = free_graph::WorkflowTemplate::Empty.build_graph("1");
        plan.files = [0, files::SRT, 0, 0];
        plan.sync_graph();
        let saved = core.save_project(plan).unwrap();
        let mut doc = serde_json::to_value(saved.encode_document()).unwrap();
        doc["nodes"][0]["settings"].as_object_mut().unwrap().remove("standalone");
        let loaded = Project::decode(&doc).unwrap();
        assert_eq!(loaded.files, saved.files);
        assert_eq!(loaded.encode()["nodes"][0]["settings"]["standalone"], true);
        assert_eq!(Project::decode(&loaded.encode()).unwrap(), loaded);
        doc["files"][1] = json!(0);
        assert_eq!(Project::decode(&doc).unwrap().files, [0; 4]);
    }

    #[test]
    fn deleted_mic_translator_cannot_redirect_chat_to_mic_srt() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Mic".into());
        plan.files[0] |= files::SRT;
        plan.sync_graph();
        plan.graph.remove_node("tx.send").unwrap();
        let original = plan.graph.clone();
        assert!(matches!(
            plan.graph.connect_ports("in.chat", "text", "out.file.mic.srt", "text"),
            Err(free_graph::GraphEditError::CanonicalFileSourceMismatch { expected_source }) if expected_source == "mic"
        ));
        assert_eq!(plan.graph, original);
        plan.sync_runtime_from_graph();
        assert_eq!(plan.files[0] & files::SRT, 0);
        assert_eq!(
            plan.set_file_output_enabled(0, files::SRT, true),
            Err(free_graph::GraphEditError::UpstreamUnavailable)
        );
        let glossary = plan.graph.add_node("core.glossary", [300, 240]).unwrap();
        plan.graph.connect_ports("in.chat", "text", &glossary, "text").unwrap();
        assert!(matches!(
            plan.graph.connect_ports(&glossary, "text", "out.file.mic.srt", "text"),
            Err(free_graph::GraphEditError::CanonicalFileSourceMismatch { .. })
        ));
        // A detached translator cannot prove the recording source either.
        let detached_tx = plan.graph.add_node("core.translate", [300, 320]).unwrap();
        assert!(matches!(
            plan.graph.connect_ports(&detached_tx, "text", "out.file.mic.srt", "text"),
            Err(free_graph::GraphEditError::CanonicalFileSourceMismatch { .. })
        ));
    }

    #[test]
    fn deleting_or_rewiring_canonical_file_node_and_disconnecting_route_stays_in_sync() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut draft = approved(&core, "FileAndRouteSync");
        draft.files[0] |= files::SRT;
        draft.sync_graph();
        assert!(draft.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));

        // 1a. Cross-source rewiring (`in.chat -> out.file.mic.srt`, `tx.receive -> out.file.mic.srt`)
        //     is rejected because runtime `Project.files` records `mic`, not `chat` or `speaker/ocr`.
        assert!(matches!(
            draft.graph.connect_ports("in.chat", "text", "out.file.mic.srt", "text"),
            Err(free_graph::GraphEditError::CanonicalFileSourceMismatch { .. })
        ));
        assert!(matches!(
            draft.graph.connect_ports("tx.receive", "text", "out.file.mic.srt", "text"),
            Err(free_graph::GraphEditError::CanonicalFileSourceMismatch { .. })
        ));

        // 1b. Same-source intermediate rewiring (`tx.send -> glossary -> out.file.mic.srt`) keeps
        //     the new input edge on save without re-adding the direct `tx.send` edge, AND rejects
        //     later rewiring of `glossary`'s input to `in.chat` directly (bypassing `tx.send`).
        let glossary = draft.graph.add_node("core.glossary", [900, 32]).unwrap();
        draft.graph.disconnect_edge("tx.send", "text", "out.file.mic.srt", "text").unwrap();
        draft.graph.connect_ports("tx.send", "text", &glossary, "text").unwrap();
        draft.graph.connect_ports(&glossary, "text", "out.file.mic.srt", "text").unwrap();
        assert!(
            matches!(
                draft.graph.connect_ports("in.chat", "text", &glossary, "text"),
                Err(free_graph::GraphEditError::CanonicalFileSourceMismatch { ref expected_source }) if expected_source == "mic"
            ),
            "wiring direct chat bypass into intermediate node upstream of canonical mic SRT must be refused before commit"
        );
        let saved_rewired = core.save_project(draft).unwrap();
        let file_inputs: Vec<&free_graph::GraphEdge> = saved_rewired
            .graph
            .edges
            .iter()
            .filter(|e| e.to[0] == "out.file.mic.srt")
            .collect();
        assert_eq!(file_inputs.len(), 1);
        assert_eq!(file_inputs[0].from[0], glossary);

        // 1c. Disconnecting or disabling `out.file.mic.srt` clears the `files` bit while keeping the card on canvas.
        let mut draft_off = saved_rewired.clone();
        draft_off.graph.set_node_enabled("out.file.mic.srt", false).unwrap();
        draft_off.sync_runtime_from_graph();
        assert_eq!(draft_off.files[0] & files::SRT, 0);
        let saved_off = core.save_project(draft_off).unwrap();
        assert_eq!(saved_off.files[0] & files::SRT, 0);
        assert!(saved_off.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));

        // 1d. Empty workflow with explicit file bit added (`files[1] |= SRT`) materializes only the file node.
        let mut empty_wf = core.default_project().duplicate("EmptyPlusFile".into());
        empty_wf.graph = free_graph::WorkflowTemplate::Empty.build_graph("1");
        empty_wf.files = [0, files::SRT, 0, 0];
        empty_wf.sync_graph();
        assert_eq!(empty_wf.graph.nodes.len(), 1);
        assert_eq!(empty_wf.graph.nodes[0].id, "out.file.chat.srt");

        // 2. Re-enabling restores the file bit automatically; deleting the node + syncing keeps it deleted across save.
        let mut draft_del = saved_off;
        draft_del.graph.set_node_enabled("out.file.mic.srt", true).unwrap();
        draft_del.sync_runtime_from_graph();
        assert_eq!(draft_del.files[0] & files::SRT, files::SRT);
        draft_del.graph.remove_node("out.file.mic.srt").unwrap();
        draft_del.sync_runtime_from_graph();
        assert_eq!(draft_del.files[0] & files::SRT, 0);
        let saved_del = core.save_project(draft_del).unwrap();
        assert_eq!(saved_del.files[0] & files::SRT, 0);
        assert!(!saved_del.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));

        // 3. Disconnecting send -> chatbox and syncing turns off routes.mic_chatbox.on while keeping
        //    canonical mic SRT active even when `tx.send` has no explicit `enabled` flag (Thread 3 regression).
        let mut draft_disc = saved_del;
        draft_disc.files[0] |= files::SRT;
        draft_disc.sync_graph();
        assert!(draft_disc.routes.get("mic_chatbox").on);
        assert!(draft_disc.graph.nodes.iter().find(|n| n.id == "tx.send").unwrap().explicit_enabled().is_none());
        assert!(draft_disc.graph.disconnect_edge("tx.send", "text", "out.chatbox", "text").is_some());
        draft_disc.sync_runtime_from_graph();
        assert!(!draft_disc.routes.get("mic_chatbox").on);
        assert_eq!(
            draft_disc.files[0] & files::SRT,
            files::SRT,
            "disconnecting chatbox must not clear canonical mic SRT bit"
        );
        let saved_disc = core.save_project(draft_disc).unwrap();
        assert!(!saved_disc.routes.get("mic_chatbox").on);
        assert_eq!(saved_disc.files[0] & files::SRT, files::SRT);
    }

    #[test]
    fn explicit_enabled_true_and_legacy_ocr_edge_decode_losslessly() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut legacy = approved(&core, "ExplicitEnabled");
        legacy.graph = free_graph::FreeGraph::canonical_legacy_four_tx(
            &legacy.routes,
            &legacy.tab,
            legacy.files,
            &std::collections::HashMap::new(),
        );
        legacy.graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap().confirm_consent();
        let saved = core.save_project(legacy).unwrap();
        let path = core.project_path(saved.id);
        let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        // Mark an enabled canonical edge with explicit `"enabled": true` and downgrade OCR edge to legacy `text`.
        for edge in doc["edges"].as_array_mut().unwrap() {
            if edge["from"][0] == "tx.mic" && edge["to"][0] == "out.chatbox" {
                edge["enabled"] = json!(true);
            }
            if edge["from"][0] == "tx.ocr" && edge["to"][0] == "out.caption" {
                edge["to"][1] = json!("text");
            }
        }
        std::fs::write(&path, doc.to_string()).unwrap();

        let loaded = core.saved_projects().pop().unwrap();
        assert!(
            loaded.unresolved.is_empty(),
            "explicit enabled:true and legacy OCR edge must stay editable, got: {:?}",
            loaded.unresolved
        );

        assert!(loaded.graph.edges.iter().any(|e| e.from[0] == "tx.ocr" && e.to[1] == "text"));
    }

    #[test]
    fn route_and_file_sync_round_trip_through_save_reload_and_runtime_selection() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());

        // 1. Template enabled: turning all nodes of CaptionOnly ON produces an enabled path across save/reload.
        let mut tpl = core.default_project().duplicate("TplOn".into());
        tpl.graph = free_graph::WorkflowTemplate::CaptionOnly.build_graph("1");
        for node in &mut tpl.graph.nodes {
            node.settings.insert("enabled".into(), json!(true));
        }
        let saved_tpl = core.save_project(tpl).unwrap();
        let reloaded_tpl = core.saved_projects().into_iter().find(|p| p.id == saved_tpl.id).unwrap();
        assert!(reloaded_tpl.unresolved.is_empty());
        assert!(reloaded_tpl.graph.has_enabled_path("tpl.mic", "tpl.caption", &reloaded_tpl.routes));

        // 2. Node off -> on + file output disconnect/disable verified through save, reload, and runtime `select_project`.
        let mut plan = approved(&core, "RuntimeSync");
        plan.routes.get_mut("mic_chatbox").unwrap().on = true;
        plan.routes.get_mut("chat_chatbox").unwrap().on = false;
        plan.files = [files::TXT | files::SRT, 0, 0, 0];
        plan.sync_graph();
        let saved1 = core.save_project(plan).unwrap();

        // Disable `in.mic`, disconnect `out.file.mic.txt`, disable `out.file.mic.srt`.
        let mut edited = saved1;
        edited.graph.set_node_enabled("in.mic", false).unwrap();
        assert!(edited.graph.disconnect_edge("tx.send", "text", "out.file.mic.txt", "text").is_some());
        edited.graph.set_node_enabled("out.file.mic.srt", false).unwrap();
        edited.sync_runtime_from_graph();
        let saved2 = core.save_project(edited).unwrap();
        let reloaded2 = core.saved_projects().into_iter().find(|p| p.id == saved2.id).unwrap();
        assert!(reloaded2.unresolved.is_empty());
        let epoch = core.delivery_epoch();
        assert!(core.select_project(reloaded2.clone(), epoch));
        assert!(!core.output_route(Some("mic_chatbox")).on, "runtime route must be off after disabling in.mic");
        assert!(!core.output_route(Some("chat_chatbox")).on, "originally-off route stays off");
        assert_eq!(core.active_project().unwrap().files[0], 0, "disconnected/disabled file outputs must clear runtime files bits");
        assert!(reloaded2.graph.nodes.iter().any(|n| n.id == "out.file.mic.txt"));
        assert!(reloaded2.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));

        // Re-enable `in.mic` -> restores only previously-ON `mic_chatbox` (not originally-off `chat_chatbox`),
        // without deleting `out.file.mic.srt` or `out.file.mic.txt`.
        let mut reenabled = reloaded2;
        reenabled.graph.set_node_enabled("in.mic", true).unwrap();
        reenabled.sync_runtime_from_graph();
        let saved3 = core.save_project(reenabled).unwrap();
        let reloaded3 = core.saved_projects().into_iter().find(|p| p.id == saved3.id).unwrap();
        assert!(reloaded3.unresolved.is_empty());
        let epoch2 = core.delivery_epoch();
        assert!(core.select_project(reloaded3, epoch2));
        assert!(core.output_route(Some("mic_chatbox")).on, "runtime route must be restored when in.mic turns back on");
        assert!(!core.output_route(Some("chat_chatbox")).on, "originally-off route must stay off");

        // 3. Empty workflow + explicit file addition survives save, reload, and runtime selection.
        let mut empty_plus = core.default_project().duplicate("EmptyFile".into());
        empty_plus.graph = free_graph::WorkflowTemplate::Empty.build_graph("1");
        empty_plus.files = [0, files::SRT, 0, 0];
        empty_plus.sync_graph();
        let saved_empty = core.save_project(empty_plus).unwrap();
        let reloaded_empty = core.saved_projects().into_iter().find(|p| p.id == saved_empty.id).unwrap();
        assert!(reloaded_empty.unresolved.is_empty());
        let epoch3 = core.delivery_epoch();
        assert!(core.select_project(reloaded_empty, epoch3));
        let active_empty = core.active_project().unwrap();
        assert_eq!(active_empty.files[1] & files::SRT, files::SRT);
        assert_eq!(active_empty.graph.nodes.len(), 1);
        assert_eq!(active_empty.graph.nodes[0].id, "out.file.chat.srt");
    }

    #[test]
    fn round2_regressions_inspector_srt_in_mic_toggle_and_streaming_template_srt_through_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let rec_dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());

        // Regression 1 (Thread 1 / Major):
        // Card OFF on canonical mic SRT -> Save -> Inspector SRT ON -> Save -> Reload -> editable & recordable.
        let mut p1 = core.default_project().duplicate("InspectorSrt".into());
        p1.files[0] |= files::SRT;
        p1.sync_graph();
        let p1 = core.save_project(p1).unwrap();

        let mut p1_off = p1;
        p1_off.graph.set_node_enabled("out.file.mic.srt", false).unwrap();
        p1_off.sync_runtime_from_graph();
        let p1_off = core.save_project(p1_off).unwrap();
        assert_eq!(p1_off.files[0] & files::SRT, 0);

        let mut p1_insp_on = p1_off;
        assert!(p1_insp_on.set_file_output_enabled(0, files::SRT, true).unwrap());
        assert_eq!(p1_insp_on.files[0] & files::SRT, files::SRT);
        let p1_saved = core.save_project(p1_insp_on).unwrap();
        let p1_reloaded = core.saved_projects().into_iter().find(|p| p.id == p1_saved.id).unwrap();
        assert!(
            p1_reloaded.unresolved.is_empty(),
            "saved Inspector SRT re-enable must NOT become read-only on reload: {:?}",
            p1_reloaded.unresolved
        );
        assert!(core.can_select_project(&p1_reloaded));
        assert!(core.select_project(p1_reloaded.clone(), core.delivery_epoch()));
        assert_eq!(core.active_project().unwrap().files[0] & files::SRT, files::SRT);
        assert!(core.start_files(&p1_reloaded, rec_dir.path(), core.delivery_epoch()).is_ok());
        core.stop_files();

        // When disconnected, Inspector SRT ON must refuse before save instead of creating a broken bit.
        let mut p1_disc = p1_reloaded;
        assert!(p1_disc.graph.disconnect_edge("tx.send", "text", "out.file.mic.srt", "text").is_some());
        p1_disc.sync_runtime_from_graph();
        assert_eq!(
            p1_disc.set_file_output_enabled(0, files::SRT, true),
            Err(free_graph::GraphEditError::UpstreamUnavailable)
        );
        assert_eq!(p1_disc.files[0] & files::SRT, 0);

        // Regression 2 (Thread 2 / Major):
        // Connected mic SRT + `in.mic` OFF -> `in.mic` ON must preserve card, edge, route, and SRT bit
        // both in-memory AND across save -> reload -> runtime selection.
        let mut p2 = approved(&core, "MicToggleKeepsSrt");
        p2.routes.get_mut("mic_chatbox").unwrap().on = true;
        p2.routes.get_mut("chat_chatbox").unwrap().on = false;
        p2.files[0] |= files::SRT;
        p2.sync_graph();
        let mut p2 = core.save_project(p2).unwrap();
        p2.graph.set_node_enabled("in.mic", false).unwrap();
        p2.sync_runtime_from_graph();
        assert!(!p2.routes.get("mic_chatbox").on);
        assert_eq!(p2.files[0] & files::SRT, 0);
        assert!(p2.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));
        let p2_off_saved = core.save_project(p2).unwrap();
        let mut p2_off_reloaded = core.saved_projects().into_iter().find(|p| p.id == p2_off_saved.id).unwrap();
        assert!(p2_off_reloaded.unresolved.is_empty());
        assert!(p2_off_reloaded.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"));

        p2_off_reloaded.graph.set_node_enabled("in.mic", true).unwrap();
        p2_off_reloaded.sync_runtime_from_graph();
        assert!(p2_off_reloaded.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"), "SRT card must not vanish");
        assert!(p2_off_reloaded.routes.get("mic_chatbox").on);
        assert!(!p2_off_reloaded.routes.get("chat_chatbox").on);
        assert_eq!(p2_off_reloaded.files[0] & files::SRT, files::SRT);
        let p2_on_saved = core.save_project(p2_off_reloaded).unwrap();
        let p2_on_reloaded = core.saved_projects().into_iter().find(|p| p.id == p2_on_saved.id).unwrap();
        assert!(p2_on_reloaded.unresolved.is_empty());
        assert!(core.select_project(p2_on_reloaded.clone(), core.delivery_epoch()));
        assert!(core.output_route(Some("mic_chatbox")).on);
        assert!(!core.output_route(Some("chat_chatbox")).on);
        assert_eq!(core.active_project().unwrap().files[0] & files::SRT, files::SRT);
        assert!(core.start_files(&p2_on_reloaded, rec_dir.path(), core.delivery_epoch()).is_ok());
        core.stop_files();

        // Regression 8a (Thread 8 / Major):
        // Streaming starts with SRT enabled without spawning a duplicate `out.file.mic.srt`, survives save/reload,
        // and records SRT through `select_project` + `start_files`.
        let mut p3 = core.default_project().duplicate("StreamingSrt".into());
        p3.graph = free_graph::WorkflowTemplate::Streaming.build_graph(&p3.tab);
        p3.sync_runtime_from_graph();
        assert_eq!(p3.files[0] & files::SRT, files::SRT);
        let p3_saved = core.save_project(p3).unwrap();
        assert!(
            !p3_saved.graph.nodes.iter().any(|n| n.id == "out.file.mic.srt"),
            "Streaming template must not spawn duplicate canonical out.file.mic.srt"
        );
        let p3_reloaded = core.saved_projects().into_iter().find(|p| p.id == p3_saved.id).unwrap();
        assert!(p3_reloaded.unresolved.is_empty());
        assert!(core.select_project(p3_reloaded.clone(), core.delivery_epoch()));
        assert_eq!(core.active_project().unwrap().files[0] & files::SRT, files::SRT);
        assert!(
            core.start_files(&p3_reloaded, rec_dir.path(), core.delivery_epoch()).is_ok(),
            "applied Streaming template with tpl.srt enabled must be accepted by file recorder"
        );
        core.stop_files();
    }

    #[test]
    fn field_matrix_and_round3_regressions_match_across_canonical_template_and_custom_wiring() {
        let dir = tempfile::tempdir().unwrap();
        let rec_dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());

        // --- Thread 1 (Major): CLI `translate.tab=2` on saved Listening template updates `tpl.tx.tab`
        //     and reloads editable with runtime `delivery_inputs().tab == "2"`; unrepresentable CLI edit
        //     returns error before mutating disk. ---
        let mut tpl_listen = core.default_project().duplicate("ListenTab".into());
        tpl_listen.routes.get_mut("speaker_caption").unwrap().translate = false;
        tpl_listen.graph = free_graph::WorkflowTemplate::Listening.build_graph("1");
        tpl_listen.sync_runtime_from_graph();
        // Thread 5 (Minor): Listening template `tpl.tx` has `translate: true`, so even when default
        // config had `speaker_caption.translate = false`, Listening derives `translate: true`.
        assert!(tpl_listen.routes.get("speaker_caption").on);
        assert!(
            tpl_listen.routes.get("speaker_caption").translate,
            "template route must derive translate=true from tpl.tx"
        );
        let saved_listen = core.save_project(tpl_listen).unwrap();
        let store = graph::Library { directory: dir.path() };
        let tab_edit = store.execute(
            graph::Request::MutateGraph {
                id: saved_listen.id,
                ops: vec![graph::GraphOp::SetPlanField { key: "translate.tab".into(), value: "2".into() }],
            },
            Some(saved_listen.revision),
            false,
        );
        assert!(tab_edit.is_ok(), "CLI tab change on template must succeed: {tab_edit:?}");
        let reloaded_listen = core.saved_projects().into_iter().find(|p| p.id == saved_listen.id).unwrap();
        assert!(reloaded_listen.unresolved.is_empty(), "reloaded template after CLI tab edit must stay editable");
        assert_eq!(reloaded_listen.tab, "2");
        assert_eq!(
            reloaded_listen.graph.nodes.iter().find(|n| n.id == "tpl.tx").unwrap().settings.get("tab"),
            Some(&json!("2"))
        );
        assert!(core.select_project(reloaded_listen.clone(), core.delivery_epoch()));
        assert_eq!(core.delivery_inputs(TextSource::Mic).tab, "2");
        assert!(core.output_route(Some("speaker_caption")).on);
        assert!(core.output_route(Some("speaker_caption")).translate);
        // Unrepresentable CLI route edit (`route.mic_chatbox.on=true` on Listening template with no mic/chatbox)
        // must fail BEFORE mutating the file on disk.
        let disk_before = std::fs::read_to_string(core.project_path(saved_listen.id)).unwrap();
        let bad_cli = store.execute(
            graph::Request::MutateGraph {
                id: saved_listen.id,
                ops: vec![graph::GraphOp::SetPlanField { key: "route.mic_chatbox.on".into(), value: "true".into() }],
            },
            Some(reloaded_listen.revision),
            false,
        );
        assert!(bad_cli.is_err(), "unrepresentable CLI route edit on template must error");
        assert_eq!(std::fs::read_to_string(core.project_path(saved_listen.id)).unwrap(), disk_before);

        // --- Thread 2 (Minor): Inspector turning OFF mic WAV keeps sibling canonical chat WAV ON. ---
        let mut p_wav = core.default_project().duplicate("BothWavs".into());
        p_wav.files = [files::WAV, files::WAV, 0, 0];
        p_wav.sync_graph();
        assert!(p_wav.set_file_output_enabled(0, files::WAV, false).unwrap());
        assert_eq!(p_wav.files[0] & files::WAV, 0);
        assert_eq!(p_wav.files[1] & files::WAV, files::WAV, "sibling canonical chat WAV must stay enabled");
        assert!(p_wav.graph.nodes.iter().any(|n| n.id == "out.file.chat.wav"));
        let saved_wav = core.save_project(p_wav).unwrap();
        let reloaded_wav = core.saved_projects().into_iter().find(|p| p.id == saved_wav.id).unwrap();
        assert!(reloaded_wav.unresolved.is_empty());
        assert!(core.select_project(reloaded_wav.clone(), core.delivery_epoch()));
        assert_eq!(core.active_project().unwrap().files[0] & files::WAV, 0);
        assert_eq!(core.active_project().unwrap().files[1] & files::WAV, files::WAV);
        assert!(core.start_files(&reloaded_wav, rec_dir.path(), core.delivery_epoch()).is_ok());
        core.stop_files();

        // --- Thread 3 (Major): Custom wiring `in.mic -> new_asr -> out.chatbox` can be turned OFF
        //     and back ON via `set_route_enabled` without breaking sibling `chat_chatbox`. ---
        let mut p_custom = approved(&core, "CustomRoute");
        p_custom.routes.get_mut("mic_chatbox").unwrap().on = true;
        p_custom.routes.get_mut("chat_chatbox").unwrap().on = true;
        p_custom.sync_graph();
        // This case exercises an already approved route.
        p_custom.graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap()
            .confirm_consent();
        let new_asr = p_custom.graph.add_node("core.asr", [400, 120]).unwrap();
        p_custom.graph.connect_ports("in.mic", "audio", &new_asr, "audio").unwrap();
        p_custom.graph.connect_ports(&new_asr, "text", "out.chatbox", "text").unwrap();
        p_custom.sync_runtime_from_graph();
        assert!(p_custom.routes.get("mic_chatbox").on);
        assert!(p_custom.set_route_enabled("mic_chatbox", false).unwrap());
        assert!(!p_custom.routes.get("mic_chatbox").on, "custom mic->chatbox route must turn off");
        let saved_custom_off = core.save_project(p_custom).unwrap();
        let mut reloaded_custom = core.saved_projects().into_iter().find(|p| p.id == saved_custom_off.id).unwrap();
        assert!(reloaded_custom.unresolved.is_empty());
        assert!(core.select_project(reloaded_custom.clone(), core.delivery_epoch()));
        assert!(!core.output_route(Some("mic_chatbox")).on);
        // Re-enable custom route cleanly.
        assert!(reloaded_custom.set_route_enabled("mic_chatbox", true).unwrap());
        assert!(reloaded_custom.routes.get("mic_chatbox").on);
        let saved_custom_on = core.save_project(reloaded_custom).unwrap();
        let reloaded_custom_on = core.saved_projects().into_iter().find(|p| p.id == saved_custom_on.id).unwrap();
        assert!(core.select_project(reloaded_custom_on, core.delivery_epoch()));
        assert!(core.output_route(Some("mic_chatbox")).on);

        // --- Thread 6 (Minor): Empty workflow + explicit chat SRT stays active after adding unrelated
        //     disconnected glossary node; explicitly connecting then disconnecting clears the bit. ---
        let mut p_empty = core.default_project().duplicate("StandaloneFile".into());
        p_empty.graph = free_graph::WorkflowTemplate::Empty.build_graph("1");
        p_empty.files = [0, files::SRT, 0, 0];
        p_empty.sync_graph();
        let _unrelated = p_empty.graph.add_node("core.glossary", [400, 200]).unwrap();
        p_empty.sync_runtime_from_graph();
        assert_eq!(p_empty.files[1] & files::SRT, files::SRT, "unrelated node must not clear standalone file bit");
        let saved_standalone = core.save_project(p_empty).unwrap();
        let reloaded_standalone = core.saved_projects().into_iter().find(|p| p.id == saved_standalone.id).unwrap();
        assert!(reloaded_standalone.unresolved.is_empty());
        assert!(core.select_project(reloaded_standalone.clone(), core.delivery_epoch()));
        assert_eq!(core.active_project().unwrap().files[1] & files::SRT, files::SRT);

        // --- Thread 7 (Minor): Disabling an inserted intermediate node (`asr.mic -> glossary -> tx.send -> out.file.mic.srt`)
        //     clears mic SRT bit; re-enabling restores it; disconnecting chatbox keeps SRT active. ---
        let mut p_mid = core.default_project().duplicate("MidUpstream".into());
        p_mid.files[0] |= files::SRT;
        p_mid.sync_graph();
        let gl = p_mid.graph.add_node("core.glossary", [540, 32]).unwrap();
        p_mid.graph.disconnect_edge("asr.mic", "text", "tx.send", "text").unwrap();
        p_mid.graph.connect_ports("asr.mic", "text", &gl, "text").unwrap();
        p_mid.graph.connect_ports(&gl, "text", "tx.send", "text").unwrap();
        p_mid.sync_runtime_from_graph();
        assert_eq!(p_mid.files[0] & files::SRT, files::SRT);

        p_mid.graph.set_node_enabled(&gl, false).unwrap();
        p_mid.sync_runtime_from_graph();
        assert_eq!(p_mid.files[0] & files::SRT, 0, "disabling upstream glossary must clear mic SRT bit");
        let saved_mid_off = core.save_project(p_mid).unwrap();
        let mut reloaded_mid_off = core.saved_projects().into_iter().find(|p| p.id == saved_mid_off.id).unwrap();
        assert!(reloaded_mid_off.unresolved.is_empty());
        assert!(core.select_project(reloaded_mid_off.clone(), core.delivery_epoch()));
        assert_eq!(core.active_project().unwrap().files[0] & files::SRT, 0);

        reloaded_mid_off.graph.set_node_enabled(&gl, true).unwrap();
        assert!(reloaded_mid_off.graph.disconnect_edge("tx.send", "text", "out.chatbox", "text").is_some());
        reloaded_mid_off.sync_runtime_from_graph();
        assert!(!reloaded_mid_off.routes.get("mic_chatbox").on);
        assert_eq!(
            reloaded_mid_off.files[0] & files::SRT,
            files::SRT,
            "re-enabling glossary restores mic SRT even with chatbox disconnected"
        );
        let saved_mid_on = core.save_project(reloaded_mid_off).unwrap();
        let reloaded_mid_on = core.saved_projects().into_iter().find(|p| p.id == saved_mid_on.id).unwrap();
        assert!(reloaded_mid_on.unresolved.is_empty());
        assert!(core.select_project(reloaded_mid_on, core.delivery_epoch()));
        assert!(!core.output_route(Some("mic_chatbox")).on);
        assert_eq!(core.active_project().unwrap().files[0] & files::SRT, files::SRT);

        // --- Table-driven 3-shape matrix verification (Canonical, Template, Custom wiring):
        //     save -> reload -> select_project -> delivery_inputs / output_route / files match. ---
        let canonical_case = {
            let mut p = approved(&core, "MatrixCanonical");
            p.tab = "2".into();
            p.routes.get_mut("mic_chatbox").unwrap().on = true;
            p.routes.get_mut("mic_chatbox").unwrap().translate = false;
            p.routes.get_mut("chat_chatbox").unwrap().on = false;
            p.files = [files::TXT, 0, 0, 0];
            p.sync_graph();
            p
        };
        let template_case = {
            let mut p = core.default_project().duplicate("MatrixTemplate".into());
            p.tab = "2".into();
            p.graph = free_graph::WorkflowTemplate::Streaming.build_graph("2");
            for id in ["tpl.mic", "tpl.asr", "tpl.tx", "tpl.srt"] {
                p.graph.set_node_enabled(id, true).unwrap();
            }
            p.sync_runtime_from_graph();
            p
        };
        let custom_case = {
            let mut p = core.default_project().duplicate("MatrixCustom".into());
            p.tab = "3".into();
            p.routes.get_mut("speaker_caption").unwrap().translate = true;
            p.files = [files::SRT, 0, 0, 0];
            p.sync_graph();
            let gl_c = p.graph.add_node("core.glossary", [560, 80]).unwrap();
            p.graph.disconnect_edge("tx.send", "text", "out.file.mic.srt", "text").unwrap();
            p.graph.connect_ports("tx.send", "text", &gl_c, "text").unwrap();
            p.graph.connect_ports(&gl_c, "text", "out.file.mic.srt", "text").unwrap();
            p.sync_runtime_from_graph();
            p
        };
        for (label, case_plan) in [
            ("canonical", canonical_case),
            ("template", template_case),
            ("custom", custom_case),
        ] {
            let expected_tab = case_plan.tab.clone();
            let expected_routes = case_plan.routes.clone();
            let expected_files = case_plan.files;
            let expected_own = case_plan.own.clone();
            let expected_targets = case_plan.targets.clone();
            let expected_engines = case_plan.engines.clone();
            let saved = core.save_project(case_plan).unwrap();
            let reloaded = core.saved_projects().into_iter().find(|p| p.id == saved.id).unwrap();
            assert!(reloaded.unresolved.is_empty(), "{label} must reload editable: {:?}", reloaded.unresolved);
            assert_eq!(reloaded.tab, expected_tab, "{label} tab");
            assert_eq!(reloaded.routes, expected_routes, "{label} routes");
            assert_eq!(reloaded.files, expected_files, "{label} files");
            assert_eq!(reloaded.own, expected_own, "{label} own");
            assert_eq!(reloaded.targets, expected_targets, "{label} targets");
            assert_eq!(reloaded.engines, expected_engines, "{label} engines");
            assert!(core.select_project(reloaded.clone(), core.delivery_epoch()), "{label} select_project");
            let inputs = core.delivery_inputs(TextSource::Mic);
            assert_eq!(inputs.tab, expected_tab, "{label} runtime tab");
            assert_eq!(core.active_project().unwrap().files, expected_files, "{label} runtime files");
            for rid in Project::ROUTE_IDS {
                assert_eq!(
                    core.output_route(Some(rid)).on,
                    expected_routes.get(rid).on,
                    "{label} runtime route {rid}.on"
                );
                assert_eq!(
                    core.output_route(Some(rid)).translate,
                    expected_routes.get(rid).translate,
                    "{label} runtime route {rid}.translate"
                );
            }
        }
    }

    #[test]
    fn legacy_four_translate_schema3_workflow_loads_without_rewriting_and_keeps_per_node_presets() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut legacy = approved(&core, "LegacyFourTx");
        legacy.routes.get_mut("mic_chatbox").unwrap().translate = true;
        legacy.routes.get_mut("chat_chatbox").unwrap().translate = false;
        legacy.files = [files::SRT, 0, 0, 0];
        legacy.graph = free_graph::FreeGraph::canonical_legacy_four_tx(
            &legacy.routes,
            &legacy.tab,
            legacy.files,
            &std::collections::HashMap::new(),
        );
        legacy.graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap().confirm_consent();
        // Give each legacy translator its own preset and exercise both node version 1 and version 2.
        for (id, preset) in [("tx.mic", "1"), ("tx.chat", "2"), ("tx.speaker", "3"), ("tx.ocr", "2")] {
            let node = legacy.graph.nodes.iter_mut().find(|n| n.id == id).unwrap();
            node.set_own(&node_values::NodeValue::Languages(preset.into()));
        }
        let asr = legacy.graph.nodes.iter_mut().find(|n| n.id == "asr.mic").unwrap();
        asr.kind = "core.asr.speechcpp".into();
        asr.version = runtimes::OWN_RUNTIME;

        let saved = core.save_project(legacy).unwrap();
        let path = core.project_path(saved.id);
        let raw_on_disk = serde_json::to_string(&saved.encode_document()).unwrap();
        std::fs::write(&path, &raw_on_disk).unwrap();
        assert!(raw_on_disk.contains("\"tx.mic\"") && raw_on_disk.contains("\"tx.ocr\""));
        assert!(!raw_on_disk.contains("\"tx.send\"") && !raw_on_disk.contains("\"tx.receive\""));

        // Reading must keep all 4 legacy translators untouched without rewriting the file on disk.
        let mut loaded = core.saved_projects().into_iter().find(|p| p.id == saved.id).unwrap();
        assert!(loaded.unresolved.is_empty(), "legacy 4-tx plan must stay editable: {:?}", loaded.unresolved);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), raw_on_disk);
        assert_eq!(
            TextSource::ALL.map(|src| loaded.preset_of(src)),
            ["1", "2", "3", "2"]
        );
        assert!(loaded.routes.get("mic_chatbox").translate);
        assert!(!loaded.routes.get("chat_chatbox").translate);
        assert_eq!(loaded.files[0] & files::SRT, files::SRT);

        // Cross-source rewiring on a legacy 4-tx plan is still rejected.
        assert!(matches!(
            loaded.graph.connect_ports("tx.chat", "text", "out.file.mic.srt", "text"),
            Err(free_graph::GraphEditError::CanonicalFileSourceMismatch { expected_source }) if expected_source == "mic"
        ));

        // Explicit re-save keeps the user's legacy 4-translate nodes intact (no silent migration).
        loaded.set_node_xy("tx.mic", [710, 48]);
        let resaved = core.save_project(loaded).unwrap();
        assert!(resaved.graph.nodes.iter().any(|n| n.id == "tx.mic"));
        assert!(resaved.graph.nodes.iter().any(|n| n.id == "tx.chat"));
        assert!(!resaved.graph.nodes.iter().any(|n| n.id == "tx.send"));
        assert_eq!(resaved.graph.coordinates().get("tx.mic"), Some(&[710, 48]));
    }

    #[test]
    fn chatbox_consent_stays_node_level_when_adding_second_sending_source() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = approved(&core, "NodeLevelConsent");
        // Confirm Chatbox once at the node level.
        let extra_chat = plan.graph.add_node("core.chat", [380, 320]).unwrap();
        assert_eq!(
            plan.graph.connect_ports(&extra_chat, "text", "out.chatbox", "text"),
            Ok(free_graph::ConnectOutcome::Added)
        );
        // Existing confirmed Chatbox stays confirmed and enabled (no per-source re-confirmation).
        let chatbox = plan.graph.nodes.iter().find(|n| n.id == "out.chatbox").unwrap();
        assert!(chatbox.consent_confirmed());
        assert!(plan.graph.node_is_enabled_in_graph("out.chatbox"));
        assert!(!chatbox.settings.contains_key("consentedSources"));
        // Existing `tx.send -> out.chatbox` wire remains alongside the newly added wire.
        assert!(plan.graph.edges.iter().any(|e| e.from[0] == "tx.send" && e.to[0] == "out.chatbox"));
        assert!(plan.graph.edges.iter().any(|e| e.from[0] == extra_chat && e.to[0] == "out.chatbox"));

        // Duplicating or sharing still clears node-level consent.
        let copy = plan.duplicate("Copy".into());
        let copy_cb = copy.graph.nodes.iter().find(|n| n.id == "out.chatbox").unwrap();
        assert!(!copy_cb.consent_confirmed());
        assert_eq!(copy_cb.explicit_enabled(), Some(false));
    }

    #[test]
    fn disabled_canonical_file_card_keeps_rewired_upstream_across_lane_translate_changes() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = approved(&core, "DisabledFileLaneSync");

        assert_eq!(plan.set_file_output_enabled(0, files::SRT, true), Ok(true));
        assert_eq!(plan.files[0] & files::SRT, files::SRT);

        // Turn the file card OFF via graph toggle so its bit clears while the card stays on canvas.
        plan.graph.set_node_enabled("out.file.mic.srt", false).unwrap();
        plan.sync_runtime_from_graph();
        assert_eq!(plan.files[0] & files::SRT, 0);

        // Disabling mic translation (splitting the shared `tx.send` lane): the disabled file card
        // must keep its incoming wire updated to `asr.mic`, stay OFF, and resume cleanly later.
        plan.routes.get_mut("mic_chatbox").unwrap().translate = false;
        plan.sync_graph();
        assert_eq!(plan.files[0] & files::SRT, 0, "disabled file card must not turn on by itself");
        assert!(
            plan.graph
                .edges
                .iter()
                .any(|e| e.from[0] == "asr.mic" && e.to[0] == "out.file.mic.srt"),
            "disabled file card must re-point to the lane's new upstream"
        );
        assert_eq!(plan.set_file_output_enabled(0, files::SRT, true), Ok(true));
        assert_eq!(plan.files[0] & files::SRT, files::SRT);
    }

    #[test]
    fn lane_translate_sync_never_restores_direct_chatbox_wire_around_required_guard() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = approved(&core, "GuardedLaneSync");

        // Replace direct `tx.send -> out.chatbox` with `tx.send -> g(requiredGuard) -> out.chatbox`.
        let guard = plan.graph.add_node("core.glossary", [900, 84]).unwrap();
        plan.graph
            .nodes
            .iter_mut()
            .find(|n| n.id == guard)
            .unwrap()
            .settings
            .insert("requiredGuard".into(), json!(true));
        plan.graph.disconnect_edge("tx.send", "text", "out.chatbox", "text").unwrap();
        plan.graph.connect_ports("tx.send", "text", &guard, "text").unwrap();
        plan.graph.connect_ports(&guard, "text", "out.chatbox", "text").unwrap();
        plan.sync_runtime_from_graph();
        assert!(plan.graph.validate().is_ok());

        // Disconnecting the required guard and wiring directly to chatbox in a Schema 3 batch
        // must be refused and leave the guarded graph intact.
        let before = plan.clone();
        assert!(matches!(
            plan.apply_ops(&[
                graph::GraphOp::Disconnect {
                    from: format!("{guard}:text"),
                    to: "out.chatbox:text".into(),
                },
                graph::GraphOp::Connect {
                    from: "tx.send:text".into(),
                    to: "out.chatbox:text".into(),
                },
            ]),
            Err(graph::PlanError::GraphEditError(_))
        ));
        assert_eq!(plan, before);
        assert!(!plan.graph.edges.iter().any(|e| e.from[0] == "asr.mic" && e.to[0] == "out.chatbox"));
        assert!(!plan.graph.edges.iter().any(|e| e.from[0] == "tx.send" && e.to[0] == "out.chatbox"));

        // Turning BOTH routes in the lane to `translate = false` updates `tx.send` in place
        // without restoring a direct `tx.send -> out.chatbox` bypass wire.
        plan.routes.get_mut("mic_chatbox").unwrap().translate = false;
        plan.routes.get_mut("chat_chatbox").unwrap().translate = false;
        plan.sync_graph();
        assert!(plan.graph.validate().is_ok());
        assert!(!plan.graph.edges.iter().any(|e| e.from[0] == "tx.send" && e.to[0] == "out.chatbox"));
        assert!(plan.graph.edges.iter().any(|e| e.from[0] == guard && e.to[0] == "out.chatbox"));
        assert_eq!(
            plan.graph
                .nodes
                .iter()
                .find(|n| n.id == "tx.send")
                .unwrap()
                .settings
                .get("translate"),
            Some(&json!(false))
        );
    }
}
