use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_astarot-cli"));
    cmd.env("ASTAROT_CONFIG_DIR", dir.join("unused"))
        .arg("--config-dir")
        .arg(dir);
    cmd
}

fn run(dir: &Path, args: &[&str], code: i32) -> Value {
    let out = command(dir).arg("--json").args(args).output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?} {out:?}");
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["ok"], code == 0);
    assert_eq!(result["schema"], "astarot-cli-2");
    assert!(!dir.join("unused").exists());
    if code == 0 {
        assert!(result["warnings"].is_array(), "cli-2 requires warnings array: {result}");
        result["data"].clone()
    } else {
        result["error"].clone()
    }
}

fn run_stdin(dir: &Path, args: &[&str], stdin_bytes: &[u8], code: i32) -> Value {
    let mut child = command(dir)
        .arg("--json")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin_bytes).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?} {out:?}");
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["ok"], code == 0);
    assert_eq!(result["schema"], "astarot-cli-2");
    if code == 0 {
        assert!(result["warnings"].is_array(), "cli-2 requires warnings array: {result}");
        result["data"].clone()
    } else {
        result["error"].clone()
    }
}

fn added_node_id(write: &Value) -> String {
    assert_eq!(write["action"], "mutated");
    assert_eq!(write["dryRun"], false);
    write["outcomes"][0]["nodeId"].as_str().unwrap().to_owned()
}

fn connect_outcome(write: &Value) -> &str {
    assert_eq!(write["action"], "mutated");
    write["outcomes"][0]["outcome"].as_str().unwrap()
}

