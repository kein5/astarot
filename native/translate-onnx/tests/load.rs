//! Loading a model reads its tokens before it needs ONNX Runtime, and a missing ONNX Runtime is
//! an error value.
//!
//! A test binary of its own: a process chooses its ONNX Runtime library once, and these tests
//! choose one that is not there, whatever library the PC has.
#![cfg(feature = "load-dynamic")]

mod common;

use astarot_translate_onnx::{codes, runtime, Accelerator, Bundle, Provider, Translator};
use common::Model;

/// Before each test: the library this process loads is one no file can be, a path under this
/// test's own source file (not under the shared temporary folder, where another user could put a
/// library to be loaded). The first test to get here chooses it; ONNX Runtime has not been loaded
/// before.
fn without_onnx_runtime() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("load.rs");
    assert!(source.is_file(), "{} is this test's source", source.display());
    let missing = source.join("onnxruntime");
    match astarot_onnx_runtime::load(&missing) {
        Err(astarot_onnx_runtime::Error::Unavailable(_)) | Err(astarot_onnx_runtime::Error::AlreadyLoaded) => {}
        Ok(()) => panic!("no ONNX Runtime library is at {}", missing.display()),
    }
}

fn load(model: &Model, at: Accelerator) -> &'static str {
    without_onnx_runtime();
    let folder = model.write();
    let bundle = Bundle::open(&folder.0).unwrap();
    bundle.verify().unwrap();
    Translator::load(&bundle, at).err().expect("a model never loads without ONNX Runtime").code
}

#[test]
fn a_model_whose_start_or_end_token_the_vocabulary_lacks_is_refused_before_onnx_runtime() {
    for field in ["decoder_start_token", "end_token"] {
        for mut model in [Model::m2m100(), Model::nllb()] {
            model.manifest[field] = "<absent>".into();
            assert_eq!(load(&model, Accelerator::CPU), codes::BUNDLE_INVALID, "{field}");
        }
    }
}

#[test]
fn a_model_without_onnx_runtime_fails_with_its_code_on_the_cpu_and_after_a_gpus_fallback() {
    for model in [Model::m2m100(), Model::nllb()] {
        assert_eq!(load(&model, Accelerator::CPU), codes::RUNTIME_MISSING);
        // The GPU fails to start for the same reason, and so does the CPU after it.
        assert_eq!(load(&model, Accelerator::new(Provider::Cuda, 0)), codes::RUNTIME_MISSING);
    }
}

#[test]
fn without_onnx_runtime_no_provider_is_listed() {
    without_onnx_runtime();
    assert_eq!(runtime::available_providers().err().map(|error| error.code), Some(codes::RUNTIME_MISSING));
}
