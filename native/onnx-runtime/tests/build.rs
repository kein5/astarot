//! A build's folder, given at start, names the library the process loads and those it loads first.
//! Its own test binary, because the library is chosen once per process. With `ORT_DYLIB_PATH` set
//! the variable wins, and this test does nothing.
//!
//!     cargo test --manifest-path native/onnx-runtime/Cargo.toml --test build

use astarot_onnx_runtime::{library_path, use_build, Build, LIBRARY_VARIABLE};

#[test]
fn the_build_given_is_the_library_loaded() {
    if std::env::var_os(LIBRARY_VARIABLE).is_some_and(|value| !value.is_empty()) {
        return;
    }
    let folder = std::env::temp_dir().join("astarot-onnx-runtime-test").join("onnxruntime-cuda").join("lib");
    use_build(&folder, Build::Cuda);
    assert_eq!(library_path(), Build::Cuda.library_in(&folder));
    // The first call decides for the process.
    use_build(&folder.join("other"), Build::DirectMl);
    assert_eq!(library_path(), Build::Cuda.library_in(&folder));
}
