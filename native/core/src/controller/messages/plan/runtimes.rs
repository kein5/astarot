//! The kinds of speech recognition and of text to speech. There is one kind for each runtime, so
//! the name of a node says what runs it (decided on 2026-12-24).
//!
//! - [`RUNTIMES`] is the one table of these kinds. Each names the engine it runs with, by the id
//!   the settings know it by.
//! - A node of [`OWN_RUNTIME`] runs with the engine of its kind, whatever the settings say.
//! - Until then the engine was one common setting, whatever the node was called. A node written
//!   before has an older version and still follows the settings. [`Project::follow_settings`] gives
//!   it the kind of the engine it runs with, in memory alone: its file changes only when the user
//!   saves the workflow, which gives every node its runtime ([`FreeGraph::own_runtimes`]). A
//!   recognition saved before the user has chosen an engine waits for that choice.
//! - The built-in workflow always follows the settings.

use super::Project;
use super::free_graph::{FreeGraph, GraphNode};
use crate::config::{Config, Platform, keys};

/// Speech recognition, before it was split by runtime.
pub const RECOGNITION: &str = "core.asr";
/// Text to speech, before it was split by runtime.
pub const SPEECH: &str = "core.tts";
/// Text to speech under the names of what it could run with, which chose nothing: the engine was a
/// common setting for them too.
const IRODORI: &str = "core.tts.irodori";
const VOICEVOX: &str = "core.tts.voicevox";

/// The [`GraphNode::version`] from which a node runs with the engine of its kind.
pub const OWN_RUNTIME: u32 = 2;

/// A kind of node for one runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Runtime {
    pub kind: &'static str,
    /// [`RECOGNITION`] or [`SPEECH`].
    pub feature: &'static str,
    /// The engine's id in `SELECTED_TRANSCRIPTION_ENGINE`, or in the speech settings'
    /// `japanese_engine`.
    pub engine: &'static str,
}

impl Runtime {
    /// Whether the app runs it, and so uses this PC's memory for it. The others are services, or
    /// programs that the user starts.
    pub fn in_app(&self) -> bool {
        [
            crate::languages::LOCAL_SPEECH_ENGINE,
            astarot_tts::settings::SPEECHCPP,
            astarot_tts::settings::IRODORI_CPU,
            astarot_tts::settings::VOICEVOX_CORE,
        ]
        .contains(&self.engine)
    }
}

const fn recognition(kind: &'static str, engine: &'static str) -> Runtime {
    Runtime { kind, feature: RECOGNITION, engine }
}

const fn speech(kind: &'static str, engine: &'static str) -> Runtime {
    Runtime { kind, feature: SPEECH, engine }
}

/// Every runtime, in the order the settings list the engines. The first of a feature is the one the
/// app brings and recommends.
pub const RUNTIMES: [Runtime; 12] = [
    recognition("core.asr.speechcpp", crate::languages::LOCAL_SPEECH_ENGINE),
    recognition("core.asr.groq", "Groq_Whisper"),
    recognition("core.asr.openai", "OpenAI_Whisper"),
    recognition("core.asr.deepgram", "Deepgram"),
    recognition("core.asr.custom", "Custom_Whisper"),
    speech("core.tts.speechcpp", astarot_tts::settings::SPEECHCPP),
    speech("core.tts.irodori_cpu", astarot_tts::settings::IRODORI_CPU),
    speech("core.tts.voicevox_core", astarot_tts::settings::VOICEVOX_CORE),
    speech("core.tts.voicevox_app", "voicevox"),
    speech("core.tts.coeiroink", "coeiroink"),
    speech("core.tts.aivis", "aivis"),
    speech("core.tts.sharevox", "sharevox"),
];

/// The runtime `kind` is of.
pub fn runtime_of(kind: &str) -> Option<&'static Runtime> {
    RUNTIMES.iter().find(|runtime| runtime.kind == kind)
}

/// The kind for `engine` of `feature`.
pub fn kind_of(feature: &str, engine: &str) -> Option<&'static str> {
    RUNTIMES.iter().find(|runtime| runtime.feature == feature && runtime.engine == engine).map(|runtime| runtime.kind)
}

/// `kind` without its runtime: [`RECOGNITION`] or [`SPEECH`] for their kinds, and any other kind as
/// it is.
pub fn feature_of(kind: &str) -> &str {
    match kind {
        SPEECH | IRODORI | VOICEVOX => SPEECH,
        _ => runtime_of(kind).map_or(kind, |runtime| runtime.feature),
    }
}

