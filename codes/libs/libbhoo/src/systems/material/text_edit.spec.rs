use super::*;
use crate::{TextMove, motion::MotionPreference};

const FIELD: Rect = Rect {
    x: 10.0,
    y: 10.0,
    width: 102.0,
    height: 48.0,
};

/// Estimated widths are 0.55 em for plain letters, so 10 logical pixels at this size.
const LETTER: f32 = 10.0;

struct Test {
    ui: Ui,
    editor: TextEditor,
    multiline: bool,
    read_only: bool,
    input: Input,
    last: TextEditResponse,
    commands: Vec<DrawCommand>,
}

impl Test {
    fn new(text: &str) -> Self {
        Self {
            ui: Ui::default(),
            editor: TextEditor::new(text),
            multiline: false,
            read_only: false,
            input: Input::default(),
            last: TextEditResponse::default(),
            commands: Vec::new(),
        }
    }
    fn frame(&mut self, change: impl FnOnce(&mut Input)) -> &TextEditResponse {
        let mut input = Input {
            pointer: self.input.pointer,
            time: self.input.time,
            ..Input::default()
        };
        change(&mut input);
        self.input = input;
        let options = TextEditOptions {
            multiline: self.multiline,
            read_only: self.read_only,
            style: TextStyle {
                size: LETTER / 0.55,
                ..TextStyle::default()
            },
            ..TextEditOptions::default()
        };
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 400.0,
        };
        self.commands = self.ui.frame(input, bounds, 0.0, |f| {
            let below = Rect {
                y: 300.0,
                height: 60.0,
                ..bounds
            };
            f.within(below, |f| {
                f.button(2, "Other");
            });
            self.last = f.text_edit_at(1, FIELD, "Name", &mut self.editor, &options);
        });
        &self.last
    }
    fn press(&mut self, letters: f32, line: f32) {
        self.frame(|input| {
            input.pointer = Some([FIELD.x + letters * LETTER, FIELD.y + line * 24.0 + 12.0]);
            input.pressed = true;
        });
    }
    fn release(&mut self) {
        self.frame(|input| input.released = true);
    }
    fn click(&mut self, letters: f32, line: f32) {
        self.press(letters, line);
        self.release();
    }
    fn key(&mut self, key: Key) -> bool {
        self.frame(|input| {
            input.key = Some(KeyInput {
                key,
                pressed: true,
                repeat: false,
                shift: false,
            })
        })
        .response
        .changed
    }
    fn caret(&self) -> Option<Rect> {
        self.ui.editing().map(|editing| editing.caret)
    }
    fn draws_caret(&self) -> bool {
        self.commands.iter().any(|command| {
            matches!(command, DrawCommand::RoundedRect { bounds, .. } if Some(*bounds) == self.caret())
        })
    }
}

#[test]
fn a_click_puts_the_caret_between_letters_and_keys_edit_there() {
    let mut test = Test::new("hello");
    assert!(!test.key(Key::Character('x')), "it has no focus yet");
    test.click(2.2, 0.0);
    assert_eq!(test.editor.caret(), 2);
    assert!(test.key(Key::Character('x')));
    assert!(test.key(Key::Space), "a space is text, not a press");
    assert_eq!(test.editor.text(), "hex llo");
    assert!(test.key(Key::Character('\u{8}')));
    assert!(!test.key(Key::Left));
    assert_eq!(test.editor.caret(), 2);
    test.key(Key::Enter);
    assert!(test.last.submitted && !test.last.response.changed);
}

#[test]
fn commands_win_over_the_key_they_came_with() {
    let mut test = Test::new("one two");
    test.click(9.0, 0.0);
    test.ui.send_text_edit(TextEditCommand::BackspaceWord);
    test.key(Key::Character('\u{8}'));
    assert_eq!(test.editor.text(), "one ");
    // And they don't wait for a field that is focused later.
    let mut test = Test::new("");
    test.ui.send_text_edit(TextEditCommand::Insert("x".into()));
    test.frame(|_| {});
    test.click(0.0, 0.0);
    test.frame(|_| {});
    assert_eq!(test.editor.text(), "");
}