fn validate(dir: &Path, bytes: &[u8], code: i32) {
    let mut child = command(dir)
        .args(["graph", "validate", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
}

#[test]
fn round_trip_preserves_schema3_graph_edits_and_portable_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let config = br#"{"SELECTED_TAB_NO":"3","AUTH_KEYS":{"key":"never-copy"}}"#;
    fs::write(d.join("config.json"), config).unwrap();
    let p = run(d, &["plan", "save", "default", "--name", "会話"], 0);
    assert_eq!(p["action"], "saved");
    assert_eq!(p["dryRun"], false);
    let doc = &p["document"];
    assert_eq!(doc["tab"], "3");
    assert!(!p.to_string().contains("never-copy"));
    assert_eq!(doc["schema"], 3);
    assert!(doc["nodes"].as_array().is_some_and(|n| !n.is_empty()));
    assert!(doc["edges"].as_array().is_some_and(|e| !e.is_empty()));

    run(
        d,
        &[
            "graph",
            "set",
            "会話",
            "translate.tab=2",
            "translate.tab2.engine=DeepL",
        ],
        0,
    );

    // Add a Schema 3 file node, wire it, and verify generated nodeId & connect outcome in `outcomes`.
    let added = run(
        d,
        &[
            "graph",
            "add",
            "1",
            "core.file.srt",
            "--xy",
            "820,260",
            "--name",
            "Chat Subtitles",
        ],
        0,
    );
    let srt_id = added_node_id(&added);
    let connected = run(
        d,
        &["graph", "connect", "1", "in.chat:text", &format!("{srt_id}:text")],
        0,
    );
    assert_eq!(connect_outcome(&connected), "added");
    assert_eq!(connected["document"]["engines"]["2"], "DeepL_API");
    assert_eq!(connected["document"]["schema"], 3);

    // Schema 3 graph json (plain and --with-ports) validates directly via stdin.
    let graph = command(d).args(["graph", "json", "1"]).output().unwrap().stdout;
    validate(d, &graph, 0);
    let graph_ports = command(d)
        .args(["graph", "json", "1", "--with-ports"])
        .output()
        .unwrap()
        .stdout;
    let ports_val: Value = serde_json::from_slice(&graph_ports).unwrap();
    assert!(ports_val["nodes"][0]["ports"]["outputs"].is_array());
    validate(d, &graph_ports, 0);

    // Tampered edge fails Schema 3 validation.
    let mut bad: Value = serde_json::from_slice(&graph).unwrap();
    bad["edges"][0]["to"] = json!(["in.mic", "text"]);
    validate(d, bad.to_string().as_bytes(), 3);

    // Export and import preset.
    let preset = d.join("preset.json");
    let path = preset.to_str().unwrap();
    let shared = run(d, &["plan", "save", "1", "--preset", path], 0);
    assert_eq!(shared["format"], "astarot-workflow-1");
    assert!(shared.get("name").is_none());
    run(d, &["plan", "save", "1", "--preset", path], 4);
    run(d, &["plan", "validate", path], 0);
    let copy = run(d, &["plan", "apply", "--preset", path, "--name", "copy"], 0);
    assert_eq!(copy["action"], "imported");
    assert_eq!(copy["document"]["projectId"], 2);
    assert!(
        copy["document"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["id"] == srt_id && n["settings"]["name"] == "Chat Subtitles")
    );
    run(d, &["graph", "rm", "2", &srt_id], 0);
    assert_eq!(fs::read(d.join("config.json")).unwrap(), config);
    assert!(!d.join("secrets.json").exists());
}

#[test]
fn multi_input_single_edge_removal_preserves_siblings_coords_and_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "Multi"], 0);

    // Move and configure a translation node, then wire two sources into a multi-input caption port.
    let gl = run(
        d,
        &["graph", "add", "1", "core.glossary", "--xy", "610,220", "--name", "Terms"],
        0,
    );
    let gl_id = added_node_id(&gl);
    run(d, &["graph", "node", "set", "1", "tx.send", "languagePreset=2"], 0);
    run(d, &["graph", "node", "mv", "1", "tx.send", "715", "-40"], 0);
    let c1 = run(d, &["graph", "connect", "1", "asr.mic:text", &format!("{gl_id}:text")], 0);
    assert_eq!(connect_outcome(&c1), "added");
    let c2 = run(d, &["graph", "connect", "1", &format!("{gl_id}:text"), "out.caption:text"], 0);
    assert_eq!(connect_outcome(&c2), "added");

    // Caption's `text` port now has both the existing edge(s) and our new glossary edge.
    let before = run(d, &["graph", "json", "1"], 0);
    let before_edges = before["edges"].as_array().unwrap().len();
    assert!(before_edges >= 2);

    // Disconnect only the glossary -> caption edge; sibling edges, coordinates, and settings stay intact.
    run(
        d,
        &[
            "graph",
            "disconnect",
            "1",
            &format!("{gl_id}:text"),
            "out.caption:text",
        ],
        0,
    );
    let after = run(d, &["graph", "json", "1"], 0);
    assert_eq!(after["edges"].as_array().unwrap().len(), before_edges - 1);
    let tx = after["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "tx.send")
        .unwrap();
    assert_eq!(tx["xy"], json!([715, -40]));
    assert_eq!(tx["settings"]["languagePreset"], "2");
    assert!(
        after["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["from"] == json!(["asr.mic", "text"]) && e["to"] == json!([gl_id, "text"]))
    );
}

#[test]
fn rate_limit_and_debounce_nodes_can_be_added_configured_and_exported() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "FlowControl"], 0);

    let rl = run(
        d,
        &["graph", "add", "1", "core.rate_limit", "--xy", "420,120"],
        0,
    );
    let rl_id = added_node_id(&rl);
    run(d, &["graph", "node", "set", "1", &rl_id, "intervalMs=2500"], 0);
    run(d, &["graph", "node", "set", "1", &rl_id, "overflow=queue"], 0);

    let db = run(
        d,
        &["graph", "add", "1", "core.debounce", "--xy", "640,120"],
        0,
    );
    let db_id = added_node_id(&db);
    run(d, &["graph", "node", "set", "1", &db_id, "windowMs=3000"], 0);
    run(d, &["graph", "node", "set", "1", &db_id, "mode=any"], 0);

    run(d, &["graph", "connect", "1", "in.chat:text", &format!("{rl_id}:text")], 0);
    run(d, &["graph", "connect", "1", &format!("{rl_id}:text"), &format!("{db_id}:text")], 0);

    let doc = run(d, &["graph", "json", "1"], 0);
    let rl_node = doc["nodes"].as_array().unwrap().iter().find(|n| n["id"] == rl_id).unwrap();
    assert_eq!(rl_node["settings"]["intervalMs"], 2500);
    assert_eq!(rl_node["settings"]["overflow"], "queue");
    let db_node = doc["nodes"].as_array().unwrap().iter().find(|n| n["id"] == db_id).unwrap();
    assert_eq!(db_node["settings"]["windowMs"], 3000);
    assert_eq!(db_node["settings"]["mode"], "any");

    let preset = d.join("flow-control.json");
    let path = preset.to_str().unwrap();
    run(d, &["plan", "save", "1", "--preset", path], 0);
    run(d, &["plan", "validate", path], 0);
    let imported = run(d, &["plan", "apply", "--preset", path, "--name", "FlowCopy"], 0);
    let imported_rl = imported["document"]["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == "core.rate_limit").unwrap();
    assert_eq!(imported_rl["settings"]["intervalMs"], 2500);
    assert_eq!(imported_rl["settings"]["overflow"], "queue");
    let imported_db = imported["document"]["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == "core.debounce").unwrap();
    assert_eq!(imported_db["settings"]["windowMs"], 3000);
    assert_eq!(imported_db["settings"]["mode"], "any");
}

#[test]
fn text_shaping_and_phrase_source_nodes_roundtrip_via_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "TextShaping"], 0);

    let rep = run(d, &["graph", "add", "1", "core.text_replace", "--xy", "300,120"], 0);
    let rep_id = added_node_id(&rep);
    run(d, &["graph", "node", "set", "1", &rep_id, "find=VRChat"], 0);
    run(d, &["graph", "node", "set", "1", &rep_id, "replace=VRC"], 0);
    run(d, &["graph", "node", "set", "1", &rep_id, "maxChars=120"], 0);

    let tpl = run(d, &["graph", "add", "1", "core.text_template", "--xy", "500,120"], 0);
    let tpl_id = added_node_id(&tpl);
    run(d, &["graph", "node", "set", "1", &tpl_id, "template=[{time}] {text}"], 0);

    let sp = run(d, &["graph", "add", "1", "core.text_split", "--xy", "700,120"], 0);
    let sp_id = added_node_id(&sp);
    run(d, &["graph", "node", "set", "1", &sp_id, "maxChars=144"], 0);
    run(d, &["graph", "node", "set", "1", &sp_id, "intervalMs=250"], 0);

    let ph = run(d, &["graph", "add", "1", "core.phrase_source", "--xy", "100,240"], 0);
    let ph_id = added_node_id(&ph);
    run(d, &["graph", "node", "set", "1", &ph_id, "phrase=BRB"], 0);

    let preset = d.join("text-shaping.json");
    let path = preset.to_str().unwrap();
    run(d, &["plan", "save", "1", "--preset", path], 0);
    run(d, &["plan", "validate", path], 0);
    let imported = run(d, &["plan", "apply", "--preset", path, "--name", "Copy"], 0);
    let nodes = imported["document"]["nodes"].as_array().unwrap();
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.text_replace").unwrap()["settings"]["maxChars"], 120);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.text_template").unwrap()["settings"]["template"], "[{time}] {text}");
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.text_split").unwrap()["settings"]["intervalMs"], 250);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.phrase_source").unwrap()["settings"]["phrase"], "BRB");
}

