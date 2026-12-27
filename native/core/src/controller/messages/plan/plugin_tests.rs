use super::*;
use crate::{
    controller::{Services, test_support::core},
    plugin::{Candidate, Entry, Fault, Refusal},
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

/// Registers the example, as the user does after reading what it can do.
pub(super) fn example(core: &Core) -> Entry {
    core.install_plugin(&Candidate::example(), None).unwrap().entry
}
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
    let p = core.save_project(p).unwrap();
    (p, id, out)
}
pub(super) fn turned_on(core: &Core, entry: &Entry) -> (Project, String, String) {
    let (mut p, id, out) = wired(core, entry);
    core.enable_plugin(&mut p, &id).unwrap();
    assert!(p.graph.node_is_enabled_in_graph(&id));
    assert_eq!(p.files[1], files::SRT);
    let p = core.save_project(p).unwrap();
    assert_eq!(core.saved_projects(), [p.clone()]);
    (p, id, out)
}
/// The folder the plugin of node `id` runs in.
fn work(core: &Core, p: &Project, id: &str) -> std::path::PathBuf {
    p.graph.plugin_route(id).unwrap().unwrap().work(&core.plugin_root(), p.id)
}
#[test]
// CT-35 (docs/spec/contracts.md): permission is asked for once, when the program is registered.
fn plugin_moves_to_another_place_without_a_new_permission() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);
    let (mut p, id, out) = turned_on(&c, &entry);
    // Between two outputs it has nowhere to send, and it runs again once it has.
    p.graph.disconnect_edge(&id, "text", &out, "text").unwrap();
    assert!(!p.graph.node_is_enabled_in_graph(&id));
    assert_eq!(p.plugin_refusal(&id), Some(Refusal::NoOutput));
    let txt = p.graph.add_node("core.file.txt", [450, 250]).unwrap();
    p.graph.connect_ports(&id, "text", &txt, "text").unwrap();
    p.graph.connect_ports("in.ocr", "text", &id, "text").unwrap();
    p.sync_runtime_from_graph();
    assert_eq!(p.plugin_refusal(&id), None);
    let p = c.save_project(p).unwrap();
    assert!(p.graph.node_is_enabled_in_graph(&id));
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    assert_eq!(c.plugin_branch(&p, "ocr", "core.file.txt").unwrap().run("text").unwrap(), "[ASTAROT] text");
    assert_eq!(c.saved_projects(), [p.clone()]);

    // Another node and another workflow start off, and turning them on asks nothing either.
    let mut other = p.duplicate("Other".into());
    let copy = other.graph.duplicate_node(&id, [12, 12]).unwrap();
    assert!(!other.graph.node_is_enabled_in_graph(&id) && !other.graph.node_is_enabled_in_graph(&copy));
    c.enable_plugin(&mut other, &id).unwrap();
    let other = c.save_project(other).unwrap();
    assert!(other.graph.node_is_enabled_in_graph(&id));
    // What others said or what is on the screen still cannot go to VRChat.
    let mut p = p;
    p.graph.disconnect_edge(&id, "text", &txt, "text").unwrap();
    assert!(p.graph.connect_ports(&id, "text", "out.chatbox", "text").is_err());
}
#[test]
fn plugin_file_and_cli_cannot_forge_local_permission() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);
    let (p, id, _) = wired(&c, &entry);
    let mut raw = p.encode();
    let nodes = raw["nodes"].as_array_mut().unwrap();
    let n = nodes.iter_mut().find(|n| n["id"] == id).unwrap();
    n["settings"]["enabled"] = json!(true);
    let turned_on = raw.to_string();
    let n = raw["nodes"].as_array_mut().unwrap().iter_mut().find(|n| n["id"] == id).unwrap();
    n["settings"]["consentConfirmed"] = json!(true);
    fs::write(c.project_path(p.id), raw.to_string()).unwrap();
    assert!(!c.saved_projects()[0].graph.node_is_enabled_in_graph(&id));
    let library = graph::Library {
        directory: dir.path(),
    };
    let ops = vec![graph::GraphOp::SetNodeEnabled { id: id.clone(), enabled: true }];
    let request = graph::Request::MutateGraph { id: p.id, ops };
    assert!(library.execute(request, Some(p.revision), false).is_err());
    assert_eq!(fs::read_to_string(c.project_path(p.id)).unwrap(), raw.to_string());

    fs::write(c.project_path(p.id), turned_on).unwrap();
    assert!(c.saved_projects()[0].graph.node_is_enabled_in_graph(&id), "the program was allowed");
    fs::remove_file(allowed(&c, &entry)).unwrap();
    let mut p = c.saved_projects().remove(0);
    assert!(!p.graph.node_is_enabled_in_graph(&id));
    assert_eq!(c.enable_plugin(&mut p, &id), Err(Refusal::NotAllowed(Box::new(entry.clone()))));
    assert_eq!(c.plugin_status(&p)[&id], std::io::ErrorKind::PermissionDenied);
    c.allow_plugin(&entry).unwrap();
    assert!(c.saved_projects()[0].graph.node_is_enabled_in_graph(&id));
    assert!(c.plugin_status(&p).is_empty());
}
/// Where the permission for a registered program is.
fn allowed(core: &Core, entry: &Entry) -> std::path::PathBuf {
    core.plugin_root().join(&entry.installation).join("allowed")
}
#[test]
// CT-35 (docs/spec/contracts.md): binding and copy checks fail closed.
fn plugin_tamper_corrupt_consent_and_reinstall_stop_the_branch() {
    for mode in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = example(&c);
        let (p, id, _) = turned_on(&c, &entry);
        let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
        match mode {
            0 => fs::write(
                c.plugin_root().join(&entry.installation).join("plugin.exe"),
                "bad",
            )
            .unwrap(),
            1 => fs::write(allowed(&c, &entry), "{").unwrap(),
            _ => {
                c.install_plugin(&Candidate::example(), Some(&entry)).unwrap();
            }
        }
        assert!(!c.can_select_project(&p));
        assert!(branch.run("test").is_err());
        let refused = match mode {
            0 => Err(Refusal::Damaged),
            1 => Err(Refusal::NotAllowed(Box::new(entry.clone()))),
            _ => Ok(()),
        };
        assert_eq!(c.enable_plugin(&mut p.clone(), &id), refused);
        // The new copy of the same program was allowed when it was registered.
        assert_eq!(c.saved_projects()[0].graph.node_is_enabled_in_graph(&id), mode == 2);
    }
}
#[test]
fn plugin_files_the_system_does_not_let_read_are_not_asked_about() {
    for registry in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = example(&c);
        let (mut p, id, _) = turned_on(&c, &entry);
        let path = if registry {
            c.plugin_root().join("registry.json")
        } else {
            c.plugin_root().join(&entry.installation).join("plugin.exe")
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        }
        // Windows denies a program that opens a folder as a file.
        #[cfg(windows)]
        {
            fs::remove_file(&path).unwrap();
            fs::create_dir(&path).unwrap();
        }
        let Err(error) = fs::read(&path) else { return }; // root reads every file
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(c.check_plugin(&entry), Err(Refusal::Damaged));
        let refused = if registry { Refusal::Missing } else { Refusal::Damaged };
        assert_eq!(c.enable_plugin(&mut p, &id), Err(refused));
        assert_ne!(c.plugin_status(&p)[&id], std::io::ErrorKind::PermissionDenied);
    }
}
#[test]
fn plugin_sample_transforms_only_the_selected_file() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);
    let (mut p, _, _) = turned_on(&c, &entry);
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
    let entry = c.install_plugin(&Candidate::read(dir).unwrap(), None).unwrap().entry;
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
        let (p, id, _) = turned_on(&c, &entry);
        let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
        for _ in 0..2 {
            assert_eq!(branch.run("synthetic"), Err(fault), "{body}")
        }
        assert_eq!(c.plugin_fault(p.id, &id), Some(fault));
        assert_eq!(
            fs::read_to_string(
                work(&c, &p, &id).join("started")
            )
            .unwrap()
            .lines()
            .count(),
            1
        );
    }
}
#[test]
// CT-35 (docs/spec/contracts.md): emergency stop reaps the child, on Windows too.
fn plugin_emergency_stop_reaps_child_and_blocks_restart() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = native_child(&c, dir.path());
    let (p, id, _) = turned_on(&c, &entry);
    let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    let child = std::thread::spawn(move || branch.run("hold"));
    let work = work(&c, &p, &id);
    let deadline = Instant::now() + Duration::from_secs(2);
    // Its process ID, once the whole of it is in the file.
    while fs::read_to_string(work.join("started")).map_or(true, |id| id.is_empty()) {
        assert!(Instant::now() < deadline && !child.is_finished());
        std::thread::yield_now();
    }
    let lock = fs::File::options().read(true).write(true).open(work.join("lock")).unwrap();
    assert!(matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)));
    c.revoke_delivery();
    assert_eq!(child.join().unwrap(), Err(Fault::Stopped));
    // A stale selection cannot undo the concurrent stop.
    assert!(!c.plugins.reset_if(false, || false));
    wait_for_lock(&lock, "child still holds the lock after the stop");
    #[cfg(unix)]
    {
        let pid = fs::read_to_string(work.join("started")).unwrap().parse().unwrap();
        // SAFETY: signal zero checks existence only.
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    }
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
    let (mut p, id, _) = turned_on(&c, &entry);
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
        assert!(Candidate::read(dir.path()).is_err());
    }
    assert_eq!(c.plugins().unwrap(), [entry.clone()]);
    let (p, _, _) = turned_on(&c, &entry);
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

/// Builds and registers a program that runs on every OS. It writes its process ID to `started`
/// and keeps the file `lock` locked while it runs, and so does a helper with `nested-lock`.
fn native_child(c: &Core, dir: &Path) -> Entry {
    let source = dir.join("fixture.rs");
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
            if input.contains("wait") {
                while !std::path::Path::new("go").exists() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                println!("{{\"text\":\"ok\"}}");
                return;
            }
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
            .current_dir(dir)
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
    fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
    let entry = c.install_plugin(&Candidate::read(dir).unwrap(), None).unwrap().entry;
    fs::remove_file(dir.join("fixture.exe")).unwrap();
    assert!(!c.plugin_root().join(&entry.installation).join("work").exists());
    entry
}

/// Windows releases the locks of a process that ended a little later.
fn wait_for_lock(file: &fs::File, message: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while let Err(error) = file.try_lock() {
        assert!(matches!(error, fs::TryLockError::WouldBlock));
        assert!(Instant::now() < deadline, "{message}");
        std::thread::yield_now();
    }
}

fn check_native_child(mode: &str) {
    let dir = tempfile::Builder::new()
        .prefix("plugin 試験 ")
        .tempdir()
        .unwrap();
    let c = core(dir.path(), Services::default());
    let entry = native_child(&c, dir.path());
    let (mut p, id, _) = turned_on(&c, &entry);
    let work = work(&c, &p, &id);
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
        wait_for_lock(&nested, "helper still holds the lock after parent exit");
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
    let entry = example(&c);
    let path = c.plugin_root().join(&entry.installation);
    fs::remove_dir_all(&path).unwrap();
    c.remove_plugin(&entry).unwrap();
    assert!(c.plugins().unwrap().is_empty());
    let entry = example(&c);
    let path = c.plugin_root().join(&entry.installation);
    fs::remove_dir_all(&path).unwrap();
    fs::write(&path, "blocked").unwrap();
    assert!(c.remove_plugin(&entry).is_err());
    let listed = c.plugins().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].manifest.id, entry.manifest.id);
    assert_eq!(listed[0].installation, entry.installation);
    fs::remove_file(path).unwrap();
    c.remove_plugin(&entry).unwrap();
}

#[test]
// CT-35 (docs/spec/contracts.md): new connections count from the save on.
fn plugin_draft_rewiring_preserves_saved_route_until_save() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);
    let (p, id, out) = turned_on(&c, &entry);
    let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    let mut draft = p.clone();
    draft.graph.disconnect_edge(&id, "text", &out, "text").unwrap();
    let txt = draft.graph.add_node("core.file.txt", [450, 250]).unwrap();
    draft.graph.connect_ports(&id, "text", &txt, "text").unwrap();
    draft.sync_runtime_from_graph();
    assert!(c.can_select_project(&p));
    let failed = c.plugins.save_routes(&p, &draft, || Err(std::io::ErrorKind::AlreadyExists.into()));
    assert_eq!(failed.unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(c.plugin_fault(p.id, &id), None);
    branch.run("kept").unwrap();
    let saved = c.save_project(draft).unwrap();
    assert_eq!(branch.run("late"), Err(Fault::Rewired));
    assert!(branch.publication_guard().is_err());
    assert!(c.select_project(saved.clone(), c.delivery_epoch()));
    assert_eq!(c.plugin_fault(p.id, &id), None);
    c.plugin_branch(&saved, "chat", "core.file.txt").unwrap().run("new").unwrap();
}

#[test]
// CT-35 (docs/spec/contracts.md): saving a disconnect prevents a pending launch.
fn plugin_disconnect_between_verification_and_spawn_blocks_input() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = native_child(&c, dir.path());
    let (p, id, out) = turned_on(&c, &entry);
    let mut branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    let marker = work(&c, &p, &id).join("started");
    branch.before_spawn = Some(Box::new(move || {
        let mut draft = p.clone();
        draft
            .graph
            .disconnect_edge(&id, "text", &out, "text")
            .unwrap();
        draft.sync_runtime_from_graph();
        c.save_project(draft).unwrap();
    }));
    assert_eq!(branch.run("finish"), Err(Fault::Rewired));
    assert!(!marker.exists());
}

#[test]
fn plugin_disconnect_stops_the_child_of_that_workflow_only() {
    for own in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = native_child(&c, dir.path());
        let (p, id, out) = turned_on(&c, &entry);
        // A copy has the same nodes and wires, so its routes are equal to those of the original.
        let mut copy = p.duplicate("Copy".into());
        c.enable_plugin(&mut copy, &id).unwrap();
        let copy = c.save_project(copy).unwrap();
        assert_eq!(copy.graph.plugin_route(&id), p.graph.plugin_route(&id));
        let running = if own { &p } else { &copy };
        let branch = c.plugin_branch(running, "chat", "core.file.srt").unwrap();
        let work = work(&c, running, &id);
        let mut draft = p.clone();
        draft.graph.disconnect_edge(&id, "text", &out, "text").unwrap();
        draft.sync_runtime_from_graph();
        let child = std::thread::spawn(move || branch.run("wait"));
        let deadline = Instant::now() + Duration::from_secs(2);
        while !work.join("started").exists() {
            assert!(Instant::now() < deadline && !child.is_finished());
            std::thread::yield_now();
        }
        c.save_project(draft).unwrap();
        fs::write(work.join("go"), "").unwrap();
        assert_eq!(child.join().unwrap(), if own { Err(Fault::Rewired) } else { Ok("ok".into()) });
        assert_eq!(c.plugin_fault(copy.id, &id), None);
    }
}

