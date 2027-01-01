//! Asking for files and folders with the system's own dialog.
use crate::{Background, Reporter};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileDialogKind {
    #[default]
    OpenFile,
    OpenFiles,
    OpenFolder,
    OpenFolders,
    /// Where to save a file. The system asks before one is replaced.
    SaveFile,
}

/// What the dialog shows. Empty parts are left to the system.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDialog {
    pub kind: FileDialogKind,
    pub title: String,
    /// The folder it starts in.
    pub directory: Option<PathBuf>,
    /// The name it suggests for a file to save.
    pub file_name: String,
    /// Kinds of files to choose from: a name, and its extensions without the dot.
    pub filters: Vec<(String, Vec<String>)>,
}

/// A dialog a view has asked for. The host shows it and reports the chosen paths once, or drops
/// this when nothing was chosen.
pub struct FileDialogRequest {
    pub dialog: FileDialog,
    pub reporter: Reporter<Vec<PathBuf>>,
}

impl crate::Frame<'_> {
    /// Show the system's dialog for files or folders. The window goes on meanwhile.
    ///
    /// Keep what this returns. The chosen paths arrive in it once. When it is done without any,
    /// the dialog was cancelled or there is none on this system. Dropping it ignores the answer,
    /// and the dialog stays until somebody closes it.
    pub fn file_dialog(&mut self, dialog: FileDialog) -> Background<Vec<PathBuf>> {
        let (background, reporter) = Background::pair(self.ui.waker.clone());
        self.ui
            .file_dialogs
            .push(FileDialogRequest { dialog, reporter });
        background
    }
}
