//! The files of a VOICEVOX runtime folder and of the worker.
//!
//! The runtime is set up after consent into `<state>/vc_runtimes/voicevox` (the runtime setup of
//! `native/voice-conversion`). Every file the worker loads sits flat in its `lib/`: the C API,
//! VOICEVOX's ONNX Runtime and the Open JTalk system dictionary, with the license texts that come
//! with them. The voice models (VVM) are downloads of the model catalog and are passed to the
//! worker one at a time (`--model`).

use std::path::Path;

/// The folder of a runtime that holds its files.
pub const LIB: &str = "lib";

/// The C API's library on this platform.
pub fn core_library() -> &'static str {
    core_library_on(cfg!(windows))
}

/// The C API's library on Windows or on Linux, for the runtime setup's pins of either.
pub fn core_library_on(windows: bool) -> &'static str {
    if windows { "voicevox_core.dll" } else { "libvoicevox_core.so" }
}

/// VOICEVOX's ONNX Runtime on this platform.
pub fn onnxruntime_library() -> &'static str {
    onnxruntime_library_on(cfg!(windows))
}

/// VOICEVOX's ONNX Runtime on Windows or on Linux. The Linux archive holds the versioned file
/// behind a link, which the setup does not take; the file is taken under its own name.
pub fn onnxruntime_library_on(windows: bool) -> &'static str {
    if windows { "voicevox_onnxruntime.dll" } else { "libvoicevox_onnxruntime.so.1.17.3" }
}

/// The files of the Open JTalk system dictionary (`open_jtalk_dic_utf_8-1.11`), which Open JTalk
/// reads from the folder it is given.
pub const DICTIONARY: [&str; 8] = ["sys.dic", "unk.dic", "char.bin", "matrix.bin", "left-id.def", "right-id.def", "pos-id.def", "rewrite.def"];

/// The license texts the setup takes with the libraries, under names of their own so that they
/// do not collide in `lib/`.
pub const LICENSES: [&str; 4] = ["voicevox_core-LICENSE", "voicevox_onnxruntime-TERMS.txt", "voicevox_onnxruntime-third-party-notices.html", "open_jtalk_dic-COPYING"];

/// The worker's file name in the shipped `build/` folder.
pub fn worker_name() -> &'static str {
    if cfg!(windows) {
        "astarot-voicevox-worker.exe"
    } else {
        "astarot-voicevox-worker"
    }
}

/// Every required library and dictionary file must be a nonempty regular file.
pub fn runtime_complete(runtime: &Path) -> bool {
    let lib = runtime.join(LIB);
    [core_library(), onnxruntime_library()]
        .into_iter()
        .chain(DICTIONARY)
        .all(|name| lib.join(name).metadata().is_ok_and(|file| file.is_file() && file.len() > 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runtime_is_complete_with_the_libraries_and_the_whole_dictionary() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join(LIB);
        std::fs::create_dir_all(&lib).unwrap();
        assert!(!runtime_complete(dir.path()));
        for name in [core_library(), onnxruntime_library()].into_iter().chain(DICTIONARY) {
            std::fs::write(lib.join(name), b"x").unwrap();
        }
        assert!(runtime_complete(dir.path()));
        for name in [core_library(), onnxruntime_library()].into_iter().chain(DICTIONARY) {
            std::fs::write(lib.join(name), b"").unwrap();
            assert!(!runtime_complete(dir.path()), "{name} is empty");
            std::fs::write(lib.join(name), b"x").unwrap();
        }
        assert!(runtime_complete(dir.path()));
        std::fs::remove_file(lib.join("matrix.bin")).unwrap();
        assert!(!runtime_complete(dir.path()), "a dictionary file is missing");
    }

    #[test]
    fn runtime_complete_requires_every_expected_file_and_rejects_directories() {
        let required: Vec<&str> = [core_library(), onnxruntime_library()].into_iter().chain(DICTIONARY).collect();
        for missing in &required {
            let dir = tempfile::tempdir().unwrap();
            let lib = dir.path().join(LIB);
            std::fs::create_dir_all(&lib).unwrap();
            for name in &required {
                if name != missing {
                    std::fs::write(lib.join(name), b"x").unwrap();
                }
            }
            assert!(!runtime_complete(dir.path()), "{missing} is missing");
            std::fs::create_dir(lib.join(missing)).unwrap();
            assert!(!runtime_complete(dir.path()), "{missing} is a directory, not a file");
        }
    }

    #[test]
    fn library_names_match_each_platform_and_exact_filenames() {
        assert_eq!(core_library_on(true), "voicevox_core.dll");
        assert_eq!(core_library_on(false), "libvoicevox_core.so");
        assert_eq!(onnxruntime_library_on(true), "voicevox_onnxruntime.dll");
        assert_eq!(onnxruntime_library_on(false), "libvoicevox_onnxruntime.so.1.17.3");

        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join(LIB);
        std::fs::create_dir_all(&lib).unwrap();
        for name in [core_library()].into_iter().chain(DICTIONARY) {
            std::fs::write(lib.join(name), b"x").unwrap();
        }
        let prefix = &onnxruntime_library()[..onnxruntime_library().len() - 2];
        std::fs::write(lib.join(prefix), b"x").unwrap();
        assert!(!runtime_complete(dir.path()), "a prefix match must not satisfy runtime_complete");
    }
}
