//! Turns `locales/en.yml` and `locales/ja.yml` into what the crate embeds: one Fluent file per
//! language and the Rust constants of the keys, all in `OUT_DIR`. The locale files stay the source
//! of truth (the Tauri UI reads the same files), and nothing generated is committed.

use std::env;
use std::fs;
use std::path::PathBuf;

#[path = "codegen/convert.rs"]
mod convert;

/// The languages of the UI, the reference language first: a text a language lacks is shown in it,
/// as the Tauri UI's `fallbackLng` does. `LANGUAGES` in src/lib.rs lists the same.
const LANGUAGES: [&str; 2] = ["en", "ja"];

fn main() {
    if let Err(error) = generate() {
        // Cargo shows a build script's panic with its output; the message names the key.
        panic!("native/i18n/build.rs: {error}");
    }
}

fn generate() -> Result<(), String> {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("no CARGO_MANIFEST_DIR")?);
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("no OUT_DIR")?);
    let locales_dir = manifest_dir.join("../../locales");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=codegen/convert.rs");

    let mut locales = Vec::new();
    for language in LANGUAGES {
        let path = locales_dir.join(format!("{language}.yml"));
        println!("cargo:rerun-if-changed={}", path.display());
        let source =
            fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        locales.push(convert::read_locale(language, &source)?);
    }
    let catalog = convert::convert(&locales)?;
    for (language, file) in &catalog.fluent {
        write(&out_dir.join(format!("{language}.ftl")), file)?;
    }
    write(
        &out_dir.join("keys.rs"),
        &convert::rust_keys(&catalog.messages)?,
    )?;
    write(
        &out_dir.join("index.rs"),
        &convert::rust_index(&catalog.messages),
    )?;
    write(
        &out_dir.join("reference_texts.rs"),
        &convert::rust_reference_texts(&catalog.messages),
    )?;
    let ja_messages = catalog
        .locale_messages
        .iter()
        .find(|(lang, _)| lang == "ja")
        .map(|(_, msgs)| msgs.as_slice())
        .unwrap_or(&[]);
    write(
        &out_dir.join("japanese_texts.rs"),
        &convert::rust_locale_texts(&catalog.messages, ja_messages, "JAPANESE_TEXTS"),
    )
}

fn write(path: &PathBuf, content: &str) -> Result<(), String> {
    fs::write(path, content).map_err(|error| format!("{}: {error}", path.display()))
}
