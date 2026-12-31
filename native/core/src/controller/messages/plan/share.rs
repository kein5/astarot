//! A workflow in a file that another person can open: its nodes with their places, their names and
//! their settings, its connections, and its language presets.
//!
//! - Nothing of this PC crosses the boundary: no device, no reference recording, no program of a
//!   plugin, no path and no id or name of the workflow. [`carried`] lists what a node takes along,
//!   so a setting that it does not name stays here.
//! - Nor does a permission. What waits for consent is off in the file and off after reading it.
//! - The names of the nodes, non-secret plugin parameters, and per-node translation instructions
//!   are the only free text. The dialog shows the export preview before the file is written.
//! - A file is read only if writing what was read gives the same document again. Every field is one
//!   that this module writes, with a value that it would write.
//!
//! Files of [`ROUTES`], from before, hold the switches of the four fixed routes instead of the
//! nodes. They are read, and no longer written.
use super::free_graph::{FreeGraph, GraphEdge, GraphNode, is_known_kind};
use super::runtimes::{OWN_RUNTIME, SettingsEngines, feature_of};
use super::*;
use crate::config::project_file;
use std::{
    collections::BTreeMap,
    io::{self, ErrorKind::InvalidData},
    path::Path,
};

/// The `format` of a file that holds the nodes.
const WORKFLOW: &str = "astarot-workflow-1";
/// The `format` of a file that holds the switches of the fixed routes.
const ROUTES: &str = "astarot-routes-1";
/// The longest id of a node in a file.
const ID_CHARS: usize = 128;

/// The settings of `node` that a file takes along.
fn carried(node: &GraphNode) -> BTreeMap<String, Value> {
    let one_of = |value: &Value, list: &[&str]| value.as_str().is_some_and(|text| list.contains(&text));
    let keeps = |key: &str, value: &Value| match key {
        "enabled" | "translate" | "standalone" | "requiredGuard" | "wordFilterGuard" => value.is_boolean(),
        "name" => value.as_str().is_some_and(|name| GraphNode::takes_name(name)),
        "cardWidth" => value.as_i64().is_some_and(|width| i64::from(node.card_width()) == width),
        "guard" => value == "confirm_and_filter",
        "tab" => one_of(value, &TABS),
        "route" => one_of(value, &Project::ROUTE_IDS),
        "source" => one_of(value, &files::SOURCES),
        "format" => Project::FILE_FORMAT_BITS.iter().any(|(format, ..)| value == format),
        "deviceRole" => one_of(value, &["mic", "speaker", "voice_output"]),
        "pluginRole" => {
            node.kind == "core.plugin"
                && (one_of(value, &["sink", "input", "event_source", "event_sink"])
                    || value.as_str().and_then(crate::plugin::stream::capability).is_some())
        }
        key => node.shares(key),
    };
    node.settings.iter().filter(|(key, value)| keeps(key, value)).map(|(key, value)| (key.clone(), value.clone())).collect()
}

/// `node` as a file holds it. One that follows the settings is written without the engine those
/// have here.
fn shared_node(node: &GraphNode) -> GraphNode {
    let mut node = node.clone();
    if node.follows_settings() {
        node.kind = feature_of(&node.kind).to_owned();
    }
    GraphNode { settings: carried(&node), ..node }
}

/// The text of a file. Indented, unless only the short form fits.
pub(super) fn text(data: &Value) -> io::Result<String> {
    let fits = |text: &String| text.len() as u64 <= project_file::LIMIT;
    let indented = serde_json::to_string_pretty(data)?;
    if fits(&indented) {
        return Ok(indented);
    }
    Some(data.to_string()).filter(fits).ok_or_else(|| io::ErrorKind::FileTooLarge.into())
}

impl Project {
    pub(super) fn portable(&self, engines: &Value) -> bool {
        self.unresolved.is_empty()
            && TABS.contains(&self.tab.as_str())
            && self.valid_files()
            && self.engines.iter().all(|(_, e)| engines.as_array().is_some_and(|list| list.iter().any(|v| v == e)))
            && [self.own.to_stored(), self.targets.to_stored()].iter().all(|tabs| {
                TABS.iter().all(|tab| {
                    tabs[*tab].as_object().is_some_and(|slots| {
                        slots.values().all(|slot| {
                            crate::languages::known_language(
                                slot["language"].as_str().unwrap_or_default(),
                                slot["country"].as_str().unwrap_or_default(),
                            )
                        })
                    })
                })
            })
            && self.graph.nodes.iter().all(|node| {
                is_known_kind(&node.kind)
                    && (1..=OWN_RUNTIME).contains(&node.version)
                    && node.id.chars().count() <= ID_CHARS
                    && !node.id.chars().any(char::is_control)
            })
            && self.graph.validate().is_ok()
    }

