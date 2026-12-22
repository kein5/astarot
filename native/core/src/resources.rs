//! Where the files shipped with the app are: speech.cpp, the helper programs, the license texts
//! (decision 7 in `docs/records/core-integration.md`).
//!
//! The packages keep them in a `_internal` folder, the name the Python sidecar's resources had,
//! so that the installer's update step, which swaps that folder as a whole, also takes away the
//! Python runtime of an older version:
//!
//! - beside the binary (the Windows installer and ZIP, the Linux tar.gz, the deb and rpm in
//!   `/opt/astarot`, `/opt/vrct-vox` up to 0.6.x):
//!   `<app>/_internal/build/speechcpp`
//! - in the AppImage, where the binary is `usr/bin/astarot`:
//!   `usr/lib/astarot/_internal/build/speechcpp` (`usr/lib/vrct-vox` up to 0.6.x)
//! - a development checkout keeps them in `build/` at its root (`build/speechcpp`, and the
//!   libraries in `build/onnxruntime` and `build/openvr`); a debug build of the app names that root
//!   with [`use_development_checkout`].
//!
//! speech.cpp is bundled as one folder per build: `build/speechcpp` is the Vulkan build (the
//! only one on Windows), and the Linux packages add the CPU build in `build/speechcpp-cpu`
//! (decision 5 in `docs/records/core-integration.md`).
//!
//! Callers ask by the path inside the folder (`"build/speechcpp"`).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folder of the shipped files beside the binary.
pub const FOLDER: &str = "_internal";

static DEVELOPMENT_CHECKOUT: OnceLock<PathBuf> = OnceLock::new();

/// A debug build of the app runs from the workspace's `target/`; its shipped files are staged in the
/// checkout's `build/` (`build/speechcpp`, `build/astarot-rvc-worker.exe`). Set once, before the
/// backend starts. Packaged builds never call it, and tests leave it unset.
pub fn use_development_checkout(root: PathBuf) {
    let _ = DEVELOPMENT_CHECKOUT.set(root);
}

/// The folders searched, in order.
pub fn folders(app_dir: &Path) -> Vec<PathBuf> {
    folders_from(DEVELOPMENT_CHECKOUT.get().map(PathBuf::as_path), app_dir)
}

/// [`folders`] from its inputs.
fn folders_from(checkout: Option<&Path>, app_dir: &Path) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(root) = checkout {
        folders.push(root.to_path_buf());
        // What the packages have beside `_internal/build` (`_internal/onnxruntime`), the tools put
        // in the checkout's `build/` too.
        folders.push(root.join("build"));
    }
    folders.push(app_dir.join(FOLDER));
    if cfg!(target_os = "linux") {
        // The AppImage: usr/bin/astarot with its files in usr/lib/astarot. Each AppImage carries
        // its own, so the name up to 0.6.x is not looked for.
        if let Some(prefix) = app_dir.parent() {
            folders.push(prefix.join("lib").join(astarot_app_identity::LINUX_PACKAGE.current()).join(FOLDER));
        }
    }
    folders
}

/// The shipped file or folder `relative` (`"build/speechcpp"`): the first that exists, or
/// `<app>/<relative>` when none does (a source checkout run from its root), so that the caller
/// reports the path it looked for.
pub fn locate(app_dir: &Path, relative: &str) -> PathBuf {
    locate_in(folders(app_dir), app_dir, relative)
}

/// [`locate`] in `folders`.
fn locate_in(folders: Vec<PathBuf>, app_dir: &Path, relative: &str) -> PathBuf {
    folders
        .into_iter()
        .map(|folder| folder.join(relative))
        .find(|path| path.exists())
        .unwrap_or_else(|| app_dir.join(relative))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shipped_libraries::{ONNX_RUNTIME, OPENVR};

    #[test]
    fn the_folder_beside_the_binary_comes_first_and_a_checkout_is_the_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        std::fs::create_dir_all(app.join("build/speechcpp")).unwrap();
        assert_eq!(locate(&app, "build/speechcpp"), app.join("build/speechcpp"), "a checkout run from its root");
        std::fs::create_dir_all(app.join("_internal/build/speechcpp")).unwrap();
        assert_eq!(locate(&app, "build/speechcpp"), app.join("_internal/build/speechcpp"));
        assert_eq!(locate(&app, "build/missing"), app.join("build/missing"), "the path looked for");
    }

    #[test]
    fn a_debug_build_reads_the_checkouts_build_folder_before_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let checkout = dir.path().join("checkout");
        // The debug build runs from the checkout's target/debug.
        let app = checkout.join("target/debug");
        let own = app.join("_internal");
        std::fs::create_dir_all(own.join("build/speechcpp")).unwrap();
        std::fs::create_dir_all(own.join("build/speechcpp-cpu")).unwrap();
        std::fs::create_dir_all(checkout.join("build/speechcpp")).unwrap();
        let found = |relative: &str| locate_in(folders_from(Some(&checkout), &app), &app, relative);
        assert_eq!(found("build/speechcpp"), checkout.join("build/speechcpp"));
        assert_eq!(found("build/speechcpp-cpu"), own.join("build/speechcpp-cpu"), "what the checkout does not have");
        assert_eq!(found("build/missing"), app.join("build/missing"), "the path looked for");
        // Without the checkout, as in a package, its build/ is not looked at.
        assert_eq!(locate_in(folders_from(None, &app), &app, "build/speechcpp"), own.join("build/speechcpp"));
    }

    #[test]
    fn a_debug_build_finds_the_libraries_in_the_checkouts_build_folder() {
        let dir = tempfile::tempdir().unwrap();
        let checkout = dir.path().join("checkout");
        let app = checkout.join("target/debug");
        let put = |file: PathBuf| {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"library").unwrap();
            file
        };
        for relative in [ONNX_RUNTIME, OPENVR] {
            let found = |checkout: Option<&Path>| locate_in(folders_from(checkout, &app), &app, relative);
            assert_eq!(found(Some(&checkout)), app.join(relative), "the path looked for");
            let own = put(app.join("_internal").join(relative));
            assert_eq!(found(Some(&checkout)), own, "what the checkout does not have");
            // Where tools/runtime_libraries.py puts it.
            let built = put(checkout.join("build").join(relative));
            assert_eq!(found(Some(&checkout)), built);
            assert_eq!(found(None), own, "a package does not look at build/");
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn linux_packages_keep_the_files_under_lib() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("usr/bin");
        let shipped = dir.path().join("usr/lib/astarot/_internal/build/speechcpp");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&shipped).unwrap();
        assert_eq!(locate(&bin, "build/speechcpp"), shipped);
        // The folder of an AppImage up to 0.6.x is not this version's.
        let older = dir.path().join("old/usr/lib/vrct-vox/_internal/build/speechcpp");
        std::fs::create_dir_all(&older).unwrap();
        std::fs::create_dir_all(dir.path().join("old/usr/bin")).unwrap();
        assert_eq!(locate(&dir.path().join("old/usr/bin"), "build/speechcpp"), dir.path().join("old/usr/bin/build/speechcpp"));
    }
}
