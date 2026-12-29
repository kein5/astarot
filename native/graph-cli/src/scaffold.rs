//! Offline authoring only. Never invoke Cargo or a candidate here.
use super::{PlanError, Result};
use astarot_core::controller::live::PluginDoctorResponse;
use std::{env, fs, io::Write, path::Path};

const FILES: &[(&str, &[u8])] = &[
    ("Cargo.toml", include_bytes!("../template/Cargo.toml.in")),
    ("Cargo.lock", include_bytes!("../template/Cargo.lock.in")),
    ("README.md", include_bytes!("../template/README.md.in")),
    (
        "sdk/Cargo.toml",
        include_bytes!("../template/sdk/Cargo.toml.in"),
    ),
    (
        "sdk/src/lib.rs",
        include_bytes!("../../plugin-sdk/src/lib.rs"),
    ),
    ("sdk/LICENSE", include_bytes!("../../../LICENSE")),
    (
        "src/main.rs",
        include_bytes!("../../../docs/internals/plugin-templates/rust-prefix/src/main.rs"),
    ),
    (
        "data/dict.tsv",
        include_bytes!("../../../docs/internals/plugin-templates/rust-prefix/data/dict.tsv"),
    ),
    (
        "examples/stage.rs",
        include_bytes!("../template/examples/stage.rs"),
    ),
    (
        "tests/dictionary.rs",
        include_bytes!("../template/tests/dictionary.rs"),
    ),
];

pub fn init(root: &Path) -> Result<()> {
    if !root.try_exists().map_err(|_| PlanError::Io)? {
        fs::create_dir_all(root).map_err(|_| PlanError::Io)?;
    }
    if !root.symlink_metadata().map_err(|_| PlanError::Io)?.is_dir()
        || fs::read_dir(root)
            .map_err(|_| PlanError::Io)?
            .next()
            .is_some()
    {
        return Err(PlanError::ValidationFailed(vec![
            "expected an empty directory, without a symlink".into(),
        ])
        .into());
    }
    let mut manifest: astarot_core::plugin::Manifest = serde_json::from_str(include_str!(
        "../../../docs/internals/plugin-templates/rust-prefix/plugin.json.example"
    ))
    .expect("built-in plugin manifest");
    manifest.os = env::consts::OS.into();
    manifest.arch = env::consts::ARCH.into();
    manifest.program.push_str(env::consts::EXE_SUFFIX);
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|_| PlanError::Io)?;
    for dir in ["sdk", "sdk/src", "src", "data", "examples", "tests"] {
        fs::create_dir(root.join(dir)).map_err(|_| PlanError::Io)?;
    }
    for &(name, data) in FILES
        .iter()
        .chain([("plugin.json.example", bytes.as_slice())].iter())
    {
        fs::File::create_new(root.join(name))
            .and_then(|mut f| f.write_all(data))
            .map_err(|_| PlanError::Io)?;
    }
    Ok(())
}

pub fn doctor() -> PluginDoctorResponse {
    let path = env::var_os("PATH").unwrap_or_default();
    let found = |tool: &str| {
        let name = format!("{tool}{}", env::consts::EXE_SUFFIX);
        env::split_paths(&path).any(|dir| dir.join(&name).is_file())
    };
    PluginDoctorResponse {
        os: env::consts::OS.into(),
        arch: env::consts::ARCH.into(),
        cargo_found: found("cargo"),
        rustc_found: found("rustc"),
    }
}