pub fn is_recognition(kind: &str) -> bool {
    feature_of(kind) == RECOGNITION
}

pub fn is_speech(kind: &str) -> bool {
    feature_of(kind) == SPEECH
}

/// The kinds a file can hold for a feature: those of its runtimes, and those of before.
pub const RECOGNITION_KINDS: &[&str] = &[RECOGNITION, "core.asr.speechcpp", "core.asr.groq", "core.asr.openai", "core.asr.deepgram", "core.asr.custom"];
pub const SPEECH_KINDS: &[&str] = &[
    SPEECH, IRODORI, VOICEVOX, "core.tts.speechcpp", "core.tts.irodori_cpu", "core.tts.voicevox_core", "core.tts.voicevox_app", "core.tts.coeiroink",
    "core.tts.aivis", "core.tts.sharevox",
];

/// The engines the settings use, which a node written before the split runs with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsEngines {
    /// `None` where speech.cpp recognizes without being named: until an engine is chosen, and
    /// always on Linux.
    pub recognition: Option<String>,
    /// Whether the user has chosen an engine for recognition.
    pub recognition_chosen: bool,
    pub speech: String,
}

impl SettingsEngines {
    pub fn read(config: &Config) -> Self {
        let chosen = config.read(keys::SELECTED_TRANSCRIPTION_ENGINE).filter(|engine| !engine.trim().is_empty());
        Self {
            recognition_chosen: chosen.is_some(),
            // The services' engines run on Windows alone. On Linux speech.cpp recognizes, whatever
            // a file from there chose.
            recognition: chosen.filter(|_| config.environment().platform == Platform::Windows),
            speech: config.read(keys::VOICE_SETTINGS).japanese_engine,
        }
    }

    /// The kind of a node of `feature` that follows the settings. Before an engine is chosen it is
    /// the recommended one. An engine this version does not know leaves the kind without one.
    fn kind(&self, feature: &'static str) -> &'static str {
        let engine = match feature {
            RECOGNITION => self.recognition.as_deref().unwrap_or(crate::languages::LOCAL_SPEECH_ENGINE),
            _ => &self.speech,
        };
        kind_of(feature, engine).unwrap_or(feature)
    }
}

impl GraphNode {
    /// Whether it runs with the engine the settings choose: a recognition or a text to speech that
    /// was written before each runtime had its kind.
    pub fn follows_settings(&self) -> bool {
        match feature_of(&self.kind) {
            RECOGNITION | SPEECH => self.version < OWN_RUNTIME || runtime_of(&self.kind).is_none(),
            _ => false,
        }
    }

    /// The engine it runs with whatever the settings say.
    pub fn own_engine(&self) -> Option<&'static str> {
        runtime_of(&self.kind).filter(|_| !self.follows_settings()).map(|runtime| runtime.engine)
    }

    /// The version a new node of `kind` is written with.
    pub(super) fn version_for(kind: &str) -> u32 {
        if runtime_of(kind).is_some() { OWN_RUNTIME } else { 1 }
    }
}

/// Two nodes that follow the settings are the same whatever engine those had when each was read.
impl PartialEq for GraphNode {
    fn eq(&self, other: &Self) -> bool {
        let same_kind = self.kind == other.kind
            || self.follows_settings() && other.follows_settings() && feature_of(&self.kind) == feature_of(&other.kind);
        same_kind && self.id == other.id && self.version == other.version && self.xy == other.xy && self.settings == other.settings
    }
}

impl Eq for GraphNode {}

impl FreeGraph {
    /// Names the nodes that follow the settings by the engine they run with.
    pub fn follow_settings(&mut self, engines: &SettingsEngines) {
        for node in self.nodes.iter_mut().filter(|node| node.follows_settings()) {
            let feature = if is_recognition(&node.kind) { RECOGNITION } else { SPEECH };
            engines.kind(feature).clone_into(&mut node.kind);
        }
    }

    /// Gives every recognition and text to speech the runtime its kind names, as the workflow is
    /// saved. A recognition that follows the settings has none to be given until they name one:
    /// a workflow saved in the middle of the setup runs with the engine chosen after that.
    pub(super) fn own_runtimes(&mut self, engines: &SettingsEngines) {
        for node in &mut self.nodes {
            if runtime_of(&node.kind).is_some_and(|runtime| runtime.feature == SPEECH || engines.recognition_chosen) {
                node.version = OWN_RUNTIME;
            }
        }
    }