    /// Typed portable preset document (`astarot-workflow-1`) for `astarot-cli-2`.
    pub(crate) fn share_document(&self) -> crate::controller::live::protocol::PresetDocument {
        let mut plan = self.clone();
        plan.sync_graph();
        // No permission goes along: what waits for consent is off.
        plan.enforce_consent(true);
        let nodes: Vec<_> = plan.graph.nodes.iter().map(shared_node).collect();
        let routes = plan.routes_dto();
        let own = plan.own_dto();
        let targets = plan.targets_dto();
        let engines = plan.engines_dto();
        crate::controller::live::protocol::PresetDocument {
            format: WORKFLOW.to_owned(),
            nodes,
            edges: plan.graph.edges,
            tab: plan.tab,
            routes,
            own,
            targets,
            engines,
        }
    }

    /// The document of a file of [`WORKFLOW`].
    pub(crate) fn share(&self) -> Value {
        let mut plan = self.clone();
        plan.sync_graph();
        // No permission goes along: what waits for consent is off.
        plan.enforce_consent(true);
        let nodes: Vec<_> = plan.graph.nodes.iter().map(shared_node).collect();
        // The switches of the routes say whether a text without a translation node is translated.
        json!({"format": WORKFLOW, "nodes": nodes, "edges": plan.graph.edges, "tab": plan.tab, "routes": plan.routes.to_stored(),
               "own": plan.own.to_stored(), "targets": plan.targets.to_stored(), "engines": plan.engines.to_stored()})
    }

    fn share_routes(&self) -> Value {
        json!({"format": ROUTES, "tab": self.tab, "routes": self.routes.to_stored(), "own": self.own.to_stored(),
               "targets": self.targets.to_stored(), "engines": self.engines.to_stored(), "files": self.files})
    }
}

impl Core {
    /// The text of the file for `project`. Each recognition and text to speech takes the engine
    /// along that it has here.
    pub fn shared_plan(&self, project: &Project) -> io::Result<String> {
        if !project.unresolved.is_empty() {
            return Err(InvalidData.into());
        }
        let engines = self.config().get("SELECTABLE_TRANSLATION_ENGINE_LIST");
        let mut project = project.clone();
        let settings = SettingsEngines::read(self.config());
        project.graph.follow_settings(&settings);
        project.graph.own_runtimes(&settings);
        let data = project.share();
        // What cannot be read back and saved on import is not written.
        let imported = decode_preset(&data, String::new(), &engines)?;
        check_saved_size(imported, Some(&settings))?;
        text(&data)
    }

    pub fn export_plan(&self, project: &Project, preview: &str, path: &Path) -> io::Result<()> {
        self.export_plan_at(project, preview, path, &files::Destination::prepare(files::export_parent(path))?)
    }

    pub fn export_plan_at(&self, project: &Project, preview: &str, path: &Path, destination: &files::Destination) -> io::Result<()> {
        if self.shared_plan(project)? != preview || path.extension().is_none_or(|s| s != "json") {
            return Err(InvalidData.into());
        }
        match files::export_json(path, destination, preview.as_bytes())? {
            files::PresetLocation::Requested => Ok(()),
            files::PresetLocation::Changed(_) => Err(InvalidData.into()),
        }
    }

    pub fn import_plan(&self, path: &Path, name: String) -> io::Result<Project> {
        let data = project_file::read(path)?;
        self.save_project(decode_preset(&data, name, &self.config().get("SELECTABLE_TRANSLATION_ENGINE_LIST"))?)
    }
}

