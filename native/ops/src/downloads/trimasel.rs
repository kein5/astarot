//! The optional Windows keyboard lives outside the model catalog and never starts on install.
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{Error, directory, transport, verification::verify_file};

pub const SUPPORTED: bool = cfg!(all(windows, target_arch = "x86_64"));
pub const VERSION: &str = "0.1.0";
pub const SIZE: u64 = 22_825_908;
const URL: &str = "https://github.com/kein5/trimasel/releases/download/v0.1.0/TRIMASEL-0.1.0-windows-x64.zip";
const SHA: &str = "a3edd23c58bc7fd96fa69fe559e42253c7821dbd9acdecc4883ede05813fed3b";
const OWNER: &str = ".astarot-trimasel";
const EXE: &str = "trimasel.exe";
const UNSAFE: Error = Error::Code("unsafe_destination");

// Also verify the installed payload before launch, including the Mozc helpers.
const FILES: &[(&str, u64, &str)] = &[
    ("LICENSE", 1070, "03d4f6f7704b6b07f315bb4a0e55b620f17354bc3889823abce000ba200c501f"),
    ("MANIFEST.txt", 876, "e26e49f754073ea75212b1b9ecc10b9c1f5f171b60c2b4b2fe4b084c62c3987f"),
    ("NOTICE.md", 119522, "193cf9bea3f6917f8564b9ec3ec926d9a20aa2b4df467f4880488c6dd1c0b343"),
    ("trimasel.exe", 5524992, "cfd9b6ebd8e44de600e6b15bce0fd06312454a3c3bf6d00f69cea7af75346712"),
    ("USER-GUIDE.md", 29267, "81cf4310c80fdc2b4481ea73685ea0639782a232a3529d92f11232e6852bfcd3"),
    ("mozc/llama-server.exe", 9937408, "49af96efe3041bc723ce72c69a7ff917ffcd644d69670d46777758b5cbe7d458"),
    ("mozc/mozc_server.exe", 24412160, "cd2114736827049101adf97994568f0069615100285f5158d8d1d523530b5a03"),
    ("mozc/mozc_zenz_scorer.exe", 376832, "b533d2092e1b969a3a17a54a382e59a3e82d893334d6f1b686a50e44572cd72b"),
    ("mozc/trimasel_mozc_launcher.exe", 434176, "18c3136843ebb3660f9cb5aec4a96087ea4b93a82a714c9c97f55baa64d49515"),
];

fn destination(data: &Path) -> PathBuf {
    data.join("trimasel").join(VERSION)
}

fn plain_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if m.file_attributes() & 0x400 != 0 { return false; }
        }
        m.is_dir()
    })
}

pub fn installed(data: &Path) -> bool {
    let dir = destination(data);
    let marker = dir.join(OWNER);
    plain_dir(&data.join("trimasel")) && plain_dir(&dir)
        && fs::symlink_metadata(&marker).is_ok_and(|m| m.is_file() && m.len() == SHA.len() as u64)
        && fs::read_to_string(marker).is_ok_and(|s| s == SHA)
}

fn verify_payload(dir: &Path) -> Result<(), Error> {
    if !plain_dir(dir) || !plain_dir(&dir.join("mozc")) { return Err(UNSAFE); }
    for &(name, size, hash) in FILES {
        verify_file::<Error>(&dir.join(name), size, hash, || Ok(()))?;
    }
    Ok(())
}

pub fn install(data: &Path) -> Result<(), Error> {
    if !SUPPORTED || destination(data).try_exists()? { return Err(UNSAFE); }
    let response = transport::open_public(URL, transport::TIMEOUT, &["github.com", "release-assets.githubusercontent.com"])?;
    publish(data, response)
}