#[test]
fn plugin_file_uses_default_translation_input_with_chatbox_off() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);
    // A plugin downstream of the shared multi-input `tx.send` (receiving both mic and chat) is
    // refused with `Refusal::ManyInputs`; when wired through a single-source translator (legacy
    // `tx.chat` here), the recording exception still works with chatbox off.
    let mut multi_p = c.default_project().duplicate("MultiRefused".into());
    let multi_plugin = multi_p.graph.add_node("core.plugin", [100, 200]).unwrap();
    let multi_out = multi_p.graph.add_node("core.file.srt", [400, 200]).unwrap();
    multi_p.graph.connect_ports("tx.send", "text", &multi_plugin, "text").unwrap();
    multi_p.graph.connect_ports(&multi_plugin, "text", &multi_out, "text").unwrap();
    entry.bind(&mut multi_p, &multi_plugin).unwrap();
    assert_eq!(c.enable_plugin(&mut multi_p, &multi_plugin), Err(Refusal::ManyInputs));

    let mut p = c.default_project().duplicate("Recording".into());
    p.routes.get_mut("chat_chatbox").unwrap().on = false;
    p.graph = free_graph::FreeGraph::canonical_legacy_four_tx(&p.routes, &p.tab, p.files, &Default::default());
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
    let mut off = p.clone();
    off.graph
        .edges
        .iter_mut()
        .find(|e| e.to[0] == id)
        .unwrap()
        .enabled = Some(false);
    assert_eq!(c.enable_plugin(&mut off, &id), Err(Refusal::Off));
    let mut off = p.clone();
    off.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == "tx.chat")
        .unwrap()
        .settings
        .insert("enabled".into(), false.into());
    assert_eq!(c.enable_plugin(&mut off, &id), Err(Refusal::Off));
    c.enable_plugin(&mut p, &id).unwrap();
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
        let entry = example(&c);
        let (p, id, out) = turned_on(&c, &entry);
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
            assert_eq!(branch.run("cue"), Err(Fault::Rewired));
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
    let entry = example(&c);
    let (p, _, _) = turned_on(&c, &entry);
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
    let entry = example(&c);
    let path = c.plugin_root().join(&entry.installation);
    fs::remove_dir_all(&path).unwrap();
    fs::write(&path, "blocked").unwrap();
    assert!(c.install_plugin(&Candidate::example(), Some(&entry)).is_err());
    let listed = c.plugins().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].manifest.id, entry.manifest.id);
    assert_eq!(listed[0].installation, entry.installation);
    fs::remove_file(path).unwrap();
    let new = c.install_plugin(&Candidate::example(), Some(&entry)).unwrap().entry;
    assert_eq!(c.plugins().unwrap(), [new]);
}

/// A saved workflow of plugins alone, `from` → plugin → `to` for each route. Answers the plugins.
fn routed(core: &Core, entry: &Entry, routes: &[(&str, &str)]) -> (Project, Vec<String>) {
    let mut p = core.default_project().duplicate("Routes".into());
    p.graph = Default::default();
    let mut plugins = Vec::new();
    for (row, (from, to)) in routes.iter().enumerate() {
        let y = row as i32 * 200;
        let mut from = (p.graph.add_node(from, [0, y]).unwrap(), "text");
        if p.graph.nodes.iter().any(|n| n.id == from.0 && matches!(n.kind.as_str(), "core.mic" | "core.speaker")) {
            let asr = p.graph.add_node("core.asr", [100, y]).unwrap();
            p.graph.connect_ports(&from.0, "audio", &asr, "audio").unwrap();
            from.0 = asr;
        }
        let plugin = p.graph.add_node("core.plugin", [200, y]).unwrap();
        let to = p.graph.add_node(to, [400, y]).unwrap();
        p.graph.connect_ports(&from.0, from.1, &plugin, "text").unwrap();
        p.graph.connect_ports(&plugin, "text", &to, "text").unwrap();
        let sink = p.graph.nodes.iter_mut().find(|n| n.id == to).unwrap();
        if sink.kind == "core.chatbox" {
            sink.confirm_consent();
            p.graph.set_node_enabled(&to, true).unwrap();
        }
        entry.bind(&mut p, &plugin).unwrap();
        plugins.push(plugin);
    }
    (core.save_project(p).unwrap(), plugins)
}

#[test]
fn plugin_on_both_sides_of_a_workflow_is_told() {
    const HEARD: (&str, &str) = ("core.speaker", "core.file.srt");
    const READ: (&str, &str) = ("core.ocr", "core.file.txt");
    const SPOKEN: (&str, &str) = ("core.mic", "core.file.srt");
    const SENT: (&str, &str) = ("core.chat", "core.chatbox");
    for (first, second, crosses) in [
        (HEARD, SENT, true),
        (SENT, HEARD, true),
        (READ, SENT, true),
        (SPOKEN, SENT, false),
        (HEARD, READ, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = example(&c);
        let (mut p, ids) = routed(&c, &entry, &[first, second]);
        c.enable_plugin(&mut p, &ids[0]).unwrap();
        assert!(p.plugin_crossings().is_empty(), "the other node is off");
        c.enable_plugin(&mut p, &ids[1]).unwrap();
        let told = p.plugin_crossings();
        assert_eq!(told.len(), if crosses { 2 } else { 0 }, "{first:?} {second:?}");
        p.graph.set_node_enabled(&ids[0], false).unwrap();
        assert!(p.plugin_crossings().is_empty());
    }
}

#[test]
fn plugin_nodes_of_one_program_run_in_folders_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);
    let (mut p, ids) = routed(&c, &entry, &[("core.ocr", "core.file.srt"), ("core.chat", "core.chatbox")]);
    for id in &ids {
        c.enable_plugin(&mut p, id).unwrap();
    }
    let p = c.save_project(p).unwrap();
    let folders: Vec<_> = ids.iter().map(|id| work(&c, &p, id)).collect();
    assert_ne!(folders[0], folders[1]);
    for ((source, sink), folder) in [("ocr", "core.file.srt"), ("chat", "core.chatbox")].into_iter().zip(&folders) {
        assert!(!folder.exists());
        assert_eq!(c.plugin_branch(&p, source, sink).unwrap().run("text").unwrap(), "[ASTAROT] text");
        assert!(folder.is_dir());
    }
    c.remove_plugin(&entry).unwrap();
    assert!(folders.iter().all(|folder| !folder.exists()));
}

#[test]
fn plugin_node_that_takes_the_id_of_a_receiving_one_does_not_get_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);
    let (mut p, ids) = routed(&c, &entry, &[("core.ocr", "core.file.srt")]);
    c.enable_plugin(&mut p, &ids[0]).unwrap();
    let received = work(&c, &p, &ids[0]);
    p.graph = Default::default();
    let [chat, id, out] = ["core.chat", "core.plugin", "core.chatbox"].map(|kind| p.graph.add_node(kind, [0, 0]).unwrap());
    assert_eq!(id, ids[0], "the ID of a deleted node is used again");
    p.graph.connect_ports(&chat, "text", &id, "text").unwrap();
    p.graph.connect_ports(&id, "text", &out, "text").unwrap();
    p.graph.nodes.iter_mut().find(|n| n.id == out).unwrap().confirm_consent();
    p.graph.set_node_enabled(&out, true).unwrap();
    entry.bind(&mut p, &id).unwrap();
    c.enable_plugin(&mut p, &id).unwrap();
    assert_ne!(work(&c, &p, &id), received);
}

#[test]
fn plugin_that_cannot_run_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);
    let (saved, ids) = routed(&c, &entry, &[("core.chat", "core.file.srt")]);
    let id = &ids[0];
    let of = |p: &Project, kind: &str| p.graph.nodes.iter().find(|n| n.kind == kind).unwrap().id.clone();
    let (input, output) = (of(&saved, "core.chat"), of(&saved, "core.file.srt"));
    let why = |change: &dyn Fn(&mut Project)| {
        let mut p = saved.clone();
        change(&mut p);
        let before = p.clone();
        let refused = c.enable_plugin(&mut p, id).err();
        assert!(refused.is_none() || p == before, "a refusal leaves the draft as it was");
        refused
    };
    let rewire = |p: &mut Project, kind: &str| {
        p.graph.disconnect_edge(id, "text", &output, "text").unwrap();
        let to = p.graph.add_node(kind, [900, 0]).unwrap();
        p.graph.connect_ports(id, "text", &to, "text").unwrap();
        to
    };
    assert_eq!(why(&|_| ()), None);
    assert_eq!(why(&|p| p.revision = 0), None, "a workflow that is not saved yet");
    assert_eq!(why(&|p| drop(p.graph.disconnect_edge(&input, "text", id, "text"))), Some(Refusal::NoInput));
    assert_eq!(why(&|p| drop(p.graph.disconnect_edge(id, "text", &output, "text"))), Some(Refusal::NoOutput));
    assert_eq!(why(&|p| drop(p.graph.set_node_enabled(&input, false))), Some(Refusal::Off));
    assert_eq!(why(&|p| drop(rewire(p, "core.caption"))), None, "Tier 2 allows plugins before captions");
    assert_eq!(why(&|p| drop(rewire(p, "core.glossary"))), Some(Refusal::Output));
    assert_eq!(why(&|p| drop(rewire(p, "core.plugin"))), Some(Refusal::Output));
    assert_eq!(why(&|p| drop(rewire(p, "core.chatbox"))), Some(Refusal::Chatbox));
    let same = |p: &mut Project| {
        let other = p.graph.add_node("core.file.srt", [900, 0]).unwrap();
        p.graph.connect_ports(&input, "text", &other, "text").unwrap();
    };
    assert_eq!(why(&same), Some(Refusal::SameOutput));
    let node = |p: &mut Project, key: &str, value: &str| {
        let node = p.graph.nodes.iter_mut().find(|n| &n.id == id).unwrap();
        node.settings.insert(key.into(), json!(value));
    };
    assert_eq!(why(&|p| node(p, "pluginId", "unknown")), Some(Refusal::Missing));
    assert_eq!(why(&|p| node(p, "command", "other")), Some(Refusal::Program));
    assert_eq!(why(&|p| node(p, "pluginNodeId", "extra")), Some(Refusal::Program));
}

#[cfg(unix)]
#[test]
fn v2_multi_node_plugin_sends_declared_node_id_and_preserves_v1_compat() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let plugin_src = tempfile::tempdir().unwrap();
    let manifest = json!({
        "id": "org.example.v2tools",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "v2tools",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {
                "id": "prefix",
                "name": "Prefix",
                "description": "Adds [PRE]",
                "category": "transform",
                "kind": "text.final"
            },
            {
                "id": "suffix",
                "name": "Suffix",
                "description": "Adds [SUF]",
                "category": "extension",
                "kind": "text.final"
            }
        ]
    });
    fs::write(plugin_src.path().join("plugin.json"), manifest.to_string()).unwrap();
    fs::write(
        plugin_src.path().join("v2tools"),
        r#"#!/bin/sh
line=$(/bin/cat)
case "$line" in
  *'"node":"prefix"'*) printf '{"text":"[PRE] ok"}\n' ;;
  *'"node":"suffix"'*) printf '{"text":"ok [SUF]"}\n' ;;
  *) exit 2 ;;
esac
"#,
    )
    .unwrap();
    let v2 = c
        .install_plugin(&Candidate::read(plugin_src.path()).unwrap(), None)
        .unwrap()
        .entry;

    let mut p = c.default_project().duplicate("V2Multi".into());
    p.graph = Default::default();
    let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let n_pre = p.graph.add_node("core.plugin", [200, 0]).unwrap();
    let srt = p.graph.add_node("core.file.srt", [400, 0]).unwrap();
    p.graph.connect_ports(&chat, "text", &n_pre, "text").unwrap();
    p.graph.connect_ports(&n_pre, "text", &srt, "text").unwrap();

    let ocr = p.graph.add_node("core.ocr", [0, 200]).unwrap();
    let n_suf = p.graph.add_node("core.plugin", [200, 200]).unwrap();
    let txt = p.graph.add_node("core.file.txt", [400, 200]).unwrap();
    p.graph.connect_ports(&ocr, "text", &n_suf, "text").unwrap();
    p.graph.connect_ports(&n_suf, "text", &txt, "text").unwrap();

    // Binding unknown declared node or omitting it fails cleanly.
    assert!(v2.bind_node(&mut p, &n_pre, None).is_err());
    assert!(v2.bind_node(&mut p, &n_pre, Some("missing")).is_err());

    v2.bind_node(&mut p, &n_pre, Some("prefix")).unwrap();
    v2.bind_node(&mut p, &n_suf, Some("suffix")).unwrap();
    assert_eq!(p.graph.requires.plugins[0].protocol_major, 2);
    c.enable_plugin(&mut p, &n_pre).unwrap();
    c.enable_plugin(&mut p, &n_suf).unwrap();

    // Persistence keeps kind = "core.plugin" and settings.pluginNodeId, and restores both on.
    let saved = c.save_project(p).unwrap();
    let reloaded = c.saved_projects().remove(0);
    assert!(reloaded.graph.node_is_enabled_in_graph(&n_pre));
    assert!(reloaded.graph.node_is_enabled_in_graph(&n_suf));
    assert_eq!(
        reloaded.graph.nodes.iter().find(|n| n.id == n_pre).unwrap().settings["pluginNodeId"],
        "prefix"
    );
    assert_eq!(
        reloaded.graph.nodes.iter().find(|n| n.id == n_suf).unwrap().settings["pluginNodeId"],
        "suffix"
    );
    assert!(c.select_project(saved.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&saved, "chat", "core.file.srt").unwrap().run("hi").unwrap(),
        "[PRE] ok"
    );
    assert_eq!(
        c.plugin_branch(&saved, "ocr", "core.file.txt").unwrap().run("hi").unwrap(),
        "ok [SUF]"
    );

    // Mutating pluginNodeId to an undeclared node refuses execution.
    let mut bad = saved.clone();
    bad.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == n_pre)
        .unwrap()
        .settings
        .insert("pluginNodeId".into(), json!("gone"));
    assert_eq!(c.enable_plugin(&mut bad, &n_pre), Err(Refusal::Program));

    // v1 plugin still runs with {"text":"..."} (no "node" or "params" key) alongside v2.
    let v1_dir = tempfile::tempdir().unwrap();
    let v1 = script(&c, v1_dir.path(), r#"echo '{"text":"[V1] ok"}'"#);
    let (mut p1, id1, _) = wired(&c, &v1);
    c.enable_plugin(&mut p1, &id1).unwrap();
    let p1 = c.save_project(p1).unwrap();
    assert!(c.select_project(p1.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&p1, "chat", "core.file.srt").unwrap().run("hi").unwrap(),
        "[V1] ok"
    );
}

