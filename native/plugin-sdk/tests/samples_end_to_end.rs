//! End-to-end verification of the official Rust plugin samples from `.astarot-plugin` archive
//! packaging through `Core` registration, workflow execution, and branch fault isolation.

use astarot_core::{
    backend::{Backend, Options, Sink},
    config::{Environment, Platform},
    plugin::{Candidate, Fault, pack_archive},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn build_sample_archive(
    template_name: &str,
    bin_path: &Path,
    program_stem: &str,
    out_dir: &Path,
) -> PathBuf {
    let template_dir = repo_root()
        .join("docs/internals/plugin-templates")
        .join(template_name);
    let stage_dir = tempfile::tempdir().unwrap();
    let program_name = if cfg!(windows) {
        format!("{program_stem}.exe")
    } else {
        program_stem.to_owned()
    };

    let bin_bytes = fs::read(bin_path).expect("compiled sample binary must exist");
    fs::write(stage_dir.path().join(&program_name), &bin_bytes).unwrap();

    let mut manifest: Value = serde_json::from_str(
        &fs::read_to_string(template_dir.join("plugin.json.example")).unwrap(),
    )
    .unwrap();
    manifest["os"] = json!(std::env::consts::OS);
    manifest["arch"] = json!(std::env::consts::ARCH);
    manifest["program"] = json!(program_name);
    manifest["program_sha256"] = json!(sha256_hex(&bin_bytes));

    if let Some(files) = manifest["files"].as_array() {
        for entry in files {
            let rel = entry["path"].as_str().unwrap();
            let dst = stage_dir.path().join(rel);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&dst, fs::read(template_dir.join(rel)).unwrap()).unwrap();
        }
    }
    fs::write(
        stage_dir.path().join("plugin.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let archive_path = out_dir.join(format!("{template_name}.astarot-plugin"));
    pack_archive(stage_dir.path(), &archive_path).expect("sample must pack cleanly");
    archive_path
}

fn start_backend(dir: &Path) -> (Backend, Arc<(Mutex<Vec<Value>>, Condvar)>) {
    let lines = Arc::new((Mutex::new(Vec::<Value>::new()), Condvar::new()));
    let sink_lines = Arc::clone(&lines);
    let sink = Sink {
        line: Arc::new(move |line| {
            let value: Value = serde_json::from_str(&line).expect("JSON line");
            let (lock, cv) = &*sink_lines;
            lock.lock().unwrap().push(value);
            cv.notify_all();
        }),
        exit: Arc::new(|_| {}),
    };
    let platform = if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Linux
    };
    let mut options = Options::new(Environment {
        version: "0.11.0-test".into(),
        state_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        platform,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    });
    options.logs = false;
    let backend = Backend::start(options, sink);
    wait_for_endpoint(&lines, 0, "/run/initialization_complete");
    (backend, lines)
}

fn wait_for_endpoint(
    lines: &Arc<(Mutex<Vec<Value>>, Condvar)>,
    from: usize,
    endpoint: &str,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    let (lock, cv) = &**lines;
    let mut guard = lock.lock().unwrap();
    loop {
        if let Some(found) = guard.iter().skip(from).find(|v| v["endpoint"] == endpoint) {
            return found.clone();
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "timed out waiting for {endpoint}; got {:#?}",
            *guard
        );
        guard = cv.wait_timeout(guard, left).unwrap().0;
    }
}

fn send_chat(
    backend: &Backend,
    lines: &Arc<(Mutex<Vec<Value>>, Condvar)>,
    id: &str,
    message: &str,
) {
    let mark = lines.0.lock().unwrap().len();
    backend.send_request(
        "/run/send_message_box",
        Some(&json!({ "id": id, "message": message })),
    );
    let reply = wait_for_endpoint(lines, mark, "/run/send_message_box");
    assert_eq!(reply["status"], 200, "unexpected reply: {reply}");
}

fn find_files_named(root: &Path, filename: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().and_then(|n| n.to_str()) == Some(filename) {
                found.push(path);
            }
        }
    }
    found
}

