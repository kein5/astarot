// Minimal ASTAROT protocol 2 plugin template in Rust.
// Build:
//   cargo build --release
//   Output: target/release/rust_prefix (or target/release/rust_prefix.exe on Windows)
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read},
    path::PathBuf,
};

#[derive(Deserialize)]
struct RequestFrame {
    text: String,
    #[serde(default)]
    params: Params,
}

#[derive(Deserialize)]
struct Params {
    #[serde(default = "default_prefix")]
    prefix: String,
    #[serde(default = "default_repeat")]
    repeat: usize,
    #[serde(default)]
    uppercase: bool,
    #[serde(default = "default_position")]
    position: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            prefix: default_prefix(),
            repeat: default_repeat(),
            uppercase: false,
            position: default_position(),
        }
    }
}

fn default_prefix() -> String {
    String::from("[TAG] ")
}

fn default_repeat() -> usize {
    1
}

fn default_position() -> String {
    String::from("start")
}

#[derive(Serialize)]
struct ResponseFrame {
    text: String,
}

fn apply_dictionary(mut text: String) -> String {
    let Some(files_dir) = env::var_os("ASTAROT_PLUGIN_FILES_DIR") else {
        return text;
    };
    let path = PathBuf::from(files_dir).join("data").join("dict.tsv");
    let Ok(contents) = fs::read_to_string(path) else {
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

fn main() -> io::Result<()> {
    let mut input = String::new();
    io::stdin().take(65537).read_to_string(&mut input)?;
    if input.len() > 65536 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let req: RequestFrame =
        serde_json::from_str(&input).map_err(|_| io::ErrorKind::InvalidData)?;

    let mut body = apply_dictionary(req.text);
    if req.params.uppercase {
        body = body.to_uppercase();
    }
    let tag = req.params.prefix.repeat(req.params.repeat.clamp(1, 3));
    let out = if req.params.position == "end" {
        format!("{body}{tag}")
    } else {
        format!("{tag}{body}")
    };
    let encoded =
        serde_json::to_string(&ResponseFrame { text: out }).map_err(|_| io::ErrorKind::Other)?;
    println!("{encoded}");
    Ok(())
}
