// Run manually after reviewing and building the plugin.
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

fn hex_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read("plugin.json.example")?)?;
    let program = format!("rust_prefix{}", std::env::consts::EXE_SUFFIX);
    if manifest["program"] != program || manifest["files"][0]["path"] != "data/dict.tsv" {
        return Err("expected the sample executable and dictionary".into());
    }
    let binary = fs::read(Path::new("target/release").join(&program))?;
    let dictionary = fs::read("data/dict.tsv")?;
    manifest["program_sha256"] = hex_digest(&binary).into();
    manifest["files"][0]["sha256"] = hex_digest(&dictionary).into();
    fs::create_dir("package")?;
    fs::create_dir("package/data")?;
    fs::write(Path::new("package").join(program), binary)?;
    fs::write("package/data/dict.tsv", dictionary)?;
    fs::write("package/plugin.json", serde_json::to_vec_pretty(&manifest)?)?;
    Ok(())
}
