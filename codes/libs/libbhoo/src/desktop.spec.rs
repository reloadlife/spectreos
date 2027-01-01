//! What a host and a view tell each other about the desktop: its colors, and its dialogs.
use crate::*;
use std::path::PathBuf;

const AREA: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 300.0,
    height: 200.0,
};

fn at(time: f64) -> Input {
    Input {
        time,
        ..Input::default()
    }
}

fn background(ui: &mut Ui, time: f64, choice: Option<ColorScheme>) -> Color {
    let mut seen = None;
    let commands = ui.frame(at(time), AREA, 0.0, |frame| {
        frame.use_color_scheme(choice, Theme::light(), Theme::default());
        seen = Some(frame.theme().background);
    });
    let painted = commands.iter().rev().find_map(|command| match command {
        DrawCommand::Clear(color) => Some(*color),
        _ => None,
    });
    assert_eq!(painted, seen, "what is behind everything fits the theme");
    seen.unwrap()
}

#[test]
fn colors_follow_the_system_unless_the_user_chose() {
    let (light, dark) = (Theme::light().background, Theme::default().background);
    let mut ui = Ui::default();
    assert_eq!(
        background(&mut ui, 0.0, None),
        light,
        "the system says nothing"
    );
    ui.color_scheme = Some(ColorScheme::Dark);
    background(&mut ui, 1.0, None);
    let half = background(&mut ui, 1.1, None);
    assert!(half != light && half != dark, "they fade: {half:?}");
    assert!(ui.needs_redraw());
    assert_eq!(background(&mut ui, 2.0, None), dark);
    assert_eq!(ui.drawn_color_scheme(), Some(ColorScheme::Dark));
    assert!(!ui.needs_redraw());
    background(&mut ui, 3.0, Some(ColorScheme::Light));
    assert_eq!(background(&mut ui, 4.0, Some(ColorScheme::Light)), light);
    assert_eq!(ui.drawn_color_scheme(), Some(ColorScheme::Light));
}

#[test]
fn the_first_frame_and_reduced_motion_do_not_fade() {
    let (light, dark) = (Theme::light().background, Theme::default().background);
    let mut ui = Ui {
        color_scheme: Some(ColorScheme::Dark),
        motion_preference: MotionPreference::Reduced,
        ..Ui::default()
    };
    assert_eq!(background(&mut ui, 0.0, None), dark);
    ui.color_scheme = Some(ColorScheme::Light);
    assert_eq!(background(&mut ui, 1.0, None), light);
}

fn ask(ui: &mut Ui) -> Background<Vec<PathBuf>> {
    let mut answer = None;
    ui.frame(at(0.0), AREA, 0.0, |frame| {
        answer = Some(frame.file_dialog(FileDialog {
            kind: FileDialogKind::OpenFolder,
            ..FileDialog::default()
        }));
    });
    answer.unwrap()
}

#[test]
fn a_dialog_answers_once_and_can_be_cancelled() {
    let mut ui = Ui::default();
    let answer = ask(&mut ui);
    let mut asked = ui.take_file_dialogs();
    assert_eq!(asked.len(), 1);
    let request = asked.pop().unwrap();
    assert_eq!(request.dialog.kind, FileDialogKind::OpenFolder);
    assert!(answer.take().is_none() && !answer.is_done());
    request.reporter.send(vec!["/disk".into()]);
    drop(request);
    assert_eq!(answer.take(), Some(vec![PathBuf::from("/disk")]));
    assert!(answer.is_done());

    let cancelled = ask(&mut ui);
    drop(ui.take_file_dialogs());
    assert!(cancelled.take().is_none() && cancelled.is_done());
}

#[test]
fn a_host_without_dialogs_cancels_them_and_a_lost_owner_is_known() {
    let mut ui = Ui::default();
    let answer = ask(&mut ui);
    ui.frame(at(1.0), AREA, 0.0, |_| {});
    assert!(answer.is_done(), "nobody took it");

    drop(ask(&mut ui));
    let request = ui.take_file_dialogs().pop().unwrap();
    assert!(request.reporter.is_cancelled());
}
