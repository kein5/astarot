use super::*;
use crate::{
    controller::{Services, test_support::core},
    plugin::{Entry, Fault},
};
use std::{
    fs,
    time::{Duration, Instant},
};

#[cfg(unix)]
use std::path::Path;

fn wired(core: &Core, entry: &Entry) -> (Project, String, String) {
    let mut p = core.default_project().duplicate("Plugin".into());
    let id = p.graph.add_node("core.plugin", [100, 200]).unwrap();
    let out = p.graph.add_node("core.file.srt", [400, 200]).unwrap();
    p.graph
        .connect_ports("in.chat", "text", &id, "text")
        .unwrap();
    p.graph.connect_ports(&id, "text", &out, "text").unwrap();
    entry.bind(&mut p, &id).unwrap();
    assert!(!p.graph.node_is_enabled_in_graph(&id));
    assert!(p.graph.set_node_enabled(&id, true).is_err());
    assert!(core.plugin_proposal(&p, &id).is_err());
    let p = core.save_project(p).unwrap();
    (p, id, out)
}
pub(super) fn approved(core: &Core, entry: &Entry) -> (Project, String, String) {
    let (mut p, id, out) = wired(core, entry);
    let grant = core.plugin_proposal(&p, &id).unwrap();
    core.approve_plugin(&mut p, &grant).unwrap();
    assert!(p.graph.node_is_enabled_in_graph(&id));
    assert_eq!(p.files[1], files::SRT);
    let p = core.save_project(p).unwrap();
    assert_eq!(core.saved_projects(), [p.clone()]);
    (p, id, out)
}
#[test]
fn plugin_wiring_duplicates_and_stale_confirmation_never_supply_permission() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let (mut p, id, out) = approved(&c, &entry);
    let shown = c.plugin_proposal(&p, &id).unwrap();
    let duplicate = p.duplicate("Other".into());
    assert!(!duplicate.graph.node_is_enabled_in_graph(&id));
    let copy = p.graph.duplicate_node(&id, [12, 12]).unwrap();
    assert!(!p.graph.node_is_enabled_in_graph(&copy));
    p.graph.disconnect_edge(&id, "text", &out, "text").unwrap();
    p.graph.connect_ports(&id, "text", &copy, "text").unwrap();
    assert!(!p.graph.node_is_enabled_in_graph(&id));
    assert!(c.approve_plugin(&mut p, &shown).is_err());
    p.graph
        .connect_ports("in.ocr", "text", &id, "text")
        .unwrap();
    assert!(
        p.graph
            .connect_ports(&id, "text", "out.chatbox", "text")
            .is_err()
    );
}
#[test]
fn plugin_saved_file_and_cli_cannot_forge_local_permission() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let (p, id, _) = wired(&c, &entry);
    let mut raw = p.encode();
    let n = raw["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["id"] == id)
        .unwrap();
    n["settings"]["enabled"] = json!(true);
    n["settings"]["consentConfirmed"] = json!(true);
    fs::write(c.project_path(p.id), raw.to_string()).unwrap();
    assert!(!c.saved_projects()[0].graph.node_is_enabled_in_graph(&id));
    let library = graph::Library {
        directory: dir.path(),
    };
    assert!(
        library
            .execute(
                graph::Request::MutateGraph {
                    id: p.id,
                    ops: vec![graph::Edit::Set {
                        key: format!("{id}.enabled"),
                        value: "true".into()
                    }]
                },
                Some(p.revision),
                false
            )
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(c.project_path(p.id)).unwrap(),
        raw.to_string()
    );
}
#[test]
// CT-35 (docs/spec/contracts.md): binding and copy checks fail closed.
fn plugin_tamper_corrupt_consent_and_reinstall_stop_the_branch() {
    for mode in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = c.install_plugin(None, None).unwrap();
        let (p, id, _) = approved(&c, &entry);
        let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
        match mode {
            0 => fs::write(
                c.plugin_root().join(&entry.installation).join("plugin.exe"),
                "bad",
            )
            .unwrap(),
            1 => fs::write(c.plugin_root().join("consent.json"), "{").unwrap(),
            _ => {
                c.install_plugin(None, Some(&entry)).unwrap();
            }
        }
        assert!(!c.can_select_project(&p));
        assert!(branch.run("test").is_err());
        assert!(!c.saved_projects()[0].graph.node_is_enabled_in_graph(&id));
    }
}
#[test]
fn plugin_sample_transforms_only_the_selected_file() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let (mut p, _, _) = approved(&c, &entry);
    p.set_file_output_enabled(1, files::TXT, true).unwrap();
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    c.start_files(&p, dir.path(), c.delivery_epoch()).unwrap();
    c.file_text("chat", Instant::now(), None, Some("試験 \"A\""), false);
    c.stop_files();
    c.finish_files();
    let read = |suffix: &str| {
        let path = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.to_string_lossy().ends_with(suffix))
            .unwrap();
        fs::read_to_string(path).unwrap()
    };
    assert!(read("chat.srt").contains("[ASTAROT] 試験 \"A\""));
    assert_eq!(read("chat.txt").trim(), "試験 \"A\"");
}
#[cfg(unix)]
fn script(c: &Core, dir: &Path, body: &str) -> Entry {
    let manifest = json!({"id":"fixture","version":"1","license":"MIT","os":std::env::consts::OS,"arch":std::env::consts::ARCH,"program":"child","protocol":1,"kind":"text.final"});
    fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
    fs::write(
        dir.join("child"),
        format!("#!/bin/sh\necho $$ >> started\n/bin/cat >/dev/null\n{body}\n"),
    )
    .unwrap();
    let entry = c.install_plugin(Some(dir), None).unwrap();
    fs::remove_file(dir.join("child")).unwrap();
    assert!(
        !c.plugin_root()
            .join(&entry.installation)
            .join("work")
            .exists()
    );
    entry
}
#[cfg(unix)]
#[test]
fn plugin_faults_are_latched_and_never_retry() {
    for (body, fault) in [
        ("exit 9", Fault::Exit),
        ("echo invalid", Fault::Output),
        (r#"echo '["text"]'"#, Fault::Output),
        ("echo '{\"text\":\"a\",\"text\":\"b\"}'", Fault::Output),
        ("/usr/bin/head -c 65537 /dev/zero", Fault::Size),
        ("exec /bin/sleep 60", Fault::Timeout),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = script(&c, dir.path(), body);
        let (p, id, _) = approved(&c, &entry);
        let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
        for _ in 0..2 {
            assert_eq!(branch.run("synthetic"), Err(fault), "{body}")
        }
        assert_eq!(c.plugin_fault(p.id, &id), Some(fault));
        assert_eq!(
            fs::read_to_string(
                c.plugin_root()
                    .join(&entry.installation)
                    .join("work/started")
            )
            .unwrap()
            .lines()
            .count(),
            1
        );
    }
}
#[cfg(unix)]
#[test]
// CT-35 (docs/spec/contracts.md): emergency stop reaps the child.
fn plugin_emergency_stop_reaps_child_and_blocks_restart() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = script(&c, dir.path(), "exec /bin/sleep 60");
    let (p, _, _) = approved(&c, &entry);
    let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    let child = std::thread::spawn(move || branch.run("synthetic"));
    let file = c
        .plugin_root()
        .join(&entry.installation)
        .join("work/started");
    let deadline = Instant::now() + Duration::from_secs(2);
    let pid = loop {
        if let Some(pid) = fs::read_to_string(&file)
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
        {
            break pid;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    };
    c.revoke_delivery();
    assert_eq!(child.join().unwrap(), Err(Fault::Stopped));
    // A stale selection cannot undo the concurrent stop.
    assert!(!c.plugins.reset_if(false, || false));
    // SAFETY: signal zero checks existence only.
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(
        c.plugin_branch(&p, "chat", "core.file.srt")
            .unwrap()
            .run("late"),
        Err(Fault::Stopped)
    );
}

#[cfg(unix)]
#[test]
fn plugin_failure_does_not_stop_the_other_file_or_leak_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = script(&c, dir.path(), "echo invalid");
    let (mut p, id, _) = approved(&c, &entry);
    p.set_file_output_enabled(1, files::TXT, true).unwrap();
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    c.start_files(&p, dir.path(), c.delivery_epoch()).unwrap();
    for line in ["first", "second"] {
        c.file_text("chat", Instant::now(), None, Some(line), false);
    }
    c.stop_files();
    c.finish_files();
    assert_eq!(c.plugin_fault(p.id, &id), Some(Fault::Output));
    let outputs: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    assert!(
        !outputs
            .iter()
            .any(|p| p.to_string_lossy().ends_with("chat.srt"))
    );
    let txt = outputs
        .iter()
        .find(|p| p.to_string_lossy().ends_with("chat.txt"))
        .unwrap();
    assert_eq!(fs::read_to_string(txt).unwrap(), "first\nsecond\n");
}

