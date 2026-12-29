use serde_json::{Value, json};
use std::{fs, process::Command};

fn cli(args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_astarot-cli"))
        .env("PATH", "")
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["schema"], "astarot-cli-2");
    assert_eq!(response["ok"], code == 0);
    response
}

#[test]
fn init_creates_a_standalone_candidate_and_refuses_to_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    for dir in [temp.path().join("new"), temp.path().join("empty")] {
        if dir.ends_with("empty") {
            fs::create_dir(&dir).unwrap();
        }
        let args = ["plugin", "init", dir.to_str().unwrap()];
        assert_eq!(cli(&args, 0)["data"], json!({"directory":dir}));
        let manifest: astarot_core::plugin::Manifest =
            serde_json::from_slice(&fs::read(dir.join("plugin.json.example")).unwrap()).unwrap();
        assert_eq!(manifest.os, std::env::consts::OS);
        assert_eq!(manifest.arch, std::env::consts::ARCH);
        assert_eq!(manifest.nodes.len(), 1);
        assert_eq!(manifest.nodes[0].kind, "text.final");
        for file in [
            "sdk/src/lib.rs",
            "sdk/LICENSE",
            "Cargo.lock",
            "tests/dictionary.rs",
            "README.md",
            "data/dict.tsv",
            "examples/stage.rs",
            "src/main.rs",
        ] {
            assert!(dir.join(file).is_file(), "{file}");
        }
        for file in ["Cargo.toml", "sdk/Cargo.toml"] {
            assert!(!fs::read_to_string(dir.join(file)).unwrap().contains("../"));
        }
        fs::write(dir.join("src/main.rs"), "mine").unwrap();
        assert_eq!(cli(&args, 3)["error"]["code"], "ValidationFailed");
        assert_eq!(fs::read_to_string(dir.join("src/main.rs")).unwrap(), "mine");
    }
    let path = temp.path().to_str().unwrap();
    cli(&["plugin", "init", path], 3);
    assert!(!temp.path().join("sdk").exists());
}

#[test]
fn doctor_reports_missing_tools_without_running_them_and_rejects_live_flags() {
    assert_eq!(
        cli(&["plugin", "doctor"], 0)["data"],
        json!({
            "os":std::env::consts::OS,"arch":std::env::consts::ARCH,
            "cargoFound":false,"rustcFound":false
        })
    );
    cli(&["--mode", "live", "plugin", "doctor"], 2);
    cli(&["--dry-run", "plugin", "init", "unused"], 2);
    cli(&["plugin", "approve"], 2);
}

#[cfg(unix)]
#[test]
fn init_rejects_a_symlink_to_an_empty_directory() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("target");
    let link = temp.path().join("link");
    fs::create_dir(&target).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    cli(&["plugin", "init", link.to_str().unwrap()], 3);
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}