#[test]
fn dragging_selects_and_goes_on_outside() {
    let mut test = Test::new("hello");
    test.press(1.0, 0.0);
    test.frame(|input| input.pointer = Some([FIELD.x + 31.0, 200.0]));
    assert_eq!(test.editor.selected_text(), "el");
    test.frame(|input| input.pointer = Some([0.0, 20.0]));
    assert_eq!(test.editor.selected_text(), "h");
    test.release();
    test.frame(|input| input.pointer = Some([FIELD.x + 40.0, 20.0]));
    assert_eq!(test.editor.selected_text(), "h", "the button is up");
}

#[test]
fn double_click_takes_a_word_and_triple_a_line() {
    let mut test = Test::new("one two\nthree");
    test.multiline = true;
    test.click(5.0, 0.0);
    test.press(5.0, 0.0);
    assert_eq!(test.editor.selected_text(), "two");
    // A drag goes on by words.
    test.frame(|input| input.pointer = Some([FIELD.x + 11.0, 20.0]));
    assert_eq!(test.editor.selected_text(), "one two");
    test.release();
    test.click(5.0, 0.0);
    assert_eq!(test.editor.selected_text(), "one two");
    test.frame(|input| input.time = 5.0);
    test.click(5.0, 0.0);
    assert_eq!(test.editor.selected_text(), "", "too late for another");
    test.ui.shift = true;
    test.frame(|input| input.time = 6.0);
    test.click(2.0, 0.0);
    assert_eq!(test.editor.selected_text(), "e t");
}

#[test]
fn long_text_scrolls_with_the_caret() {
    let mut test = Test::new("");
    test.click(0.0, 0.0);
    for _ in 0..30 {
        test.key(Key::Character('m'));
    }
    let caret = test.caret().unwrap();
    assert!((caret.x + caret.width - FIELD.x - FIELD.width).abs() < 0.01);
    test.key(Key::Home);
    assert_eq!(test.caret().unwrap().x, FIELD.x);
    // Lines too: the field shows two.
    let mut test = Test::new("a\nb\nc\nd");
    test.multiline = true;
    test.click(0.0, 0.0);
    test.ui.send_text_edit(TextEditCommand::Move(TextMove::End));
    test.frame(|_| {});
    assert_eq!(
        test.caret().unwrap().y,
        FIELD.y + 24.0 + (24.0 - 22.727272) * 0.5
    );
    test.frame(|input| input.scroll = [0.0, -24.0]);
    assert!(
        test.caret().unwrap().y > FIELD.y + 40.0,
        "the wheel moves it away"
    );
    test.frame(|input| input.scroll = [0.0, -999.0]);
    assert_eq!(test.editor.scroll, [0.0, 0.0]);
}

#[test]
fn the_caret_blinks_and_then_lets_the_window_rest() {
    let mut test = Test::new("a");
    test.click(1.0, 0.0);
    test.frame(|_| {});
    assert!(test.draws_caret());
    assert_eq!(test.ui.next_wakeup(), Some(0.5));
    test.frame(|input| input.time = 0.5);
    assert!(!test.draws_caret());
    test.key(Key::Left);
    assert!(test.draws_caret(), "it shows at once when it moves");
    test.frame(|input| input.time = 0.5 + BLINK_FOR);
    assert!(test.draws_caret());
    assert_eq!(test.ui.next_wakeup(), None);
    assert!(!test.ui.needs_redraw());
    // Without focus there is none.
    test.frame(|input| input.blurred = true);
    assert_eq!(test.caret(), None);
}

#[test]
fn tabbing_in_selects_everything() {
    let mut test = Test::new("old");
    test.frame(|_| {});
    test.key(Key::Tab);
    test.key(Key::Tab);
    assert_eq!(test.editor.selected_text(), "old");
    test.key(Key::Character('n'));
    assert_eq!(test.editor.text(), "n");
}

