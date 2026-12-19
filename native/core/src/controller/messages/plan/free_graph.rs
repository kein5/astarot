//! Free-placement node graph schema (schema 3) for ASTAROT conversion plans.
//!
//! Each saved plan stores explicit node coordinates (`xy`), typed ports, directed edges,
//! and dependency declarations (`requires`), while co-writing the legacy route/language
//! fields during the compatibility window. If an older version edits the legacy fields,
//! decoding prefers the legacy values while preserving any saved node coordinates.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::RouteSwitches;

use super::files;

/// Schema version for free-placement graph plans.
pub const FREE_GRAPH_SCHEMA: u64 = 3;

/// Built-in node kinds recognized by this version. Any other `kind` marks a plan unresolved
/// and keeps the original file read-only.
pub const KNOWN_NODE_KINDS: &[&str] = &[
    "core.mic",
    "core.chat",
    "core.speaker",
    "core.ocr",
    "core.asr",
    "core.translate",
    "core.tts",
    "core.rvc",
    "core.chatbox",
    "core.caption",
    "core.output",
    "core.file.txt",
    "core.file.srt",
    "core.file.translated_srt",
    "core.file.wav",
];

/// Data type carried by a node port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortKind {
    Audio,
    Text,
    Event,
}

/// Static port declaration for a built-in node kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortSpec {
    pub id: &'static str,
    pub kind: PortKind,
}

/// A single node on the free-placement canvas.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GraphNode {
    pub id: String,
    pub kind: String,
    pub version: u32,
    /// Logical canvas coordinates `[x, y]`.
    pub xy: [i32; 2],
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
}

/// A directed edge between `[nodeId, portId]` endpoints.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GraphEdge {
    pub from: [String; 2],
    pub to: [String; 2],
    /// Whether the edge is currently active. Omitted when true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl GraphEdge {
    pub fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }
}

/// External model dependency declared by a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModelRequirement {
    #[serde(rename = "ref")]
    pub reference: String,
    pub catalog_id: String,
    pub version: String,
}

/// External plugin dependency declared by a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PluginRequirement {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub protocol_major: u32,
}

/// Model and plugin requirements recorded in a plan document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GraphRequires {
    #[serde(default)]
    pub models: Vec<ModelRequirement>,
    #[serde(default)]
    pub plugins: Vec<PluginRequirement>,
}

/// Free-placement node graph embedded in a schema 3 plan.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FreeGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    #[serde(default)]
    pub requires: GraphRequires,
}

/// Input and output port specifications for a built-in node `kind`.
pub fn ports_for_kind(kind: &str) -> (&'static [PortSpec], &'static [PortSpec]) {
    const EMPTY: &[PortSpec] = &[];
    const AUDIO_IN: &[PortSpec] = &[PortSpec { id: "audio", kind: PortKind::Audio }];
    const AUDIO_OUT: &[PortSpec] = &[PortSpec { id: "audio", kind: PortKind::Audio }];
    const TEXT_IN: &[PortSpec] = &[PortSpec { id: "text", kind: PortKind::Text }];
    const TEXT_OUT: &[PortSpec] = &[PortSpec { id: "text", kind: PortKind::Text }];
    const AUDIO_TO_TEXT_IN: &[PortSpec] = &[PortSpec { id: "audio", kind: PortKind::Audio }];
    const AUDIO_TO_TEXT_OUT: &[PortSpec] = &[
        PortSpec { id: "text", kind: PortKind::Text },
        PortSpec { id: "event", kind: PortKind::Event },
    ];
    const TEXT_EVENT_OUT: &[PortSpec] = &[
        PortSpec { id: "text", kind: PortKind::Text },
        PortSpec { id: "event", kind: PortKind::Event },
    ];
    const AUDIO_EVENT_OUT: &[PortSpec] = &[
        PortSpec { id: "audio", kind: PortKind::Audio },
        PortSpec { id: "event", kind: PortKind::Event },
    ];
    const SINK_EVENT_OUT: &[PortSpec] = &[PortSpec { id: "event", kind: PortKind::Event }];

    match kind {
        "core.mic" | "core.speaker" => (EMPTY, AUDIO_OUT),
        "core.chat" | "core.ocr" => (EMPTY, TEXT_OUT),
        "core.asr" => (AUDIO_TO_TEXT_IN, AUDIO_TO_TEXT_OUT),
        "core.translate" => (TEXT_IN, TEXT_EVENT_OUT),
        "core.tts" => (TEXT_IN, AUDIO_EVENT_OUT),
        "core.rvc" => (AUDIO_IN, AUDIO_EVENT_OUT),
        "core.chatbox" | "core.caption" | "core.file.txt" | "core.file.srt" | "core.file.translated_srt" => {
            (TEXT_IN, SINK_EVENT_OUT)
        }
        "core.output" | "core.file.wav" => (AUDIO_IN, SINK_EVENT_OUT),
        _ => (EMPTY, EMPTY),
    }
}

