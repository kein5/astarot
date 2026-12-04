//! In-app VOICEVOX CORE (ADR-019): the pipe contract of `astarot-voicevox-worker`, the files of
//! its runtime, and how it synthesizes.
//!
//! The worker is a child process of its own. It loads the official `voicevox_core` C API, the
//! ONNX Runtime built for VOICEVOX (`voicevox_onnxruntime`) and the Open JTalk dictionary from
//! the runtime the user set up after consent, and one voice model (VVM). The app's own ONNX
//! Runtime is another build and version and cannot share a process with it.
//!
//! - [`protocol`]: the packets on the worker's standard input and output ("VVX1").
//! - [`files`]: the files of a runtime folder and the worker's name.
//! - [`synthesis`]: the request loop, synthesis in parts or by whole sentences, and the
//!   measurement of how fast parts render, behind a trait the worker implements with the C API.
//!
//! The worker itself (`src/bin/voicevox_worker.rs`) builds with the `worker` feature. Nothing
//! here or in the worker logs a text, a voice's audio or a path.

pub mod files;
pub mod protocol;
pub mod synthesis;