#[cfg(unix)]
#[test]
fn v2_different_declared_nodes_of_same_program_still_trigger_crossing_warning() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let plugin_src = tempfile::tempdir().unwrap();
    let manifest = json!({
        "id": "org.example.v2cross",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "v2cross",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {"id": "recv", "name": "Recv", "description": "", "category": "extension", "kind": "text.final"},
            {"id": "send", "name": "Send", "description": "", "category": "extension", "kind": "text.final"}
        ]
    });
    fs::write(plugin_src.path().join("plugin.json"), manifest.to_string()).unwrap();
    fs::write(plugin_src.path().join("v2cross"), "#!/bin/sh\n/bin/cat >/dev/null\necho '{\"text\":\"ok\"}'\n").unwrap();
    let v2 = c
        .install_plugin(&Candidate::read(plugin_src.path()).unwrap(), None)
        .unwrap()
        .entry;

    let mut p = c.default_project().duplicate("CrossV2".into());
    p.graph = Default::default();
    let [ocr, n_recv, srt] = ["core.ocr", "core.plugin", "core.file.srt"].map(|k| p.graph.add_node(k, [0, 0]).unwrap());
    p.graph.connect_ports(&ocr, "text", &n_recv, "text").unwrap();
    p.graph.connect_ports(&n_recv, "text", &srt, "text").unwrap();
    let [chat, n_send, box_out] = ["core.chat", "core.plugin", "core.chatbox"].map(|k| p.graph.add_node(k, [0, 200]).unwrap());
    p.graph.connect_ports(&chat, "text", &n_send, "text").unwrap();
    p.graph.connect_ports(&n_send, "text", &box_out, "text").unwrap();
    p.graph.nodes.iter_mut().find(|n| n.id == box_out).unwrap().confirm_consent();
    p.graph.set_node_enabled(&box_out, true).unwrap();

    v2.bind_node(&mut p, &n_recv, Some("recv")).unwrap();
    v2.bind_node(&mut p, &n_send, Some("send")).unwrap();
    c.enable_plugin(&mut p, &n_recv).unwrap();
    c.enable_plugin(&mut p, &n_send).unwrap();
    assert_eq!(p.plugin_crossings().len(), 2);
}

#[test]
fn example_plugin_applies_declared_params_per_workflow_without_repermission() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);
    assert_eq!(entry.manifest.protocol, 2);
    assert_eq!(entry.manifest.nodes.len(), 1);
    assert_eq!(entry.manifest.nodes[0].params.len(), 4);

    let (mut p1, id1, _) = turned_on(&c, &entry);
    // Default params keep "[ASTAROT] " prefix.
    assert!(c.select_project(p1.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&p1, "chat", "core.file.srt").unwrap().run("hello").unwrap(),
        "[ASTAROT] hello"
    );

    // Edit params on workflow 1: no re-permission required, and saving does not set Fault::Rewired.
    assert!(p1.set_plugin_param(&id1, &entry, "prefix", json!("[W1] ")).unwrap());
    assert!(p1.set_plugin_param(&id1, &entry, "repeat", json!(2)).unwrap());
    assert!(p1.set_plugin_param(&id1, &entry, "uppercase", json!(true)).unwrap());
    assert!(p1.set_plugin_param(&id1, &entry, "position", json!("start")).unwrap() == false);
    // Out-of-range / wrong-type / undeclared params are rejected cleanly.
    assert!(p1.set_plugin_param(&id1, &entry, "repeat", json!(99)).is_err());
    assert!(p1.set_plugin_param(&id1, &entry, "position", json!("middle")).is_err());
    assert!(p1.set_plugin_param(&id1, &entry, "undeclared", json!("x")).is_err());

    let p1 = c.save_project(p1).unwrap();
    assert_eq!(c.plugin_fault(p1.id, &id1), None);
    assert!(c.select_project(p1.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&p1, "chat", "core.file.srt").unwrap().run("hello").unwrap(),
        "[W1] [W1] HELLO"
    );

    // Workflow 2 holds independent parameter values for the same registered plugin.
    let (mut p2, id2, _) = wired(&c, &entry);
    c.enable_plugin(&mut p2, &id2).unwrap();
    assert!(p2.set_plugin_param(&id2, &entry, "prefix", json!(" [END]")).unwrap());
    assert!(p2.set_plugin_param(&id2, &entry, "position", json!("end")).unwrap());
    let p2 = c.save_project(p2).unwrap();
    assert!(c.select_project(p2.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&p2, "chat", "core.file.srt").unwrap().run("hello").unwrap(),
        "hello [END]"
    );

    // Workflow 1 still keeps its own saved params after reload.
    let reloaded_p1 = c.saved_projects().into_iter().find(|p| p.id == p1.id).unwrap();
    assert!(c.select_project(reloaded_p1.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&reloaded_p1, "chat", "core.file.srt").unwrap().run("hello").unwrap(),
        "[W1] [W1] HELLO"
    );

    // Resetting restores defaults.
    let mut reset = reloaded_p1;
    assert!(reset.reset_plugin_params(&id1));
    let reset = c.save_project(reset).unwrap();
    assert!(c.select_project(reset.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&reset, "chat", "core.file.srt").unwrap().run("hello").unwrap(),
        "[ASTAROT] hello"
    );
}

#[cfg(unix)]
#[test]
fn secrets_and_common_settings_never_reach_plugin_params_or_env() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    // Seed app secrets and common settings in core config.
    c.config()
        .set(
            "AUTH_KEYS",
            json!({
                "OpenAI_API": "sk-test-openai-secret-999",
                "DeepL_API": "deepl-secret-888",
                "Gemini_API": "gemini-secret-777"
            }),
        )
        .unwrap();
    c.config().set("WEBSOCKET_AUTH_TOKEN", json!("ws-secret-token-666")).unwrap();
    c.config().set("OSC_IP_ADDRESS", json!("127.0.0.1")).unwrap();
    c.config().set("MIC_WORD_FILTER", json!(["forbidden-secret-word"])).unwrap();

    let src = tempfile::tempdir().unwrap();
    let manifest = json!({
        "id": "org.example.boundary",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "inspect",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [{
            "id": "inspect",
            "name": "Inspect",
            "kind": "text.final",
            "params": [
                {"key": "tag", "label": "Tag", "type": "string", "default": "ok"},
                {"key": "int_val", "label": "Int", "type": "int", "default": 7, "min": 0, "max": 10},
                {"key": "float_val", "label": "Float", "type": "float", "default": 0.5, "min": 0.0, "max": 1.0},
                {"key": "flag", "label": "Flag", "type": "bool", "default": true},
                {"key": "mode", "label": "Mode", "type": "select", "default": "fast", "options": [{"value": "fast", "label": "Fast"}, {"value": "slow", "label": "Slow"}]}
            ]
        }]
    });
    fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
    fs::write(
        src.path().join("inspect"),
        "#!/bin/sh\n/bin/cat > raw_stdin.json\n/usr/bin/env > raw_env.txt\nprintf '{\"text\":\"checked\"}\\n'\n",
    )
    .unwrap();
    let entry = c.install_plugin(&Candidate::read(src.path()).unwrap(), None).unwrap().entry;
    let (mut p, id, _) = turned_on(&c, &entry);

    // Inject undeclared keys into node.settings and node.settings["pluginParams"].
    let node = p.graph.nodes.iter_mut().find(|n| n.id == id).unwrap();
    node.settings.insert("OPENAI_API_KEY".into(), json!("leaked-node-setting"));
    node.settings.insert(
        "pluginParams".into(),
        json!({
            "tag": "custom",
            "api_key": "injected-secret",
            "OPENAI_API_KEY": "injected-openai",
            "token": "injected-token"
        }),
    );
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&p, "chat", "core.file.srt").unwrap().run("hello").unwrap(),
        "checked"
    );

    let work_dir = work(&c, &p, &id);
    let raw_stdin = fs::read_to_string(work_dir.join("raw_stdin.json")).unwrap();
    let raw_env = fs::read_to_string(work_dir.join("raw_env.txt")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw_stdin).unwrap();
    assert_eq!(
        parsed,
        json!({
            "text": "hello",
            "node": "inspect",
            "params": {
                "flag": true,
                "float_val": 0.5,
                "int_val": 7,
                "mode": "fast",
                "tag": "custom"
            }
        })
    );
    for forbidden in [
        "sk-test-openai-secret-999",
        "deepl-secret-888",
        "gemini-secret-777",
        "ws-secret-token-666",
        "forbidden-secret-word",
        "leaked-node-setting",
        "injected-secret",
        "injected-openai",
        "injected-token",
        "OPENAI_API_KEY",
        "WEBSOCKET_AUTH_TOKEN",
        "OSC_IP_ADDRESS",
    ] {
        assert!(!raw_stdin.contains(forbidden), "stdin leaked {forbidden}: {raw_stdin}");
        assert!(!raw_env.contains(forbidden), "env leaked {forbidden}: {raw_env}");
    }
    assert!(
        raw_env
            .lines()
            .all(|line| line.starts_with("PWD=") || line.starts_with("SHLVL=") || line.starts_with("_=")),
        "unexpected inherited env vars: {raw_env}"
    );
}

#[cfg(unix)]
#[test]
fn directory_package_plugin_reads_bundled_dictionary_and_stops_on_tamper() {
    use sha2::{Digest, Sha256};

    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let src = tempfile::tempdir().unwrap();
    let dict = b"replaced-from-dict";
    let dict_hash: String = Sha256::digest(dict).iter().map(|b| format!("{b:02x}")).collect();
    fs::create_dir_all(src.path().join("data")).unwrap();
    fs::write(src.path().join("data/word.txt"), dict).unwrap();
    let manifest = json!({
        "id": "org.example.dict",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "dict_plugin",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [{"id": "lookup", "name": "Lookup", "kind": "text.final"}],
        "files": [{"path": "data/word.txt", "sha256": dict_hash}]
    });
    fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
    fs::write(
        src.path().join("dict_plugin"),
        "#!/bin/sh\n/bin/cat >/dev/null\nword=$(/bin/cat \"$ASTAROT_PLUGIN_FILES_DIR/data/word.txt\")\nprintf '{\"text\":\"%s\"}\\n' \"$word\"\n",
    )
    .unwrap();
    let entry = c.install_plugin(&Candidate::read(src.path()).unwrap(), None).unwrap().entry;
    let (p, _, _) = turned_on(&c, &entry);
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&p, "chat", "core.file.srt").unwrap().run("hi").unwrap(),
        "replaced-from-dict"
    );

    // Tampering with the installed bundled file fails closed before launch.
    let installed_dict = c
        .plugin_root()
        .join(&entry.installation)
        .join("files/data/word.txt");
    fs::write(&installed_dict, b"tampered").unwrap();
    assert_eq!(
        c.plugin_branch(&p, "chat", "core.file.srt").unwrap().run("hi"),
        Err(Fault::Permission)
    );
}

#[cfg(unix)]
#[test]
fn serial_plugin_chain_runs_up_to_limit_refuses_deeper_and_enforces_cumulative_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let src = tempfile::tempdir().unwrap();
    let manifest = json!({
        "id": "org.example.chain",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "chain_plugin",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {
                "id": "tag",
                "name": "Tag",
                "category": "transform",
                "kind": "text.final",
                "params": [
                    {"key": "suffix", "label": "Suffix", "type": "string", "default": "+"}
                ]
            },
            {
                "id": "slow",
                "name": "Slow",
                "category": "transform",
                "kind": "text.final"
            }
        ]
    });
    fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
    fs::write(
        src.path().join("chain_plugin"),
        "#!/bin/sh\nline=$(/bin/cat)\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"slow\"'; then\n  /bin/sleep 0.2\n  printf '{\"text\":\"slow-ok\"}\\n'\n  exit 0\nfi\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nsuffix=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"suffix\":\"\\([^\"]*\\)\".*/\\1/p')\n[ -z \"$suffix\" ] && suffix='+'\nprintf '{\"text\":\"%s%s\"}\\n' \"$text\" \"$suffix\"\n",
    )
    .unwrap();
    let entry = c.install_plugin(&Candidate::read(src.path()).unwrap(), None).unwrap().entry;

    // 4-stage serial chain (MAX_SERIAL_STAGES) runs in order.
    let mut p = c.default_project().duplicate("serial-4".into());
    p.graph.nodes.clear();
    p.graph.edges.clear();
    let input = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let out = p.graph.add_node("core.file.srt", [1000, 0]).unwrap();
    let mut prev = input.clone();
    let mut stages = Vec::new();
    for (idx, suffix) in ["1", "2", "3", "4"].into_iter().enumerate() {
        let id = p.graph.add_node("core.plugin", [(idx as i32 + 1) * 180, 0]).unwrap();
        entry.bind_node(&mut p, &id, Some("tag")).unwrap();
        p.set_plugin_param(&id, &entry, "suffix", json!(suffix)).unwrap();
        p.graph.connect_ports(&prev, "text", &id, "text").unwrap();
        prev = id.clone();
        stages.push(id);
    }
    p.graph.connect_ports(&prev, "text", &out, "text").unwrap();
    // Turning on stages in reverse order works without deadlock; chain stays inactive until all are on.
    for id in stages.iter().rev() {
        c.enable_plugin(&mut p, id).unwrap();
    }
    assert_eq!(p.graph.max_plugin_chain_depth(), crate::plugin::MAX_SERIAL_STAGES);
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&p, "chat", "core.file.srt").unwrap().run("a").unwrap(),
        "a1234"
    );

    // Adding a 5th serial stage exceeds MAX_SERIAL_STAGES and is refused with Refusal::ChainLimit.
    let mut too_deep = p.clone();
    let extra = too_deep.graph.add_node("core.plugin", [900, 0]).unwrap();
    entry.bind_node(&mut too_deep, &extra, Some("tag")).unwrap();
    too_deep.graph.disconnect_edge(&stages[3], "text", &out, "text").unwrap();
    too_deep.graph.connect_ports(&stages[3], "text", &extra, "text").unwrap();
    too_deep.graph.connect_ports(&extra, "text", &out, "text").unwrap();
    assert_eq!(c.enable_plugin(&mut too_deep, &extra), Err(Refusal::ChainLimit));
    assert_eq!(too_deep.plugin_refusal(&stages[0]), Some(Refusal::ChainLimit));

    // Cumulative chain timeout stops stage 2 when shared budget is exhausted.
    let mut slow_p = c.default_project().duplicate("budget".into());
    slow_p.graph.nodes.clear();
    slow_p.graph.edges.clear();
    let s_in = slow_p.graph.add_node("core.chat", [0, 0]).unwrap();
    let s1 = slow_p.graph.add_node("core.plugin", [200, 0]).unwrap();
    let s2 = slow_p.graph.add_node("core.plugin", [400, 0]).unwrap();
    let s_out = slow_p.graph.add_node("core.file.srt", [600, 0]).unwrap();
    for id in [&s1, &s2] {
        entry.bind_node(&mut slow_p, id, Some("slow")).unwrap();
    }
    slow_p.graph.connect_ports(&s_in, "text", &s1, "text").unwrap();
    slow_p.graph.connect_ports(&s1, "text", &s2, "text").unwrap();
    slow_p.graph.connect_ports(&s2, "text", &s_out, "text").unwrap();
    c.enable_plugin(&mut slow_p, &s1).unwrap();
    c.enable_plugin(&mut slow_p, &s2).unwrap();
    let slow_p = c.save_project(slow_p).unwrap();
    assert!(c.select_project(slow_p.clone(), c.delivery_epoch()));
    let branch = c.plugin_branch(&slow_p, "chat", "core.file.srt").unwrap();
    assert_eq!(
        branch.run_with_budget("go", Duration::from_millis(280)),
        Err(Fault::Timeout)
    );
    assert_eq!(c.plugin_fault(slow_p.id, &s2), Some(Fault::Timeout));

    // Translated SRT recording worker also honors the remaining cumulative chain budget.
    let mut srt_p = c.default_project().duplicate("budget-translated-srt".into());
    srt_p.graph.nodes.clear();
    srt_p.graph.edges.clear();
    let t_in = srt_p.graph.add_node("core.chat", [0, 0]).unwrap();
    let tr_node = srt_p.graph.add_node("core.translate", [200, 0]).unwrap();
    let t_s1 = srt_p.graph.add_node("core.plugin", [400, 0]).unwrap();
    let t_s2 = srt_p.graph.add_node("core.plugin", [600, 0]).unwrap();
    let t_out = srt_p.graph.add_node("core.file.translated_srt", [800, 0]).unwrap();
    for id in [&t_s1, &t_s2] {
        entry.bind_node(&mut srt_p, id, Some("slow")).unwrap();
    }
    srt_p.graph.connect_ports(&t_in, "text", &tr_node, "text").unwrap();
    srt_p.graph.connect_ports(&tr_node, "text", &t_s1, "text").unwrap();
    srt_p.graph.connect_ports(&t_s1, "text", &t_s2, "text").unwrap();
    srt_p.graph.connect_ports(&t_s2, "text", &t_out, "text").unwrap();
    c.enable_plugin(&mut srt_p, &t_s1).unwrap();
    c.enable_plugin(&mut srt_p, &t_s2).unwrap();
    let srt_p = c.save_project(srt_p).unwrap();
    assert!(c.select_project(srt_p.clone(), c.delivery_epoch()));
    let srt_branch = c.plugin_branch(&srt_p, "chat", "core.file.translated_srt").unwrap();
    assert_eq!(
        srt_branch.run_with_cache_and_budget("go", Duration::from_millis(280), None),
        Err(Fault::Timeout)
    );
    assert_eq!(c.plugin_fault(srt_p.id, &t_s2), Some(Fault::Timeout));
}