/// Checks that `imported` fits within [`project_file::LIMIT`] under the worst-case save encoding
/// used on import (`to_python_json` with a max-length UTF-8 name and `u64::MAX` id).
pub(super) fn check_saved_size(mut imported: Project, settings: Option<&SettingsEngines>) -> io::Result<()> {
    imported.id = u64::MAX;
    imported.revision = 1;
    // Worst-case 64-char name (4 bytes/char in UTF-8) so import can always save it.
    imported.name = "\u{1F600}".repeat(64);
    imported.sync_graph();
    if let Some(settings) = settings {
        imported.graph.follow_settings(settings);
        imported.graph.own_runtimes(settings);
    }
    imported.enforce_consent(false);
    if crate::config::to_python_json(&imported.encode()).len() as u64 > project_file::LIMIT {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(())
}

/// Reads the document of a file as a new workflow, with what waits for consent off.
pub(super) fn decode_preset(data: &Value, name: String, engines: &Value) -> io::Result<Project> {
    let mut project = Project {
        id: 0,
        revision: 0,
        name,
        tab: data["tab"].as_str().ok_or(InvalidData)?.into(),
        routes: RouteSwitches::from_stored(&data["routes"]),
        own: YourLanguages::from_stored(&data["own"]),
        targets: TargetLanguages::from_stored(&data["targets"]),
        engines: TabEngines::from_stored(&data["engines"]),
        files: [0; 4],
        graph: FreeGraph::default(),
        unresolved: vec![],
        config_summary: Box::default(),
    };
    let written = match data["format"].as_str() {
        Some(WORKFLOW) => {
            project.graph.nodes = serde_json::from_value::<Vec<GraphNode>>(data["nodes"].clone())?;
            project.graph.edges = serde_json::from_value::<Vec<GraphEdge>>(data["edges"].clone())?;
            // Before anything follows the connections: they may form a circle.
            project.graph.validate().map_err(|_| InvalidData)?;
            project.sync_runtime_from_graph();
            project.share()
        }
        Some(ROUTES) => {
            project.files = serde_json::from_value(data["files"].clone())?;
            // Reconstruct every edge. No user-defined endpoints, loops or extra fields.
            project.graph = FreeGraph::canonical(&project.routes, &project.tab, project.files, &std::collections::HashMap::new());
            project.share_routes()
        }
        _ => return Err(InvalidData.into()),
    };
    if !project.portable(engines) || written != *data {
        return Err(InvalidData.into());
    }
    project.enforce_consent(true);
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Services, test_support::core};
    use std::fs;

    #[cfg(target_os = "linux")]
    #[test]
    fn import_rejects_a_pipe_without_a_writer_and_reads_only_the_checked_file() {
        use project_file::open_plan;
        use std::{io::Read, os::unix::fs::symlink};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("incoming.json");
        let original = dir.path().join("original.json");
        fs::write(&path, b"original").unwrap();
        let mut file = open_plan(&path).unwrap();
        fs::rename(&path, &original).unwrap();

        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: name is a valid, terminated path for the duration of the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(open_plan(&path).unwrap_err().kind(), InvalidData);
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"original");

        fs::remove_file(&path).unwrap();
        symlink(&original, &path).unwrap();
        assert!(open_plan(&path).is_err());
        assert!(open_plan(&original).is_ok());
    }

    #[test]
    fn failed_import_keeps_the_old_plan_and_the_incoming_file_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let old = core.save_project(core.default_project().duplicate("first".into())).unwrap();
        assert!(core.select_project(old.clone(), core.delivery_epoch()));
        let path = dir.path().join("incoming.json");
        let json = core.shared_plan(&old).unwrap();
        fs::write(&path, &json).unwrap();
        // No project number remains. An unrelated damaged file must survive recovery too.
        let damaged = core.project_path(2);
        fs::write(&damaged, b"{").unwrap();
        let mut last = old.clone();
        last.id = u64::MAX;
        let occupied = core.project_path(last.id);
        fs::write(&occupied, last.encode().to_string()).unwrap();
        assert!(core.import_plan(&path, "copy".into()).is_err());
        assert_eq!(core.active_project(), Some(old.clone()));
        assert_eq!(core.broken_plans(), [2]);
        assert_eq!(fs::read_to_string(&path).unwrap(), json);
        fs::remove_file(occupied).unwrap();
        let copy = core.import_plan(&path, "copy".into()).unwrap();
        assert_eq!(copy.id, 3);
        assert_eq!(fs::read_to_string(damaged).unwrap(), "{");
        assert_eq!(core.active_project(), Some(old));
    }

    #[test]
    fn focused_text_input_wiring_survives_sharing_but_the_switch_stays_off() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut project = core.default_project().duplicate("FOCUSED_TEXT Input".into());
        let id = project.graph.add_node(free_graph::FOCUSED_TEXT_INPUT_KIND, [0, 0]).unwrap();
        let tts = project.graph.add_node("core.tts.speechcpp", [240, 0]).unwrap();
        project.graph.connect_ports(&id, "text", &tts, "text").unwrap();
        project.graph.set_node_enabled(&id, true).unwrap();
        let saved = core.save_project(project).unwrap();
        assert!(saved.graph.node_is_enabled_in_graph(&id));
        assert_eq!(saved.graph.speech_input_for_node(&id, &tts), "original");
        let mut imported = read(&core, &core.shared_plan(&saved).unwrap()).unwrap();
        assert!(!imported.graph.node_is_enabled_in_graph(&id));
        assert_eq!(imported.graph.speech_input_for_node(&id, &tts), "off");
        imported.graph.set_node_enabled(&id, true).unwrap();
        assert!(imported.graph.node_is_enabled_in_graph(&id));
        assert_eq!(imported.graph.speech_input_for_node(&id, &tts), "original");
    }

    #[test]
    fn trimasel_input_wiring_survives_sharing_but_the_switch_stays_off() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut project = core.default_project().duplicate("TRIMASEL Input".into());
        let id = project.graph.add_node(free_graph::TRIMASEL_INPUT_KIND, [0, 0]).unwrap();
        let tts = project.graph.add_node("core.tts.speechcpp", [240, 0]).unwrap();
        project.graph.connect_ports(&id, "text", &tts, "text").unwrap();
        project.graph.set_node_enabled(&id, true).unwrap();
        let saved = core.save_project(project).unwrap();
        assert!(saved.graph.has_enabled_trimasel_input());
        assert_eq!(saved.graph.speech_input_for_node(&id, &tts), "original");
        let mut imported = read(&core, &core.shared_plan(&saved).unwrap()).unwrap();
        assert!(!imported.graph.has_enabled_trimasel_input());
        assert_eq!(imported.graph.speech_input_for_node(&id, &tts), "off");
        imported.graph.set_node_enabled(&id, true).unwrap();
        assert!(imported.graph.has_enabled_trimasel_input());
        assert_eq!(imported.graph.speech_input_for_node(&id, &tts), "original");
    }

    #[test]
    fn sharing_keeps_edges_but_neither_the_name_of_the_workflow_nor_a_permission() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut copy = core.default_project().duplicate("test-secret-token".into());
        copy.files = [7, 3, 1, 0];
        copy.routes.get_mut("chat_chatbox").unwrap().on = false;
        let copy = core.save_project(copy).unwrap();
        let path = dir.path().join("copy.json");
        let preview = core.shared_plan(&copy).unwrap();
        assert!(!preview.contains("test-secret-token"));
        core.export_plan(&copy, &preview, &path).unwrap();
        assert!(core.export_plan(&copy, &preview, &path).is_err());
        let imported = core.import_plan(&path, "Imported".into()).unwrap();
        assert_ne!(copy.id, imported.id);
        assert_eq!(core.shared_plan(&imported).unwrap(), preview);
        assert!(core.active_project().is_none());
        assert!(!core.active_features().contains(&true));
        assert!(!core.saving_files());
        let mut bad = copy.clone();
        bad.engines.set("3", "test-secret-token");
        assert!(core.shared_plan(&bad).is_err());
        for bytes in [
            preview.replacen('{', "{\"tab\":\"1\",", 1),
            preview[..preview.len() / 2].to_owned(),
            " ".repeat(65537),
            preview.replace("}", ",\"path\":\"secret\"}"),
            preview.replace(WORKFLOW, "unknown"),
            preview.replace(WORKFLOW, ROUTES),
        ] {
            fs::write(&path, bytes).unwrap();
            assert!(core.import_plan(&path, "Bad".into()).is_err());
        }
        assert_eq!(core.saved_projects(), [copy, imported]);
        fs::write(&path, preview).unwrap();
        assert!(core.import_plan(&path, "Retry".into()).is_ok());
    }

    fn setting(plan: &mut Project, id: &str, key: &str, value: Value) {
        plan.graph.nodes.iter_mut().find(|node| node.id == id).unwrap().settings.insert(key.into(), value);
    }

    /// Reads the text of a file as this PC would.
    fn read(core: &Core, text: &str) -> io::Result<Project> {
        decode_preset(&project_file::parse_json(text.as_bytes())?, "Read".into(), &core.config().get("SELECTABLE_TRANSLATION_ENGINE_LIST"))
    }

    #[test]
    fn a_workflow_comes_back_from_a_file_as_it_was_drawn() {
        use crate::controller::messages::plan::free_graph::WorkflowTemplate;
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plans: Vec<_> = WorkflowTemplate::ALL.into_iter().map(|template| {
            let mut plan = core.default_project().duplicate("Template".into());
            plan.graph = template.build_graph(&plan.tab);
            plan
        }).collect();
        plans.push(core.default_project());

        // One that no switch of the four routes describes.
        let mut drawn = core.default_project().duplicate("Drawn".into());
        let translation = drawn.graph.add_node("core.translate", [-340, 910]).unwrap();
        let speech = drawn.graph.add_node("core.tts.voicevox_core", [120, 640]).unwrap();
        let text_file = drawn.graph.add_node("core.file.txt", [980, 1200]).unwrap();
        drawn.graph.connect_ports("in.chat", "text", &translation, "text").unwrap();
        drawn.graph.connect_ports(&translation, "text", &speech, "text").unwrap();
        drawn.graph.connect_ports(&translation, "text", &text_file, "text").unwrap();
        drawn.graph.remove_node("in.ocr").unwrap();
        drawn.graph.rename_node("asr.mic", "聞き取り").unwrap();
        drawn.graph.set_node_enabled("rvc.self", false).unwrap();
        assert!(drawn.graph.set_node_xy("out.caption", [2000, -75]));
        for (id, key, value) in [
            ("asr.mic", "cardWidth", json!(420)),
            (translation.as_str(), "languagePreset", json!("2")),
            (translation.as_str(), "translationInstructions", json!("Keep VRChat terms in English")),
            ("rvc.self", "pitch", json!(-5)),
            ("rvc.self", "indexRate", json!(0.25)),
            (speech.as_str(), "engineVoice", json!({"engine": "voicevox_core", "id": "3", "speaker": "ずんだもん", "style": "ノーマル"})),
        ] {
            setting(&mut drawn, id, key, value);
        }
        drawn.sync_runtime_from_graph();
        assert!(!drawn.graph.matches_canonical_structure());
        plans.push(drawn);

        let path = dir.path().join("workflow.json");
        for plan in plans {
            let source = core.save_project(Project { id: 0, revision: 0, name: "Source".into(), ..plan }).unwrap();
            let text = core.shared_plan(&source).unwrap();
            let _ = fs::remove_file(&path);
            core.export_plan(&source, &text, &path).unwrap();
            let read = core.import_plan(&path, "Read".into()).unwrap();
            let mut expected = source.duplicate("Read".into());
            expected.graph.template_origin = None;
            (expected.id, expected.revision) = (read.id, read.revision);
            assert_eq!(read, expected);
            assert_eq!(core.saved_projects().into_iter().find(|p| p.id == read.id), Some(read.clone()));
            assert_eq!(core.shared_plan(&read).unwrap(), text, "and can be passed on");
        }
    }

    #[test]
    fn nothing_of_this_pc_and_no_permission_goes_into_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("kept-here-workflow".into());
        let plugin = plan.graph.add_node("core.plugin", [0, 900]).unwrap();
        let talk = plan.graph.add_node("core.talk_ai", [300, 900]).unwrap();
        for id in ["out.chatbox", talk.as_str()] {
            plan.graph.nodes.iter_mut().find(|node| node.id == id).unwrap().confirm_consent();
            plan.graph.set_node_enabled(id, true).unwrap();
        }
        let device = json!({"auto": false, "id": "kept-here-id", "name": "kept-here-name", "host": "kept-here-host"});
        for (id, key, value) in [
            ("in.mic", "device", device.clone()),
            ("in.speaker", "device", device.clone()),
            ("out.audio", "device", device),
            ("tts.self", "voice", json!("kept-here-voice")),
            (plugin.as_str(), "pluginId", json!("kept-here-plugin")),
            (plugin.as_str(), "command", json!("kept-here-command")),
            ("asr.mic", "later", json!("kept-here-later")),
            ("asr.mic", "name", json!(format!("kept-here-{}", "n".repeat(64)))),
            // Of another kind of node.
            ("asr.mic", "pitch", json!(3)),
        ] {
            setting(&mut plan, id, key, value);
        }
        plan.graph.requires.plugins.push(serde_json::from_value(
            json!({"id": "kept-here-plugin", "version": "1", "sha256": "kept-here-sum", "protocolMajor": 1})).unwrap());
        plan.graph.template_origin = Some(free_graph::TemplateOrigin { id: "kept-here-template".into(), version: 1 });
        plan.sync_runtime_from_graph();
        assert!(plan.graph.node_is_enabled_in_graph("out.chatbox"));
        let text = core.shared_plan(&plan).unwrap();
        for absent in ["kept-here", "consent", "device\"", "voice\"", "pluginId", "command", "later", "pitch", "requires", "template"] {
            assert!(!text.contains(absent), "{absent}: {text}");
        }
        let read = read(&core, &text).unwrap();
        for id in ["out.chatbox", talk.as_str(), plugin.as_str()] {
            let node = read.graph.nodes.iter().find(|node| node.id == id).unwrap();
            assert!(node.explicit_enabled() == Some(false) && !node.consent_confirmed(), "{id}");
        }
        assert_eq!(read.graph.nodes.len(), plan.graph.nodes.len());
        assert_eq!(read.graph.edges, plan.graph.edges);
    }

    #[test]
    fn a_file_with_anything_that_would_not_be_written_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let good: Value = serde_json::from_str(&core.shared_plan(&core.default_project()).unwrap()).unwrap();
        let place = |id: &str| good["nodes"].as_array().unwrap().iter().position(|node| node["id"] == id).unwrap();
        let (chatbox, recognition, conversion) = (place("out.chatbox"), place("asr.mic"), place("rvc.self"));
        assert!(read(&core, &good.to_string()).is_ok());
        type Change = Box<dyn Fn(&mut Value)>;
        let set = |index: usize, key: &'static str, value: Value| -> Change { Box::new(move |file| file["nodes"][index]["settings"][key] = value.clone()) };
        let changes: Vec<(&str, Change)> = vec![
            ("the consent of another person", set(chatbox, "consentConfirmed", json!(true))),
            ("VRChat turned on", set(chatbox, "enabled", json!(true))),
            ("no guard", Box::new(move |file| drop(file["nodes"][chatbox]["settings"].as_object_mut().unwrap().remove("guard")))),
            ("a guard to bypass", set(chatbox, "bypassGuard", json!(true))),
            ("a device", set(place("in.mic"), "device", json!({"auto": true}))),
            ("a recording", set(place("tts.self"), "voice", json!("me.wav"))),
            ("a model to download", set(recognition, "autoDownloadModel", json!(true))),
            ("a name of two lines", set(recognition, "name", json!("a\nb"))),
            ("a pitch out of range", set(conversion, "pitch", json!(90))),
            ("a width out of range", set(recognition, "cardWidth", json!(90_000))),
            ("a text for a switch", set(recognition, "enabled", json!("true"))),
            ("an unknown kind", Box::new(move |file| file["nodes"][recognition]["kind"] = json!("later.kind"))),
            ("a later version", Box::new(move |file| file["nodes"][recognition]["version"] = json!(9))),
            ("a place far away", Box::new(move |file| file["nodes"][recognition]["xy"] = json!([90_000, 0]))),
            ("another field of a node", Box::new(move |file| file["nodes"][recognition]["path"] = json!("/home"))),
            ("a long id", Box::new(move |file| file["nodes"][conversion]["id"] = json!("x".repeat(ID_CHARS + 1)))),
            ("two nodes of one id", Box::new(move |file| file["nodes"][recognition]["id"] = json!("in.mic"))),
            ("a connection to nowhere", Box::new(|file| file["edges"][0]["to"][0] = json!("nowhere"))),
            ("what others say to VRChat", Box::new(|file| file["edges"].as_array_mut().unwrap().push(json!({"from": ["in.ocr", "text"], "to": ["out.chatbox", "text"]})))),
            ("a circle", Box::new(|file| file["edges"].as_array_mut().unwrap().push(json!({"from": ["tx.send", "text"], "to": ["tx.send", "text"]})))),
            ("a route that the nodes do not make", Box::new(|file| file["routes"]["chat_chatbox"]["on"] = json!(true))),
            ("another field", Box::new(|file| file["requires"] = json!({}))),
            ("a program", Box::new(|file| file["plugins"] = json!(["run"]))),
        ];
        for (what, change) in changes {
            let mut file = good.clone();
            change(&mut file);
            assert_ne!(file, good, "{what}");
            assert!(read(&core, &file.to_string()).is_err(), "{what}");
        }
    }

    #[test]
    fn a_large_workflow_near_the_limit_can_be_imported_and_one_over_the_limit_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project();
        let mut last_ok = plan.clone();
        while core.shared_plan(&plan).is_ok() {
            last_ok = plan.clone();
            for _ in 0..5 {
                plan.graph.add_node("core.translate", [0, 0]).unwrap();
            }
        }
        assert_eq!(core.shared_plan(&plan).unwrap_err().kind(), io::ErrorKind::FileTooLarge);
        let text = core.shared_plan(&last_ok).unwrap();
        assert!(text.len() as u64 <= project_file::LIMIT);
        let path = dir.path().join("near-limit.json");
        fs::write(&path, &text).unwrap();
        let saved = core.import_plan(&path, "あ".repeat(64)).unwrap();
        assert_eq!(saved.graph.nodes.len(), last_ok.graph.nodes.len());
    }

    #[test]
    fn an_unresolved_workflow_is_not_exported() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project();
        plan.unresolved.push("modified connection".into());
        assert_eq!(core.shared_plan(&plan).unwrap_err().kind(), InvalidData);
    }

    /// As version 0.9 wrote it.
    const OF_BEFORE: &str = include_str!("share_routes_1.json");

    #[test]
    fn a_file_of_the_fixed_routes_is_still_read() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let path = dir.path().join("before.json");
        fs::write(&path, OF_BEFORE).unwrap();
        let read = core.import_plan(&path, "Before".into()).unwrap();
        // The standard graph with the outputs the file names, each node at its own place.
        let ids: Vec<_> = read.graph.nodes.iter().map(|node| node.id.as_str()).collect();
        assert_eq!(ids[..13], core.default_project().graph.nodes.iter().map(|node| node.id.clone()).collect::<Vec<_>>());
        assert_eq!(ids[13..], ["out.file.mic.txt", "out.file.mic.srt", "out.file.mic.wav", "out.file.speaker.txt"]);
        assert!(read.graph.nodes.iter().all(|node| node.xy == free_graph::default_xy(&node.id)));
        assert_eq!(read.files, [files::TXT | files::SRT | files::WAV, 0, files::TXT, 0]);
        // The file has both routes to VRChat on. Consent is asked for here, whether or not it is saved.
        for plan in [&read, &self::read(&core, OF_BEFORE).unwrap()] {
            assert!(!plan.routes.get("mic_chatbox").on && !plan.routes.get("chat_chatbox").on);
        }
        assert!(read.routes.get("speaker_caption").on && !read.routes.get("ocr_caption").on);
        assert!(!read.routes.get("speaker_caption").translate);
        // It is passed on with its nodes.
        assert!(core.shared_plan(&read).unwrap().contains(WORKFLOW));
    }

    #[test]
    fn workflow_sharing_preserves_aivisspeech_ten_digit_style_id_and_rejects_out_of_range() {
        use super::node_values::NodeValue;
        use astarot_tts::settings::EngineVoice;

        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project();
        let node = plan.graph.nodes.iter_mut().find(|node| node.id == "tts.self").unwrap();
        (node.kind, node.version) = ("core.tts.aivis".into(), OWN_RUNTIME);
        let kohaku = EngineVoice { id: "1878365376".into(), speaker: "コハク".into(), style: "ノーマル".into() };
        assert!(node.set_own(&NodeValue::EngineVoice(kohaku.clone())));
        assert!(!node.set_own(&NodeValue::EngineVoice(EngineVoice { id: "2147483648".into(), speaker: "範囲外".into(), style: "ノーマル".into() })));

        let preview = core.shared_plan(&plan).unwrap();
        let path = dir.path().join("aivis-kohaku.json");
        core.export_plan(&plan, &preview, &path).unwrap();
        let imported = core.import_plan(&path, "Aivis".into()).unwrap();
        let imported_node = imported.graph.nodes.iter().find(|node| node.id == "tts.self").unwrap();
        assert_eq!(imported_node.own_engine_voice(), Some(("aivis", kohaku)));

        // An out-of-range style_id in a shared file is rejected on import.
        let mut bad: Value = serde_json::from_str(&preview).unwrap();
        let idx = bad["nodes"].as_array().unwrap().iter().position(|n| n["id"] == "tts.self").unwrap();
        bad["nodes"][idx]["settings"]["engineVoice"]["id"] = json!("2147483648");
        assert!(read(&core, &bad.to_string()).is_err());
    }

    #[test]
    fn workflow_sharing_carries_non_secret_plugin_params_and_excludes_binding_and_invalid_shapes() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let entry = core.install_plugin(&crate::plugin::Candidate::example(), None).unwrap().entry;
        let mut plan = core.default_project().duplicate("ShareParams".into());
        let plugin = plan.graph.add_node("core.plugin", [100, 900]).unwrap();
        entry.bind(&mut plan, &plugin).unwrap();
        plan.set_plugin_param(&plugin, &entry, "prefix", json!("[TEAM] ")).unwrap();
        plan.set_plugin_param(&plugin, &entry, "repeat", json!(2)).unwrap();
        plan.set_plugin_param(&plugin, &entry, "uppercase", json!(true)).unwrap();
        plan.set_plugin_param(&plugin, &entry, "position", json!("end")).unwrap();
        // Add a float value directly to cover all five non-secret parameter representations.
        plan.graph
            .nodes
            .iter_mut()
            .find(|n| n.id == plugin)
            .unwrap()
            .settings
            .get_mut("pluginParams")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("weight".into(), json!(0.75));
        plan.sync_runtime_from_graph();

        let preview = core.shared_plan(&plan).unwrap();
        assert!(preview.contains("pluginParams"));
        assert!(preview.contains("[TEAM] "));
        for absent in ["pluginId", "pluginNodeId", "command", "requires", "org.astarot.prefix"] {
            assert!(!preview.contains(absent), "{absent} must not be exported: {preview}");
        }

        let path = dir.path().join("plugin-params.json");
        core.export_plan(&plan, &preview, &path).unwrap();
        let mut imported = core.import_plan(&path, "Imported".into()).unwrap();
        let imported_node = imported.graph.nodes.iter().find(|n| n.id == plugin).unwrap();
        assert_eq!(imported_node.explicit_enabled(), Some(false));
        assert_eq!(imported_node.settings["pluginParams"]["prefix"], json!("[TEAM] "));
        assert_eq!(imported_node.settings["pluginParams"]["repeat"], json!(2));
        assert_eq!(imported_node.settings["pluginParams"]["uppercase"], json!(true));
        assert_eq!(imported_node.settings["pluginParams"]["position"], json!("end"));
        assert_eq!(imported_node.settings["pluginParams"]["weight"], json!(0.75));

        // Binding the plugin on the importing PC keeps declared params and drops undeclared ones.
        entry.bind(&mut imported, &plugin).unwrap();
        let bound_node = imported.graph.nodes.iter().find(|n| n.id == plugin).unwrap();
        assert_eq!(bound_node.settings["pluginParams"]["prefix"], json!("[TEAM] "));
        assert_eq!(bound_node.settings["pluginParams"]["repeat"], json!(2));
        assert!(bound_node.settings["pluginParams"].get("weight").is_none());

        // Invalid pluginParams shapes are rejected on import.
        let good: Value = serde_json::from_str(&preview).unwrap();
        let p_idx = good["nodes"].as_array().unwrap().iter().position(|n| n["id"] == plugin).unwrap();
        let asr_idx = good["nodes"].as_array().unwrap().iter().position(|n| n["id"] == "asr.mic").unwrap();
        for bad_params in [
            json!({}),
            json!({"nested": {"secret": "x"}}),
            json!({"arr": [1, 2]}),
            json!({"nil": null}),
            json!({"ctrl": "line1\nline2"}),
            json!({"long": "a".repeat(513)}),
            json!({"-bad-key": "x"}),
        ] {
            let mut bad = good.clone();
            bad["nodes"][p_idx]["settings"]["pluginParams"] = bad_params.clone();
            assert!(read(&core, &bad.to_string()).is_err(), "should reject {bad_params}");
        }
        // pluginParams on a non-plugin node is rejected.
        let mut wrong_kind = good;
        wrong_kind["nodes"][asr_idx]["settings"]["pluginParams"] = json!({"prefix": "x"});
        assert!(read(&core, &wrong_kind.to_string()).is_err());
    }

    #[test]
    fn workflow_sharing_carries_translation_instructions_and_rejects_invalid_values() {
        use super::node_values::{NodeValue, TextSource};

        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("ShareInstructions".into());
        let send = plan.graph.nodes.iter_mut().find(|n| n.id == "tx.send").unwrap();
        assert!(send.set_own(&NodeValue::TranslationInstructions("Keep VRChat terms in English".into())));
        plan.sync_runtime_from_graph();

        let preview = core.shared_plan(&plan).unwrap();
        assert!(preview.contains("translationInstructions"));
        assert!(preview.contains("Keep VRChat terms in English"));

        let path = dir.path().join("translation-instructions.json");
        core.export_plan(&plan, &preview, &path).unwrap();
        let imported = core.import_plan(&path, "Imported".into()).unwrap();
        assert_eq!(imported.translation_instructions_of(TextSource::Mic), Some("Keep VRChat terms in English"));
        assert_eq!(imported.translation_instructions_of(TextSource::Chat), Some("Keep VRChat terms in English"));
        assert_eq!(imported.translation_instructions_of(TextSource::Speaker), None);
        assert_eq!(core.shared_plan(&imported).unwrap(), preview);

        // Invalid translationInstructions values are rejected on import.
        let good: Value = serde_json::from_str(&preview).unwrap();
        let tx_idx = good["nodes"].as_array().unwrap().iter().position(|n| n["id"] == "tx.send").unwrap();
        let asr_idx = good["nodes"].as_array().unwrap().iter().position(|n| n["id"] == "asr.mic").unwrap();
        let over_limit = "a".repeat(crate::config::schema::LLM_INSTRUCTIONS_MAX_CHARS + 1);
        for bad_val in [
            json!(""),
            json!("   "),
            json!(123),
            json!(true),
            json!(null),
            json!({"text": "nested"}),
            json!(["list"]),
            json!("line1\nline2"),
            json!("line1\rline2"),
            json!("null\0byte"),
            json!(over_limit),
        ] {
            let mut bad = good.clone();
            bad["nodes"][tx_idx]["settings"]["translationInstructions"] = bad_val.clone();
            assert!(read(&core, &bad.to_string()).is_err(), "should reject {bad_val}");
        }

        // translationInstructions on a non-translation node is rejected.
        let mut wrong_kind = good;
        wrong_kind["nodes"][asr_idx]["settings"]["translationInstructions"] = json!("Valid text on wrong node");
        assert!(read(&core, &wrong_kind.to_string()).is_err());
    }
}