/// Whether `kind` is a built-in node supported by this version.
pub fn is_known_kind(kind: &str) -> bool {
    KNOWN_NODE_KINDS.contains(&kind)
}

/// Safety-critical nodes whose confirmation or word-filter guards cannot be bypassed by graph edits.
pub fn is_safety_guarded_kind(kind: &str) -> bool {
    matches!(kind, "core.chatbox" | "core.output")
}

/// Standard file-output formats mapped to `(format_id, node_kind, file_bit, port_kind)`.
const FILE_FORMATS: [(&str, &str, u8, PortKind); 4] = [
    ("txt", "core.file.txt", files::TXT, PortKind::Text),
    ("srt", "core.file.srt", files::SRT, PortKind::Text),
    ("translated_srt", "core.file.translated_srt", files::TRANSLATED, PortKind::Text),
    ("wav", "core.file.wav", files::WAV, PortKind::Audio),
];

/// Default coordinates for the canonical built-in nodes, arranged cleanly left-to-right:
/// - Upper band (outgoing: Mic & Typed chat -> ASR -> Translate -> Chatbox, plus TTS -> RVC -> Audio output)
/// - Lower band (incoming: Speaker & OCR -> ASR -> Translate -> Captions)
pub fn default_xy(id: &str) -> [i32; 2] {
    match id {
        "in.mic" => [32, 32],
        "asr.mic" => [308, 32],
        "tx.mic" => [584, 32],
        "out.chatbox" => [880, 76],
        "in.chat" => [308, 152],
        "tx.chat" => [584, 152],
        "tts.self" => [880, 224],
        "rvc.self" => [1156, 224],
        "out.audio" => [1432, 224],
        "in.speaker" => [32, 384],
        "asr.speaker" => [308, 384],
        "tx.speaker" => [584, 384],
        "out.caption" => [880, 440],
        "in.ocr" => [308, 504],
        "tx.ocr" => [584, 504],
        other => {
            if let Some(rest) = other.strip_prefix("out.file.")
                && let Some((source, fmt)) = rest.split_once('.')
            {
                let src_idx = files::SOURCES.iter().position(|s| *s == source).unwrap_or(0) as i32;
                let fmt_idx = FILE_FORMATS.iter().position(|(f, ..)| *f == fmt).unwrap_or(0) as i32;
                let base_y = match src_idx {
                    0 => 32,
                    1 => 152,
                    2 => 384,
                    _ => 504,
                };
                return [1156 + (fmt_idx / 2) * 268, base_y + (fmt_idx % 2) * 108];
            }
            [32, 628]
        }
    }
}

fn node(id: &str, kind: &str, saved_xy: &HashMap<String, [i32; 2]>, settings: BTreeMap<String, Value>) -> GraphNode {
    GraphNode {
        id: id.to_owned(),
        kind: kind.to_owned(),
        version: 1,
        xy: saved_xy.get(id).copied().unwrap_or_else(|| default_xy(id)),
        settings,
    }
}

fn edge(from_node: &str, from_port: &str, to_node: &str, to_port: &str, enabled: bool) -> GraphEdge {
    GraphEdge {
        from: [from_node.to_owned(), from_port.to_owned()],
        to: [to_node.to_owned(), to_port.to_owned()],
        enabled: (!enabled).then_some(false),
    }
}

