//! Exercise the actual desktop binary in its file-only mode, without opening a window.
use astarot_core::controller::obs_text::{CHILD_ARG, path};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn obs_file_is_replaced_and_clears_on_timeout_stop_and_pipe_loss() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(dir.path());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "stale").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_astarot-app"))
        .arg(CHILD_ARG)
        .arg(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut ack = BufReader::new(child.stdout.take().unwrap()).lines();
    let read = || std::fs::read_to_string(&file).unwrap();
    assert_eq!(ack.next().unwrap().unwrap(), "1");
    assert_eq!(read(), "");
    let mut send = |seconds: u64, text: &str| {
        writeln!(input, "{}", serde_json::json!([seconds, text])).unwrap();
        assert_eq!(ack.next().unwrap().unwrap(), "1");
        assert_eq!(read(), text);
    };
    send(60, "長い字幕\nsecond line");
    send(1, "短");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !read().is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    send(60, "before stop");
    send(60, "");
    send(60, "before EOF");
    drop(input);
    assert!(child.wait().unwrap().success());
    assert_eq!(read(), "");
}