#[test]
fn flow_control_nodes_configure_and_roundtrip_via_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "FlowControls"], 0);

    let sl = run(d, &["graph", "add", "1", "core.sleep", "--xy", "300,120"], 0);
    run(d, &["graph", "node", "set", "1", &added_node_id(&sl), "delayMs=1200"], 0);
    let cnt = run(d, &["graph", "add", "1", "core.counter", "--xy", "450,120"], 0);
    run(d, &["graph", "node", "set", "1", &added_node_id(&cnt), "every=3"], 0);
    let gt = run(d, &["graph", "add", "1", "core.toggle_gate", "--xy", "600,120"], 0);
    run(d, &["graph", "node", "set", "1", &added_node_id(&gt), "open=false"], 0);
    let sw = run(d, &["graph", "add", "1", "core.switch", "--xy", "750,120"], 0);
    let sw_id = added_node_id(&sw);
    run(d, &["graph", "node", "set", "1", &sw_id, "matchBy=language"], 0);
    run(d, &["graph", "node", "set", "1", &sw_id, "pattern=Japanese"], 0);
    let _ld = run(d, &["graph", "add", "1", "core.language_detect", "--xy", "900,120"], 0);
    let rn = run(d, &["graph", "add", "1", "core.random_choice", "--xy", "1050,120"], 0);
    run(d, &["graph", "node", "set", "1", &added_node_id(&rn), "candidates=a|b|c"], 0);

    let preset = d.join("flow-controls.json");
    let path = preset.to_str().unwrap();
    run(d, &["plan", "save", "1", "--preset", path], 0);
    run(d, &["plan", "validate", path], 0);
    let imported = run(d, &["plan", "apply", "--preset", path, "--name", "Copy"], 0);
    let nodes = imported["document"]["nodes"].as_array().unwrap();
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.sleep").unwrap()["settings"]["delayMs"], 1200);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.counter").unwrap()["settings"]["every"], 3);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.toggle_gate").unwrap()["settings"]["open"], false);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.switch").unwrap()["settings"]["matchBy"], "language");
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.random_choice").unwrap()["settings"]["candidates"], "a|b|c");
}

#[test]
fn triggers_audio_utilities_and_screen_region_roundtrip_via_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "TriggersAudioRegion"], 0);

    let hk = run(d, &["graph", "add", "1", "core.trigger.hotkey", "--xy", "100,400"], 0);
    run(d, &["graph", "node", "set", "1", &added_node_id(&hk), "hotkey=Ctrl+Shift+F9"], 0);
    let iv = run(d, &["graph", "add", "1", "core.trigger.interval", "--xy", "250,400"], 0);
    run(d, &["graph", "node", "set", "1", &added_node_id(&iv), "intervalMs=5000"], 0);
    let al = run(d, &["graph", "add", "1", "core.trigger.audio_level", "--xy", "400,400"], 0);
    let al_id = added_node_id(&al);
    run(d, &["graph", "node", "set", "1", &al_id, "thresholdDb=-18"], 0);
    run(d, &["graph", "node", "set", "1", &al_id, "cooldownMs=1500"], 0);
    let cd = run(d, &["graph", "add", "1", "core.caption_delay", "--xy", "550,400"], 0);
    run(d, &["graph", "node", "set", "1", &added_node_id(&cd), "delayMs=750"], 0);
    let ag = run(d, &["graph", "add", "1", "core.audio_gain", "--xy", "700,400"], 0);
    run(d, &["graph", "node", "set", "1", &added_node_id(&ag), "gainDb=-6"], 0);
    let ad = run(d, &["graph", "add", "1", "core.audio_delay", "--xy", "850,400"], 0);
    run(d, &["graph", "node", "set", "1", &added_node_id(&ad), "delayMs=250"], 0);
    let _am = run(d, &["graph", "add", "1", "core.audio_mixer", "--xy", "1000,400"], 0);
    let sr = run(d, &["graph", "add", "1", "core.screen_region", "--xy", "1150,400"], 0);
    let sr_id = added_node_id(&sr);
    run(d, &["graph", "node", "set", "1", &sr_id, "regionX=100"], 0);
    run(d, &["graph", "node", "set", "1", &sr_id, "regionY=150"], 0);
    run(d, &["graph", "node", "set", "1", &sr_id, "regionW=500"], 0);
    run(d, &["graph", "node", "set", "1", &sr_id, "regionH=400"], 0);

    let preset = d.join("pr4-nodes.json");
    let path = preset.to_str().unwrap();
    run(d, &["plan", "save", "1", "--preset", path], 0);
    run(d, &["plan", "validate", path], 0);
    let imported = run(d, &["plan", "apply", "--preset", path, "--name", "Copy"], 0);
    let nodes = imported["document"]["nodes"].as_array().unwrap();
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.trigger.hotkey").unwrap()["settings"]["hotkey"], "Ctrl+Shift+F9");
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.trigger.interval").unwrap()["settings"]["intervalMs"], 5000);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.trigger.audio_level").unwrap()["settings"]["thresholdDb"], -18);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.caption_delay").unwrap()["settings"]["delayMs"], 750);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.audio_gain").unwrap()["settings"]["gainDb"], -6);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.audio_delay").unwrap()["settings"]["delayMs"], 250);
    assert_eq!(nodes.iter().find(|n| n["kind"] == "core.screen_region").unwrap()["settings"]["regionW"], 500);
}

