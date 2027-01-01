//! Editable text: one line, a password, and wrapped lines in two directions.
//!
//! `--report` prints every change, for `tools/test-bhoo-desktop.py`.
use bhoo::window::{self, FrameAction, WindowOptions};
use bhoo::{MotionPreference, TextEditOptions, TextEditor, TextFieldStyle};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let has = |flag: &str| std::env::args().any(|argument| argument == flag);
    let (smoke, report) = (has("--smoke-test"), has("--report"));
    let mut name = TextEditor::new("");
    let mut password = TextEditor::new("");
    let mut notes = TextEditor::new(
        "Ballast finds what fills a disk, and cleans it up only when you say so.\n\
         سلام! این متن فارسی با English و عدد ۱۲۳ قاطی است.\n\
         Emoji stay whole: 👨‍👩‍👧 🇮🇷 👍🏽",
    );
    let mut frames = 0;
    let options = WindowOptions {
        title: "Bhoo text".into(),
        size: [480, 460],
        motion: if smoke {
            MotionPreference::Reduced
        } else {
            MotionPreference::Full
        },
        capture: std::env::var_os("BHOO_CAPTURE").map(Into::into),
        ..WindowOptions::default()
    };
    window::run(options, move |frame| {
        frames += 1;
        frame.label("Bhoo / editable text");
        let line = TextFieldStyle::default();
        let shown = frame.text_edit_field(
            1,
            "Name",
            &mut name,
            line,
            &TextEditOptions {
                placeholder: "What should we call you?",
                ..TextEditOptions::default()
            },
        );
        if report && shown.response.changed {
            println!("name {:?}", name.text());
        }
        if report && shown.submitted {
            println!("submitted {:?}", name.text());
        }
        let shown = frame.text_edit_field(
            2,
            "Password",
            &mut password,
            line,
            &TextEditOptions {
                secret: true,
                ..TextEditOptions::default()
            },
        );
        if report && shown.response.changed {
            println!("password {:?}", password.text());
        }
        let shown = frame.text_edit_field(
            3,
            "Notes",
            &mut notes,
            TextFieldStyle {
                height: 190.0,
                filled: true,
                ..TextFieldStyle::default()
            },
            &TextEditOptions {
                multiline: true,
                ..TextEditOptions::default()
            },
        );
        if report && shown.response.changed {
            println!("notes {:?}", notes.text());
        }
        if smoke && frames >= 4 {
            FrameAction::Exit
        } else if smoke {
            FrameAction::Redraw
        } else {
            FrameAction::Wait
        }
    })
}
