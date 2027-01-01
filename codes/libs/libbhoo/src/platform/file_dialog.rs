//! Showing the system's dialogs for files and folders: Windows' own, and on Linux the desktop's
//! through its portal, or `zenity` where there is no portal.
use crate::{FileDialogKind, FileDialogRequest};
use winit::window::Window;

/// Each dialog waits for its answer on a thread of its own.
pub(super) fn show(request: FileDialogRequest, window: &Window) {
    let FileDialogRequest { dialog, reporter } = request;
    let mut system = rfd::FileDialog::new().set_parent(window);
    if !dialog.title.is_empty() {
        system = system.set_title(dialog.title);
    }
    if let Some(directory) = dialog.directory {
        system = system.set_directory(directory);
    }
    if !dialog.file_name.is_empty() {
        system = system.set_file_name(dialog.file_name);
    }
    for (name, extensions) in &dialog.filters {
        system = system.add_filter(name, extensions);
    }
    let kind = dialog.kind;
    // When there can be no thread, this drops the reporter, as if it was cancelled.
    let _ = std::thread::Builder::new()
        .name("bhoo-file-dialog".into())
        .spawn(move || {
            let one = |path: Option<_>| path.map(|path| vec![path]);
            let chosen = match kind {
                FileDialogKind::OpenFile => one(system.pick_file()),
                FileDialogKind::OpenFiles => system.pick_files(),
                FileDialogKind::OpenFolder => one(system.pick_folder()),
                FileDialogKind::OpenFolders => system.pick_folders(),
                FileDialogKind::SaveFile => one(system.save_file()),
            };
            if let Some(chosen) = chosen.filter(|chosen| !chosen.is_empty()) {
                reporter.send(chosen);
            }
        });
}