#[test]
fn legacy_four_translation_schema3_workflow_is_preserved_across_cli_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let seed = run(d, &["plan", "save", "default", "--name", "Seed"], 0);
    let path = d.join("1.astarot-graph.json");
    let mut doc = seed["document"].clone();
    assert_eq!(doc["schema"], 3);
    // Build a minimal valid legacy 4-translation Schema 3 file on disk.
    let tx_ids = [
        ("tx.mic", "mic_chatbox"),
        ("tx.chat", "chat_chatbox"),
        ("tx.speaker", "speaker_caption"),
        ("tx.ocr", "ocr_caption"),
    ];
    let mut nodes: Vec<Value> = doc["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| !matches!(n["id"].as_str(), Some("tx.send" | "tx.receive")))
        .cloned()
        .collect();
    for (i, (id, route)) in tx_ids.iter().enumerate() {
        nodes.push(json!({
            "id": id,
            "kind": "core.translate",
            "version": 1,
            "xy": [640, 40 + (i as i32) * 120],
            "settings": {"route": route, "tab": "1", "translate": true, "languagePreset": "2"}
        }));
    }
    doc["nodes"] = json!(nodes);
    doc["edges"] = json!([
        {"from": ["in.mic", "audio"], "to": ["asr.mic", "audio"], "enabled": false},
        {"from": ["asr.mic", "text"], "to": ["tx.mic", "text"], "enabled": false},
        {"from": ["tx.mic", "text"], "to": ["out.chatbox", "text"], "enabled": false},
        {"from": ["in.chat", "text"], "to": ["tx.chat", "text"], "enabled": false},
        {"from": ["tx.chat", "text"], "to": ["out.chatbox", "text"], "enabled": false},
        {"from": ["tx.mic", "text"], "to": ["tts.self", "text"], "enabled": false},
        {"from": ["tx.chat", "text"], "to": ["tts.self", "text"], "enabled": false},
        {"from": ["tts.self", "audio"], "to": ["rvc.self", "audio"]},
        {"from": ["rvc.self", "audio"], "to": ["out.audio", "audio"]},
        {"from": ["in.speaker", "audio"], "to": ["asr.speaker", "audio"]},
        {"from": ["asr.speaker", "text"], "to": ["tx.speaker", "text"]},
        {"from": ["tx.speaker", "text"], "to": ["out.caption", "text"]},
        {"from": ["in.ocr", "text"], "to": ["tx.ocr", "text"]},
        {"from": ["tx.ocr", "text"], "to": ["out.caption", "translated"]}
    ]);
    fs::write(&path, serde_json::to_string_pretty(&doc).unwrap()).unwrap();

    // Editing a node coordinate or setting keeps all 4 legacy translation nodes without rewriting to tx.send/tx.receive.
    run(d, &["graph", "node", "mv", "1", "tx.mic", "700", "55"], 0);
    let migrated: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(migrated["schema"], 4);
    assert!(migrated.get("routes").is_none() && migrated.get("files").is_none());
    let updated = run(d, &["graph", "json", "1"], 0);
    let node_ids: Vec<&str> = updated["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["id"].as_str())
        .collect();
    for (id, _) in tx_ids {
        assert!(node_ids.contains(&id), "missing legacy node {id}");
    }
    assert!(!node_ids.contains(&"tx.send"));
    assert!(!node_ids.contains(&"tx.receive"));
}

#[test]
fn consent_cannot_be_forged_and_batch_failure_preserves_original_file() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "Safe"], 0);
    let path = d.join("1.astarot-graph.json");
    let before = fs::read(&path).unwrap();

    // Enabling unconfirmed chatbox or setting consent/guard flags must fail with exit 3.
    let err = run(d, &["graph", "node", "enable", "1", "out.chatbox"], 3);
    assert_eq!(err["code"], "ConsentRequired");
    let err = run(
        d,
        &["graph", "node", "set", "1", "out.chatbox", "consentConfirmed=true"],
        3,
    );
    assert_eq!(err["code"], "ConsentRequired");
    let err = run(
        d,
        &["graph", "node", "set", "1", "out.chatbox", "bypassGuard=true"],
        3,
    );
    assert_eq!(err["code"], "PolicyDenied");

    // Batch with a valid add + connect followed by a forbidden consent enable must roll back completely.
    let batch = json!([
        {"op": "addNode", "kind": "core.plugin", "xy": [300, 300]},
        {"op": "connect", "from": "asr.mic:text", "to": "$new0:text"},
        {"op": "setNodeEnabled", "id": "$new0", "enabled": true}
    ]);
    let err = run_stdin(d, &["graph", "batch", "1", "-"], batch.to_string().as_bytes(), 3);
    assert_eq!(err["code"], "ConsentRequired");
    assert_eq!(fs::read(&path).unwrap(), before);

    // Valid batch adds a plugin disabled, renames it, duplicates a node, and commits in one revision.
    let ok_batch = json!([
        {"op": "addNode", "kind": "core.plugin", "xy": [300, 300], "name": "My Plugin"},
        {"op": "duplicateNode", "id": "$new0", "offset": [20, 20]}
    ]);
    let saved = run_stdin(d, &["graph", "batch", "1", "-"], ok_batch.to_string().as_bytes(), 0);
    assert_eq!(saved["action"], "mutated");
    assert_eq!(saved["document"]["revision"], 2);
    let plugins: Vec<&Value> = saved["document"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == "core.plugin")
        .collect();
    assert_eq!(plugins.len(), 2);
    assert!(plugins.iter().all(|n| n["settings"]["enabled"] == false));
}

