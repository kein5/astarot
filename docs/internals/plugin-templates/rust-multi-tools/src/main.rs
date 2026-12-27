// Official ASTAROT protocol 2 multi-node sample (transform + output-only sink)
// using astarot-plugin-sdk.
// Build:
//   cargo build --release
//   Output: target/release/rust_multi_tools (or target/release/rust_multi_tools.exe on Windows)
use astarot_plugin_sdk::{PluginOutput, Request, SdkError, read_bundled_string, run_router};
use std::{fs::OpenOptions, io::Write};

fn apply_rules(mut text: String) -> String {
    let Ok(contents) = read_bundled_string("data/rules.tsv") else {
        return text;
    };
    for line in contents.lines() {
        if let Some((from, to)) = line.split_once('\t')
            && !from.is_empty()
        {
            text = text.replace(from, to);
        }
    }
    text
}

fn run_cleanup(req: &Request) -> String {
    let collapse_spaces = req.param_bool("collapse_spaces").unwrap_or(true);
    let case_mode = req.param_str("case_mode").unwrap_or("keep");
    let suffix = req.param_str("suffix").unwrap_or("");
    let keep_ratio = req.param_f64("keep_word_ratio").unwrap_or(1.0).clamp(0.25, 1.0);

    let mut body = apply_rules(req.text.clone());
    if collapse_spaces {
        body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if keep_ratio < 1.0 {
        let words: Vec<&str> = body.split_whitespace().collect();
        if !words.is_empty() {
            let keep = ((words.len() as f64) * keep_ratio).ceil().max(1.0) as usize;
            body = words[..keep.min(words.len())].join(" ");
        }
    }
    match case_mode {
        "upper" => body = body.to_uppercase(),
        "lower" => body = body.to_lowercase(),
        _ => {}
    }
    format!("{body}{suffix}")
}

fn sanitize_filename(raw: &str) -> Result<&str, SdkError> {
    if raw.is_empty()
        || raw.len() > 64
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains("..")
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(SdkError::Handler(format!("invalid log filename '{raw}'")));
    }
    Ok(raw)
}

fn run_jsonl_sink(req: &Request) -> Result<(), SdkError> {
    let filename = sanitize_filename(req.param_str("filename").unwrap_or("messages.jsonl"))?;
    let include_length = req.param_bool("include_length").unwrap_or(true);

    let record = if include_length {
        serde_json::json!({
            "text": req.text,
            "chars": req.text.chars().count(),
        })
    } else {
        serde_json::json!({
            "text": req.text,
        })
    };
    let mut line = serde_json::to_string(&record)?;
    line.push('\n');

    // ASTAROT runs every node in its own isolated working directory, so writing to a relative
    // filename keeps records scoped to this node and source side.
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(filename)?;
    file.write_all(line.as_bytes())?;
    file.flush()?;
    Ok(())
}

fn main() -> Result<(), SdkError> {
    run_router(|req| match req.node_id() {
        Some("text_cleanup") => Ok(PluginOutput::Transform(run_cleanup(&req))),
        Some("jsonl_archive_sink") => {
            run_jsonl_sink(&req)?;
            Ok(PluginOutput::Sink)
        }
        other => Err(SdkError::UnknownNode(
            other.unwrap_or("<missing>").to_owned(),
        )),
    })
}
