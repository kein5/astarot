// Build the standalone example for the target. No interpreter or extra installed files.
fn main() {
    use std::{env, path::PathBuf, process::Command};
    println!("cargo:rerun-if-changed=sample.rs");
    let dst = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sample.bin");
    let mut rustc = Command::new(env::var_os("RUSTC").unwrap());
    // Avoid copying and hashing the GNU debug symbols on every Windows launch.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        rustc.args(["-C", "strip=symbols"]);
    }
    assert!(
        rustc
            .args([
                "--edition=2024",
                "--target",
                &env::var("TARGET").unwrap(),
                "-O",
                "sample.rs",
                "-o"
            ])
            .arg(dst)
            .status()
            .unwrap()
            .success()
    );
}