#[test]
fn legacy_projection_json_and_invalid_splice_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "Splice"], 0);

    // Legacy projection JSON on stdin is rejected with ValidationFailed (3).
    let legacy = json!({
        "schema": 1,
        "projectId": 1,
        "revision": 1,
        "name": "Legacy",
        "nodes": [{"id": "tx.translate", "tab": "1"}],
        "edges": [{"from": "in.mic:text", "to": "out.chatbox:text", "translate": true}]
    });
    let err = run_stdin(
        d,
        &["graph", "validate", "-"],
        legacy.to_string().as_bytes(),
        3,
    );
    assert_eq!(err["code"], "ValidationFailed");

    // Splicing an intermediate node feeding a public sink (tx.send -> out.chatbox) is refused.
    let err = run(d, &["graph", "rm", "1", "tx.send", "--splice"], 3);
    assert_eq!(err["code"], "GraphEditError");
}

#[test]
fn rejected_edits_and_previews_do_not_write() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "draft", "--dry-run"], 0);
    run(d, &["graph", "set", "default", "plan.name=x"], 3);
    assert_eq!(fs::read_dir(d).unwrap().count(), 0);
    run(d, &["plan", "save", "default", "--name", "draft"], 0);
    let path = d.join("1.astarot-graph.json");
    let original = fs::read(&path).unwrap();
    let preview = run(d, &["graph", "set", "1", "plan.name=next", "--dry-run"], 0);
    assert_eq!(preview["action"], "mutated");
    assert_eq!(preview["dryRun"], true);
    assert_eq!(preview["document"]["revision"], 2);
    let stored: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(stored["schema"], 4);
    assert!(stored["defaults"].is_object());
    let shown = run(d, &["plan", "show", "1"], 0);
    assert_eq!(shown["schema"], 3);
    assert_eq!(shown["document"], preview["before"]);
    assert!(stored.get("routes").is_none() && stored.get("files").is_none());
    assert_eq!(preview["before"]["revision"], 1);
    for snapshot in [&preview["before"], &preview["document"]] {
        assert_eq!(snapshot["tab"], stored["defaults"]["tab"]);
        assert!(snapshot["routes"].is_object() && snapshot["files"].is_array());
        assert!(snapshot.get("defaults").is_none());
    }
    run(d, &["graph", "add", "1", "unknown.kind"], 3);
    run(
        d,
        &["graph", "set", "1", "plan.name=next", "translate.tab1.engine=unknown"],
        3,
    );
    run(d, &["graph", "set", "1", "translate.tab1.own.1.language=unknown"], 3);
    run(d, &["graph", "set", "1", "plan.name=next", "--expected-rev", "2"], 4);
    run(d, &["plan", "apply", "1"], 5);
    run(d, &["plan", "apply", "--preset", "missing.json"], 6);
    run(d, &["plan", "save", "1"], 2);
    assert_eq!(fs::read(&path).unwrap(), original);
    run(d, &["graph", "set", "1", "plan.name=next", "--expected-rev", "1"], 0);
    run(d, &["graph", "set", "1", "plan.name=stale", "--expected-rev", "1"], 4);
    assert_eq!(run(d, &["plan", "show", "1"], 0)["name"], "next");
}

#[test]
fn broken_and_future_files_are_read_only() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let path = d.join("1.astarot-graph.json");
    for bytes in [b"{".to_vec(), vec![b' '; 65537], br#"{"schema":1,"schema":2}"#.to_vec()] {
        fs::write(&path, &bytes).unwrap();
        run(d, &["plan", "validate", path.to_str().unwrap()], 3);
        run(d, &["plan", "apply", "--preset", path.to_str().unwrap()], 3);
        assert_eq!(run(d, &["plan", "list"], 0)[1]["broken"], true);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let future =
        br#"{"schema":3,"projectId":1,"revision":4,"name":"future","nodes":[{"kind":"external","secret":"never-print"}]}"#;
    fs::write(&path, future).unwrap();
    assert_eq!(run(d, &["plan", "show", "1"], 0)["unresolved"], true);
    run(d, &["graph", "json", "1"], 3);
    run(d, &["graph", "validate", "1"], 3);
    run(d, &["graph", "set", "1", "plan.name=new"], 3);
    assert_eq!(fs::read(path).unwrap(), future);
}