#[cfg(unix)]
#[test]
fn plugin_registration_rejects_sibling_paths_and_links_and_does_not_probe() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = script(&c, dir.path(), "echo invalid");
    let mut manifest = entry.manifest.clone();
    for name in ["../child", "/bin/true", "child"] {
        manifest.program = name.into();
        fs::write(
            dir.path().join("plugin.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        if name == "child" {
            std::os::unix::fs::symlink("/bin/true", dir.path().join("child")).unwrap();
        }
        assert!(c.install_plugin(Some(dir.path()), Some(&entry)).is_err());
    }
    assert_eq!(c.plugins().unwrap(), [entry.clone()]);
    let (p, _, _) = approved(&c, &entry);
    assert_eq!(
        c.plugin_branch(&p, "chat", "core.file.srt")
            .unwrap()
            .run(&"a".repeat(65536)),
        Err(Fault::Size)
    );
    assert!(
        !c.plugin_root()
            .join(&entry.installation)
            .join("work")
            .exists()
    );
    c.remove_plugin(&entry).unwrap();
    assert!(!c.plugin_root().join(&entry.installation).exists());
}

#[test]
fn plugin_saved_disconnect_revokes_even_if_the_old_document_is_restored() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let (mut p, id, out) = approved(&c, &entry);
    let path = c.project_path(p.id);
    let before = fs::read(&path).unwrap();
    p.graph.disconnect_edge(&id, "text", &out, "text").unwrap();
    p.sync_runtime_from_graph();
    c.save_project(p).unwrap();
    fs::write(path, before).unwrap();
    assert!(!c.saved_projects()[0].graph.node_is_enabled_in_graph(&id));
}

