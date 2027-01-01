//! What a desktop app needs around its widgets: work on another thread, the system's light or
//! dark mode, its dialogs for files and folders, and a map of what fills a folder.
//!
//! `--report` prints what happens, for `tools/test-bhoo-desktop.py`.
use bhoo::window::{self, FrameAction, WindowOptions};
use bhoo::{
    Background, ColorScheme, FileDialog, FileDialogKind, Frame, MotionPreference, Reporter, Theme,
    TreemapTile,
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// What is in a folder, biggest first.
#[derive(Default)]
struct Contents {
    items: Vec<(String, u64, PathBuf)>,
    files: u64,
    done: bool,
}

/// The size of everything below `path`.
fn measure(path: &Path, files: &mut u64, tell: &mut dyn FnMut(u64) -> bool) -> u64 {
    let Ok(found) = fs::symlink_metadata(path) else {
        return 0;
    };
    *files += 1;
    if !tell(*files) || !found.is_dir() {
        return found.len();
    }
    let inside = fs::read_dir(path).into_iter().flatten().flatten();
    inside
        .map(|entry| measure(&entry.path(), files, tell))
        .sum()
}

fn scan(folder: &Path, report: &Reporter<Contents>) {
    let mut contents = Contents::default();
    let mut told = Instant::now();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let mut files = contents.files;
        let size = measure(&entry.path(), &mut files, &mut |files| {
            if told.elapsed() > Duration::from_millis(50) {
                told = Instant::now();
                report.update(Contents {
                    files,
                    ..Contents::default()
                });
            }
            !report.is_cancelled()
        });
        contents.files = files;
        let name = entry.file_name().to_string_lossy().into_owned();
        contents.items.push((name, size, entry.path()));
        if report.is_cancelled() {
            return;
        }
    }
    contents.items.sort_by_key(|item| std::cmp::Reverse(item.1));
    contents.done = true;
    report.send(contents);
}

fn size(bytes: u64) -> String {
    let (mut size, mut unit) = (bytes as f64, "bytes");
    for next in ["KB", "MB", "GB", "TB"] {
        if size < 1000.0 {
            break;
        }
        (size, unit) = (size / 1000.0, next);
    }
    if unit == "bytes" {
        format!("{bytes} bytes")
    } else {
        format!("{size:.1} {unit}")
    }
}

struct App {
    folder: PathBuf,
    contents: Contents,
    scanning: Option<Background<Contents>>,
    choosing: Option<Background<Vec<PathBuf>>>,
    scheme: Option<ColorScheme>,
    in_front: Option<bool>,
    report: bool,
}

impl App {
    fn open(&mut self, frame: &Frame<'_>, folder: PathBuf) {
        self.folder = folder.clone();
        self.contents = Contents::default();
        // This also stops a scan that is still running.
        self.scanning = Some(frame.background(move |report| scan(&folder, report)));
    }

    fn listen(&mut self, frame: &mut Frame<'_>) {
        while let Some(contents) = self.scanning.as_ref().and_then(Background::take) {
            if self.report && contents.done {
                println!("scanned {} {}", contents.items.len(), contents.files);
            }
            self.contents = contents;
        }
        if self.scanning.as_ref().is_some_and(Background::is_done) {
            self.scanning = None;
        }
        if let Some(choosing) = &self.choosing {
            let chosen = choosing.take();
            let done = choosing.is_done();
            if done {
                self.choosing = None;
            }
            if let Some(folder) = chosen.and_then(|paths| paths.into_iter().next()) {
                if self.report {
                    println!("chosen {}", folder.display());
                }
                self.open(frame, folder);
            } else if done && self.report {
                println!("cancelled");
            }
        }
    }

    fn view(&mut self, frame: &mut Frame<'_>) {
        let scheme = frame.use_color_scheme(None, Theme::light(), Theme::default());
        if self.report && self.scheme != Some(scheme) {
            println!("scheme {scheme:?}");
        }
        self.scheme = Some(scheme);
        if self.report && frame.window_activated() {
            println!("activated");
        }
        let in_front = frame.window_in_front();
        if self.report && self.in_front != Some(in_front) {
            println!("front {in_front}");
        }
        self.in_front = Some(in_front);
        self.listen(frame);
        let bounds = frame.available();
        if frame.button(1, "Choose a folder").clicked && self.choosing.is_none() {
            self.choosing = Some(frame.file_dialog(FileDialog {
                kind: FileDialogKind::OpenFolder,
                title: "What fills this folder?".into(),
                directory: Some(self.folder.clone()),
                ..FileDialog::default()
            }));
        }
        let status = if self.scanning.is_some() {
            format!("Counting: {} files", self.contents.files)
        } else {
            let all: u64 = self.contents.items.iter().map(|item| item.1).sum();
            format!("{} in {} files", size(all), self.contents.files)
        };
        frame.label(&status);
        let sizes: Vec<String> = self
            .contents
            .items
            .iter()
            .map(|item| size(item.1))
            .collect();
        let tiles: Vec<TreemapTile<'_>> = self
            .contents
            .items
            .iter()
            .zip(&sizes)
            .map(|((name, bytes, _), size)| TreemapTile {
                label: name,
                detail: size,
                value: *bytes as f64,
                ..TreemapTile::default()
            })
            .collect();
        let top = frame.available().y.max(bounds.y);
        let height = (bounds.y + bounds.height - top - 32.0).max(80.0);
        let map = frame.treemap(2, "What fills the folder", height, &tiles, None);
        let clicked = map
            .clicked
            .map(|index| self.contents.items[index].2.clone());
        let pointed = map
            .pointed
            .map(|index| format!("{} · {}", self.contents.items[index].0, sizes[index]));
        frame.label(
            pointed
                .as_deref()
                .unwrap_or("Point at a tile, or click to open it"),
        );
        if let Some(folder) = clicked {
            if self.report {
                println!("opened {}", folder.display());
            }
            if folder.is_dir() {
                self.open(frame, folder);
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| arguments.iter().any(|argument| argument == flag);
    let (smoke, report) = (has("--smoke-test"), has("--report"));
    let folder = arguments
        .iter()
        .find(|argument| !argument.starts_with("--"));
    let mut app = App {
        folder: folder.map_or_else(|| ".".into(), PathBuf::from),
        contents: Contents::default(),
        scanning: None,
        choosing: None,
        scheme: None,
        in_front: None,
        report,
    };
    let options = WindowOptions {
        title: "Bhoo desktop".into(),
        size: [720, 520],
        motion: if smoke {
            MotionPreference::Reduced
        } else {
            MotionPreference::Full
        },
        capture: std::env::var_os("BHOO_CAPTURE").map(Into::into),
        ..WindowOptions::default()
    };
    let mut started = false;
    window::run(options, move |frame| {
        if !std::mem::replace(&mut started, true) {
            let folder = app.folder.clone();
            app.open(frame, folder);
        }
        app.view(frame);
        if smoke && app.contents.done {
            FrameAction::Exit
        } else {
            FrameAction::Wait
        }
    })?;
    Ok(())
}
