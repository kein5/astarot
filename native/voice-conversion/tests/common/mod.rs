//! What the tests of the worker, the sessions and the runtime setup share: the stand-in worker, a
//! voice of its kind in a temporary folder, and waiting for a condition.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// How long a condition may take to come true. Generous: the workers are processes, and CI's
/// Windows runners are slow.
pub const TIMEOUT: Duration = Duration::from_secs(15);

/// The stand-in RVC worker (native/test-fakes/tests/fixture/fake_rvc_worker.rs).
pub fn worker() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-rvc-worker-vc"))
}

/// A voice for the stand-in worker in a temporary folder: a complete runtime and a voice model
/// whose text says how the worker behaves (`cpu`, `silence`, `stall`, `fail:<code>`, ...).
pub struct Voice {
    pub dir: tempfile::TempDir,
}

impl Voice {
    pub fn new(behaviour: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = dir.path().join("rvc");
        for name in astarot_voice_conversion::worker::ASSETS {
            let path = runtime.join("assets").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"asset").unwrap();
        }
        std::fs::create_dir_all(runtime.join("lib")).unwrap();
        std::fs::write(runtime.join("lib").join(astarot_voice_conversion::worker::ort_library()), b"ort").unwrap();
        std::fs::write(dir.path().join("voice.pth"), behaviour).unwrap();
        Self { dir }
    }

    pub fn runtime(&self) -> PathBuf {
        self.dir.path().join("rvc")
    }

    /// The options of a start, with the block `block_ms` (`None`: the worker chooses).
    pub fn options(&self, block_ms: Option<u32>) -> Value {
        let mut options = json!({
            "engine": "rvc", "runtime": self.runtime(), "model": self.dir.path().join("voice.pth"),
            "index": "", "pitch": 0, "index_rate": 0,
        });
        if let Some(ms) = block_ms {
            options["block_ms"] = json!(ms);
        }
        options
    }

    /// What the worker was asked for as its block (`--block-ms`), once it has started.
    pub fn asked_block(&self) -> String {
        std::fs::read_to_string(self.runtime().join("asked-block-ms")).unwrap_or_default()
    }
}

/// Waits until `condition` holds, or panics with `what` after [`TIMEOUT`].
pub fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let began = Instant::now();
    while !condition() {
        assert!(began.elapsed() < TIMEOUT, "{what} did not happen within {TIMEOUT:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The stand-in worker's answer to `pcm`: every sample's sign turned, plus one.
pub fn converted(pcm: &[u8]) -> Vec<u8> {
    pcm.as_chunks::<2>().0.iter().flat_map(|s| i16::from_le_bytes(*s).wrapping_neg().wrapping_add(1).to_le_bytes()).collect()
}

/// A file the tests run as a program (Unix): `script` after `#!/bin/sh`, made executable.
#[cfg(unix)]
pub fn script(path: &Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}