impl FreeGraph {
    /// Builds the canonical free-placement graph for a plan's routes, active language tab,
    /// and file outputs, preserving any previously saved `[x, y]` coordinates by node ID.
    pub fn canonical(
        routes: &RouteSwitches,
        tab: &str,
        files_bits: [u8; 4],
        saved_xy: &HashMap<String, [i32; 2]>,
    ) -> Self {
        let mic = routes.get("mic_chatbox");
        let chat = routes.get("chat_chatbox");
        let speaker = routes.get("speaker_caption");
        let ocr = routes.get("ocr_caption");

        let mut nodes = vec![
            node("in.mic", "core.mic", saved_xy, BTreeMap::from([("deviceRole".into(), json!("mic"))])),
            node("asr.mic", "core.asr", saved_xy, BTreeMap::from([("source".into(), json!("mic"))])),
            node(
                "tx.mic",
                "core.translate",
                saved_xy,
                BTreeMap::from([
                    ("route".into(), json!("mic_chatbox")),
                    ("tab".into(), json!(tab)),
                    ("translate".into(), json!(mic.translate)),
                ]),
            ),
            node("in.chat", "core.chat", saved_xy, BTreeMap::from([("source".into(), json!("chat"))])),
            node(
                "tx.chat",
                "core.translate",
                saved_xy,
                BTreeMap::from([
                    ("route".into(), json!("chat_chatbox")),
                    ("tab".into(), json!(tab)),
                    ("translate".into(), json!(chat.translate)),
                ]),
            ),
            node(
                "out.chatbox",
                "core.chatbox",
                saved_xy,
                BTreeMap::from([("guard".into(), json!("confirm_and_filter"))]),
            ),
            node("tts.self", "core.tts", saved_xy, BTreeMap::from([("tab".into(), json!(tab))])),
            node("rvc.self", "core.rvc", saved_xy, BTreeMap::new()),
            node(
                "out.audio",
                "core.output",
                saved_xy,
                BTreeMap::from([("deviceRole".into(), json!("voice_output"))]),
            ),
            node(
                "in.speaker",
                "core.speaker",
                saved_xy,
                BTreeMap::from([("deviceRole".into(), json!("speaker"))]),
            ),
            node("asr.speaker", "core.asr", saved_xy, BTreeMap::from([("source".into(), json!("speaker"))])),
            node(
                "tx.speaker",
                "core.translate",
                saved_xy,
                BTreeMap::from([
                    ("route".into(), json!("speaker_caption")),
                    ("tab".into(), json!(tab)),
                    ("translate".into(), json!(speaker.translate)),
                ]),
            ),
            node("in.ocr", "core.ocr", saved_xy, BTreeMap::from([("source".into(), json!("ocr"))])),
            node(
                "tx.ocr",
                "core.translate",
                saved_xy,
                BTreeMap::from([
                    ("route".into(), json!("ocr_caption")),
                    ("tab".into(), json!(tab)),
                    ("translate".into(), json!(ocr.translate)),
                ]),
            ),
            node("out.caption", "core.caption", saved_xy, BTreeMap::new()),
        ];

        let mut edges = vec![
            edge("in.mic", "audio", "asr.mic", "audio", mic.on),
            edge("asr.mic", "text", "tx.mic", "text", mic.on),
            edge("tx.mic", "text", "out.chatbox", "text", mic.on),
            edge("in.chat", "text", "tx.chat", "text", chat.on),
            edge("tx.chat", "text", "out.chatbox", "text", chat.on),
            edge("tx.mic", "text", "tts.self", "text", mic.on),
            edge("tx.chat", "text", "tts.self", "text", chat.on),
            edge("tts.self", "audio", "rvc.self", "audio", true),
            edge("rvc.self", "audio", "out.audio", "audio", true),
            edge("in.speaker", "audio", "asr.speaker", "audio", speaker.on),
            edge("asr.speaker", "text", "tx.speaker", "text", speaker.on),
            edge("tx.speaker", "text", "out.caption", "text", speaker.on),
            edge("in.ocr", "text", "tx.ocr", "text", ocr.on),
            edge("tx.ocr", "text", "out.caption", "text", ocr.on),
        ];

        for (i, source) in files::SOURCES.iter().enumerate() {
            for (fmt, kind, bit, port_kind) in FILE_FORMATS {
                if files_bits[i] & bit == 0 {
                    continue;
                }
                let id = format!("out.file.{source}.{fmt}");
                let mut settings = BTreeMap::new();
                settings.insert("source".into(), json!(source));
                settings.insert("format".into(), json!(fmt));
                nodes.push(node(&id, kind, saved_xy, settings));
                let (from_node, from_port, to_port) = match port_kind {
                    PortKind::Audio => ("tts.self", "audio", "audio"),
                    PortKind::Text | PortKind::Event => {
                        let tx_id = match i {
                            0 => "tx.mic",
                            1 => "tx.chat",
                            2 => "tx.speaker",
                            _ => "tx.ocr",
                        };
                        (tx_id, "text", "text")
                    }
                };
                edges.push(edge(from_node, from_port, &id, to_port, true));
            }
        }

        Self { nodes, edges, requires: GraphRequires::default() }
    }