#[test]
fn plugin_native_child_uses_private_working_directory_and_releases_lock_on_stop() {
    check_native_child("group");
}

#[cfg(target_os = "linux")]
#[test]
fn plugin_linux_helper_stays_in_group_on_normal_exit() {
    check_native_child("session-exit");
}

#[cfg(target_os = "linux")]
#[test]
fn plugin_linux_helper_stays_in_group_on_stop() {
    check_native_child("session-stop");
}

fn check_native_child(mode: &str) {
    let dir = tempfile::Builder::new()
        .prefix("plugin 試験 ")
        .tempdir()
        .unwrap();
    let c = core(dir.path(), Services::default());
    let source = dir.path().join("fixture.rs");
    fs::write(
        &source,
        r#"
        fn main() {
            if std::env::args().nth(1).as_deref() == Some("nested") {
                #[cfg(target_os = "linux")]
                if std::env::args().nth(2).as_deref() == Some("session") {
                    unsafe extern "C" {
                        fn setsid() -> i32;
                        fn setpgid(pid: i32, pgid: i32) -> i32;
                    }
                    // Record the result before signaling readiness to the parent.
                    let session = unsafe { setsid() };
                    let group = unsafe { setpgid(0, 0) };
                    std::fs::write("session-result", format!("{session} {group}")).unwrap();
                }
                let lock = std::fs::File::create("nested-lock").unwrap();
                lock.lock().unwrap();
                std::fs::write("nested-ready", "").unwrap();
                std::thread::sleep(std::time::Duration::from_secs(5));
                return;
            }
            let input = std::io::read_to_string(std::io::stdin()).unwrap();
            assert!(std::env::vars_os().all(|(k, _)|
                cfg!(windows) && k.to_string_lossy().eq_ignore_ascii_case("SystemRoot")));
            let file = std::fs::File::create("lock").unwrap();
            file.lock().unwrap();
            let _nested = if input.contains("hold") || input.contains("finish") {
                use std::process::{Command, Stdio};
                let child = Command::new(std::env::current_exe().unwrap())
                    .arg("nested")
                    .arg(if input.contains("session") { "session" } else { "group" })
                    .stdin(Stdio::null())
                    .stdout(if input.contains("inherit") { Stdio::inherit() } else { Stdio::null() })
                    .stderr(Stdio::null())
                    .spawn().unwrap();
                while !std::path::Path::new("nested-ready").exists() {
                    std::thread::yield_now();
                }
                Some(child)
            } else {
                None
            };
            std::fs::write("started", std::process::id().to_string()).unwrap();
            if input.contains("hold") {
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
            if input.contains("finish") {
                println!("{{\"text\":\"ok\"}}");
                return;
            }
            println!("invalid");
        }
    "#,
    )
    .unwrap();
    assert!(
        std::process::Command::new("rustc")
            .current_dir(dir.path())
            .args([
                "--edition=2024",
                "-C",
                "strip=symbols",
                "fixture.rs",
                "-o",
                "fixture.exe"
            ])
            .status()
            .unwrap()
            .success()
    );
    let manifest = json!({"id":"fixture","version":"1","license":"MIT","os":std::env::consts::OS,"arch":std::env::consts::ARCH,"program":"fixture.exe","protocol":1,"kind":"text.final"});
    fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    let entry = c.install_plugin(Some(dir.path()), None).unwrap();
    fs::remove_file(dir.path().join("fixture.exe")).unwrap();
    let work = c.plugin_root().join(&entry.installation).join("work");
    assert!(!work.exists());
    let (mut p, id, _) = approved(&c, &entry);
    let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    // A helper may keep the parent's output pipe open even after the parent exits.
    let requests: &[&str] = match mode {
        "session-stop" => &[],
        "session-exit" => &["finish-session"],
        _ => &["finish", "finish-inherit"],
    };
    for &request in requests {
        assert_eq!(branch.run(request).unwrap(), "ok");
        let nested = fs::File::open(work.join("nested-lock")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while let Err(error) = nested.try_lock() {
            assert!(matches!(error, std::fs::TryLockError::WouldBlock));
            assert!(
                Instant::now() < deadline,
                "helper still holds the lock after parent exit"
            );
            std::thread::yield_now();
        }
        if mode == "session-exit" {
            assert_eq!(
                fs::read_to_string(work.join("session-result")).unwrap(),
                "-1 -1"
            );
            return;
        }
        drop(nested);
        fs::remove_file(work.join("nested-ready")).unwrap();
        fs::remove_file(work.join("started")).unwrap();
    }
    p.set_file_output_enabled(1, files::TXT, true).unwrap();
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    c.start_files(&p, dir.path(), c.delivery_epoch()).unwrap();
    c.file_text("chat", Instant::now(), None, Some("first"), false);
    c.stop_files();
    c.finish_files();
    assert_eq!(c.plugin_fault(p.id, &id), Some(Fault::Output));
    assert!(fs::read_dir(dir.path()).unwrap().flatten().any(|e| {
        e.path().to_string_lossy().ends_with("chat.txt")
            && fs::read_to_string(e.path()).unwrap().trim() == "first"
    }));
    fs::remove_file(work.join("started")).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    let request = if mode == "session-stop" {
        "hold-session"
    } else {
        "hold"
    };
    let child = std::thread::spawn(move || branch.run(request));
    let deadline = Instant::now() + Duration::from_secs(2);
    while !work.join("started").exists() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .open(work.join("lock"))
        .unwrap();
    assert!(matches!(
        lock.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    let nested = {
        let file = fs::File::options()
            .read(true)
            .write(true)
            .open(work.join("nested-lock"))
            .unwrap();
        assert!(matches!(
            file.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        file
    };
    c.revoke_delivery();
    assert_eq!(child.join().unwrap(), Err(Fault::Stopped));
    lock.try_lock().unwrap();
    while let Err(error) = nested.try_lock() {
        assert!(matches!(error, std::fs::TryLockError::WouldBlock));
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    if mode == "session-stop" {
        assert_eq!(
            fs::read_to_string(work.join("session-result")).unwrap(),
            "-1 -1"
        );
    }
    assert_eq!(
        c.plugin_branch(&p, "chat", "core.file.srt")
            .unwrap()
            .run("late"),
        Err(Fault::Stopped)
    );
}

#[test]
fn plugin_remove_missing_copy_and_retry_failed_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let path = c.plugin_root().join(&entry.installation);
    fs::remove_dir_all(&path).unwrap();
    c.remove_plugin(&entry).unwrap();
    assert!(c.plugins().unwrap().is_empty());
    let entry = c.install_plugin(None, None).unwrap();
    let path = c.plugin_root().join(&entry.installation);
    fs::remove_dir_all(&path).unwrap();
    fs::write(&path, "blocked").unwrap();
    assert!(c.remove_plugin(&entry).is_err());
    assert_eq!(c.plugins().unwrap(), [entry.clone()]);
    fs::remove_file(path).unwrap();
    c.remove_plugin(&entry).unwrap();
}

#[test]
fn plugin_draft_approval_preserves_saved_route_until_save() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let (p, id, out) = approved(&c, &entry);
    let mut draft = p.clone();
    draft
        .graph
        .disconnect_edge(&id, "text", &out, "text")
        .unwrap();
    let txt = draft.graph.add_node("core.file.txt", [450, 250]).unwrap();
    draft
        .graph
        .connect_ports(&id, "text", &txt, "text")
        .unwrap();
    let grant = c.plugin_proposal(&draft, &id).unwrap();
    c.approve_plugin(&mut draft, &grant).unwrap();
    assert!(c.can_select_project(&p));
    assert!(grant.check(&c.plugin_root()).is_err());
    let failed = c
        .plugins
        .save_permissions(&c.plugin_root(), &p, &draft, || {
            Err(std::io::ErrorKind::AlreadyExists.into())
        });
    assert_eq!(
        failed.unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert!(c.can_select_project(&p));
    assert!(grant.check(&c.plugin_root()).is_err());
    let saved = c.save_project(draft).unwrap();
    assert!(c.can_select_project(&saved));
    assert!(p.graph.grants[&id].check(&c.plugin_root()).is_err());
}

#[cfg(unix)]
#[test]
// CT-35 (docs/spec/contracts.md): saving a disconnect prevents a pending launch.
fn plugin_disconnect_between_verification_and_spawn_blocks_input() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = script(&c, dir.path(), r#"echo '{"text":"unexpected"}'"#);
    let (p, id, out) = approved(&c, &entry);
    let mut branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    let marker = c
        .plugin_root()
        .join(&entry.installation)
        .join("work/started");
    branch.before_spawn = Some(Box::new(move || {
        let mut draft = p.clone();
        draft
            .graph
            .disconnect_edge(&id, "text", &out, "text")
            .unwrap();
        draft.sync_runtime_from_graph();
        c.save_project(draft).unwrap();
    }));
    assert_eq!(branch.run("synthetic"), Err(Fault::Permission));
    assert!(!marker.exists());
}

#[test]
fn plugin_file_uses_default_translation_input_with_chatbox_off() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let mut p = c.default_project().duplicate("Recording".into());
    p.routes.get_mut("chat_chatbox").unwrap().on = false;
    p.graph = free_graph::FreeGraph::canonical(&p.routes, &p.tab, p.files, &Default::default());
    let id = p.graph.add_node("core.plugin", [100, 200]).unwrap();
    let out = p.graph.add_node("core.file.srt", [400, 200]).unwrap();
    p.graph
        .connect_ports("tx.chat", "text", &id, "text")
        .unwrap();
    p.graph.connect_ports(&id, "text", &out, "text").unwrap();
    entry.bind(&mut p, &id).unwrap();
    let mut p = c.save_project(p).unwrap();
    assert!(
        p.graph
            .edges
            .iter()
            .any(|e| e.from[0] == "in.chat" && e.to[0] == "tx.chat" && !e.is_enabled())
    );
    let shown = c.plugin_proposal(&p, &id).unwrap();
    let mut off = p.clone();
    off.graph
        .edges
        .iter_mut()
        .find(|e| e.to[0] == id)
        .unwrap()
        .enabled = Some(false);
    assert!(c.plugin_proposal(&off, &id).is_err());
    let mut off = p.clone();
    off.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == "tx.chat")
        .unwrap()
        .settings
        .insert("enabled".into(), false.into());
    assert!(c.plugin_proposal(&off, &id).is_err());
    c.approve_plugin(&mut p, &shown).unwrap();
    let p = c.save_project(p).unwrap();
    assert_eq!(p.files[1], files::SRT);
    assert!(p.graph.has_active_non_canonical_file(1, files::SRT));
    assert!(!p.routes.get("chat_chatbox").on);
    assert_eq!(c.saved_projects(), [p.clone()]);
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    c.start_files(&p, dir.path(), c.delivery_epoch()).unwrap();
    c.file_text("chat", Instant::now(), None, Some("recorded"), false);
    c.stop_files();
    c.finish_files();
    assert!(fs::read_dir(dir.path()).unwrap().flatten().any(|e| {
        e.path().to_string_lossy().ends_with("chat.srt")
            && fs::read_to_string(e.path())
                .unwrap()
                .contains("[ASTAROT] recorded")
    }));
}

#[test]
fn plugin_disconnect_blocks_completed_and_returning_results() {
    for returning in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = c.install_plugin(None, None).unwrap();
        let (p, id, out) = approved(&c, &entry);
        let mut branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
        let disconnect = move || {
            let mut draft = p.clone();
            draft
                .graph
                .disconnect_edge(&id, "text", &out, "text")
                .unwrap();
            draft.sync_runtime_from_graph();
            c.save_project(draft).unwrap();
        };
        if returning {
            branch.after_exchange = Some(Box::new(disconnect));
            assert_eq!(branch.run("cue"), Err(Fault::Permission));
        } else {
            branch.run("cue").unwrap();
            assert!(branch.delivery_guard().is_some());
            disconnect();
            assert!(branch.delivery_guard().is_none());
        }
    }
}

#[test]
fn plugin_shutdown_drains_accepted_recordings() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let (p, _, _) = approved(&c, &entry);
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    c.start_files(&p, dir.path(), c.delivery_epoch()).unwrap();
    for text in ["first", "last"] {
        c.file_text("chat", Instant::now(), None, Some(text), false);
    }
    c.request_shutdown();
    c.finish_files();
    let path = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().ends_with("chat.srt"))
        .unwrap();
    let data = fs::read_to_string(path).unwrap();
    for text in ["first", "last"] {
        assert!(data.contains(&format!("[ASTAROT] {text}")));
    }
}

#[test]
fn plugin_replacement_keeps_failed_cleanup_visible() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let path = c.plugin_root().join(&entry.installation);
    fs::remove_dir_all(&path).unwrap();
    fs::write(&path, "blocked").unwrap();
    assert!(c.install_plugin(None, Some(&entry)).is_err());
    assert_eq!(c.plugins().unwrap(), [entry.clone()]);
    fs::remove_file(path).unwrap();
    let new = c.install_plugin(None, Some(&entry)).unwrap();
    assert_eq!(c.plugins().unwrap(), [new]);
}

#[test]
fn plugin_interrupted_save_does_not_restore_missing_permission() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(None, None).unwrap();
    let (p, id, out) = approved(&c, &entry);
    let mut draft = p.clone();
    draft
        .graph
        .disconnect_edge(&id, "text", &out, "text")
        .unwrap();
    draft.sync_runtime_from_graph();
    let path = c.plugin_root().join("consent.json");
    let mut interrupted = None;
    // Capture the durable state between the two writes without killing the test process.
    let saved = c
        .plugins
        .save_permissions(&c.plugin_root(), &p, &draft, || {
            interrupted = Some(fs::read(&path)?);
            Err(std::io::ErrorKind::Interrupted.into())
        });
    assert_eq!(saved.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
    assert!(c.can_select_project(&p));
    fs::write(path, interrupted.unwrap()).unwrap();
    assert!(!c.can_select_project(&p));
    assert!(!c.saved_projects()[0].graph.node_is_enabled_in_graph(&id));
}