#[test]
fn read_only_text_can_be_copied_and_nothing_else() {
    let mut test = Test::new("text");
    test.read_only = true;
    test.click(0.0, 0.0);
    test.ui.send_text_edit(TextEditCommand::SelectAll);
    test.ui.send_text_edit(TextEditCommand::Copy);
    test.ui.send_text_edit(TextEditCommand::Delete);
    assert!(!test.frame(|_| {}).response.changed);
    assert_eq!(test.ui.take_copied_text().as_deref(), Some("text"));
    assert_eq!(test.ui.take_copied_text(), None);
    assert_eq!(test.editor.text(), "text");
    assert_eq!(test.ui.editing(), None, "no input method is needed");
    assert_eq!(test.ui.pointer_shape(), PointerShape::Text);
}

#[test]
fn a_tap_places_the_caret_when_the_finger_lifts() {
    let mut test = Test::new("hello");
    let at = Some([FIELD.x + 2.2 * LETTER, 20.0]);
    for pressed in [true, false] {
        test.frame(|input| {
            input.pointer = at;
            input.pointer_kind = PointerKind::Touch;
            (input.pressed, input.released) = (pressed, !pressed);
        });
        assert_eq!(test.editor.caret(), if pressed { 5 } else { 2 });
    }
}

#[test]
fn the_material_field_edits_and_keeps_its_label_out_of_the_way() {
    let mut ui = Ui {
        motion_preference: MotionPreference::Reduced,
        ..Ui::default()
    };
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 400.0,
    };
    for (filled, multiline) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut editor = TextEditor::new("");
        let field = TextFieldStyle {
            filled,
            height: if multiline { 120.0 } else { 56.0 },
            ..TextFieldStyle::default()
        };
        let options = TextEditOptions {
            multiline,
            ..TextEditOptions::default()
        };
        for input in [
            Input {
                pointer: Some([50.0, 30.0]),
                pressed: true,
                ..Input::default()
            },
            Input {
                pointer: Some([50.0, 30.0]),
                released: true,
                ..Input::default()
            },
        ] {
            ui.frame(input, bounds, 0.0, |f| {
                f.text_edit_field(1, "Name", &mut editor, field, &options);
            });
        }
        ui.send_text_edit(TextEditCommand::Insert("Hi".into()));
        let commands = ui.frame(Input::default(), bounds, 0.0, |f| {
            let changed = f.text_edit_field(1, "Name", &mut editor, field, &options);
            assert!(changed.response.changed);
        });
        assert_eq!(editor.text(), "Hi");
        let text = |wanted: &str| {
            commands.iter().find_map(|command| match command {
                DrawCommand::Text { bounds, text, .. } if **text == *wanted => Some(*bounds),
                _ => None,
            })
        };
        let (label, value) = (text("Name").unwrap(), text("Hi").unwrap());
        assert!(
            label.y + label.height * 0.5 + 8.0 <= value.y + 2.0,
            "{label:?} {value:?}"
        );
        ui.adapter_focus(None);
    }
}

#[test]
fn a_focused_material_field_rests_between_blinks() {
    let mut ui = Ui::default();
    let mut editor = TextEditor::new("");
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 400.0,
    };
    for frame in 0..60 {
        let input = Input {
            pointer: Some([50.0, 30.0]),
            pressed: frame == 5,
            released: frame == 6,
            time: f64::from(frame) / 60.0,
            ..Input::default()
        };
        ui.frame(input, bounds, 0.0, |f| {
            f.text_edit_field(
                1,
                "Name",
                &mut editor,
                TextFieldStyle::default(),
                &TextEditOptions::default(),
            );
        });
    }
    assert!(ui.editing().is_some());
    assert!(!ui.needs_redraw(), "its label has moved up long ago");
    assert!(ui.next_wakeup().is_some());
}