    /// The same nodes without their runtimes, as the built-in structure knows them.
    pub(super) fn without_runtimes(nodes: &mut [GraphNode]) {
        for node in nodes {
            let feature = feature_of(&node.kind);
            if matches!(feature, RECOGNITION | SPEECH) {
                node.kind = feature.to_owned();
                node.version = 1;
            }
        }
    }

    /// Takes the runtimes of the nodes of `from` with the same ids, after a rebuild.
    pub(super) fn keep_runtimes(&mut self, from: &[GraphNode]) {
        for node in &mut self.nodes {
            if let Some(before) = from.iter().find(|before| before.id == node.id && feature_of(&before.kind) == feature_of(&node.kind)) {
                node.kind.clone_from(&before.kind);
                node.version = before.version;
            }
        }
    }
}

impl Project {
    /// Names the nodes that follow the settings by the engines those choose now.
    pub fn follow_settings(&mut self, config: &Config) {
        self.graph.follow_settings(&SettingsEngines::read(config));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::messages::plan::free_graph::{ADDABLE_NODE_KINDS, KNOWN_NODE_KINDS, WorkflowTemplate, ports_for_kind};
    use crate::controller::test_support::core_for;
    use serde_json::json;

    fn node(kind: &str, version: u32) -> GraphNode {
        GraphNode { id: "n".into(), kind: kind.into(), version, xy: [0, 0], settings: Default::default() }
    }

    #[test]
    fn every_engine_of_the_settings_has_one_kind_with_the_ports_of_its_feature() {
        let engines: Vec<_> = RUNTIMES.iter().filter(|runtime| runtime.feature == SPEECH).map(|runtime| runtime.engine).collect();
        assert_eq!(engines.len(), astarot_tts::settings::ENGINES.len());
        assert!(astarot_tts::settings::ENGINES.iter().all(|engine| engines.contains(engine)));
        for engine in crate::languages::transcription_engines() {
            assert!(kind_of(RECOGNITION, &engine).is_some(), "{engine}");
        }
        for runtime in RUNTIMES {
            assert_eq!(ports_for_kind(runtime.kind), ports_for_kind(runtime.feature));
            assert!(KNOWN_NODE_KINDS.contains(&runtime.kind) && ADDABLE_NODE_KINDS.contains(&runtime.kind), "{}", runtime.kind);
            let kinds = if runtime.feature == RECOGNITION { RECOGNITION_KINDS } else { SPEECH_KINDS };
            assert!(kinds.contains(&runtime.kind));
        }
        for kind in [RECOGNITION, SPEECH, IRODORI, VOICEVOX] {
            assert!(KNOWN_NODE_KINDS.contains(&kind) && !ADDABLE_NODE_KINDS.contains(&kind), "{kind}: read, never offered");
        }
    }

    #[test]
    fn a_node_of_before_takes_the_name_of_the_engine_it_runs_with() {
        let engines = |recognition: Option<&str>, speech: &str| SettingsEngines { recognition: recognition.map(str::to_owned), recognition_chosen: recognition.is_some(), speech: speech.into() };
        // Whatever it was called, the settings chose what ran it.
        for (written, recognition, speech, shown) in [
            ("core.asr", Some("Deepgram"), "speechcpp", "core.asr.deepgram"),
            ("core.asr", None, "speechcpp", "core.asr.speechcpp"),
            ("core.asr", Some("Later"), "speechcpp", "core.asr"),
            ("core.tts", None, "voicevox_core", "core.tts.voicevox_core"),
            ("core.tts.irodori", None, "voicevox", "core.tts.voicevox_app"),
            ("core.tts.voicevox", None, "speechcpp", "core.tts.speechcpp"),
        ] {
            let mut graph = FreeGraph { nodes: vec![node(written, 1)], ..FreeGraph::default() };
            graph.follow_settings(&engines(recognition, speech));
            assert_eq!(graph.nodes[0].kind, shown, "{written}");
            assert!(graph.nodes[0].follows_settings() && graph.nodes[0].own_engine().is_none());
            assert_eq!(graph.nodes[0], node(written, 1), "the same node under another name");
        }
        // A node with a runtime of its own keeps it.
        let mut graph = FreeGraph { nodes: vec![node("core.tts.voicevox_app", OWN_RUNTIME), node("core.mic", 1)], ..FreeGraph::default() };
        let before = graph.clone();
        graph.follow_settings(&engines(None, "speechcpp"));
        assert_eq!(graph, before);
        assert_eq!(graph.nodes[0].own_engine(), Some("voicevox"));
        assert_ne!(graph.nodes[0], node("core.tts.voicevox_app", 1));
    }

    #[test]
    fn a_file_of_before_is_left_alone_until_the_workflow_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let core = core_for(dir.path(), Platform::Windows);
        let config = core.config();
        let mut plan = core.default_project();
        assert!(plan.graph.nodes.iter().any(|node| node.kind == "core.asr.speechcpp" && node.follows_settings()));
        plan.name = "Before".into();
        let saved = core.save_project(plan).unwrap();
        // As a version without the split wrote it.
        let path = config.path().with_file_name(format!("{}.astarot-graph.json", saved.id));
        let mut data: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for node in data["nodes"].as_array_mut().unwrap() {
            let feature = feature_of(node["kind"].as_str().unwrap()).to_owned();
            node["kind"] = json!(feature);
            node["version"] = json!(1);
        }
        let written = crate::config::to_python_json(&data);
        std::fs::write(&path, &written).unwrap();

        let engine_of = |id: &str| core.saved_projects()[0].graph.nodes.iter().find(|node| node.id == id).unwrap().clone();
        assert_eq!(engine_of("asr.mic").kind, "core.asr.speechcpp");
        let read = core.saved_projects().remove(0);
        assert!(read.unresolved.is_empty());
        config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("Groq_Whisper".into())).unwrap();
        config.write_json(keys::VOICE_SETTINGS, json!({ "japanese_engine": "voicevox" })).unwrap();
        assert_eq!((engine_of("asr.mic").kind.as_str(), engine_of("tts.self").kind.as_str()), ("core.asr.groq", "core.tts.voicevox_app"));
        assert!(core.can_select_project(&read), "the engine of the settings is not an edit");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), written, "reading writes nothing");

        // Saving gives the nodes the runtimes they have at that moment.
        let saved = core.save_project(read).unwrap();
        assert!(saved.graph.nodes.iter().all(|node| !node.follows_settings()));
        config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("Deepgram".into())).unwrap();
        assert_eq!(engine_of("asr.speaker").own_engine(), Some("Groq_Whisper"));
        assert_eq!(core.saved_projects(), [saved]);
        assert_eq!(core.default_project().graph.nodes.iter().find(|node| node.id == "asr.mic").unwrap().kind, "core.asr.deepgram");
    }

    #[test]
    fn a_recognition_saved_before_an_engine_is_chosen_runs_with_the_one_chosen_later() {
        let dir = tempfile::tempdir().unwrap();
        let core = core_for(dir.path(), Platform::Windows);
        let mut plan = core.default_project();
        let added = plan.graph.add_node("core.asr.deepgram", [0, 0]).unwrap();
        plan.name = "During the setup".into();
        let saved = core.save_project(plan).unwrap();
        let node = |id: &str| core.saved_projects()[0].graph.nodes.iter().find(|node| node.id == id).unwrap().clone();
        assert_eq!(saved, core.saved_projects()[0]);
        assert_eq!((node("asr.mic").kind.as_str(), node("asr.mic").own_engine()), ("core.asr.speechcpp", None));
        assert_eq!(node("tts.self").own_engine(), Some("speechcpp"), "speech always has an engine");
        assert_eq!(node(&added).own_engine(), Some("Deepgram"), "a node added by its runtime has it already");

        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("OpenAI_Whisper".into())).unwrap();
        assert_eq!((node("asr.mic").kind.as_str(), node("asr.mic").own_engine()), ("core.asr.openai", None));
        assert_eq!(node(&added).own_engine(), Some("Deepgram"));
    }

    #[test]
    fn a_new_node_and_a_named_template_have_a_runtime_from_the_start() {
        let mut graph = WorkflowTemplate::CaptionAndSpeech.build_graph("1");
        let at = |graph: &FreeGraph, id: &str| graph.nodes.iter().find(|node| node.id == id).unwrap().own_engine();
        assert_eq!(at(&graph, "tpl.voicevox"), Some("voicevox_core"));
        assert_eq!(at(&graph, "tpl.asr"), None, "the engine of the settings, until it is saved");
        let added = graph.add_node("core.asr.groq", [0, 0]).unwrap();
        let copy = graph.duplicate_node(&added, [10, 10]).unwrap();
        assert_eq!((at(&graph, &added), at(&graph, &copy)), (Some("Groq_Whisper"), Some("Groq_Whisper")));
    }
}