#[cfg(unix)]
#[test]
fn only_confirms_a_running_instance_while_the_lock_is_held() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let lock = fs::File::create(d.join(".io.github.kein5.astarot.instance.lock")).unwrap();
    lock.lock().unwrap();
    let save = || {
        command(d)
            .args(["plan", "save", "default", "--name", "copy"])
            .output()
            .unwrap()
    };
    assert!(String::from_utf8(save().stderr).unwrap().contains("reapply"));
    drop(lock);
    assert!(String::from_utf8(save().stderr).unwrap().contains("If ASTAROT"));
}

#[test]
fn rejects_duplicate_and_extra_fields_even_on_otherwise_valid_documents() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "one"], 0);
    let saved = d.join("1.astarot-graph.json");
    let raw = fs::read_to_string(&saved).unwrap();
    run(d, &["plan", "validate", saved.to_str().unwrap()], 0);
    fs::write(&saved, raw.replacen('{', r#"{"revision":1,"#, 1)).unwrap();
    run(d, &["plan", "validate", "1"], 3);
    let path = d.join("preset.json");
    let preset = path.to_str().unwrap();
    let mut portable = run(d, &["plan", "save", "default", "--preset", preset], 0);
    portable["api_key"] = json!("never-echo");
    fs::write(&path, portable.to_string()).unwrap();
    let error = run(d, &["plan", "apply", "--preset", preset], 3);
    assert!(!error.to_string().contains("never-echo"));
    for name in ["config.json", "secrets.json", "2.astarot-graph.json"] {
        let target = d.join(name);
        run(d, &["plan", "save", "default", "--preset", target.to_str().unwrap()], 3);
        assert!(!target.exists());
    }
}

#[test]
fn concurrent_writers_cannot_both_commit_the_same_revision() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "one"], 0);
    let start = |edit: &str| {
        command(d)
            .args(["--json", "graph", "set", "1", edit, "--expected-rev", "1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = start("plan.name=first");
    let second = start("plan.name=second");
    let mut writers = [
        ("first", first.wait_with_output().unwrap()),
        ("second", second.wait_with_output().unwrap()),
    ];
    writers.sort_by_key(|(_, out)| out.status.code());
    let [(winner, success), (_, rejected)] = writers;
    assert!(success.status.success(), "{success:?}");
    let response: Value = serde_json::from_slice(&rejected.stdout).unwrap();
    assert!(
        matches!(
            (rejected.status.code(), response["error"]["code"].as_str()),
            (Some(4), Some("RevisionConflict")) | (Some(6), Some("LockTimeout"))
        ),
        "{rejected:?}"
    );
    let plan = run(d, &["plan", "show", "1"], 0);
    assert_eq!(plan["revision"], 2);
    assert_eq!(plan["name"], winner);
    let stale = run(d, &["graph", "set", "1", "plan.name=retry", "--expected-rev", "1"], 4);
    assert_eq!(stale["code"], "RevisionConflict");
}

#[test]
fn conflicting_selectors_require_an_explicit_id_or_name() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "2"], 0);
    run(d, &["plan", "save", "default", "--name", "Other"], 0);
    run(d, &["plan", "save", "default", "--name", "default"], 0);
    for selector in ["2", "default"] {
        let e = run(d, &["graph", "set", selector, "plan.name=wrong"], 3);
        assert_eq!(e["code"], "ValidationFailed");
    }
    for id in ["id:1", "id:2", "id:3"] {
        assert_eq!(run(d, &["plan", "show", id], 0)["revision"], 1);
    }
    assert_eq!(run(d, &["plan", "show", "id:0"], 0)["projectId"], 0);
    for (selector, id) in [("name:default", 3), ("id:2", 2), ("name:2", 1)] {
        assert_eq!(
            run(d, &["graph", "set", selector, "translate.tab=2"], 0)["document"]["projectId"],
            id
        );
    }
}

#[test]
fn validate_prefers_a_saved_name_and_allows_an_explicit_file() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "demo.json"], 0);
    let validate_plan = |s: &str| {
        command(d)
            .current_dir(d)
            .args(["plan", "validate", s])
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(validate_plan("demo.json"), Some(0));
    fs::write(d.join("demo.json"), b"{").unwrap();
    assert_eq!(validate_plan("demo.json"), Some(0));
    assert_eq!(validate_plan("file:demo.json"), Some(3));
    assert_eq!(validate_plan("./demo.json"), Some(3));
    assert_eq!(validate_plan("1.astarot-graph.json"), Some(0));
}

#[test]
fn broken_default_does_not_hide_a_saved_plan_or_block_an_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "copy"], 0);
    fs::write(d.join("config.json"), b"{").unwrap();
    let saved = run(d, &["plan", "show", "1"], 0);
    assert_eq!(saved["name"], "copy");
    assert_eq!(saved.get("providerMatches"), Some(&Value::Null));
    run(d, &["plan", "show", "default"], 3);
    run(d, &["graph", "set", "1", "plan.name=edited"], 0);
}

#[test]
fn option_values_do_not_trigger_help_and_an_engine_mismatch_warns() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    assert_eq!(
        run(d, &["plan", "save", "default", "--name", "-h"], 0)["document"]["name"],
        "-h"
    );
    let help = command(d).arg("-h").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8(help.stdout).unwrap().contains("translation engine"));
    let out = command(d)
        .args(["graph", "set", "name:-h", "translate.tab1.engine=DeepL"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8(out.stderr).unwrap().contains("translation engine"));
    assert_eq!(run(d, &["plan", "show", "1"], 0)["providerMatches"], false);
}

