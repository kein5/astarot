//! SDK for authoring ASTAROT `protocol: 2` final-text transform (`text.final`) and output-sink
//! (`text.sink`) plugins in Rust.
//!
//! ASTAROT starts one process per final sentence, writes one UTF-8 JSON object up to
//! [`MAX_FRAME_BYTES`] (65,536 bytes) to stdin and closes stdin, then reads one JSON line from
//! stdout (`{"text":"..."}` for `text.final` nodes, or `{}` for `text.sink` nodes).
//!
//! # Single-node transform example
//!
//! ```no_run
//! use astarot_plugin_sdk::{Request, SdkError, run_transform};
//!
//! fn main() -> Result<(), SdkError> {
//!     run_transform(|req: Request| {
//!         let prefix = req.param_str("prefix").unwrap_or("[TAG] ");
//!         Ok(format!("{prefix}{}", req.text))
//!     })
//! }
//! ```
//!
//! # Multi-node router example
//!
//! ```no_run
//! use astarot_plugin_sdk::{PluginOutput, Request, SdkError, run_router};
//!
//! fn main() -> Result<(), SdkError> {
//!     run_router(|req: Request| match req.node_id() {
//!         Some("upper") => Ok(PluginOutput::Transform(req.text.to_uppercase())),
//!         Some("audit_sink") => Ok(PluginOutput::Sink),
//!         other => Err(SdkError::UnknownNode(other.unwrap_or("<none>").to_owned())),
//!     })
//! }
//! ```

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fmt, fs,
    io::{self, Read, Write},
    path::PathBuf,
};

/// Maximum stdin and stdout JSON frame size enforced by ASTAROT (65,536 bytes).
pub const MAX_FRAME_BYTES: usize = 65_536;

/// Environment variable pointing to the installed read-only `files/` directory when `files` is
/// declared in `plugin.json`.
pub const FILES_DIR_ENV: &str = "ASTAROT_PLUGIN_FILES_DIR";

/// Incoming request frame sent by ASTAROT on stdin for one final sentence.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Request {
    /// Final recognized or typed text to transform or observe.
    pub text: String,
    /// Declared node ID from `plugin.json` (`None` for `protocol: 1` invocations).
    #[serde(default)]
    pub node: Option<String>,
    /// Resolved non-secret node parameters declared on this node.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

impl Request {
    /// Returns the declared node identifier, if present (`protocol: 2`).
    pub fn node_id(&self) -> Option<&str> {
        self.node.as_deref()
    }

    /// Returns a declared `string` parameter value.
    pub fn param_str(&self, key: &str) -> Option<&str> {
        self.params.get(key).and_then(Value::as_str)
    }

    /// Returns a declared `int` parameter value.
    pub fn param_i64(&self, key: &str) -> Option<i64> {
        self.params.get(key).and_then(Value::as_i64)
    }

    /// Returns a declared `float` parameter value (accepts integer JSON numbers as finite `f64`).
    pub fn param_f64(&self, key: &str) -> Option<f64> {
        self.params
            .get(key)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
    }

    /// Returns a declared `bool` parameter value.
    pub fn param_bool(&self, key: &str) -> Option<bool> {
        self.params.get(key).and_then(Value::as_bool)
    }
}

/// Output frame produced by a plugin handler and written to stdout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginOutput {
    /// Transformed text for a `text.final` node (`{"text":"..."}`).
    Transform(String),
    /// Empty acknowledgement for a `text.sink` node (`{}`).
    Sink,
}

#[derive(Serialize)]
struct TransformResponse<'a> {
    text: &'a str,
}

#[derive(Serialize)]
struct EmptySinkResponse {}

/// Errors returned by the plugin SDK.
#[derive(Debug)]
pub enum SdkError {
    /// Underlying I/O error.
    Io(io::Error),
    /// Input or output JSON frame exceeded [`MAX_FRAME_BYTES`].
    FrameTooLarge { size: usize, limit: usize },
    /// Malformed request JSON or serialization failure.
    InvalidJson(serde_json::Error),
    /// Bundled file path was invalid or [`FILES_DIR_ENV`] was not set.
    InvalidBundledPath(String),
    /// Multi-node router received an unknown or missing node identifier.
    UnknownNode(String),
    /// Plugin handler returned an application error.
    Handler(String),
}