fn publish(data: &Path, input: impl Read) -> Result<(), Error> {
    let root = data.join("trimasel");
    directory(&root)?;
    if !plain_dir(&root) { return Err(UNSAFE); }
    let stage = root.join(uuid::Uuid::new_v4().to_string());
    super::create_private_dir(&stage)?;
    let result = (|| {
        let zip = stage.join("release.zip");
        io::copy(&mut input.take(SIZE + 1), &mut File::create_new(&zip)?)?;
        // Deny writes and replacement from verification through extraction.
        #[cfg(windows)]
        let _archive_guard = {
            use std::os::windows::fs::OpenOptionsExt;
            File::options().read(true).share_mode(1).open(&zip)?
        };
        verify_file::<Error>(&zip, SIZE, SHA, || Ok(()))?;

        // Only this exact reviewed ZIP can reach Windows' built-in extractor.
        let system = std::env::var_os("SystemRoot").ok_or(UNSAFE)?;
        let mut tar = Command::new(PathBuf::from(system).join("System32/tar.exe"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            tar.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        astarot_app_identity::appimage::restore_host_environment(&mut tar);
        if !tar.current_dir(&stage).args(["-xf", "release.zip"]).stderr(Stdio::null()).status()?.success() {
            return Err(Error::Code("extract_failed"));
        }
        let payload = stage.join("TRIMASEL-0.1.0-windows-x64");
        verify_payload(&payload)?;
        fs::write(payload.join(OWNER), SHA)?;
        fs::rename(payload, destination(data))?;
        Ok(())
    })();
    let _ = fs::remove_dir_all(stage);
    result
}

pub fn launch(data: &Path) -> Result<(), Error> {
    if !SUPPORTED || !installed(data) { return Err(UNSAFE); }
    let dir = std::path::absolute(destination(data))?;
    verify_payload(&dir)?;
    let mut command = Command::new(dir.join(EXE));
    astarot_app_identity::appimage::restore_host_environment(&mut command);
    let mut child = command.current_dir(dir).spawn()?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

pub fn uninstall(data: &Path) -> Result<(), Error> {
    if !installed(data) { return Err(UNSAFE); }
    let dir = destination(data);
    let mozc = dir.join("mozc");
    if mozc.try_exists()? && !plain_dir(&mozc) { return Err(UNSAFE); }
    // Try the main executable first. Windows keeps it locked while running.
    for name in std::iter::once(EXE).chain(FILES.iter().map(|f| f.0).filter(|&n| n != EXE)) {
        match fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    fs::remove_file(dir.join(OWNER))?;
    let _ = fs::remove_dir(mozc);
    // Leave files added by the user in place.
    let _ = fs::remove_dir(dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_or_corrupt_archives_never_publish() {
        let tmp = tempfile::tempdir().unwrap();
        for (len, reason) in [(1, "size_mismatch"), (SIZE, "hash_mismatch"), (SIZE+1, "size_mismatch")] {
            assert_eq!(publish(tmp.path(), io::repeat(0).take(len)).unwrap_err().code(), Some(reason));
            assert_eq!(fs::read_dir(tmp.path().join("trimasel")).unwrap().count(), 0);
        }
    }

    #[test]
    fn removal_requires_ownership_and_preserves_unrelated_files() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let dir = destination(data);
        fs::create_dir_all(dir.join("mozc")).unwrap();
        fs::write(dir.join(EXE), "changed").unwrap();
        fs::write(dir.join("keep"), "mine").unwrap();
        assert!(uninstall(data).is_err());
        assert!(dir.join(EXE).exists());
        fs::write(dir.join(OWNER), SHA).unwrap();
        assert!(installed(data));
        assert!(launch(data).is_err());
        uninstall(data).unwrap();
        assert!(!installed(data));
        assert!(!dir.join(EXE).exists());
        assert!(dir.join("keep").exists());
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    #[ignore = "downloads the pinned official release"]
    fn official_release_round_trip_without_launch() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        install(data).unwrap();
        assert!(installed(data));
        verify_payload(&destination(data)).unwrap();
        assert!(install(data).is_err());
        uninstall(data).unwrap();
        assert!(!destination(data).exists());
    }
}
