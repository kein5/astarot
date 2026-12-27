//! Windows executable version information for `astarot-cli.exe` (ADR-029).
//!
//! Keeps `ProductName`, `CompanyName`, `LegalCopyright`, `FileVersion`, and `ProductVersion`
//! synchronized with `native/app` and `tools/update_version.py`.

fn main() {
    #[cfg(target_os = "windows")]
    windows::embed_version_info();
}

#[cfg(target_os = "windows")]
mod windows {
    use std::env;
    use std::fmt::Write as _;
    use std::path::PathBuf;

    const STRINGS: [(&str, &str); 4] = [
        ("ProductName", "ASTAROT"),
        ("FileDescription", "ASTAROT CLI"),
        ("CompanyName", "kein5"),
        (
            "LegalCopyright",
            "Copyright (c) 2023 misyaguziya, Copyright (c) 2026 kein5 (VRCT-VOX changes)",
        ),
    ];

    pub fn embed_version_info() {
        if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
            return;
        }
        let version = env::var("CARGO_PKG_VERSION").expect("cargo sets CARGO_PKG_VERSION");
        let numbers = ["MAJOR", "MINOR", "PATCH"].map(|part| {
            env::var(format!("CARGO_PKG_VERSION_{part}"))
                .ok()
                .and_then(|n| n.parse::<u16>().ok())
                .unwrap_or_else(|| {
                    panic!("the version's {part} part must fit a Windows version number")
                })
        });
        let script = version_script(&version, numbers);
        let path = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR"))
            .join("astarot-cli.rc");
        std::fs::write(&path, script).expect("write astarot-cli.rc");
        embed_resource::compile(&path, embed_resource::NONE)
            .manifest_required()
            .expect("compile Windows VERSIONINFO resource for astarot-cli");
    }

    fn version_script(version: &str, [major, minor, patch]: [u16; 3]) -> String {
        let mut script = String::from("#pragma code_page(65001)\n");
        writeln!(script, "1 VERSIONINFO").unwrap();
        writeln!(script, "FILEVERSION {major},{minor},{patch},0").unwrap();
        writeln!(script, "PRODUCTVERSION {major},{minor},{patch},0").unwrap();
        script.push_str(
            "FILEFLAGSMASK 0x3fL\nFILEFLAGS 0x0L\nFILEOS 0x40004L\nFILETYPE 0x1L\nFILESUBTYPE 0x0L\n",
        );
        script.push_str("BEGIN\nBLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"000004b0\"\nBEGIN\n");
        for (name, value) in STRINGS {
            writeln!(script, "VALUE \"{name}\", \"{}\"", quoted(value)).unwrap();
        }
        for name in ["FileVersion", "ProductVersion"] {
            writeln!(script, "VALUE \"{name}\", \"{}\"", quoted(version)).unwrap();
        }
        script.push_str(
            "END\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x0, 0x4b0\nEND\nEND\n",
        );
        script
    }

    fn quoted(text: &str) -> String {
        text.replace('\\', "\\\\").replace('"', "\"\"")
    }
}