impl fmt::Display for SdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::FrameTooLarge { size, limit } => {
                write!(f, "frame size {size} bytes exceeds limit {limit} bytes")
            }
            Self::InvalidJson(err) => write!(f, "JSON error: {err}"),
            Self::InvalidBundledPath(msg) => write!(f, "bundled file error: {msg}"),
            Self::UnknownNode(id) => write!(f, "unknown declared node '{id}'"),
            Self::Handler(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for SdkError {}

impl From<io::Error> for SdkError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for SdkError {
    fn from(err: serde_json::Error) -> Self {
        Self::InvalidJson(err)
    }
}

/// Reads and parses a single [`Request`] from `reader`, enforcing [`MAX_FRAME_BYTES`].
pub fn read_request<R: Read>(reader: R) -> Result<Request, SdkError> {
    let mut raw = Vec::new();
    reader
        .take((MAX_FRAME_BYTES + 1) as u64)
        .read_to_end(&mut raw)?;
    if raw.len() > MAX_FRAME_BYTES {
        return Err(SdkError::FrameTooLarge {
            size: raw.len(),
            limit: MAX_FRAME_BYTES,
        });
    }
    Ok(serde_json::from_slice(&raw)?)
}

/// Serializes `output` as one UTF-8 JSON line and writes it to `writer`, enforcing
/// [`MAX_FRAME_BYTES`] (including the trailing newline).
pub fn write_output<W: Write>(mut writer: W, output: &PluginOutput) -> Result<(), SdkError> {
    let mut encoded = match output {
        PluginOutput::Transform(text) => serde_json::to_vec(&TransformResponse { text })?,
        PluginOutput::Sink => serde_json::to_vec(&EmptySinkResponse {})?,
    };
    encoded.push(b'\n');
    if encoded.len() > MAX_FRAME_BYTES {
        return Err(SdkError::FrameTooLarge {
            size: encoded.len(),
            limit: MAX_FRAME_BYTES,
        });
    }
    writer.write_all(&encoded)?;
    writer.flush()?;
    Ok(())
}

/// Runs a `text.final` transform handler over arbitrary `reader` and `writer` streams.
pub fn run_transform_io<R, W, F>(reader: R, writer: W, handler: F) -> Result<(), SdkError>
where
    R: Read,
    W: Write,
    F: FnOnce(Request) -> Result<String, SdkError>,
{
    let req = read_request(reader)?;
    let out = handler(req)?;
    write_output(writer, &PluginOutput::Transform(out))
}

/// Runs a `text.sink` output-only handler over arbitrary `reader` and `writer` streams.
pub fn run_sink_io<R, W, F>(reader: R, writer: W, handler: F) -> Result<(), SdkError>
where
    R: Read,
    W: Write,
    F: FnOnce(Request) -> Result<(), SdkError>,
{
    let req = read_request(reader)?;
    handler(req)?;
    write_output(writer, &PluginOutput::Sink)
}

/// Runs a multi-node handler over arbitrary `reader` and `writer` streams.
pub fn run_router_io<R, W, F>(reader: R, writer: W, handler: F) -> Result<(), SdkError>
where
    R: Read,
    W: Write,
    F: FnOnce(Request) -> Result<PluginOutput, SdkError>,
{
    let req = read_request(reader)?;
    let out = handler(req)?;
    write_output(writer, &out)
}

/// Runs a single-node `text.final` transform plugin on standard input and output.
pub fn run_transform<F>(handler: F) -> Result<(), SdkError>
where
    F: FnOnce(Request) -> Result<String, SdkError>,
{
    run_transform_io(io::stdin().lock(), io::stdout().lock(), handler)
}

/// Runs a single-node `text.sink` output-only plugin on standard input and output.
pub fn run_sink<F>(handler: F) -> Result<(), SdkError>
where
    F: FnOnce(Request) -> Result<(), SdkError>,
{
    run_sink_io(io::stdin().lock(), io::stdout().lock(), handler)
}

/// Runs a multi-node plugin on standard input and output, dispatching on [`Request::node_id`].
pub fn run_router<F>(handler: F) -> Result<(), SdkError>
where
    F: FnOnce(Request) -> Result<PluginOutput, SdkError>,
{
    run_router_io(io::stdin().lock(), io::stdout().lock(), handler)
}

/// Returns the installed bundled files directory from [`FILES_DIR_ENV`], if set and non-empty.
pub fn bundled_files_dir() -> Option<PathBuf> {
    env::var_os(FILES_DIR_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn validate_rel_posix_path(rel_path: &str) -> Result<(), SdkError> {
    if rel_path.is_empty()
        || rel_path.starts_with('/')
        || rel_path.ends_with('/')
        || rel_path.contains('\\')
        || rel_path.contains(':')
        || rel_path.chars().any(char::is_control)
    {
        return Err(SdkError::InvalidBundledPath(format!(
            "invalid relative bundled path '{rel_path}'"
        )));
    }
    for seg in rel_path.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(SdkError::InvalidBundledPath(format!(
                "unsafe path segment in '{rel_path}'"
            )));
        }
    }
    Ok(())
}

/// Resolves a declared POSIX relative path (such as `"data/dict.tsv"`) inside [`FILES_DIR_ENV`].
///
/// Rejects absolute paths, backslashes, drive letters and `..` segments.
pub fn bundled_file_path(rel_posix_path: &str) -> Result<PathBuf, SdkError> {
    validate_rel_posix_path(rel_posix_path)?;
    let mut path = bundled_files_dir().ok_or_else(|| {
        SdkError::InvalidBundledPath(format!("{FILES_DIR_ENV} is not set"))
    })?;
    for seg in rel_posix_path.split('/') {
        path.push(seg);
    }
    Ok(path)
}

/// Reads a UTF-8 bundled file declared in `plugin.json` from [`FILES_DIR_ENV`].
pub fn read_bundled_string(rel_posix_path: &str) -> Result<String, SdkError> {
    let path = bundled_file_path(rel_posix_path)?;
    Ok(fs::read_to_string(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn read_request_parses_protocol_2_params_and_helpers() {
        let raw = br#"{"text":"hello","node":"clean","params":{"tag":"[A]","repeat":2,"ratio":0.5,"loud":true}}"#;
        let req = read_request(Cursor::new(raw)).unwrap();
        assert_eq!(req.text, "hello");
        assert_eq!(req.node_id(), Some("clean"));
        assert_eq!(req.param_str("tag"), Some("[A]"));
        assert_eq!(req.param_i64("repeat"), Some(2));
        assert_eq!(req.param_f64("ratio"), Some(0.5));
        assert_eq!(req.param_f64("repeat"), Some(2.0));
        assert_eq!(req.param_bool("loud"), Some(true));
        assert_eq!(req.param_str("missing"), None);
    }

    #[test]
    fn frame_limit_is_enforced_on_both_input_and_output() {
        let oversized = vec![b' '; MAX_FRAME_BYTES + 1];
        assert!(matches!(
            read_request(Cursor::new(oversized)),
            Err(SdkError::FrameTooLarge { .. })
        ));

        let mut out = Vec::new();
        let big = "a".repeat(MAX_FRAME_BYTES);
        assert!(matches!(
            write_output(&mut out, &PluginOutput::Transform(big)),
            Err(SdkError::FrameTooLarge { .. })
        ));
        assert!(out.is_empty());
    }

    #[test]
    fn transform_sink_and_router_io_produce_contract_json() {
        let mut out = Vec::new();
        run_transform_io(
            Cursor::new(br#"{"text":"hi","node":"t","params":{"p":"!"}}"#),
            &mut out,
            |req| Ok(format!("{}{}", req.text, req.param_str("p").unwrap_or(""))),
        )
        .unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "{\"text\":\"hi!\"}\n");

        let mut sink_out = Vec::new();
        run_sink_io(
            Cursor::new(br#"{"text":"observed","node":"s"}"#),
            &mut sink_out,
            |req| {
                assert_eq!(req.text, "observed");
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(String::from_utf8(sink_out).unwrap(), "{}\n");

        let mut routed = Vec::new();
        run_router_io(
            Cursor::new(br#"{"text":"abc","node":"upper"}"#),
            &mut routed,
            |req| match req.node_id() {
                Some("upper") => Ok(PluginOutput::Transform(req.text.to_uppercase())),
                other => Err(SdkError::UnknownNode(other.unwrap_or("").to_owned())),
            },
        )
        .unwrap();
        assert_eq!(String::from_utf8(routed).unwrap(), "{\"text\":\"ABC\"}\n");
    }

    #[test]
    fn bundled_path_validation_rejects_traversal_and_unsafe_paths() {
        for bad in ["", "/abs", "data/", "../escape", "data/../x", "a\\b", "C:file", "a\0b"] {
            assert!(
                matches!(validate_rel_posix_path(bad), Err(SdkError::InvalidBundledPath(_))),
                "expected rejection for '{bad}'"
            );
        }
        assert!(validate_rel_posix_path("data/dict.tsv").is_ok());
    }
}
