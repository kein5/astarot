//! Model folders for the tests, written to a temporary folder: the tokenizer of a small model
//! written by hand (`tests/fixtures/`), stand-ins for the two graphs, and a manifest that names
//! each file's size and SHA-256. The crate's unit tests use it too (`src/lib.rs`).
//!
//! The tokenizer has the form `tools/translation_onnx/export.py` writes: SentencePiece's
//! segmentation as a BPE model with Metaspace, and its normalization, for which NFKC stands in
//! (a real folder holds SentencePiece's precompiled table). It knows 22 pieces, enough for
//! "Hello, world!", and the special tokens.
//!
//! - `tiny-m2m100`: `vocab.json` gives the model's own ids, as for M2M100. It lacks `!`, a piece
//!   the tokenizer makes, and has `X`, which the tokenizer lacks.
//! - `tiny-nllb`: `vocab.json` is the tokenizer's own, as for NLLB.

#![allow(dead_code)] // Each test binary uses part of it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

pub const TOKENIZER: &str = "tokenizer.json";
pub const VOCABULARY: &str = "vocab.json";

/// A temporary folder, removed with its contents when dropped.
pub struct Folder(pub PathBuf);

impl Folder {
    /// A new folder that this call made. A name already taken in the shared temporary folder,
    /// perhaps by another user, is passed over rather than used or emptied.
    pub fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        loop {
            let name = format!("astarot-translate-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
            let path = std::env::temp_dir().join(name);
            match std::fs::create_dir(&path) {
                Ok(()) => return Folder(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot make {}: {error}", path.display()),
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The files of a model folder and its manifest, before they are written.
pub struct Model {
    pub manifest: Value,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Model {
    /// The small M2M100 model: languages `en` and `ja`, written `__en__` and `__ja__`.
    pub fn m2m100() -> Model {
        Model::new(
            "m2m100",
            "__{}__",
            &["en", "ja"],
            include_bytes!("../fixtures/tiny-m2m100/tokenizer.json"),
            include_bytes!("../fixtures/tiny-m2m100/vocab.json"),
        )
    }

    /// The small NLLB model: languages `eng_Latn` and `jpn_Jpan`, written as they are.
    pub fn nllb() -> Model {
        Model::new(
            "nllb",
            "{}",
            &["eng_Latn", "jpn_Jpan"],
            include_bytes!("../fixtures/tiny-nllb/tokenizer.json"),
            include_bytes!("../fixtures/tiny-nllb/vocab.json"),
        )
    }

    fn new(family: &str, language_token: &str, languages: &[&str], tokenizer: &[u8], vocabulary: &[u8]) -> Model {
        let manifest = json!({
            "schema": 2, "name": format!("tiny-{family}"), "family": family, "license": "MIT", "variant": "int8",
            "encoder": "encoder.onnx", "decoder": "decoder.onnx",
            "decoder_layers": 2, "decoder_attention_heads": 4, "hidden_size": 16,
            "decoder_start_token": "</s>", "end_token": "</s>", "unknown_token": "<unk>",
            "language_token": language_token, "languages": languages,
            "beam_size": 2, "max_input_length": 1024, "max_decoding_length": 256,
        });
        let mut files = BTreeMap::new();
        // Not ONNX graphs: nothing here runs a model.
        files.insert("encoder.onnx".to_string(), b"not an encoder".to_vec());
        files.insert("decoder.onnx".to_string(), b"not a decoder".to_vec());
        files.insert(TOKENIZER.to_string(), tokenizer.to_vec());
        files.insert(VOCABULARY.to_string(), vocabulary.to_vec());
        Model { manifest, files }
    }

    /// `vocab.json`, as an object.
    pub fn vocabulary(&self) -> Map<String, Value> {
        serde_json::from_slice(&self.files[VOCABULARY]).unwrap()
    }

    pub fn set_vocabulary(&mut self, vocabulary: Map<String, Value>) {
        self.files.insert(VOCABULARY.to_string(), serde_json::to_vec(&vocabulary).unwrap());
    }

    /// The folder: every file, and the manifest with each file's size and SHA-256.
    pub fn write(&self) -> Folder {
        let folder = Folder::new();
        let mut manifest = self.manifest.clone();
        let mut pins = Map::new();
        for (name, content) in &self.files {
            std::fs::write(folder.0.join(name), content).unwrap();
            let sha256: String = Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect();
            pins.insert(name.clone(), json!({"size": content.len(), "sha256": sha256}));
        }
        manifest["files"] = Value::Object(pins);
        std::fs::write(folder.0.join("manifest.json"), manifest.to_string()).unwrap();
        folder
    }
}
