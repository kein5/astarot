//! Native file/folder picker and confirmation dialog boundary.

use std::path::{Path, PathBuf};

/// File extension filter for open/save dialogs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

/// Kind of confirmation dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    Info,
    Warning,
    Error,
}

/// OS native dialog boundary.
pub trait DialogService: Send + Sync {
    fn pick_file(
        &self,
        title: &str,
        initial_dir: Option<&Path>,
        filters: &[FileFilter],
    ) -> Option<PathBuf>;

    fn pick_folder(&self, title: &str, initial_dir: Option<&Path>) -> Option<PathBuf>;

    fn confirm(&self, kind: DialogKind, title: &str, message: &str) -> bool;
}
