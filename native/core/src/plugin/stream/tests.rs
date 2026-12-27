use super::*;

#[test]
fn rejects_wrong_rate_and_overlong_stream_before_delivery() {
    for count in [0u32, 1501, u32::MAX] {
        assert!(synthesis(&count.to_le_bytes()[..]).is_err());
    }
    let mut bytes = 1u32.to_le_bytes().to_vec();
    PipeFormat::new(Format::Pcm {
        hz: 16000,
        samples: 320,
    })
    .unwrap()
    .write(&mut bytes, &[0; 640])
    .unwrap();
    assert!(synthesis(bytes.as_slice()).is_err());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "requires a static C runtime and Landlock ABI 3"]
fn offline_worker_can_echo_but_cannot_read_files_or_open_sockets() {
    use std::{
        fs,
        process::{Command, Stdio},
    };
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("probe");
    fs::write(dir.path().join("secret"), "private").unwrap();
    fs::write(
        dir.path().join("probe.c"),
        r#"
#include <fcntl.h>
#include <sys/socket.h>
#include <unistd.h>
int main(void){
    char buf[4];
    if(open("secret",O_RDONLY)>=0 || open("write",O_CREAT|O_WRONLY,0600)>=0 ||
       socket(AF_INET,SOCK_STREAM,0)>=0 || fork()>=0) return 1;
    return read(0,buf,4)!=4 || write(1,buf,4)!=4;
}"#,
    )
    .unwrap();
    assert!(
        Command::new("cc")
            .current_dir(dir.path())
            .args(["-static", "probe.c", "-o", "probe"])
            .status()
            .unwrap()
            .success()
    );
    let mut cmd = Command::new(&exe);
    cmd.current_dir(dir.path())
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    isolate(&mut cmd, &exe).unwrap();
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"ASM1").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"ASM1");
}

pub(super) fn wired(kind: &str, source: &str, target: &str) -> (FreeGraph, Entry) {
    use serde_json::json;
    let mut manifest = crate::plugin::Candidate::example().manifest;
    manifest.protocol = 3;
    manifest.kind = "media".into();
    manifest.nodes.truncate(1);
    manifest.nodes[0].kind = kind.into();
    manifest.capabilities = vec![capability(kind).unwrap()];
    let entry = Entry {
        manifest,
        sha256: "a".repeat(64),
        installation: "fixture".into(),
    };
    let mut g:FreeGraph=serde_json::from_value(json!({"nodes":[
        {"id":"source","kind":source,"version":1,"xy":[0,0]},
        {"id":"worker","kind":"core.plugin","version":1,"xy":[1,0],"settings":{"pluginId":entry.manifest.id,"command":entry.manifest.program,"pluginRole":kind,"pluginNodeId":entry.manifest.nodes[0].id}},
        {"id":"output","kind":target,"version":1,"xy":[2,0]}],
        "edges":[{"from":["source","audio"],"to":["worker","audio"]},{"from":["worker","audio"],"to":["output","audio"]}]})).unwrap();
    g.requires.plugins.push(entry.requirement());
    (g, entry)
}

#[test]
fn only_synthesized_audio_enters_post_effect() {
    for source in ["core.mic", "core.speaker", "core.rvc", "core.tts.voicevox"] {
        let (g, e) = wired("audio.post", source, "core.output");
        assert_eq!(
            route(&g, "worker", &e).is_ok(),
            source == "core.tts.voicevox"
        );
    }
}

#[cfg(unix)]
#[test]
fn two_missed_blocks_are_silent_then_worker_stops() {
    let temp = tempfile::tempdir().unwrap();
    let (child, mut tx, mut rx) =
        text_runner::spawn_program("/bin/cat".into(), temp.path().into(), None, false).unwrap();
    let host = super::super::Host::default();
    let key = (1, "effect".to_owned());
    let token = Arc::new(());
    let (jobs, requests) = mpsc::sync_channel::<Job>(1);
    let (release, wait) = mpsc::channel();
    let (taken, ack) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let first = requests.recv().unwrap();
        taken.send(()).unwrap();
        wait.recv().unwrap();
        first(&mut tx, &mut rx);
        while let Ok(job) = requests.recv() {
            job(&mut tx, &mut rx)
        }
    });
    let session = Session {
        host: host.clone(),
        key: key.clone(),
        token: token.clone(),
        jobs,
        kind: "audio.post".into(),
        virtual_mic: false,
        started: std::time::Instant::now(),
        namespace: "test".into(),
        recognition: Default::default(),
        busy: Default::default(),
        missed: Default::default(),
        indicator: Arc::new(|| true),
    };
    host.lock_state().media.insert(
        key,
        Running {
            child,
            token,
            installation: "test".into(),
            kind: "audio.post".into(),
            session: Default::default(),
        },
    );
    assert_eq!(session.effect_block(vec![1; 1920]).unwrap(), vec![0; 1920]);
    assert!(session.active());
    ack.recv().unwrap();
    assert_eq!(session.effect_block(vec![2; 1920]).unwrap(), vec![0; 1920]);
    assert!(!session.active());
    release.send(()).unwrap();
    drop(session);
    worker.join().unwrap();
}

#[test]
fn microphone_effect_refuses_other_sources_and_mixed_edges() {
    let (mut g, e) = wired("audio.mic", "core.mic", "core.rvc");
    assert!(route(&g, "worker", &e).is_ok());
    g.edges.push(g.edges[0].clone());
    assert_eq!(route(&g, "worker", &e), Err(Refusal::ManyInputs));
    g.edges.pop();
    for source in ["core.speaker", "core.tts", "core.rvc"] {
        g.nodes[0].kind = source.into();
        assert_eq!(route(&g, "worker", &e), Err(Refusal::Input));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn stopping_blocked_inference_reaps_group_and_rejects_late_results() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let exe = temp.path().join("blocked");
    std::fs::write(&exe, "#!/bin/sh\nsleep 30 &\necho ready\nwait\n").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (child, mut tx, mut rx) =
        text_runner::spawn_program(exe, temp.path().into(), None, false).unwrap();
    let host = super::super::Host::default();
    let key = (3, "inference".to_owned());
    let token = Arc::new(());
    let (jobs, requests) = mpsc::sync_channel::<Job>(1);
    let io = std::thread::spawn(move || requests.recv().unwrap()(&mut tx, &mut rx));
    let session = Arc::new(Session {
        host: host.clone(),
        key: key.clone(),
        token: token.clone(),
        jobs,
        kind: "audio.recognize".into(),
        virtual_mic: false,
        started: std::time::Instant::now(),
        namespace: "blocked".into(),
        recognition: Default::default(),
        busy: Default::default(),
        missed: Default::default(),
        indicator: Arc::new(|| true),
    });
    host.lock_state().media.insert(
        key,
        Running {
            child,
            token,
            installation: "test".into(),
            kind: "audio.recognize".into(),
            session: Arc::downgrade(&session),
        },
    );
    let (ready, wait) = mpsc::sync_channel(1);
    let worker = session.clone();
    let blocked = std::thread::spawn(move || {
        worker.exchange(Duration::from_secs(5), move |_, rx| {
            let mut marker = [0; 6];
            rx.read_exact(&mut marker)?;
            ready.send(marker).unwrap();
            rx.read_exact(&mut [0; 1])
        })
    });
    assert_eq!(
        wait.recv_timeout(Duration::from_secs(3)).unwrap(),
        *b"ready\n"
    );
    host.cancel_installation("test");
    assert_eq!(blocked.join().unwrap(), Err(Fault::Stopped));
    io.join().unwrap();
    assert!(!session.active());
}