#[cfg(unix)]
#[test]
fn output_only_sink_plugin_runs_and_enforces_safety_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let src = tempfile::tempdir().unwrap();
    let sink_log = dir.path().join("sink-received.txt");
    let manifest = json!({
        "id": "org.example.sink",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "sink_plugin",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {"id": "prefix", "name": "Prefix", "category": "transform", "kind": "text.final"},
            {"id": "audit_sink", "name": "Audit Sink", "category": "sink", "kind": "text.sink"}
        ]
    });
    fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
    fs::write(
        src.path().join("sink_plugin"),
        format!(
            "#!/bin/sh\nline=$(/bin/cat)\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"audit_sink\"'; then\n  printf '%s\\n' \"$line\" >> '{}'\n  printf '{{}}\\n'\n  exit 0\nfi\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nprintf '{{\"text\":\"[X]%s\"}}\\n' \"$text\"\n",
            sink_log.display()
        ),
    )
    .unwrap();
    let entry = c.install_plugin(&Candidate::read(src.path()).unwrap(), None).unwrap().entry;

    // Transform -> Sink chain on receiving side (speaker -> asr) works, and sink refuses outgoing edges.
    let mut p = c.default_project().duplicate("sink-chain".into());
    p.graph.nodes.clear();
    p.graph.edges.clear();
    let speaker = p.graph.add_node("core.speaker", [0, 0]).unwrap();
    let asr = p.graph.add_node("core.asr.speechcpp", [150, 0]).unwrap();
    let xform = p.graph.add_node("core.plugin", [350, 0]).unwrap();
    let sink = p.graph.add_node("core.plugin", [550, 0]).unwrap();
    entry.bind_node(&mut p, &xform, Some("prefix")).unwrap();
    entry.bind_node(&mut p, &sink, Some("audit_sink")).unwrap();
    p.graph.connect_ports(&speaker, "audio", &asr, "audio").unwrap();
    p.graph.connect_ports(&asr, "text", &xform, "text").unwrap();
    p.graph.connect_ports(&xform, "text", &sink, "text").unwrap();
    c.enable_plugin(&mut p, &xform).unwrap();
    c.enable_plugin(&mut p, &sink).unwrap();
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    let sinks = c.plugin_sinks(&p, "speaker");
    assert_eq!(sinks.len(), 1);
    assert!(!sinks[0].after_translate);
    sinks[0].branch.run_sink("heard").unwrap();
    let logged = fs::read_to_string(&sink_log).unwrap();
    assert!(logged.contains("\"[X]heard\""), "sink received transformed text: {logged}");
    assert!(logged.contains("\"node\":\"audit_sink\""), "{logged}");

    // Wiring an output edge out of a text.sink node is blocked at connect_ports (no output port)
    // and also refused by Route with Refusal::Output as defense-in-depth.
    let mut bad_sink = p.clone();
    let srt = bad_sink.graph.add_node("core.file.srt", [750, 0]).unwrap();
    assert!(matches!(
        bad_sink.graph.connect_ports(&sink, "text", &srt, "text"),
        Err(super::free_graph::GraphEditError::UnknownPort { .. })
    ));
    bad_sink.graph.edges.push(super::free_graph::GraphEdge {
        from: [sink.clone(), "text".into()],
        to: [srt.clone(), "text".into()],
        enabled: None,
    });
    assert_eq!(bad_sink.plugin_refusal(&sink), Some(Refusal::Output));

    // Multi-hop safety: speaker -> p1 -> p2 -> confirmed chatbox is still refused with Refusal::Received,
    // and chat -> p1 -> p2 -> unconfirmed chatbox is refused with Refusal::Chatbox.
    let mut recv_chatbox = c.default_project().duplicate("recv-chain".into());
    recv_chatbox.graph.nodes.clear();
    recv_chatbox.graph.edges.clear();
    let spk = recv_chatbox.graph.add_node("core.speaker", [0, 0]).unwrap();
    let spk_asr = recv_chatbox.graph.add_node("core.asr.speechcpp", [120, 0]).unwrap();
    let p1 = recv_chatbox.graph.add_node("core.plugin", [260, 0]).unwrap();
    let p2 = recv_chatbox.graph.add_node("core.plugin", [420, 0]).unwrap();
    let cb = recv_chatbox.graph.add_node("core.chatbox", [600, 0]).unwrap();
    let cb_node = recv_chatbox.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
    cb_node.confirm_consent();
    cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
    entry.bind_node(&mut recv_chatbox, &p1, Some("prefix")).unwrap();
    entry.bind_node(&mut recv_chatbox, &p2, Some("prefix")).unwrap();
    recv_chatbox.graph.connect_ports(&spk, "audio", &spk_asr, "audio").unwrap();
    recv_chatbox.graph.connect_ports(&spk_asr, "text", &p1, "text").unwrap();
    recv_chatbox.graph.connect_ports(&p1, "text", &p2, "text").unwrap();
    assert!(matches!(
        recv_chatbox.graph.connect_ports(&p2, "text", &cb, "text"),
        Err(super::free_graph::GraphEditError::PrivateSourceToPublicSink { .. })
    ));
    // Defense-in-depth: even if an external file injects the edge, Route refuses with Received.
    recv_chatbox.graph.edges.push(super::free_graph::GraphEdge {
        from: [p2.clone(), "text".into()],
        to: [cb.clone(), "text".into()],
        enabled: None,
    });
    assert_eq!(c.enable_plugin(&mut recv_chatbox, &p1), Err(Refusal::Received));
    assert_eq!(c.enable_plugin(&mut recv_chatbox, &p2), Err(Refusal::Received));

    let mut unconfirmed = c.default_project().duplicate("unconfirmed-chain".into());
    unconfirmed.graph.nodes.clear();
    unconfirmed.graph.edges.clear();
    let ch = unconfirmed.graph.add_node("core.chat", [0, 0]).unwrap();
    let u1 = unconfirmed.graph.add_node("core.plugin", [200, 0]).unwrap();
    let u2 = unconfirmed.graph.add_node("core.plugin", [400, 0]).unwrap();
    let ucb = unconfirmed.graph.add_node("core.chatbox", [600, 0]).unwrap();
    entry.bind_node(&mut unconfirmed, &u1, Some("prefix")).unwrap();
    entry.bind_node(&mut unconfirmed, &u2, Some("prefix")).unwrap();
    unconfirmed.graph.connect_ports(&ch, "text", &u1, "text").unwrap();
    unconfirmed.graph.connect_ports(&u1, "text", &u2, "text").unwrap();
    unconfirmed.graph.connect_ports(&u2, "text", &ucb, "text").unwrap();
    assert_eq!(c.enable_plugin(&mut unconfirmed, &u1), Err(Refusal::Chatbox));
    assert_eq!(c.enable_plugin(&mut unconfirmed, &u2), Err(Refusal::Chatbox));
}

#[cfg(unix)]
#[test]
fn disabled_sibling_branch_incomplete_recording_chain_and_midchain_rewire_are_safe() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let src = tempfile::tempdir().unwrap();
    let sink_log = dir.path().join("sink-out.txt");
    let manifest = json!({
        "id": "org.example.reviewfixes",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "review_plugin",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {"id": "step", "name": "Step", "category": "transform", "kind": "text.final"},
            {"id": "sink", "name": "Sink", "category": "sink", "kind": "text.sink"}
        ]
    });
    fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
    fs::write(
        src.path().join("review_plugin"),
        format!(
            "#!/bin/sh\nline=$(/bin/cat)\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"sink\"'; then\n  printf '%s\\n' \"$line\" >> '{}'\n  printf '{{}}\\n'\n  exit 0\nfi\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nprintf '{{\"text\":\"[R]%s\"}}\\n' \"$text\"\n",
            sink_log.display()
        ),
    )
    .unwrap();
    let entry = c.install_plugin(&Candidate::read(src.path()).unwrap(), None).unwrap().entry;

    // 1. Disabling one outgoing sibling edge (P -> S2) must keep P -> S1 live;
    //    disabling all outgoing edges still refuses P with Refusal::Off.
    let mut p = c.default_project().duplicate("sibling-off".into());
    p.graph.nodes.clear();
    p.graph.edges.clear();
    let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let xform = p.graph.add_node("core.plugin", [200, 0]).unwrap();
    let s1 = p.graph.add_node("core.plugin", [400, 0]).unwrap();
    let s2 = p.graph.add_node("core.plugin", [400, 150]).unwrap();
    entry.bind_node(&mut p, &xform, Some("step")).unwrap();
    entry.bind_node(&mut p, &s1, Some("sink")).unwrap();
    entry.bind_node(&mut p, &s2, Some("sink")).unwrap();
    p.graph.connect_ports(&chat, "text", &xform, "text").unwrap();
    p.graph.connect_ports(&xform, "text", &s1, "text").unwrap();
    p.graph.connect_ports(&xform, "text", &s2, "text").unwrap();
    c.enable_plugin(&mut p, &xform).unwrap();
    c.enable_plugin(&mut p, &s1).unwrap();
    c.enable_plugin(&mut p, &s2).unwrap();
    // Turn off edge xform -> s2 only.
    for e in &mut p.graph.edges {
        if e.from[0] == xform && e.to[0] == s2 {
            e.enabled = Some(false);
        }
    }
    p.sync_runtime_from_graph();
    assert_eq!(p.plugin_refusal(&xform), None);
    let live_sinks = c.plugin_sinks(&p, "chat");
    assert_eq!(live_sinks.len(), 1);
    live_sinks[0].branch.run_sink("ok").unwrap();
    assert!(fs::read_to_string(&sink_log).unwrap().contains("[R]ok"));
    let _ = fs::remove_file(&sink_log);
    // Turning off the remaining edge xform -> s1 refuses xform with Refusal::Off.
    for e in &mut p.graph.edges {
        if e.from[0] == xform && e.to[0] == s1 {
            e.enabled = Some(false);
        }
    }
    assert_eq!(p.plugin_refusal(&xform), Some(Refusal::Off));

    // 2. Incomplete serial recording chain (disabled upstream OR disabled downstream plugin)
    //    must NOT turn on the non-canonical TXT recording bit.
    let mut rec = c.default_project().duplicate("incomplete-rec".into());
    rec.graph.nodes.clear();
    rec.graph.edges.clear();
    let r_chat = rec.graph.add_node("core.chat", [0, 0]).unwrap();
    let r_p = rec.graph.add_node("core.plugin", [200, 0]).unwrap();
    let r_q = rec.graph.add_node("core.plugin", [400, 0]).unwrap();
    let r_txt = rec.graph.add_node("core.file.txt", [600, 0]).unwrap();
    entry.bind_node(&mut rec, &r_p, Some("step")).unwrap();
    entry.bind_node(&mut rec, &r_q, Some("step")).unwrap();
    rec.graph.connect_ports(&r_chat, "text", &r_p, "text").unwrap();
    rec.graph.connect_ports(&r_p, "text", &r_q, "text").unwrap();
    rec.graph.connect_ports(&r_q, "text", &r_txt, "text").unwrap();
    // Only Q enabled (P disabled): TXT bit must stay 0.
    c.enable_plugin(&mut rec, &r_q).unwrap();
    assert_eq!(rec.files[1] & super::files::TXT, 0, "disabled upstream P must not enable TXT bit");
    // Now enable P and disable Q: TXT bit must stay 0.
    c.enable_plugin(&mut rec, &r_p).unwrap();
    rec.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == r_q)
        .unwrap()
        .settings
        .insert("enabled".into(), json!(false));
    rec.sync_runtime_from_graph();
    assert_eq!(rec.files[1] & super::files::TXT, 0, "disabled downstream Q must not enable TXT bit");
    // Both P and Q enabled: TXT bit turns on and plugin_branch resolves both stages.
    c.enable_plugin(&mut rec, &r_q).unwrap();
    assert_ne!(rec.files[1] & super::files::TXT, 0, "full enabled chain enables TXT bit");
    assert!(c.plugin_branch(&rec, "chat", "core.file.txt").is_some());

    // 3. Rewiring/disabling upstream P after P finishes must prevent downstream sink S from spawning.
    let mut mw = c.default_project().duplicate("midchain-rewire".into());
    mw.graph.nodes.clear();
    mw.graph.edges.clear();
    let m_chat = mw.graph.add_node("core.chat", [0, 0]).unwrap();
    let m_p = mw.graph.add_node("core.plugin", [200, 0]).unwrap();
    let m_s = mw.graph.add_node("core.plugin", [400, 0]).unwrap();
    entry.bind_node(&mut mw, &m_p, Some("step")).unwrap();
    entry.bind_node(&mut mw, &m_s, Some("sink")).unwrap();
    mw.graph.connect_ports(&m_chat, "text", &m_p, "text").unwrap();
    mw.graph.connect_ports(&m_p, "text", &m_s, "text").unwrap();
    c.enable_plugin(&mut mw, &m_p).unwrap();
    c.enable_plugin(&mut mw, &m_s).unwrap();
    let mw = c.save_project(mw).unwrap();
    assert!(c.select_project(mw.clone(), c.delivery_epoch()));
    let mut sink_branch = c.plugin_sinks(&mw, "chat").pop().unwrap().branch;
    let c_hook = c.clone();
    let mw_hook = mw.clone();
    let m_p_hook = m_p.clone();
    let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fired_hook = std::sync::Arc::clone(&fired);
    sink_branch.after_exchange = Some(Box::new(move || {
        if !fired_hook.swap(true, std::sync::atomic::Ordering::AcqRel) {
            let mut draft = mw_hook.clone();
            draft
                .graph
                .nodes
                .iter_mut()
                .find(|n| n.id == m_p_hook)
                .unwrap()
                .settings
                .insert("enabled".into(), json!(false));
            draft.sync_runtime_from_graph();
            c_hook.save_project(draft).unwrap();
        }
    }));
    assert_eq!(sink_branch.run_sink("secret"), Err(Fault::Rewired));
    assert!(
        !sink_log.exists(),
        "downstream sink must never spawn after upstream stage was rewired"
    );
}