#[test]
fn a_case_alias_cannot_block_all_future_saves() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let alias = d.join("1.ASTAROT-GRAPH.JSON");
    fs::write(&alias, b"keep").unwrap();
    let expected = if d.join("1.astarot-graph.json").exists() { 2 } else { 1 };
    assert_eq!(
        run(d, &["plan", "save", "default", "--name", "new"], 0)["document"]["projectId"],
        expected
    );
    assert_eq!(fs::read(alias).unwrap(), b"keep");
}

#[test]
fn a_number_can_select_a_name_only_when_the_id_path_is_absent() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "one"], 0);
    run(d, &["plan", "save", "default", "--name", "1"], 0);
    let path = d.join("1.astarot-graph.json");
    let alias = d.join("1.ASTAROT-GRAPH.JSON");
    fs::rename(&path, &alias).unwrap();
    if path.exists() {
        run(d, &["graph", "set", "1", "plan.name=wrong"], 3);
        assert_eq!(run(d, &["plan", "show", "id:1"], 0)["name"], "one");
        assert_eq!(run(d, &["plan", "show", "name:1"], 0)["revision"], 1);
    } else {
        assert_eq!(run(d, &["plan", "show", "1"], 0)["projectId"], 2);
    }
}

#[test]
fn default_tab_falls_back_without_discarding_other_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let path = d.join("config.json");
    for (tab, expected) in [(json!(2), "1"), (json!("99"), "1"), (json!("2"), "2")] {
        let config = json!({"SELECTED_TAB_NO":tab,"ROUTE_SWITCHES":{"mic_chatbox":{"on":false}}}).to_string();
        fs::write(&path, &config).unwrap();
        for args in [
            &["plan", "show", "default"][..],
            &["plan", "save", "default", "--name", "copy"],
        ] {
            let result = run(d, args, 0);
            let doc = &result["document"];
            assert_eq!(doc["tab"], expected);
            assert_eq!(doc["routes"]["mic_chatbox"]["on"], false);
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), config);
    }
    fs::write(path, b"{").unwrap();
    run(d, &["plan", "save", "default", "--name", "broken"], 3);
}

#[test]
fn broken_high_ids_do_not_block_copies_or_imports() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let preset = d.join("share.json");
    let path = preset.to_str().unwrap();
    run(d, &["plan", "save", "default", "--preset", path], 0);
    for id in [1, 3, u64::MAX] {
        fs::write(d.join(format!("{id}.astarot-graph.json")), b"{").unwrap();
    }
    assert_eq!(
        run(d, &["plan", "save", "default", "--name", "copy"], 0)["document"]["projectId"],
        2
    );
    assert_eq!(
        run(d, &["plan", "apply", "--preset", path], 0)["document"]["projectId"],
        4
    );
    let plans = run(d, &["plan", "list"], 0);
    for id in [1, 3, u64::MAX] {
        assert!(plans.as_array().unwrap().iter().any(|p| p["id"] == id && p["broken"] == true));
        assert_eq!(fs::read(d.join(format!("{id}.astarot-graph.json"))).unwrap(), b"{");
    }
}

#[test]
fn case_aliases_participate_in_name_resolution_only_if_openable() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    for _ in 0..2 {
        run(d, &["plan", "save", "default", "--name", "Demo"], 0);
    }
    let canonical = d.join("1.astarot-graph.json");
    fs::rename(&canonical, d.join("1.ASTAROT-GRAPH.JSON")).unwrap();
    let edit = ["graph", "set", "name:Demo", "plan.name=changed"];
    if canonical.exists() {
        run(d, &edit, 3);
        assert_eq!(run(d, &["plan", "show", "id:1"], 0)["revision"], 1);
        assert_eq!(run(d, &["plan", "show", "id:2"], 0)["revision"], 1);
    } else {
        assert_eq!(run(d, &edit, 0)["document"]["projectId"], 2);
    }
}

#[test]
fn a_held_lock_is_distinct_from_a_stale_revision_and_other_io_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "one"], 0);
    let path = d.join("config.json.lock");
    let lock = fs::File::options().read(true).write(true).open(&path).unwrap();
    lock.lock().unwrap();
    let edit = ["graph", "set", "1", "plan.name=two", "--expected-rev", "1"];
    assert_eq!(run(d, &edit, 6)["code"], "LockTimeout");
    drop(lock);
    assert_eq!(run(d, &edit, 0)["document"]["revision"], 2);
    assert_eq!(run(d, &edit, 4)["code"], "RevisionConflict");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(run(d, &["graph", "set", "1", "plan.name=three"], 6)["code"], "Io");
}

#[test]
fn unknown_engine_only_resets_its_own_tab() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let config = br#"{"SELECTED_TRANSLATION_ENGINES":{"1":"gone","2":"DeepL_API","3":false}}"#;
    fs::write(d.join("config.json"), config).unwrap();
    for args in [&["plan", "show", "default"][..], &["plan", "save", "default", "--name", "copy"]] {
        let plan = run(d, args, 0);
        let doc = &plan["document"];
        assert_eq!(doc["engines"]["1"], "CTranslate2");
        assert_eq!(doc["engines"]["2"], "DeepL_API");
        assert_eq!(doc["engines"]["3"], "CTranslate2");
    }
    assert_eq!(fs::read(d.join("config.json")).unwrap(), config);
}

