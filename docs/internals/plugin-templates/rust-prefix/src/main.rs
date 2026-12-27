// Official ASTAROT protocol 2 single-node transform sample using astarot-plugin-sdk.
// Build:
//   cargo build --release
//   Output: target/release/rust_prefix (or target/release/rust_prefix.exe on Windows)
use astarot_plugin_sdk::{SdkError, read_bundled_string, run_transform};

fn apply_dictionary(text: &str) -> String {
    let mut out = text.to_owned();
    let Ok(contents) = read_bundled_string("data/dict.tsv") else {
        return out;
    };
    for line in contents.lines() {
        if let Some((from, to)) = line.split_once('\t')
            && !from.is_empty()
        {
            out = out.replace(from, to);
        }
    }
    out
}

fn main() -> Result<(), SdkError> {
    run_transform(|req| {
        let prefix = req.param_str("prefix").unwrap_or("[TAG] ");
        let repeat = req.param_i64("repeat").unwrap_or(1).clamp(1, 3) as usize;
        let uppercase = req.param_bool("uppercase").unwrap_or(false);
        let position = req.param_str("position").unwrap_or("start");

        let mut body = apply_dictionary(&req.text);
        if uppercase {
            body = body.to_uppercase();
        }
        let tag = prefix.repeat(repeat);
        let out = if position == "end" {
            format!("{body}{tag}")
        } else {
            format!("{tag}{body}")
        };
        Ok(out)
    })
}
