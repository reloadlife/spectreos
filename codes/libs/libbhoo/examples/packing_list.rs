//! A list with titles and boxes to tick, shortcuts, a question before something happens, and a
//! window that stays until that is done.
//!
//! `--report` prints what happens, for `tools/test-bhoo-desktop.py`.
use bhoo::window::{self, FrameAction, WindowOptions};
use bhoo::{
    Background, CheckState, Color, ControlOptions, Frame, Key, ModalLook, ModalState, PickList,
    PickListState, Rect, Role, TextStyle, Theme,
};
use std::{thread, time::Duration};

/// Titles have no box.
const THINGS: [(&str, bool); 9] = [
    ("Clothes", false),
    ("Socks", true),
    ("Coat", true),
    ("Papers", false),
    ("Passport", true),
    ("Tickets", true),
    ("Other", false),
    ("Charger", true),
    ("Book", true),
];

#[derive(Default)]
struct App {
    list: PickListState,
    packed: [bool; THINGS.len()],
    question: ModalState,
    unpacking: Option<Background<()>>,
    closing: bool,
    report: bool,
}

impl App {
    fn say(&self, line: &str) {
        if self.report {
            println!("{line}");
        }
    }

    fn count(&self) -> usize {
        self.packed.iter().filter(|packed| **packed).count()
    }

    fn view(&mut self, frame: &mut Frame<'_>) -> FrameAction {
        frame.use_color_scheme(None, Theme::light(), Theme::default());
        if self.unpacking.as_ref().and_then(Background::take).is_some() {
            self.unpacking = None;
            self.packed = Default::default();
            self.say("unpacked");
        }
        let mut asks = false;
        frame.with_enabled(!self.question.is_open(), |frame| {
            asks = frame.button(1, "Unpack…").clicked;
            self.rows(frame);
            self.shortcuts(frame);
        });
        self.ask(frame);
        if asks && self.count() > 0 && self.unpacking.is_none() {
            frame.open_modal(&mut self.question);
            self.say("asked");
        }
        if frame.close_requested() {
            self.closing = true;
            self.say("closing");
        }
        match self.unpacking {
            Some(_) => FrameAction::BlockClose,
            None if self.closing => FrameAction::Exit,
            None => FrameAction::Wait,
        }
    }

    fn rows(&mut self, frame: &mut Frame<'_>) {
        let mut tops = vec![0.0];
        for (_, has_box) in THINGS {
            tops.push(tops[tops.len() - 1] + if has_box { 32.0 } else { 44.0 });
        }
        let list = PickList {
            label: "Things to pack",
            height: (frame.available().height - 16.0).max(100.0),
            count: THINGS.len(),
            tops: &tops,
            headings: &[0, 3, 6],
            ..PickList::default()
        };
        let packed = self.packed;
        let mut toggled = None;
        let answer = frame.pick_list(2, list, &mut self.list, |frame, row| {
            let (name, has_box) = THINGS[row.index];
            let (theme, place) = (frame.theme(), row.bounds);
            let text = Rect {
                x: place.x + if has_box { 44.0 } else { 8.0 },
                ..place
            };
            let style = TextStyle {
                size: 14.0,
                weight: if has_box { 400 } else { 600 },
                ..TextStyle::default()
            };
            frame.styled_text(text, name, theme.text, style);
            if !has_box {
                return;
            }
            let options = ControlOptions {
                role: Role::Checkbox,
                checked: Some(if packed[row.index] {
                    CheckState::Checked
                } else {
                    CheckState::Unchecked
                }),
                // The list has the keyboard, and Space ticks the selected row.
                tab_stop: false,
                ..ControlOptions::default()
            };
            let around = Rect {
                x: place.x + 4.0,
                width: 32.0,
                ..place
            };
            let id = 100 + row.index as u64;
            if frame.control(id, around, name, options).clicked {
                toggled = Some(row.index);
            }
            let mark = Rect {
                x: place.x + 12.0,
                y: place.y + 8.0,
                width: 16.0,
                height: 16.0,
            };
            frame.paint_outline(mark, 4.0, 1.5, theme.text.opacity(0.6));
            if packed[row.index] {
                let inside = Rect {
                    x: mark.x + 4.0,
                    y: mark.y + 4.0,
                    width: 8.0,
                    height: 8.0,
                };
                frame.paint_rect(inside, 2.0, theme.primary);
            }
        });
        if let Some(row) = toggled.or(answer.toggled) {
            self.packed[row] ^= true;
            self.say(&format!("packed {}", self.count()));
        }
    }

    fn shortcuts(&mut self, frame: &Frame<'_>) {
        let packed = if frame.pressed_key(Key::Shortcut('a')) {
            THINGS.map(|(_, has_box)| has_box)
        } else if frame.pressed_key(Key::Function(5)) {
            [false; THINGS.len()]
        } else {
            return;
        };
        self.packed = packed;
        self.say(&format!("packed {}", self.count()));
    }

    fn ask(&mut self, frame: &mut Frame<'_>) {
        let theme = frame.theme();
        let look = ModalLook {
            size: [300.0, 150.0],
            radius: 12.0,
            background: theme.background,
            border: theme.outline_variant,
            scrim: Color(0, 0, 0, 110),
        };
        let question = format!("Take {} things out again?", self.count());
        let (mut yes, mut no) = (false, false);
        let left = frame.modal(&mut self.question, &question, look, |frame| {
            let space = frame.available().inset(20.0);
            frame.within(space, |frame| {
                frame.label(&question);
                no = frame.button(3, "Cancel").clicked;
                yes = frame.button(4, "Take them out").clicked;
            });
        });
        if left || no {
            self.question.close();
            self.say("left");
        }
        if yes {
            self.question.close();
            self.unpacking = Some(frame.background(|report| {
                thread::sleep(Duration::from_millis(1500));
                report.send(());
            }));
            self.say("unpacking");
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App {
        report: std::env::args().any(|argument| argument == "--report"),
        ..App::default()
    };
    let options = WindowOptions {
        title: "Bhoo packing".into(),
        size: [440, 480],
        close_on_escape: false,
        ..WindowOptions::default()
    };
    window::run(options, move |frame| app.view(frame))?;
    Ok(())
}