#[test]
fn saves_without_an_instance_lock_give_conditional_advice() {
    let tmp = tempfile::tempdir().unwrap();
    let save = |extra: &[&str]| {
        command(tmp.path())
            .args(["--json", "plan", "save", "default", "--name", "copy"])
            .args(extra)
            .output()
            .unwrap()
    };
    assert!(save(&["--dry-run"]).stderr.is_empty());
    let out = save(&[]);
    assert!(serde_json::from_slice::<Value>(&out.stdout).unwrap()["ok"] == true);
    let advice = String::from_utf8(out.stderr).unwrap();
    assert!(advice.contains("If ASTAROT") && advice.contains("reapply"), "{advice}");
}

#[test]
fn repeated_modes_are_usage_errors() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(
        run(tmp.path(), &["--mode", "file", "--mode", "file", "plan", "list"], 2)["code"],
        "Usage"
    );
}

#[test]
fn text_replace_regex_mode_roundtrips_and_rejects_invalid_patterns() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "regex-test"], 0);
    let added = run(d, &["graph", "add", "1", "core.text_replace", "--xy", "300,120"], 0);
    let id = added_node_id(&added);

    run(d, &["graph", "node", "set", "1", &id, "useRegex=true"], 0);
    run(d, &["graph", "node", "set", "1", &id, "find=(\\w+)-(\\d+)"], 0);
    run(d, &["graph", "node", "set", "1", &id, "replace=$2:$1"], 0);

    let shown = run(d, &["plan", "show", "1"], 0);
    let node = shown["document"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap();
    assert_eq!(node["settings"]["useRegex"], true);
    assert_eq!(node["settings"]["find"], "(\\w+)-(\\d+)");

    // Invalid regex is rejected during graph validation.
    let bad = run(d, &["graph", "node", "set", "1", &id, "find=[unclosed"], 3);
    assert_eq!(bad["code"], "ValidationFailed");

    // Preset export and import preserves useRegex.
    let preset = d.join("regex-preset.json");
    let preset_str = preset.to_str().unwrap();
    run(d, &["plan", "save", "1", "--preset", preset_str], 0);
    run(d, &["plan", "validate", preset_str], 0);
    let imported = run(d, &["plan", "apply", "--preset", preset_str, "--name", "Copy"], 0);
    assert!(imported["document"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["kind"] == "core.text_replace" && n["settings"]["useRegex"] == true));
}

#[test]
fn local_file_append_and_osc_send_validate_boundaries_and_strip_host_on_preset_export() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "LocalSinks"], 0);

    let fa = run(d, &["graph", "add", "1", "core.file_append", "--xy", "600,120"], 0);
    let fa_id = added_node_id(&fa);
    run(d, &["graph", "node", "set", "1", &fa_id, "appendFile=notes.csv"], 0);
    run(d, &["graph", "node", "set", "1", &fa_id, "appendFormat=csv"], 0);
    // Path traversal & disallowed extensions are rejected.
    assert_eq!(
        run(d, &["graph", "node", "set", "1", &fa_id, "appendFile=../escape.txt"], 3)["code"],
        "ValidationFailed"
    );
    assert_eq!(
        run(d, &["graph", "node", "set", "1", &fa_id, "appendFile=run.sh"], 3)["code"],
        "ValidationFailed"
    );

    let osc = run(d, &["graph", "add", "1", "core.osc_send", "--xy", "600,260"], 0);
    let osc_id = added_node_id(&osc);
    run(d, &["graph", "node", "set", "1", &osc_id, "oscHost=192.168.1.42"], 0);
    run(d, &["graph", "node", "set", "1", &osc_id, "oscPort=9001"], 0);
    run(d, &["graph", "node", "set", "1", &osc_id, "oscAddress=/astarot/ping"], 0);
    run(d, &["graph", "node", "set", "1", &osc_id, "oscValueType=int"], 0);
    // Public IPs and arbitrary hostnames are rejected.
    assert_eq!(
        run(d, &["graph", "node", "set", "1", &osc_id, "oscHost=8.8.8.8"], 3)["code"],
        "ValidationFailed"
    );
    assert_eq!(
        run(d, &["graph", "node", "set", "1", &osc_id, "oscHost=example.com"], 3)["code"],
        "ValidationFailed"
    );

    // Preset export/import keeps safe fields, strips LAN oscHost, and keeps consent off.
    let preset = d.join("local-sinks.json");
    let path = preset.to_str().unwrap();
    run(d, &["plan", "save", "1", "--preset", path], 0);
    run(d, &["plan", "validate", path], 0);
    let imported = run(d, &["plan", "apply", "--preset", path, "--name", "Copy"], 0);
    let nodes = imported["document"]["nodes"].as_array().unwrap();
    let imp_fa = nodes.iter().find(|n| n["kind"] == "core.file_append").unwrap();
    assert_eq!(imp_fa["settings"]["appendFile"], "notes.csv");
    assert_eq!(imp_fa["settings"]["appendFormat"], "csv");
    assert_eq!(imp_fa["settings"]["enabled"], false);
    let imp_osc = nodes.iter().find(|n| n["kind"] == "core.osc_send").unwrap();
    assert!(imp_osc["settings"].get("oscHost").is_none());
    assert_eq!(imp_osc["settings"]["oscPort"], 9001);
    assert_eq!(imp_osc["settings"]["oscAddress"], "/astarot/ping");
    assert_eq!(imp_osc["settings"]["oscValueType"], "int");
    assert_eq!(imp_osc["settings"]["enabled"], false);
}
