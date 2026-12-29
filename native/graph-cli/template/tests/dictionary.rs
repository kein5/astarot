use std::{
    io::Write,
    process::{Command, Stdio},
};

fn matches_reply(bytes: &[u8], expected: &str) -> bool {
    bytes.len() <= astarot_plugin_sdk::MAX_FRAME_BYTES
        && serde_json::from_slice::<serde_json::Value>(bytes)
            .is_ok_and(|value| value == serde_json::json!({"text":expected}))
}

#[test]
fn malformed_or_wrong_replies_fail() {
    for bytes in [
        b"not json".as_slice(),
        br#"{}"#,
        br#"{"text":42}"#,
        br#"{"text":"wrong"}"#,
    ] {
        assert!(!matches_reply(bytes, "expected"));
    }
}

#[test]
fn dictionary_round_trip() {
    for (input, expected) in [
        ("vrchat!", "VRChat!"),
        ("unchanged", "unchanged"),
        ("今日はvrchatです", "今日はVRChatです"),
    ] {
        let request =
            serde_json::json!({"text":input,"node":"prefix_replace","params":{"prefix":""}});
        let mut child = Command::new(env!("CARGO_BIN_EXE_rust_prefix"))
            .env(
                astarot_plugin_sdk::FILES_DIR_ENV,
                env!("CARGO_MANIFEST_DIR"),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.to_string().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert!(matches_reply(&output.stdout, expected), "{output:?}");
    }
}
