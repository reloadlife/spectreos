//! An app with its own fonts and icons: the files in a folder, in a list for mouse and keyboard.
//!
//! Enter or a double click opens a folder, Backspace goes back, and the button copies a path.
//! `--report` prints what happens, for `tools/test-bhoo-desktop.py`.
use bhoo::window::{self, FrameAction, WindowOptions};
use bhoo::{
    AppFonts, Frame, Image, ImageFit, Key, PickList, PickListState, Rect, TextStyle, Theme,
};
use std::{fs, path::PathBuf};

const FOLDER: &str = r#"<svg viewBox="0 0 24 24" stroke-width="2">
  <path d="M3 18V6a2 2 0 0 1 2-2h4l2 3h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
</svg>"#;
const FILE: &str = r#"<svg viewBox="0 0 24 24" stroke-width="2">
  <rect x="5" y="3" width="14" height="18" rx="2" /><line x1="9" y1="9" x2="15" y2="9" />
  <line x1="9" y1="13" x2="15" y2="13" />
</svg>"#;

struct App {
    folder: PathBuf,
    names: Vec<(String, bool)>,
    list: PickListState,
    folder_icon: Image,
    file_icon: Image,
    report: bool,
}

impl App {
    fn open(&mut self, folder: PathBuf) {
        let found = fs::read_dir(&folder).into_iter().flatten().flatten();
        self.names = found
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                (name, entry.path().is_dir())
            })
            .collect();
        self.names
            .sort_by_key(|(name, folder)| (!folder, name.clone()));
        self.say(&format!("folder {}", folder.display()));
        self.folder = folder;
        self.list = PickListState::default();
        self.list.select((!self.names.is_empty()).then_some(0));
    }

    fn say(&self, line: &str) {
        if self.report {
            println!("{line}");
        }
    }

    fn view(&mut self, frame: &mut Frame<'_>) {
        frame.use_color_scheme(None, Theme::light(), Theme::default());
        if frame.button(1, "Copy the path").clicked
            && let Some((name, _)) = self.list.selected().map(|row| &self.names[row])
        {
            frame.copy_text(self.folder.join(name).to_string_lossy());
        }
        let area = frame.available();
        let list = PickList {
            label: "Files",
            height: (area.height - 16.0).max(100.0),
            row_height: 36.0,
            count: self.names.len(),
            ..PickList::default()
        };
        let (names, folder, file) = (&self.names, &self.folder_icon, &self.file_icon);
        let answer = frame.pick_list(2, list, &mut self.list, |frame, row| {
            let (name, is_folder) = &names[row.index];
            let theme = frame.theme();
            let (image, color) = if *is_folder {
                (folder, theme.primary)
            } else {
                (file, theme.text.opacity(0.6))
            };
            let icon = Rect {
                x: row.bounds.x + 10.0,
                y: row.bounds.y + 9.0,
                width: 18.0,
                height: 18.0,
            };
            frame.paint_tinted_image(icon, image, ImageFit::Contain, 0.0, color);
            let text = Rect {
                x: row.bounds.x + 38.0,
                width: row.bounds.width - 48.0,
                ..row.bounds
            };
            let style = TextStyle {
                size: 14.0,
                weight: if *is_folder { 600 } else { 400 },
                ..TextStyle::default()
            };
            let name = frame.shortened_text(name, text.width, style);
            frame.styled_text(text, &name, theme.text, style);
        });
        if answer.changed {
            self.say(&format!("selected {}", self.list.selected().unwrap_or(0)));
        }
        if let Some((name, true)) = answer.opened.map(|row| self.names[row].clone()) {
            self.open(self.folder.join(name));
        } else if frame.pressed_key(Key::Character('\u{8}'))
            && let Some(parent) = self.folder.parent()
        {
            self.open(parent.to_owned());
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let folder = arguments
        .iter()
        .find(|argument| !argument.starts_with("--"));
    let mut app = App {
        folder: PathBuf::new(),
        names: Vec::new(),
        list: PickListState::default(),
        folder_icon: Image::line_icon(FOLDER).ok_or("The folder icon is broken")?,
        file_icon: Image::line_icon(FILE).ok_or("The file icon is broken")?,
        report: arguments.iter().any(|argument| argument == "--report"),
    };
    // `canonicalize` gives Windows paths a form that other programs don't read.
    app.open(std::path::absolute(folder.map_or(".", String::as_str))?);
    // An app has these in its program, with `include_bytes!`.
    let app_fonts = match std::env::var_os("BHOO_FONT") {
        Some(path) => Some(AppFonts {
            regular: fs::read(path)?.leak(),
            medium: None,
            bold: None,
        }),
        None => None,
    };
    let options = WindowOptions {
        title: "Bhoo files".into(),
        size: [520, 400],
        min_size: Some([320, 240]),
        close_on_escape: false,
        app_fonts,
        ..WindowOptions::default()
    };
    window::run(options, move |frame| {
        app.view(frame);
        FrameAction::Wait
    })?;
    Ok(())
}