    /// Collects current `[x, y]` coordinates keyed by node ID.
    pub fn coordinates(&self) -> HashMap<String, [i32; 2]> {
        self.nodes.iter().map(|n| (n.id.clone(), n.xy)).collect()
    }

    /// Updates a single node's canvas position, clamping to safe logical coordinates.
    pub fn set_node_xy(&mut self, id: &str, xy: [i32; 2]) -> bool {
        let clamped = [xy[0].clamp(-50_000, 50_000), xy[1].clamp(-50_000, 50_000)];
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            if node.xy != clamped {
                node.xy = clamped;
                return true;
            }
        }
        false
    }

    /// Extracts route/file state implied by the graph nodes and edges so schema 3 decoding can
    /// detect whether an older version modified the co-written legacy fields.
    pub fn implied_state(&self) -> Option<(RouteSwitches, [u8; 4], String)> {
        let mut routes = RouteSwitches::default();
        let mut tab: Option<String> = None;
        for (route_id, tx_id, sink_id) in [
            ("mic_chatbox", "tx.mic", "out.chatbox"),
            ("chat_chatbox", "tx.chat", "out.chatbox"),
            ("speaker_caption", "tx.speaker", "out.caption"),
            ("ocr_caption", "tx.ocr", "out.caption"),
        ] {
            let tx_node = self.nodes.iter().find(|n| n.id == tx_id)?;
            let route_edge = self
                .edges
                .iter()
                .find(|e| e.from[0] == tx_id && e.to[0] == sink_id)?;
            let r = routes.get_mut(route_id)?;
            r.on = route_edge.is_enabled();
            r.translate = tx_node.settings.get("translate").and_then(Value::as_bool).unwrap_or(true);
            if tab.is_none() {
                tab = tx_node.settings.get("tab").and_then(Value::as_str).map(str::to_owned);
            }
        }
        let mut file_bits = [0u8; 4];
        for n in &self.nodes {
            if let Some(rest) = n.id.strip_prefix("out.file.")
                && let Some((source, fmt)) = rest.split_once('.')
                && let Some(src_idx) = files::SOURCES.iter().position(|s| *s == source)
                && let Some((_, _, bit, _)) = FILE_FORMATS.iter().find(|(f, ..)| *f == fmt)
            {
                file_bits[src_idx] |= *bit;
            }
        }
        Some((routes, file_bits, tab.unwrap_or_else(|| "1".to_owned())))
    }

    /// Returns true if this graph's nodes and edges match the canonical Stage-1 projection of its
    /// own implied route/file/tab state (independent of array order or explicit `enabled: true`).
    /// Any extra valid edges, extra nodes, or custom node settings that Stage-1 canonical encoding
    /// cannot preserve losslessly return `false` so decoding can open the plan read-only.
    pub fn matches_canonical_structure(&self) -> bool {
        let Some((routes, file_bits, tab)) = self.implied_state() else {
            return false;
        };
        let expected = Self::canonical(&routes, &tab, file_bits, &self.coordinates());
        if self.nodes.len() != expected.nodes.len() || self.edges.len() != expected.edges.len() {
            return false;
        }
        let mut actual_nodes: Vec<&GraphNode> = self.nodes.iter().collect();
        let mut expected_nodes: Vec<&GraphNode> = expected.nodes.iter().collect();
        actual_nodes.sort_by(|a, b| a.id.cmp(&b.id));
        expected_nodes.sort_by(|a, b| a.id.cmp(&b.id));
        if actual_nodes != expected_nodes {
            return false;
        }
        fn normalize_edges(edges: &[GraphEdge]) -> Vec<(&[String; 2], &[String; 2], bool)> {
            let mut list: Vec<(&[String; 2], &[String; 2], bool)> = edges
                .iter()
                .map(|e| (&e.from, &e.to, e.is_enabled()))
                .collect();
            list.sort();
            list
        }
        normalize_edges(&self.edges) == normalize_edges(&expected.edges)
    }

    /// Validates structural integrity: known node kinds, unique node IDs, valid typed endpoints,
    /// bounded coordinates, and acyclicity. Returns unknown node kinds separately when present so
    /// the caller can treat third-party declarations as read-only unresolved plans.
    pub fn validate(&self) -> Result<(), GraphValidationError> {
        let mut unknown = Vec::new();
        let mut seen = BTreeSet::new();
        let mut by_id: HashMap<&str, &GraphNode> = HashMap::new();
        for node in &self.nodes {
            if !is_known_kind(&node.kind) {
                unknown.push(node.kind.clone());
                continue;
            }
            if node.id.is_empty() || !seen.insert(node.id.as_str()) {
                return Err(GraphValidationError::Invalid("duplicate or empty node id".into()));
            }
            if !(-50_000..=50_000).contains(&node.xy[0]) || !(-50_000..=50_000).contains(&node.xy[1]) {
                return Err(GraphValidationError::Invalid("node coordinate out of range".into()));
            }
            by_id.insert(node.id.as_str(), node);
        }
        if !unknown.is_empty() {
            return Err(GraphValidationError::UnknownKinds(unknown));
        }
        let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
        for edge in &self.edges {
            let from_node = by_id
                .get(edge.from[0].as_str())
                .ok_or_else(|| GraphValidationError::Invalid("edge references missing source node".into()))?;
            let to_node = by_id
                .get(edge.to[0].as_str())
                .ok_or_else(|| GraphValidationError::Invalid("edge references missing target node".into()))?;
            let (_, out_ports) = ports_for_kind(&from_node.kind);
            let (in_ports, _) = ports_for_kind(&to_node.kind);
            let from_port = out_ports
                .iter()
                .find(|p| p.id == edge.from[1])
                .ok_or_else(|| GraphValidationError::Invalid("edge references unknown output port".into()))?;
            let to_port = in_ports
                .iter()
                .find(|p| p.id == edge.to[1])
                .ok_or_else(|| GraphValidationError::Invalid("edge references unknown input port".into()))?;
            if from_port.kind != to_port.kind {
                return Err(GraphValidationError::Invalid("edge connects incompatible port types".into()));
            }
            adjacency.entry(from_node.id.as_str()).or_default().push(to_node.id.as_str());
        }
        // Acyclicity check (3-color DFS).
        let mut color: HashMap<&str, u8> = HashMap::new();
        for id in by_id.keys() {
            if has_cycle(id, &adjacency, &mut color) {
                return Err(GraphValidationError::Invalid("graph contains a cycle".into()));
            }
        }
        Ok(())
    }

    /// Returns node IDs in coordinate-independent logical order (Report C §3):
    /// outgoing inputs (mic, chat), outgoing processing & outputs, then incoming inputs
    /// (speaker, ocr), incoming processing & outputs, then file outputs.
    pub fn logical_order(&self) -> Vec<String> {
        let rank = |id: &str| -> (u8, usize) {
            const FIXED: &[&str] = &[
                "in.mic",
                "asr.mic",
                "tx.mic",
                "in.chat",
                "tx.chat",
                "out.chatbox",
                "tts.self",
                "rvc.self",
                "out.audio",
                "in.speaker",
                "asr.speaker",
                "tx.speaker",
                "in.ocr",
                "tx.ocr",
                "out.caption",
            ];
            if let Some(pos) = FIXED.iter().position(|known| *known == id) {
                return (0, pos);
            }
            if id.starts_with("out.file.") {
                return (1, 0);
            }
            (2, 0)
        };
        let mut ids: Vec<String> = self.nodes.iter().map(|n| n.id.clone()).collect();
        ids.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
        ids
    }
}