#[test]
fn official_rust_samples_pack_validate_install_and_execute_end_to_end() {
    let state_dir = tempfile::tempdir().unwrap();
    let record_dir = tempfile::tempdir().unwrap();
    let pkg_dir = tempfile::tempdir().unwrap();

    let prefix_archive = build_sample_archive(
        "rust-prefix",
        Path::new(env!("CARGO_BIN_EXE_sample-rust-prefix")),
        "rust_prefix",
        pkg_dir.path(),
    );
    let multi_archive = build_sample_archive(
        "rust-multi-tools",
        Path::new(env!("CARGO_BIN_EXE_sample-rust-multi-tools")),
        "rust_multi_tools",
        pkg_dir.path(),
    );

    let prefix_cand = Candidate::validate_archive(&prefix_archive).unwrap();
    let multi_cand = Candidate::validate_archive(&multi_archive).unwrap();
    assert!(prefix_cand.archive_sha256.is_some());
    assert!(multi_cand.archive_sha256.is_some());
    assert_eq!(multi_cand.manifest.nodes.len(), 2);

    let (backend, lines) = start_backend(state_dir.path());
    let core = backend.core().clone();

    // Nothing is registered until explicit installation after consent.
    assert!(core.plugins().unwrap().is_empty());
    let prefix_entry = core.install_plugin(&prefix_cand, None).unwrap().entry;
    let multi_entry = core.install_plugin(&multi_cand, None).unwrap().entry;

    // Wire a real workflow containing:
    // 1. in.chat -> rust-prefix (prefix_replace, custom params) -> core.file.srt
    // 2. in.chat -> rust-multi-tools (text_cleanup, float + select + suffix params) -> core.file.txt
    // 3. in.chat -> rust-multi-tools (jsonl_archive_sink, text.sink)
    let mut p = core.default_project().duplicate("OfficialSamples".into());
    p.routes.get_mut("chat_chatbox").unwrap().on = false;

    let prefix_node = p.graph.add_node("core.plugin", [100, 100]).unwrap();
    let srt_node = p.graph.add_node("core.file.srt", [360, 100]).unwrap();
    p.graph
        .connect_ports("in.chat", "text", &prefix_node, "text")
        .unwrap();
    p.graph
        .connect_ports(&prefix_node, "text", &srt_node, "text")
        .unwrap();
    prefix_entry
        .bind_node(&mut p, &prefix_node, Some("prefix_replace"))
        .unwrap();
    p.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == prefix_node)
        .unwrap()
        .settings
        .insert(
            "pluginParams".into(),
            json!({ "prefix": "[SDK] ", "repeat": 2, "uppercase": false, "position": "start" }),
        );

    let cleanup_node = p.graph.add_node("core.plugin", [100, 260]).unwrap();
    let txt_node = p.graph.add_node("core.file.txt", [360, 260]).unwrap();
    p.graph
        .connect_ports("in.chat", "text", &cleanup_node, "text")
        .unwrap();
    p.graph
        .connect_ports(&cleanup_node, "text", &txt_node, "text")
        .unwrap();
    multi_entry
        .bind_node(&mut p, &cleanup_node, Some("text_cleanup"))
        .unwrap();
    p.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == cleanup_node)
        .unwrap()
        .settings
        .insert(
            "pluginParams".into(),
            json!({
                "collapse_spaces": true,
                "keep_word_ratio": 0.5,
                "case_mode": "keep",
                "suffix": "!"
            }),
        );

    let sink_node = p.graph.add_node("core.plugin", [100, 420]).unwrap();
    p.graph
        .connect_ports("in.chat", "text", &sink_node, "text")
        .unwrap();
    multi_entry
        .bind_node(&mut p, &sink_node, Some("jsonl_archive_sink"))
        .unwrap();
    p.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == sink_node)
        .unwrap()
        .settings
        .insert(
            "pluginParams".into(),
            json!({ "filename": "sample_sink.jsonl", "include_length": true }),
        );

    core.enable_plugin(&mut p, &prefix_node).unwrap();
    core.enable_plugin(&mut p, &cleanup_node).unwrap();
    core.enable_plugin(&mut p, &sink_node).unwrap();
    let p = core.save_project(p).unwrap();
    assert!(core.select_project(p.clone(), core.delivery_epoch()));

    core.start_files(&p, record_dir.path(), core.delivery_epoch())
        .unwrap();
    send_chat(&backend, &lines, "m-1", "hello   vrchat   from   astarot");

    // Wait for the async output-only sink branch to append its JSONL file inside the private work dir.
    let deadline = Instant::now() + Duration::from_secs(5);
    let sink_file = loop {
        let matches = find_files_named(&state_dir.path().join("plugins"), "sample_sink.jsonl");
        if let Some(path) = matches.into_iter().next()
            && fs::read_to_string(&path).is_ok_and(|s| !s.is_empty())
        {
            break path;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for jsonl_archive_sink output; fault={:?}",
            core.plugin_fault(p.id, &sink_node)
        );
        std::thread::sleep(Duration::from_millis(25));
    };

    core.stop_files();
    backend.close_input();
    assert_eq!(backend.wait(Duration::from_secs(5)), Some(0));

    // Verify rust-prefix SRT output (bundled dict + repeated custom prefix).
    let srt_contents = fs::read_dir(record_dir.path())
        .unwrap()
        .flatten()
        .find_map(|e| {
            e.path()
                .to_string_lossy()
                .ends_with("chat.srt")
                .then(|| fs::read_to_string(e.path()).unwrap())
        })
        .expect("chat.srt must be recorded");
    assert!(
        srt_contents.contains("[SDK] [SDK] hello   VRChat   from   astarot"),
        "unexpected SRT output: {srt_contents}"
    );

    // Verify rust-multi-tools text_cleanup TXT output (rules.tsv + collapse spaces + 0.5 word ratio + suffix).
    let txt_contents = fs::read_dir(record_dir.path())
        .unwrap()
        .flatten()
        .find_map(|e| {
            e.path()
                .to_string_lossy()
                .ends_with("chat.txt")
                .then(|| fs::read_to_string(e.path()).unwrap())
        })
        .expect("chat.txt must be recorded");
    assert!(
        txt_contents.contains("hello VRChat!"),
        "unexpected TXT output: {txt_contents}"
    );

    // Verify rust-multi-tools jsonl_archive_sink JSONL output.
    let sink_line: Value =
        serde_json::from_str(fs::read_to_string(&sink_file).unwrap().trim()).unwrap();
    assert_eq!(sink_line["text"], "hello   vrchat   from   astarot");
    assert_eq!(sink_line["chars"], "hello   vrchat   from   astarot".chars().count());
    assert_eq!(core.plugin_fault(p.id, &prefix_node), None);
    assert_eq!(core.plugin_fault(p.id, &cleanup_node), None);
    assert_eq!(core.plugin_fault(p.id, &sink_node), None);
}