#[test]
fn disabled_direct_caption_edge_does_not_block_caption_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = c.install_plugin(&Candidate::example(), None).unwrap().entry;
    let mut p = c.default_project().duplicate("disabled-direct-caption".into());
    p.graph.nodes.clear();
    p.graph.edges.clear();
    let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let plugin = p.graph.add_node("core.plugin", [200, 0]).unwrap();
    let caption = p.graph.add_node("core.caption", [400, 0]).unwrap();
    entry.bind(&mut p, &plugin).unwrap();
    p.graph.connect_ports(&chat, "text", &caption, "text").unwrap();
    p.graph.connect_ports(&chat, "text", &plugin, "text").unwrap();
    p.graph.connect_ports(&plugin, "text", &caption, "text").unwrap();
    // Enabled direct edge conflicts with the plugin branch from the same source.
    assert_eq!(c.enable_plugin(&mut p, &plugin), Err(Refusal::SharedOutput));
    // Disabling the direct edge lets the caption plugin enable cleanly.
    p.graph
        .edges
        .iter_mut()
        .find(|e| e.from[0] == chat && e.to[0] == caption)
        .unwrap()
        .enabled = Some(false);
    c.enable_plugin(&mut p, &plugin).unwrap();
    assert!(c.plugin_caption_branch(&p, "chat").is_some());
}

#[cfg(unix)]
#[test]
fn pre_and_post_translate_plugins_enforce_total_depth_and_safety_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);

    // 2 plugins before translate + 2 plugins after translate = 4 total (MAX_SERIAL_STAGES) succeeds.
    let mut p = c.default_project().duplicate("across-translate-4".into());
    p.graph.nodes.clear();
    p.graph.edges.clear();
    let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let p1 = p.graph.add_node("core.plugin", [150, 0]).unwrap();
    let p2 = p.graph.add_node("core.plugin", [300, 0]).unwrap();
    let tx = p.graph.add_node("core.translate", [450, 0]).unwrap();
    let p3 = p.graph.add_node("core.plugin", [600, 0]).unwrap();
    let p4 = p.graph.add_node("core.plugin", [750, 0]).unwrap();
    let cb = p.graph.add_node("core.chatbox", [900, 0]).unwrap();
    let cb_node = p.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
    cb_node.confirm_consent();
    cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
    cb_node.settings.insert("enabled".into(), json!(true));
    for id in [&p1, &p2, &p3, &p4] {
        entry.bind(&mut p, id).unwrap();
    }
    p.graph.connect_ports(&chat, "text", &p1, "text").unwrap();
    p.graph.connect_ports(&p1, "text", &p2, "text").unwrap();
    p.graph.connect_ports(&p2, "text", &tx, "text").unwrap();
    p.graph.connect_ports(&tx, "text", &p3, "text").unwrap();
    p.graph.connect_ports(&p3, "text", &p4, "text").unwrap();
    p.graph.connect_ports(&p4, "text", &cb, "text").unwrap();
    for id in [&p1, &p2, &p3, &p4] {
        c.enable_plugin(&mut p, id).unwrap();
    }
    assert_eq!(p.graph.max_plugin_chain_depth(), crate::plugin::MAX_SERIAL_STAGES);
    let pre = p.graph.plugin_pre_translate_chain("chat").unwrap();
    let post = p.graph.plugin_chain_for_sink("chat", "core.chatbox").unwrap();
    assert_eq!(pre.len(), 2, "pre-translate chain contains only p1, p2");
    assert_eq!(post.len(), 2, "post-translate chain contains only p3, p4");

    // Adding a 5th plugin across translate is refused with Refusal::ChainLimit.
    let mut p5_graph = p.clone();
    let p5 = p5_graph.graph.add_node("core.plugin", [820, 0]).unwrap();
    entry.bind(&mut p5_graph, &p5).unwrap();
    p5_graph.graph.disconnect_edge(&p4, "text", &cb, "text").unwrap();
    p5_graph.graph.connect_ports(&p4, "text", &p5, "text").unwrap();
    p5_graph.graph.connect_ports(&p5, "text", &cb, "text").unwrap();
    assert_eq!(c.enable_plugin(&mut p5_graph, &p5), Err(Refusal::ChainLimit));
    assert_eq!(p5_graph.plugin_refusal(&p1), Some(Refusal::ChainLimit));

    // Unconfirmed chatbox downstream of core.translate refuses pre-translate plugin with Chatbox.
    let mut unconfirmed = p.clone();
    unconfirmed
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == cb)
        .unwrap()
        .settings
        .remove("consentConfirmed");
    assert_eq!(unconfirmed.plugin_refusal(&p1), Some(Refusal::Chatbox));

    // Received source -> pre-translate plugin -> core.translate -> chatbox is refused with Received.
    let mut recv = c.default_project().duplicate("recv-across-translate".into());
    recv.graph.nodes.clear();
    recv.graph.edges.clear();
    let spk = recv.graph.add_node("core.speaker", [0, 0]).unwrap();
    let asr = recv.graph.add_node("core.asr.speechcpp", [120, 0]).unwrap();
    let rp = recv.graph.add_node("core.plugin", [260, 0]).unwrap();
    let rtx = recv.graph.add_node("core.translate", [420, 0]).unwrap();
    let rcb = recv.graph.add_node("core.chatbox", [600, 0]).unwrap();
    let rcb_node = recv.graph.nodes.iter_mut().find(|n| n.id == rcb).unwrap();
    rcb_node.confirm_consent();
    rcb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
    entry.bind(&mut recv, &rp).unwrap();
    recv.graph.connect_ports(&spk, "audio", &asr, "audio").unwrap();
    recv.graph.connect_ports(&asr, "text", &rp, "text").unwrap();
    recv.graph.connect_ports(&rp, "text", &rtx, "text").unwrap();
    recv.graph.edges.push(super::free_graph::GraphEdge {
        from: [rtx.clone(), "text".into()],
        to: [rcb.clone(), "text".into()],
        enabled: None,
    });
    assert_eq!(c.enable_plugin(&mut recv, &rp), Err(Refusal::Received));

    // Multiple `core.translate` branches from the same source are refused when a pre-translate
    // plugin feeds one of them (both two-plugin and plugin+direct variants).
    for second_has_plugin in [false, true] {
        let mut multi = c.default_project().duplicate(format!("multi-tx-{second_has_plugin}"));
        multi.graph.nodes.clear();
        multi.graph.edges.clear();
        let chat = multi.graph.add_node("core.chat", [0, 0]).unwrap();
        let pre_a = multi.graph.add_node("core.plugin", [150, 0]).unwrap();
        let tx1 = multi.graph.add_node("core.translate", [300, 0]).unwrap();
        let cb = multi.graph.add_node("core.chatbox", [450, 0]).unwrap();
        let cb_node = multi.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
        cb_node.confirm_consent();
        cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
        cb_node.settings.insert("enabled".into(), json!(true));
        let tx2 = multi.graph.add_node("core.translate", [300, 180]).unwrap();
        let cap = multi.graph.add_node("core.caption", [450, 180]).unwrap();
        entry.bind(&mut multi, &pre_a).unwrap();
        multi.graph.connect_ports(&chat, "text", &pre_a, "text").unwrap();
        multi.graph.connect_ports(&pre_a, "text", &tx1, "text").unwrap();
        multi.graph.connect_ports(&tx1, "text", &cb, "text").unwrap();
        if second_has_plugin {
            let pre_b = multi.graph.add_node("core.plugin", [150, 180]).unwrap();
            entry.bind(&mut multi, &pre_b).unwrap();
            multi.graph.connect_ports(&chat, "text", &pre_b, "text").unwrap();
            multi.graph.connect_ports(&pre_b, "text", &tx2, "text").unwrap();
        } else {
            multi.graph.connect_ports(&chat, "text", &tx2, "text").unwrap();
        }
        multi.graph.connect_ports(&tx2, "text", &cap, "text").unwrap();
        assert_eq!(c.enable_plugin(&mut multi, &pre_a), Err(Refusal::SameOutput));
    }
}

#[cfg(unix)]
#[test]
fn pre_tts_plugin_blocks_received_sources_and_triggers_crossing_warning_for_virtual_mic() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = example(&c);

    // 1. Received source (speaker -> asr) cannot feed core.tts.* through a plugin.
    let mut recv_tts = c.default_project().duplicate("recv-tts".into());
    recv_tts.graph.nodes.clear();
    recv_tts.graph.edges.clear();
    let spk = recv_tts.graph.add_node("core.speaker", [0, 0]).unwrap();
    let asr = recv_tts.graph.add_node("core.asr.speechcpp", [150, 0]).unwrap();
    let rp = recv_tts.graph.add_node("core.plugin", [320, 0]).unwrap();
    let tts = recv_tts.graph.add_node("core.tts.speechcpp", [500, 0]).unwrap();
    entry.bind(&mut recv_tts, &rp).unwrap();
    recv_tts.graph.connect_ports(&spk, "audio", &asr, "audio").unwrap();
    recv_tts.graph.connect_ports(&asr, "text", &rp, "text").unwrap();
    recv_tts.graph.connect_ports(&rp, "text", &tts, "text").unwrap();
    assert_eq!(c.enable_plugin(&mut recv_tts, &rp), Err(Refusal::Received));

    // 2. Same plugin on speaker->caption AND chat->tts->core.output (virtual mic) triggers crossing warning.
    let mut cross = c.default_project().duplicate("cross-tts".into());
    cross.graph.nodes.clear();
    cross.graph.edges.clear();
    let spk = cross.graph.add_node("core.speaker", [0, 0]).unwrap();
    let asr = cross.graph.add_node("core.asr.speechcpp", [150, 0]).unwrap();
    let p_recv = cross.graph.add_node("core.plugin", [320, 0]).unwrap();
    let cap = cross.graph.add_node("core.caption", [500, 0]).unwrap();
    let chat = cross.graph.add_node("core.chat", [0, 200]).unwrap();
    let p_tts = cross.graph.add_node("core.plugin", [200, 200]).unwrap();
    let tts = cross.graph.add_node("core.tts.speechcpp", [400, 200]).unwrap();
    let vmic = cross.graph.add_node("core.output", [600, 200]).unwrap();
    entry.bind(&mut cross, &p_recv).unwrap();
    entry.bind(&mut cross, &p_tts).unwrap();
    cross.graph.connect_ports(&spk, "audio", &asr, "audio").unwrap();
    cross.graph.connect_ports(&asr, "text", &p_recv, "text").unwrap();
    cross.graph.connect_ports(&p_recv, "text", &cap, "text").unwrap();
    cross.graph.connect_ports(&chat, "text", &p_tts, "text").unwrap();
    cross.graph.connect_ports(&p_tts, "text", &tts, "text").unwrap();
    c.enable_plugin(&mut cross, &p_recv).unwrap();
    c.enable_plugin(&mut cross, &p_tts).unwrap();
    // Without core.output connected, tts does not reach other people in VRChat yet.
    assert!(cross.plugin_crossings().is_empty());
    // Connecting tts -> core.output (virtual mic) makes it public and triggers crossing warning.
    cross.graph.connect_ports(&tts, "audio", &vmic, "audio").unwrap();
    let crossings = cross.plugin_crossings();
    assert!(crossings.contains(&p_recv) && crossings.contains(&p_tts), "{crossings:?}");
}

#[cfg(unix)]
#[test]
fn offline_archive_installs_runs_requires_reconsent_on_update_and_isolates_branch_faults() {
    let dir = tempfile::tempdir().unwrap();
    let src_ok = tempfile::tempdir().unwrap();
    let src_v2 = tempfile::tempdir().unwrap();
    let src_fail = tempfile::tempdir().unwrap();
    let pkg_dir = tempfile::tempdir().unwrap();

    let dict = b"vrchat\tVRChat\n";
    let dict_sha = crate::plugin::Candidate::validate_folder(src_ok.path()).err();
    let _ = dict_sha;
    let hex_sha = |bytes: &[u8]| -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };

    // Build a real runnable protocol 2 plugin package (reads bundled dict + param) and pack it.
    let write_pkg = |root: &Path, id: &str, version: &str, script: &[u8]| {
        fs::create_dir_all(root.join("data")).unwrap();
        fs::write(root.join("data/dict.tsv"), dict).unwrap();
        fs::write(root.join("run_plugin"), script).unwrap();
        let manifest = json!({
            "id": id,
            "version": version,
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": "run_plugin",
            "program_sha256": hex_sha(script),
            "protocol": 2,
            "kind": "text.final",
            "nodes": [{
                "id": "tag",
                "name": "Tag",
                "category": "transform",
                "kind": "text.final",
                "params": [{"key": "prefix", "label": "Prefix", "type": "string", "default": "[V1] "}]
            }],
            "files": [{"path": "data/dict.tsv", "sha256": hex_sha(dict)}]
        });
        fs::write(root.join("plugin.json"), manifest.to_string()).unwrap();
    };

    let script_v1 = br#"#!/bin/sh