fn has_cycle<'a>(node: &'a str, adj: &HashMap<&'a str, Vec<&'a str>>, color: &mut HashMap<&'a str, u8>) -> bool {
    match color.get(node).copied().unwrap_or(0) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    color.insert(node, 1);
    if let Some(nexts) = adj.get(node) {
        for next in nexts {
            if has_cycle(next, adj, color) {
                return true;
            }
        }
    }
    color.insert(node, 2);
    false
}

/// Failure modes of [`FreeGraph::validate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphValidationError {
    UnknownKinds(Vec<String>),
    Invalid(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_graph_validates_and_preserves_saved_coordinates() {
        let mut saved = HashMap::new();
        saved.insert("tx.mic".to_owned(), [612, 96]);
        let graph = FreeGraph::canonical(&RouteSwitches::default(), "1", [files::TXT, 0, files::SRT, 0], &saved);
        assert!(graph.validate().is_ok());
        assert_eq!(graph.coordinates().get("tx.mic"), Some(&[612, 96]));
        assert!(graph.nodes.iter().any(|n| n.id == "out.file.mic.txt"));
        assert!(graph.nodes.iter().any(|n| n.id == "out.file.speaker.srt"));
    }

    #[test]
    fn validation_rejects_type_mismatch_and_cycles_and_reports_unknown_kinds() {
        let mut graph = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        // Type mismatch: Audio output -> Text input.
        let mut mismatch = graph.clone();
        mismatch.edges.push(edge("in.mic", "audio", "out.chatbox", "text", true));
        assert!(matches!(mismatch.validate(), Err(GraphValidationError::Invalid(_))));

        // Cycle: tx.mic -> tx.chat -> tx.mic.
        let mut cyclic = graph.clone();
        cyclic.edges.push(edge("tx.mic", "text", "tx.chat", "text", true));
        cyclic.edges.push(edge("tx.chat", "text", "tx.mic", "text", true));
        assert!(matches!(cyclic.validate(), Err(GraphValidationError::Invalid(_))));

        // Unknown node kind must report UnknownKinds so the plan stays read-only.
        graph.nodes.push(GraphNode {
            id: "ext.1".into(),
            kind: "external.demo".into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        });
        assert_eq!(graph.validate(), Err(GraphValidationError::UnknownKinds(vec!["external.demo".into()])));
    }

    #[test]
    fn logical_order_is_independent_of_canvas_coordinates() {
        let mut moved = HashMap::new();
        moved.insert("in.mic".into(), [1800, 900]);
        moved.insert("out.caption".into(), [10, 10]);
        let a = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        let b = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &moved);
        assert_eq!(a.logical_order(), b.logical_order());
        assert_eq!(a.logical_order().first().map(String::as_str), Some("in.mic"));
    }

    #[test]
    fn file_output_edge_stays_enabled_when_chatbox_route_is_off() {
        let mut routes = RouteSwitches::default();
        routes.get_mut("chat_chatbox").unwrap().on = false;
        let graph = FreeGraph::canonical(&routes, "1", [0, files::TXT, 0, 0], &HashMap::new());
        let chatbox_edge = graph
            .edges
            .iter()
            .find(|e| e.from[0] == "tx.chat" && e.to[0] == "out.chatbox")
            .unwrap();
        let file_edge = graph
            .edges
            .iter()
            .find(|e| e.from[0] == "tx.chat" && e.to[0] == "out.file.chat.txt")
            .unwrap();
        assert!(!chatbox_edge.is_enabled());
        assert!(file_edge.is_enabled());
    }

    #[test]
    fn validation_rejects_i32_min_coordinates_without_panicking() {
        let mut graph = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        graph.nodes[0].xy = [i32::MIN, 0];
        assert!(matches!(graph.validate(), Err(GraphValidationError::Invalid(_))));
        graph.nodes[0].xy = [0, i32::MIN];
        assert!(matches!(graph.validate(), Err(GraphValidationError::Invalid(_))));
    }
}