#[test]
fn failing_sink_param_isolates_fault_to_sink_branch_while_transform_branch_runs() {
    let state_dir = tempfile::tempdir().unwrap();
    let record_dir = tempfile::tempdir().unwrap();
    let pkg_dir = tempfile::tempdir().unwrap();

    let multi_archive = build_sample_archive(
        "rust-multi-tools",
        Path::new(env!("CARGO_BIN_EXE_sample-rust-multi-tools")),
        "rust_multi_tools",
        pkg_dir.path(),
    );
    let multi_cand = Candidate::validate_archive(&multi_archive).unwrap();

    let (backend, lines) = start_backend(state_dir.path());
    let core = backend.core().clone();
    let entry = core.install_plugin(&multi_cand, None).unwrap().entry;

    let mut p = core.default_project().duplicate("FaultIsolation".into());
    p.routes.get_mut("chat_chatbox").unwrap().on = false;

    // Branch 1: healthy text_cleanup -> SRT.
    let ok_node = p.graph.add_node("core.plugin", [100, 100]).unwrap();
    let srt_node = p.graph.add_node("core.file.srt", [360, 100]).unwrap();
    p.graph.connect_ports("in.chat", "text", &ok_node, "text").unwrap();
    p.graph.connect_ports(&ok_node, "text", &srt_node, "text").unwrap();
    entry.bind_node(&mut p, &ok_node, Some("text_cleanup")).unwrap();

    // Branch 2: sink given an unsafe path (`../escape.jsonl`) so the plugin exits non-zero.
    let bad_sink = p.graph.add_node("core.plugin", [100, 260]).unwrap();
    p.graph.connect_ports("in.chat", "text", &bad_sink, "text").unwrap();
    entry.bind_node(&mut p, &bad_sink, Some("jsonl_archive_sink")).unwrap();
    p.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == bad_sink)
        .unwrap()
        .settings
        .insert("pluginParams".into(), json!({ "filename": "../escape.jsonl" }));

    core.enable_plugin(&mut p, &ok_node).unwrap();
    core.enable_plugin(&mut p, &bad_sink).unwrap();
    let p = core.save_project(p).unwrap();
    assert!(core.select_project(p.clone(), core.delivery_epoch()));
    core.start_files(&p, record_dir.path(), core.delivery_epoch()).unwrap();

    send_chat(&backend, &lines, "m-fault", "hello astarot");

    let deadline = Instant::now() + Duration::from_secs(5);
    while core.plugin_fault(p.id, &bad_sink).is_none() {
        assert!(Instant::now() < deadline, "bad sink branch should latch Fault::Exit");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(core.plugin_fault(p.id, &bad_sink), Some(Fault::Exit));
    assert_eq!(core.plugin_fault(p.id, &ok_node), None);

    core.stop_files();
    backend.close_input();
    assert_eq!(backend.wait(Duration::from_secs(5)), Some(0));

    let srt_contents = fs::read_dir(record_dir.path())
        .unwrap()
        .flatten()
        .find_map(|e| {
            e.path()
                .to_string_lossy()
                .ends_with("chat.srt")
                .then(|| fs::read_to_string(e.path()).unwrap())
        })
        .expect("healthy SRT branch must still complete");
    assert!(srt_contents.contains("hello ASTAROT"), "{srt_contents}");
}