cat >/dev/null
dict=$(cat "$ASTAROT_PLUGIN_FILES_DIR/data/dict.tsv" | cut -f2)
printf '{"text":"[V1] %s"}\n' "$dict"
"#;
    let script_v2 = br#"#!/bin/sh
cat >/dev/null
printf '{"text":"[V2] updated"}\n'
"#;
    let script_fail = br#"#!/bin/sh
cat >/dev/null
exit 42
"#;

    write_pkg(src_ok.path(), "org.example.offline_ok", "1", script_v1);
    write_pkg(src_v2.path(), "org.example.offline_ok", "2", script_v2);
    write_pkg(src_fail.path(), "org.example.offline_fail", "1", script_fail);

    let archive_v1 = pkg_dir.path().join("ok-v1.astarot-plugin");
    let archive_v2 = pkg_dir.path().join("ok-v2.astarot-plugin");
    let archive_fail = pkg_dir.path().join("fail-v1.astarot-plugin");
    crate::plugin::pack_archive(src_ok.path(), &archive_v1).unwrap();
    crate::plugin::pack_archive(src_v2.path(), &archive_v2).unwrap();
    crate::plugin::pack_archive(src_fail.path(), &archive_fail).unwrap();

    let c = core(dir.path(), Services::default());
    let cand_v1 = Candidate::validate_archive(&archive_v1).unwrap();
    let cand_fail = Candidate::validate_archive(&archive_fail).unwrap();
    // Validating alone installs nothing before consent.
    assert!(c.plugins().unwrap().is_empty());

    let entry_v1 = c.install_plugin(&cand_v1, None).unwrap().entry;
    let entry_fail = c.install_plugin(&cand_fail, None).unwrap().entry;

    // Wire two independent sibling branches from in.chat: one healthy archive plugin -> SRT,
    // and one failing archive plugin -> TXT.
    let mut p = c.default_project().duplicate("OfflineArchive".into());
    let ok_node = p.graph.add_node("core.plugin", [100, 100]).unwrap();
    let srt = p.graph.add_node("core.file.srt", [300, 100]).unwrap();
    let bad_node = p.graph.add_node("core.plugin", [100, 260]).unwrap();
    let txt = p.graph.add_node("core.file.txt", [300, 260]).unwrap();
    p.graph.connect_ports("in.chat", "text", &ok_node, "text").unwrap();
    p.graph.connect_ports(&ok_node, "text", &srt, "text").unwrap();
    p.graph.connect_ports("in.chat", "text", &bad_node, "text").unwrap();
    p.graph.connect_ports(&bad_node, "text", &txt, "text").unwrap();
    entry_v1.bind_node(&mut p, &ok_node, Some("tag")).unwrap();
    entry_fail.bind_node(&mut p, &bad_node, Some("tag")).unwrap();
    c.enable_plugin(&mut p, &ok_node).unwrap();
    c.enable_plugin(&mut p, &bad_node).unwrap();
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));

    // Failing plugin stops ONLY its own branch; healthy sibling branch keeps producing output.
    let bad_branch = c.plugin_branch(&p, "chat", "core.file.txt").unwrap();
    let ok_branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    assert_eq!(bad_branch.run("hello"), Err(Fault::Exit));
    assert_eq!(c.plugin_fault(p.id, &bad_node), Some(Fault::Exit));
    assert_eq!(c.plugin_fault(p.id, &ok_node), None);
    assert_eq!(ok_branch.run("hello").unwrap(), "[V1] VRChat");

    // Updating from v2 archive changes the copy: the retired v1 installation is immediately stopped
    // and the old workflow binding cannot be selected until re-bound to the new v2 copy.
    let cand_v2 = Candidate::validate_archive(&archive_v2).unwrap();
    let entry_v2 = c.install_plugin(&cand_v2, Some(&entry_v1)).unwrap().entry;
    assert_ne!(entry_v2.sha256, entry_v1.sha256);
    assert!(!c.can_select_project(&p));
    assert_eq!(ok_branch.run("hello"), Err(Fault::Stopped));
    let mut p2 = p.clone();
    entry_v2.bind_node(&mut p2, &ok_node, Some("tag")).unwrap();
    c.enable_plugin(&mut p2, &ok_node).unwrap();
    let p2 = c.save_project(p2).unwrap();
    assert!(c.select_project(p2.clone(), c.delivery_epoch()));
    assert_eq!(
        c.plugin_branch(&p2, "chat", "core.file.srt").unwrap().run("hello").unwrap(),
        "[V2] updated"
    );

    // Removing the local permission file on the v2 copy blocks execution until re-consented.
    fs::remove_file(allowed(&c, &entry_v2)).unwrap();
    assert_eq!(
        c.enable_plugin(&mut p2.clone(), &ok_node),
        Err(Refusal::NotAllowed(Box::new(entry_v2)))
    );
}

#[test]
fn stage4_capability_consent_input_isolation_and_event_routes() {
    use crate::plugin::PluginCapability;
    use std::collections::BTreeSet;

    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let src = tempfile::tempdir().unwrap();
    let prog = if cfg!(windows) { "s4.exe" } else { "s4" };
    fs::write(src.path().join(prog), b"#!/bin/sh\nexit 0\n").unwrap();
    let manifest = json!({
        "id": "org.example.stage4suite",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": prog,
        "protocol": 3,
        "kind": "resident",
        "capabilities": ["resident", "input", "event", "actions"],
        "nodes": [
            { "id": "feed", "name": "Feed", "category": "input", "kind": "text.input" },
            { "id": "xform", "name": "Transform", "category": "transform", "kind": "text.final" },
            { "id": "ev_src", "name": "EvSrc", "kind": "event.source" },
            { "id": "ev_sink", "name": "EvSink", "kind": "event.sink", "events": ["speech.start"] }
        ],
        "actions": [
            { "id": "ping", "label": "Ping", "vr_menu": true }
        ]
    });
    fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();

    let candidate = Candidate::validate_folder(src.path()).unwrap();
    // Core refuses installing without acknowledging declared capabilities.
    assert_eq!(
        c.install_plugin(&candidate, None).unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    let all_caps: BTreeSet<PluginCapability> = candidate.manifest.required_capabilities();
    let entry = c
        .install_plugin_with_consent(&candidate, None, &all_caps)
        .unwrap()
        .entry;

    // 1. text.input -> caption works, uses receiver-side working dir, and is counted as resident.
    let mut p = c.default_project().duplicate("s4-ok".into());
    p.graph.nodes.clear();
    p.graph.edges.clear();
    let feed = p.graph.add_node("core.plugin", [0, 0]).unwrap();
    let cap = p.graph.add_node("core.caption", [320, 0]).unwrap();
    entry.bind_node(&mut p, &feed, Some("feed")).unwrap();
    p.graph.connect_ports(&feed, "text", &cap, "text").unwrap();
    c.enable_plugin(&mut p, &feed).unwrap();
    let route = p.graph.plugin_route(&feed).unwrap().unwrap();
    assert!(route.is_input() && route.is_resident());
    assert!(
        route
            .work(&c.plugin_root(), p.id)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("-received")
    );
    assert_eq!(p.plugin_resource_summary().resident_nodes, 1);

    // 2. text.input -> xform -> chatbox (even if edges were forced past connect_ports) is refused with Received.
    let mut pub_p = c.default_project().duplicate("s4-pub".into());
    pub_p.graph.nodes.clear();
    pub_p.graph.edges.clear();
    let f2 = pub_p.graph.add_node("core.plugin", [0, 0]).unwrap();
    let x2 = pub_p.graph.add_node("core.plugin", [200, 0]).unwrap();
    let cb = pub_p.graph.add_node("core.chatbox", [400, 0]).unwrap();
    let cb_node = pub_p.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
    cb_node.confirm_consent();
    cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
    entry.bind_node(&mut pub_p, &f2, Some("feed")).unwrap();
    entry.bind_node(&mut pub_p, &x2, Some("xform")).unwrap();
    pub_p.graph.edges.push(super::free_graph::GraphEdge {
        from: [f2.clone(), "text".into()],
        to: [x2.clone(), "text".into()],
        enabled: None,
    });
    pub_p.graph.edges.push(super::free_graph::GraphEdge {
        from: [x2.clone(), "text".into()],
        to: [cb.clone(), "text".into()],
        enabled: None,
    });
    assert_eq!(c.enable_plugin(&mut pub_p, &f2), Err(Refusal::Received));
    assert_eq!(c.enable_plugin(&mut pub_p, &x2), Err(Refusal::Received));

    // 3. Same plugin on text.input -> caption AND chat -> xform -> confirmed chatbox triggers crossing warning.
    let mut cross = c.default_project().duplicate("s4-cross".into());
    cross.graph.nodes.clear();
    cross.graph.edges.clear();
    let f3 = cross.graph.add_node("core.plugin", [0, 0]).unwrap();
    let cap3 = cross.graph.add_node("core.caption", [320, 0]).unwrap();
    let chat3 = cross.graph.add_node("core.chat", [0, 200]).unwrap();
    let x3 = cross.graph.add_node("core.plugin", [200, 200]).unwrap();
    let cb3 = cross.graph.add_node("core.chatbox", [400, 200]).unwrap();
    let cb3_node = cross.graph.nodes.iter_mut().find(|n| n.id == cb3).unwrap();
    cb3_node.confirm_consent();
    cb3_node.settings.insert("guard".into(), json!("confirm_and_filter"));
    entry.bind_node(&mut cross, &f3, Some("feed")).unwrap();
    entry.bind_node(&mut cross, &x3, Some("xform")).unwrap();
    cross.graph.connect_ports(&f3, "text", &cap3, "text").unwrap();
    cross.graph.connect_ports(&chat3, "text", &x3, "text").unwrap();
    cross.graph.connect_ports(&x3, "text", &cb3, "text").unwrap();
    c.enable_plugin(&mut cross, &f3).unwrap();
    c.enable_plugin(&mut cross, &x3).unwrap();
    let crossings = cross.plugin_crossings();
    assert!(crossings.contains(&f3) && crossings.contains(&x3), "{crossings:?}");

    // 4. Event source -> event sink and standalone subscribed event sink both enable cleanly.
    let mut ev_p = c.default_project().duplicate("s4-ev".into());
    ev_p.graph.nodes.clear();
    ev_p.graph.edges.clear();
    let es = ev_p.graph.add_node("core.plugin", [0, 0]).unwrap();
    let ek = ev_p.graph.add_node("core.plugin", [320, 0]).unwrap();
    entry.bind_node(&mut ev_p, &es, Some("ev_src")).unwrap();
    entry.bind_node(&mut ev_p, &ek, Some("ev_sink")).unwrap();
    // Event sink with core event subscription works even before wiring event source.
    c.enable_plugin(&mut ev_p, &ek).unwrap();
    // Event source without outgoing wire is refused until connected.
    assert_eq!(c.enable_plugin(&mut ev_p, &es), Err(Refusal::NoOutput));
    ev_p.graph.connect_ports(&es, "event", &ek, "event").unwrap();
    c.enable_plugin(&mut ev_p, &es).unwrap();
    assert!(ev_p.graph.plugin_route(&es).unwrap().unwrap().is_event_source());
    assert!(ev_p.graph.plugin_route(&ek).unwrap().unwrap().is_event_sink());
    assert_eq!(ev_p.graph.resident_plugin_routes().len(), 2);
    assert_eq!(ev_p.graph.plugin_route(&es).unwrap().unwrap().event_targets(), vec![ek.clone()]);
    assert_eq!(ev_p.graph.plugin_route(&ek).unwrap().unwrap().subscribed_events(), &["speech.start"]);
}

#[test]
fn resident_plugin_keeps_state_handles_actions_and_stops_cleanly_on_stop_switch_and_crash() {
    use crate::plugin::{PluginActionError, PluginCapability, ResidentSignal};
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    let dir = tempfile::tempdir().unwrap();
    let build_dir = tempfile::tempdir().unwrap();
    let pkg_dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());

    fs::write(
        build_dir.path().join("resident.rs"),
        r##"
        use std::io::{self, BufRead, Write};
        fn main() {
            let stdin = io::stdin();
            let mut stdout = io::stdout();
            let mut lines = stdin.lock().lines();
            let init = match lines.next() {
                Some(Ok(l)) => l,
                _ => return,
            };
            let is_input = init.contains("\"node\":\"feed\"");
            let is_ev_sink = init.contains("\"node\":\"ev_sink\"");
            writeln!(stdout, "{{\"type\":\"ready\"}}").unwrap();
            stdout.flush().unwrap();
            if is_input {
                writeln!(stdout, "{{\"type\":\"input\",\"text\":\"  hello\\u0007 stream  \"}}").unwrap();
                stdout.flush().unwrap();
            }
            let mut count: u64 = 0;
            for line in lines.map_while(Result::ok) {
                if is_ev_sink && line.contains("\"type\":\"event\"") {
                    // The test waits for the final name. Publish it only after the write completes.
                    std::fs::write("last_event.tmp", &line).unwrap();
                    std::fs::rename("last_event.tmp", "last_event.json").unwrap();
                    continue;
                }
                let id: u64 = line
                    .split("\"id\":")
                    .nth(1)
                    .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0);
                if line.contains("\"type\":\"text\"") {
                    count += 1;
                    let text = line
                        .split("\"text\":\"")
                        .nth(1)
                        .and_then(|s| s.split('"').next())
                        .unwrap_or("");
                    writeln!(stdout, "{{\"type\":\"result\",\"id\":{id},\"text\":\"#{count}:{text}\"}}").unwrap();
                    stdout.flush().unwrap();
                } else if line.contains("\"type\":\"action\"") {
                    if line.contains("\"action\":\"crash\"") {
                        std::process::exit(2);
                    }
                    writeln!(stdout, "{{\"type\":\"action_result\",\"id\":{id},\"ok\":true,\"notice\":\"reloaded\\nnow\"}}").unwrap();
                    stdout.flush().unwrap();
                }
            }
        }
        "##,
    )
    .unwrap();
    let exe_name = if cfg!(windows) { "resident.exe" } else { "resident" };
    let built_exe = build_dir.path().join(exe_name);
    assert!(
        std::process::Command::new("rustc")
            .current_dir(build_dir.path())
            .args(["--edition=2024", "-C", "debuginfo=0", "-C", "strip=symbols", "resident.rs", "-o"])
            .arg(&built_exe)
            .status()
            .unwrap()
            .success()
    );
    std::fs::copy(&built_exe, pkg_dir.path().join(exe_name)).unwrap();
    let manifest = json!({
        "id": "org.example.resident",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": exe_name,
        "protocol": 3,
        "kind": "resident",
        "capabilities": ["resident", "input", "event", "actions"],
        "nodes": [
            { "id": "counter", "name": "Counter", "category": "transform", "kind": "text.final" },
            { "id": "feed", "name": "Feed", "category": "input", "kind": "text.input" },
            { "id": "ev_sink", "name": "EvSink", "kind": "event.sink", "events": ["speech.start"] }
        ],
        "actions": [
            { "id": "reload", "label": "Reload", "description": "Reloads state", "vr_menu": true },
            { "id": "crash", "label": "Crash", "vr_menu": false }
        ]
    });
    fs::write(pkg_dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    let candidate = Candidate::validate_folder(pkg_dir.path()).unwrap();
    let caps: BTreeSet<PluginCapability> = candidate.manifest.required_capabilities();
    let entry = c.install_plugin_with_consent(&candidate, None, &caps).unwrap().entry;

    let signals = Arc::new(Mutex::new(Vec::<ResidentSignal>::new()));
    let signals_cb = Arc::clone(&signals);
    c.plugins.set_resident_callback(Some(Arc::new(move |sig| {
        signals_cb.lock().unwrap().push(sig);
    })));

    let mut p = c.default_project().duplicate("Resident".into());
    let n_counter = p.graph.add_node("core.plugin", [100, 200]).unwrap();
    let n_srt = p.graph.add_node("core.file.srt", [400, 200]).unwrap();
    let n_feed = p.graph.add_node("core.plugin", [100, 340]).unwrap();
    let n_cap = p.graph.add_node("core.caption", [400, 340]).unwrap();
    let n_ev = p.graph.add_node("core.plugin", [100, 480]).unwrap();
    entry.bind_node(&mut p, &n_counter, Some("counter")).unwrap();
    entry.bind_node(&mut p, &n_feed, Some("feed")).unwrap();
    entry.bind_node(&mut p, &n_ev, Some("ev_sink")).unwrap();
    p.graph.connect_ports("in.chat", "text", &n_counter, "text").unwrap();
    p.graph.connect_ports(&n_counter, "text", &n_srt, "text").unwrap();
    p.graph.connect_ports(&n_feed, "text", &n_cap, "text").unwrap();
    c.enable_plugin(&mut p, &n_counter).unwrap();
    c.enable_plugin(&mut p, &n_feed).unwrap();
    c.enable_plugin(&mut p, &n_ev).unwrap();
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));

    // All three resident children started on workflow apply.
    assert_eq!(c.plugins.resident_pids().len(), 3);

    // Stateful resident transform persists counter across sentences without respawning.
    let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    assert_eq!(branch.run("first").unwrap(), "#1:first");
    assert_eq!(branch.run("second").unwrap(), "#2:second");

    // Sanitized unsolicited input arrived from the `feed` input node.
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if signals.lock().unwrap().iter().any(|s| matches!(s, ResidentSignal::Input { .. })) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(signals.lock().unwrap().iter().any(|s| matches!(
        s,
        ResidentSignal::Input { node, text, .. } if node == &n_feed && text == "hello stream"
    )));

    // Event delivery to event.sink reaches its working directory.
    c.plugins
        .send_resident_event(p.id, &n_ev, "speech.start", "core", None, &json!({"speaking": true}))
        .unwrap();
    let ev_file = work(&c, &p, &n_ev).join("last_event.json");
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline
        && !fs::read_to_string(&ev_file).is_ok_and(|s| s.contains("\"speech.start\""))
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(fs::read_to_string(&ev_file).unwrap().contains("\"speech.start\""));

    // Declared safe action runs and sanitizes control chars from its notice; unknown action refused.
    let actions = c.active_plugin_actions();
    let reload = actions
        .iter()
        .find(|a| a.node_id == n_counter && a.action_id == "reload" && a.vr_menu)
        .unwrap();
    // Even a stale or incorrect UI flag must not expose a desktop-only action to VR.
    let mut desktop = actions
        .iter()
        .find(|a| a.node_id == n_counter && a.action_id == "crash")
        .unwrap()
        .clone();
    desktop.vr_menu = true;
    assert_eq!(c.trigger_vr_plugin_action(&desktop), Err(PluginActionError::UnknownAction));
    assert_eq!(
        c.trigger_plugin_action(&n_counter, "reload"),
        Ok(Some("reloadednow".to_owned()))
    );
    assert_eq!(
        c.trigger_plugin_action(&n_counter, "nonexistent"),
        Err(PluginActionError::UnknownAction)
    );

    // Abnormal exit latches Fault::Exit, removes the resident child, and never auto-restarts.
    assert!(matches!(
        c.trigger_plugin_action(&n_counter, "crash"),
        Err(PluginActionError::Fault(Fault::Exit))
    ));
    assert_eq!(c.plugin_fault(p.id, &n_counter), Some(Fault::Exit));
    assert_eq!(c.plugins.resident_pids().len(), 2);
    assert_eq!(branch.run("after-crash"), Err(Fault::Exit));
    assert_eq!(c.plugins.resident_pids().len(), 2);

    // Stop All terminates every remaining resident child immediately.
    c.stop_plugins();
    assert!(c.plugins.resident_pids().is_empty());
    assert!(c.active_plugin_actions().is_empty());

    // Reapplying the workflow clears the latched fault and starts fresh resident children.
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    assert_eq!(c.plugin_fault(p.id, &n_counter), None);
    assert_eq!(c.plugins.resident_pids().len(), 3);
    // The replacement has the same project, node and action IDs as the old menu entry.
    assert_eq!(c.trigger_vr_plugin_action(reload), Err(PluginActionError::NotActive));
    let current = c.active_plugin_actions().into_iter()
        .find(|a| a.node_id == n_counter && a.action_id == "reload")
        .unwrap();
    assert_eq!(c.trigger_vr_plugin_action(&current), Ok(Some("reloadednow".to_owned())));
    let fresh = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    assert_eq!(fresh.run("fresh").unwrap(), "#1:fresh");

    // Switching back to the default workflow (no resident plugins) stops all resident children.
    assert!(c.select_project(c.default_project(), c.delivery_epoch()));
    assert!(c.plugins.resident_pids().is_empty());
}

#[cfg(unix)]
#[test]
fn resident_stop_and_capability_violation_kill_process_group_and_grandchild() {
    use crate::plugin::{PluginCapability, ResidentSignal};
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    let dir = tempfile::tempdir().unwrap();
    let pkg_dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let script_path = pkg_dir.path().join("resident.sh");
    fs::write(
        &script_path,
        "#!/bin/sh\nread _init\necho '{\"type\":\"ready\"}'\nsleep 30 &\necho $! > helper.pid\nwhile read line; do\n  case \"$line\" in\n    *spoof*) echo '{\"type\":\"input\",\"text\":\"forged\"}' ;;\n    *oversize*) printf '{\"type\":\"result\",\"id\":1,\"text\":\"%70000s\"}\\n' '' ;;\n    *) echo '{\"type\":\"result\",\"id\":1,\"text\":\"ok\"}' ;;\n  esac\ndone\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script_path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let manifest = json!({
        "id": "org.example.resgroup",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "resident.sh",
        "protocol": 3,
        "kind": "resident",
        "capabilities": ["resident"],
        "nodes": [{ "id": "t", "name": "T", "kind": "text.final" }]
    });
    fs::write(pkg_dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    let cand = Candidate::validate_folder(pkg_dir.path()).unwrap();
    let caps = BTreeSet::from([PluginCapability::Resident]);
    let entry = c.install_plugin_with_consent(&cand, None, &caps).unwrap().entry;

    let signals = Arc::new(Mutex::new(Vec::<ResidentSignal>::new()));
    let signals_cb = Arc::clone(&signals);
    c.plugins.set_resident_callback(Some(Arc::new(move |sig| {
        signals_cb.lock().unwrap().push(sig);
    })));

    let mut p = c.default_project().duplicate("Group".into());
    let n = p.graph.add_node("core.plugin", [100, 200]).unwrap();
    let srt = p.graph.add_node("core.file.srt", [400, 200]).unwrap();
    entry.bind_node(&mut p, &n, Some("t")).unwrap();
    p.graph.connect_ports("in.chat", "text", &n, "text").unwrap();
    p.graph.connect_ports(&n, "text", &srt, "text").unwrap();
    c.enable_plugin(&mut p, &n).unwrap();
    let p = c.save_project(p).unwrap();

    // 1. Stop All kills both the resident child and its background grandchild.
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    let helper_pid_file = work(&c, &p, &n).join("helper.pid");
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !helper_pid_file.exists() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let helper_pid: i32 = fs::read_to_string(&helper_pid_file).unwrap().trim().parse().unwrap();
    c.stop_plugins();
    assert!(c.plugins.resident_pids().is_empty());
    let wait_dead = |pid: i32| {
        let dl = Instant::now() + Duration::from_secs(2);
        while Instant::now() < dl {
            // SAFETY: signal 0 only probes process existence.
            if unsafe { libc::kill(pid, 0) } != 0 {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    assert!(wait_dead(helper_pid), "grandchild {helper_pid} must not survive Stop All");

    // 2. Capability violation (emitting `input` without `input` capability) latches Fault::Output,
    //    kills the process group, and never emits ResidentSignal::Input.
    let _ = fs::remove_file(&helper_pid_file);
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !helper_pid_file.exists() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let helper_pid2: i32 = fs::read_to_string(&helper_pid_file).unwrap().trim().parse().unwrap();
    let branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    assert_eq!(branch.run("spoof"), Err(Fault::Output));
    assert_eq!(c.plugin_fault(p.id, &n), Some(Fault::Output));
    assert!(c.plugins.resident_pids().is_empty());
    assert!(wait_dead(helper_pid2), "grandchild {helper_pid2} must not survive capability fault");
    assert!(!signals.lock().unwrap().iter().any(|s| matches!(s, ResidentSignal::Input { .. })));

    // 3. Oversized NDJSON frame (> 65,536 bytes) latches Fault::Size and kills the process.
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    let branch2 = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
    assert_eq!(branch2.run("oversize"), Err(Fault::Size));
    assert_eq!(c.plugin_fault(p.id, &n), Some(Fault::Size));
    assert!(c.plugins.resident_pids().is_empty());
}

fn install_stage4_fixture(c: &Core) -> Entry {
    use crate::plugin::PluginCapability;
    use std::collections::BTreeSet;
    let build_dir = tempfile::tempdir().unwrap();
    let pkg_dir = tempfile::tempdir().unwrap();
    fs::write(
        build_dir.path().join("io_events.rs"),
        r##"
        use std::io::{self, BufRead, Write};
        fn main() {
            let stdin = io::stdin();
            let mut stdout = io::stdout();
            let mut lines = stdin.lock().lines();
            let init = match lines.next() {
                Some(Ok(l)) => l,
                _ => return,
            };
            let is_input = init.contains("\"node\":\"feed\"");
            let is_ev_src = init.contains("\"node\":\"ev_src\"");
            let is_ev_sink = init.contains("\"node\":\"ev_sink\"");
            writeln!(stdout, "{{\"type\":\"ready\"}}").unwrap();
            stdout.flush().unwrap();
            if init.contains("\"node\":\"blocked\"") {
                loop { std::thread::park(); }
            }
            if init.contains("\"node\":\"burst\"") {
                for n in 0..10 {
                    writeln!(stdout, "{{\"type\":\"input\",\"text\":\"line {n}\"}}").unwrap();
                }
                stdout.flush().unwrap();
            }
            if is_input {
                writeln!(stdout, "{{\"type\":\"notify\",\"level\":\"info\",\"message\":\"Feed connected\"}}").unwrap();
                writeln!(stdout, "{{\"type\":\"input\",\"text\":\"contains blockedword here\"}}").unwrap();
                writeln!(stdout, "{{\"type\":\"input\",\"text\":\"clean stream line\"}}").unwrap();
                stdout.flush().unwrap();
            }
            if is_ev_src {
                writeln!(stdout, "{{\"type\":\"event\",\"event\":\"stream.raid\",\"payload\":{{\"viewers\":42}}}}").unwrap();
                stdout.flush().unwrap();
            }
            for line in lines.map_while(Result::ok) {
                if line.contains("\"type\":\"text\"") {
                    use std::fs::OpenOptions;
                    let mut f = OpenOptions::new().create(true).append(true).open("sink.ndjson").unwrap();
                    writeln!(f, "{line}").unwrap();
                    let id = line.split("\"id\":").nth(1).unwrap().split(',').next().unwrap();
                    writeln!(stdout, "{{\"type\":\"result\",\"id\":{id}}}").unwrap();
                    stdout.flush().unwrap();
                }
                if is_ev_sink && line.contains("\"type\":\"event\"") {
                    use std::fs::OpenOptions;
                    let mut f = OpenOptions::new().create(true).append(true).open("events.ndjson").unwrap();
                    writeln!(f, "{line}").unwrap();
                }
            }
        }
        "##,
    )
    .unwrap();
    let exe_name = if cfg!(windows) { "io_events.exe" } else { "io_events" };
    let built_exe = build_dir.path().join(exe_name);
    assert!(
        std::process::Command::new("rustc")
            .current_dir(build_dir.path())
            .args(["--edition=2024", "-C", "debuginfo=0", "-C", "strip=symbols", "io_events.rs", "-o"])
            .arg(&built_exe)
            .status()
            .unwrap()
            .success()
    );
    std::fs::copy(&built_exe, pkg_dir.path().join(exe_name)).unwrap();
    let manifest = json!({
        "id": "org.example.ioevents",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": exe_name,
        "protocol": 3,
        "kind": "resident",
        "capabilities": ["resident", "input", "event"],
        "nodes": [
            { "id": "feed", "name": "Feed", "category": "input", "kind": "text.input" },
            { "id": "ev_src", "name": "EvSrc", "kind": "event.source" },
            { "id": "burst", "name": "Burst", "category": "input", "kind": "text.input" },
            { "id": "idle", "name": "Idle", "category": "input", "kind": "text.input" },
            { "id": "sink", "name": "Sink", "category": "sink", "kind": "text.sink" },
            { "id": "blocked", "name": "Blocked", "kind": "event.sink", "events": ["workflow.applied"] },
            { "id": "ev_sink", "name": "EvSink", "kind": "event.sink", "events": ["workflow.applied"] }
        ]
    });
    fs::write(pkg_dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    let cand = Candidate::validate_folder(pkg_dir.path()).unwrap();
    let caps: BTreeSet<PluginCapability> = cand.manifest.required_capabilities();
    c.install_plugin_with_consent(&cand, None, &caps).unwrap().entry
}

#[test]
fn stage4_burst_reaches_only_the_wired_sink_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = install_stage4_fixture(&c);
    let mut p = c.default_project().duplicate("Burst".into());
    let mut sinks = Vec::new();
    for (y, name) in [(0, "burst"), (200, "idle")] {
        let input = p.graph.add_node("core.plugin", [0, y]).unwrap();
        let sink = p.graph.add_node("core.plugin", [300, y]).unwrap();
        entry.bind_node(&mut p, &input, Some(name)).unwrap();
        entry.bind_node(&mut p, &sink, Some("sink")).unwrap();
        p.graph.connect_ports(&input, "text", &sink, "text").unwrap();
        c.enable_plugin(&mut p, &input).unwrap();
        c.enable_plugin(&mut p, &sink).unwrap();
        sinks.push(sink);
    }
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    let path = work(&c, &p, &sinks[0]).join("sink.ndjson");
    let deadline = Instant::now() + Duration::from_secs(4);
    let lines = loop {
        let text = fs::read_to_string(&path).unwrap_or_default();
        if text.matches('\n').count() >= 10 { break text; }
        assert!(Instant::now() < deadline, "{text:?} {:?}", c.plugin_fault(p.id, &sinks[0]));
        std::thread::sleep(Duration::from_millis(10));
    };
    let texts: Vec<_> = lines.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()["text"].clone()).collect();
    assert_eq!(texts, (0..10).map(|n| json!(format!("line {n}"))).collect::<Vec<_>>());
    assert_eq!(c.plugin_fault(p.id, &sinks[0]), None);
    c.stop_plugins();
    assert!(!work(&c, &p, &sinks[1]).join("sink.ndjson").exists());
}

#[test]
fn stage4_input_uses_its_own_translation_and_recording_slots() {
    use crate::config::keys;
    use crate::controller::translation::{LocalError, LocalSetup, LocalTranslation};
    use node_values::NodeValue;

    #[derive(Default)]
    struct Translator(Mutex<Option<LocalSetup>>);
    impl LocalTranslation for Translator {
        fn load(&self, setup: &LocalSetup) -> Result<(), LocalError> {
            *self.0.lock().unwrap() = Some(setup.clone());
            Ok(())
        }
        fn loaded(&self) -> Option<LocalSetup> {
            self.0.lock().unwrap().clone()
        }
        fn translate(&self, text: &str, _: &str, _: &str) -> Result<String, LocalError> {
            assert_eq!(text, "original");
            Ok("translated".into())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let translator = Arc::new(Translator::default());
    let local = translator.clone();
    let c = core(dir.path(), Services::default().with(|s| {
        s.translation.local = Arc::new(move |_| local.clone());
    }));
    let entry = install_stage4_fixture(&c);
    let mut p = c.default_project().duplicate("Record".into());
    let input = p.graph.add_node("core.plugin", [0, 0]).unwrap();
    entry.bind_node(&mut p, &input, Some("idle")).unwrap();
    let tx = p.graph.add_node("core.translate", [300, 0]).unwrap();
    let node = p.graph.nodes.iter_mut().find(|n| n.id == tx).unwrap();
    assert!(node.set_own(&NodeValue::Languages("2".into())));
    assert!(node.set_own(&NodeValue::TranslationInstructions("Formal".into())));
    let txt = p.graph.add_node("core.file.txt", [600, 200]).unwrap();
    let srt = p.graph.add_node("core.file.translated_srt", [600, 0]).unwrap();
    for (from, to) in [(&input, &tx), (&input, &txt), (&tx, &srt)] {
        p.graph.connect_ports(from, "text", to, "text").unwrap();
    }
    c.enable_plugin(&mut p, &input).unwrap();
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    let snapshot = super::super::Snapshot::capture_for(&c, &super::super::PLUGIN_INPUT, None, Some(&input));
    assert_eq!(snapshot.tab, "2");
    assert_eq!(snapshot.custom_instructions.as_deref(), Some("Formal"));
    assert_eq!(c.delivery_inputs(TextSource::Ocr).tab, "1");
    let before_recording = Instant::now();
    c.start_files(&p, out.path(), c.delivery_epoch()).unwrap();
    let epoch = c.delivery_epoch();
    let token = c.plugin_input_token(p.id, &input).unwrap();
    assert!(!c.deliver_queued_input(p.id, &input, "stale", epoch.wrapping_sub(1), token.clone(), Instant::now()));
    assert!(c.deliver_queued_input(p.id, &input, "earlier", epoch, token.clone(), before_recording));
    translator.load(&LocalSetup {
        weight: c.config().read(keys::CTRANSLATE2_WEIGHT_TYPE),
        device: c.config().read(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE),
        compute_type: c.config().read(keys::SELECTED_TRANSLATION_COMPUTE_TYPE),
    }).unwrap();
    c.config().write(keys::ENABLE_TRANSLATION, true).unwrap();
    c.file_text("plugin_input:other", Instant::now(), None, Some("foreign"), false);
    assert!(c.deliver_plugin_input(p.id, &input, "original"));
    c.config().write(keys::ENABLE_TRANSLATION, false).unwrap();
    c.stop_files();
    c.finish_files();
    let mut paths: Vec<_> = fs::read_dir(out.path()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file()).collect();
    paths.sort();
    assert_eq!(paths.len(), 2, "{paths:?}");
    for path in paths {
        let text = fs::read_to_string(&path).unwrap();
        let original = path.extension().unwrap() == "txt";
        assert_eq!(text.contains("original"), original);
        assert_eq!(text.contains("translated"), !original);
        assert!(!text.contains("foreign") && !text.contains("stale") && !text.contains("earlier"));
    }
    c.stop_plugins();
    assert!(!c.deliver_plugin_input(p.id, &input, "stopped"));
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    assert!(!c.deliver_queued_input(p.id, &input, "old process", c.delivery_epoch(), token, Instant::now()));
    assert!(c.deliver_plugin_input(p.id, &input, "new process"));
    c.stop_plugins();
}

#[test]
fn stage4_event_writer_times_out_if_the_child_never_reads() {
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let entry = install_stage4_fixture(&c);
    let mut p = c.default_project().duplicate("Blocked".into());
    let sink = p.graph.add_node("core.plugin", [0, 0]).unwrap();
    entry.bind_node(&mut p, &sink, Some("blocked")).unwrap();
    c.enable_plugin(&mut p, &sink).unwrap();
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p.clone(), c.delivery_epoch()));
    let payload = json!("x".repeat(60000));
    let mut full = false;
    for _ in 0..128 {
        if c.plugins.send_resident_event(p.id, &sink, "workflow.applied", "core", None, &payload) == Err(Fault::Busy) {
            full = true;
            break;
        }
    }
    assert!(full);
    let deadline = Instant::now() + crate::plugin::STAGE_TIMEOUT + Duration::from_secs(1);
    while c.plugin_fault(p.id, &sink).is_none() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(c.plugin_fault(p.id, &sink), Some(Fault::Timeout));
    assert!(c.plugins.resident_pids().is_empty());
}

#[test]
fn stage4_input_pipeline_event_bus_notifications_and_resource_forecast() {
    use crate::dispatch::Output;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct CaptureOutput(Mutex<Vec<(Option<String>, serde_json::Value)>>);
    impl Output for CaptureOutput {
        fn answer(&self, _: u16, endpoint: Option<&str>, result: &serde_json::Value) {
            self.0
                .lock()
                .unwrap()
                .push((endpoint.map(str::to_owned), result.clone()));
        }
        fn received(&self, _: &str, _: &serde_json::Value) {}
        fn note(&self, _: &str) {}
    }

    let dir = tempfile::tempdir().unwrap();
    let capture = Arc::new(CaptureOutput::default());
    let c = crate::controller::test_support::core_telling(
        dir.path(),
        Services::default(),
        crate::config::secrets::MemoryStore::new(),
        Arc::clone(&capture) as Arc<dyn Output>,
    );
    // Add a blocked word to verify word-filter enforcement on plugin inputs.
    c.config()
        .write_json(crate::config::keys::MIC_WORD_FILTER, json!(["blockedword"]))
        .unwrap();

    let entry = install_stage4_fixture(&c);
    let mut p = c.default_project().duplicate("Stage4Bus".into());
    let n_feed = p.graph.add_node("core.plugin", [100, 200]).unwrap();
    let n_cap = p.graph.add_node("core.caption", [400, 200]).unwrap();
    let n_ev_src = p.graph.add_node("core.plugin", [100, 360]).unwrap();
    let n_ev_sink = p.graph.add_node("core.plugin", [400, 360]).unwrap();
    entry.bind_node(&mut p, &n_feed, Some("feed")).unwrap();
    entry.bind_node(&mut p, &n_ev_src, Some("ev_src")).unwrap();
    entry.bind_node(&mut p, &n_ev_sink, Some("ev_sink")).unwrap();
    p.graph.connect_ports(&n_feed, "text", &n_cap, "text").unwrap();
    p.graph.connect_ports(&n_ev_src, "event", &n_ev_sink, "event").unwrap();
    c.enable_plugin(&mut p, &n_feed).unwrap();
    c.enable_plugin(&mut p, &n_ev_src).unwrap();
    c.enable_plugin(&mut p, &n_ev_sink).unwrap();
    let p = c.save_project(p).unwrap();

    assert!(c.select_project(p.clone(), c.delivery_epoch()));

    // Resource forecast reports active resident plugin count.
    let forecast = c.resource_forecast();
    assert_eq!(forecast["plugins"]["resident"], json!(3));

    // Wait for clean plugin input, filtered word notice, plugin_notice, and both core + plugin events.
    let ev_log = work(&c, &p, &n_ev_sink).join("events.ndjson");
    let received = |text: &str, event: &str, source: &str| {
        text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|frame| frame["event"] == event && frame["source"] == source)
    };
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        let msgs = capture.0.lock().unwrap().clone();
        let has_input = msgs.iter().any(|(ep, res)| {
            ep.as_deref() == Some("/run/transcription_plugin_message")
                && res["original"]["message"] == "clean stream line"
        });
        let has_notice = msgs.iter().any(|(ep, res)| {
            ep.as_deref() == Some("/run/plugin_notice")
                && res["message"] == "Feed connected"
        });
        let filtered = msgs.iter().any(|(ep, res)| {
            ep.as_deref() == Some("/run/word_filter") && res["source"] == "plugin_input"
        });
        let ev_text = fs::read_to_string(&ev_log).unwrap_or_default();
        if has_input && has_notice && filtered
            && received(&ev_text, "workflow.applied", "core")
            && received(&ev_text, "stream.raid", "plugin")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let msgs = capture.0.lock().unwrap().clone();
    assert!(msgs.iter().any(|(ep, res)| {
        ep.as_deref() == Some("/run/transcription_plugin_message")
            && res["original"]["message"] == "clean stream line"
            && res["source"] == "plugin_input"
    }));
    // Word-filtered plugin input must never be published as a plugin message.
    assert!(!msgs.iter().any(|(ep, res)| {
        ep.as_deref() == Some("/run/transcription_plugin_message")
            && res["original"]["message"]
                .as_str()
                .is_some_and(|s| s.contains("blockedword"))
    }));
    assert!(msgs.iter().any(|(ep, res)| {
        ep.as_deref() == Some("/run/word_filter")
            && res["source"] == "plugin_input"
    }));
    assert!(msgs.iter().any(|(ep, res)| {
        ep.as_deref() == Some("/run/plugin_notice")
            && res["message"] == "Feed connected"
    }));

    let ev_text = fs::read_to_string(&ev_log).unwrap();
    assert!(received(&ev_text, "workflow.applied", "core"), "{ev_text}");
    assert!(received(&ev_text, "stream.raid", "plugin"), "{ev_text}");

    c.stop_plugins();
    assert!(c.plugins.resident_pids().is_empty());
    assert_eq!(c.resource_forecast()["plugins"]["resident"], 0);

    fs::remove_file(&ev_log).unwrap();
    c.activate_workflow_if_idle(p.id, Some(p.revision)).unwrap();
    assert_eq!(c.resource_forecast()["plugins"]["resident"], 3);
    let deadline = Instant::now() + Duration::from_secs(4);
    while !received(&fs::read_to_string(&ev_log).unwrap_or_default(), "workflow.applied", "core") {
        assert!(Instant::now() < deadline, "live activation did not publish workflow.applied");
        std::thread::sleep(Duration::from_millis(20));
    }
    c.stop_plugins();
}

#[cfg(target_os = "linux")]
#[test]
fn plugin_tts_requires_independent_grants_and_explicit_start() {
    use crate::plugin::stream::Start;
    use std::sync::Arc;
    use crate::{
        controller::{Services, test_support::core},
        plugin::Candidate,
    };
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let c = core(dir.path(), Services::default());
    let folder = tempfile::tempdir().unwrap();
    fs::write(
        folder.path().join("worker"),
        r#"#!/usr/bin/python3
import sys,struct
def packet():
    n,=struct.unpack('<I',sys.stdin.buffer.read(4))
    return sys.stdin.buffer.read(n)
packet()
assert packet()==b'hello'
sys.stdout.buffer.write(struct.pack('<I4sBBHHHI',1,b'ASM1',1,0,48000,960,0,1920)+bytes([9])*1920)
sys.stdout.buffer.flush()
packet()
"#,
    )
    .unwrap();
    let manifest = serde_json::json!({"id":"org.example.tts","version":"1","license":"MIT","os":"linux","arch":std::env::consts::ARCH,"program":"worker","protocol":3,"kind":"media","capabilities":["synthesis","network"],"nodes":[{"id":"say","name":"Say","kind":"audio.tts"}]});
    fs::write(folder.path().join("plugin.json"), manifest.to_string()).unwrap();
    let pkg = Candidate::validate_folder(folder.path()).unwrap();
    assert!(c.install_plugin(&pkg, None).is_err());
    let entry = c
        .install_plugin_with_consent(&pkg, None, &pkg.manifest.required_capabilities())
        .unwrap()
        .entry;
    let mut p = c.default_project().duplicate("Synthesis".into());
    let id = p.graph.add_node("core.plugin", [40, 40]).unwrap();
    let out = p.graph.add_node("core.speaker_output", [600, 40]).unwrap();
    entry.bind(&mut p, &id).unwrap();
    p.graph
        .connect_ports("in.chat", "text", &id, "text")
        .unwrap();
    p.graph.connect_ports(&id, "audio", &out, "audio").unwrap();
    let mut received = p.clone();
    received
        .graph
        .edges
        .iter_mut()
        .find(|e| e.to[0] == id)
        .unwrap()
        .from[0] = "in.ocr".into();
    assert!(c.enable_plugin(&mut received, &id).is_err());
    c.enable_plugin(&mut p, &id).unwrap();
    let p = c.save_project(p).unwrap();
    assert!(c.select_project(p, c.delivery_epoch()));
    assert_eq!(c.plugin_resource_summary().active_nodes, 0);
    let grant = |network| Start {
        virtual_mic: false,
        network,
        gpu: false,
        indicator: Arc::new(|| true),
    };
    assert!(c.start_media_plugin(&id, grant(false)).is_err());
    let session = c.start_media_plugin(&id, grant(true)).unwrap();
    assert_eq!(c.plugin_resource_summary().active_nodes, 1);
    assert_eq!(session.synthesize("hello").unwrap(), vec![9; 1920]);
    c.stop_plugins();
    assert_eq!(session.synthesize("late"), Err(Fault::Stopped));
}
