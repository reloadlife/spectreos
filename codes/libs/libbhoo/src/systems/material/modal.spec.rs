use super::*;

const WINDOW: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 400.0,
    height: 300.0,
};

#[derive(Default)]
struct Test {
    ui: Ui,
    state: ModalState,
    time: f64,
    /// What was clicked, and whether the dialog was left.
    clicked: Vec<u64>,
    left: bool,
}

impl Test {
    /// A button under the dialog, which opens it, and two in it.
    fn frame(&mut self, input: Input) {
        self.time += 0.02;
        let input = Input {
            time: self.time,
            ..input
        };
        let (state, clicked, left) = (&mut self.state, &mut self.clicked, &mut self.left);
        self.ui.frame(input, WINDOW, 0.0, |frame| {
            let mut button = |frame: &mut Frame<'_>, id: u64, x: f32, y: f32| {
                let bounds = Rect {
                    x,
                    y,
                    width: 40.0,
                    height: 20.0,
                };
                let was = frame.target(id, bounds, "Button", true, Role::Button);
                if was.clicked {
                    clicked.push(id);
                }
                was.clicked
            };
            let mut opens = false;
            frame.with_enabled(!state.is_open(), |frame| {
                opens = button(frame, 1, 10.0, 10.0);
            });
            let look = ModalLook {
                size: [200.0, 100.0],
                radius: 12.0,
                background: Color(255, 255, 255, 255),
                border: Color(255, 255, 255, 255),
                scrim: Color(0, 0, 0, 90),
            };
            *left = frame.modal(state, "Sure?", look, |frame| {
                button(frame, 2, 120.0, 120.0);
                button(frame, 3, 180.0, 120.0);
            });
            if opens {
                frame.open_modal(state);
            }
        });
    }

    fn click(&mut self, x: f32, y: f32) {
        let pointer = Some([x, y]);
        self.frame(Input {
            pointer,
            pressed: true,
            ..Input::default()
        });
        self.frame(Input {
            pointer,
            released: true,
            ..Input::default()
        });
        self.frame(Input::default());
    }

    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(Input {
                key: Some(KeyInput {
                    key,
                    pressed,
                    repeat: false,
                    shift: false,
                }),
                ..Input::default()
            });
        }
    }
}

#[test]
fn a_question_has_the_keyboard_and_the_mouse_until_it_is_answered() {
    let mut test = Test::default();
    test.frame(Input::default());
    test.key(Key::Tab);
    test.key(Key::Enter);
    assert!(test.state.is_open());
    // Held too long, or meant for what was there before.
    test.key(Key::Enter);
    test.click(20.0, 20.0 + 100.0);
    assert!(!test.state.is_open(), "a click beside it leaves it");
    assert_eq!(test.clicked, [1]);
    test.frame(Input::default());
    assert_eq!(test.ui.focused(), Some(1), "the keyboard is back");

    test.key(Key::Enter);
    for id in [2, 3, 2] {
        test.key(Key::Tab);
        assert_eq!(test.ui.focused(), Some(id));
    }
    test.key(Key::Enter);
    assert_eq!(test.clicked, [1, 1, 2]);
    assert!(test.state.is_open(), "the app closes it");
}

#[test]
fn escape_leaves_it_and_nothing_under_it_is_clicked() {
    let mut test = Test::default();
    test.frame(Input::default());
    test.click(20.0, 20.0);
    assert!(test.state.is_open());
    test.click(20.0, 20.0);
    assert!(!test.state.is_open() && test.clicked == [1]);
    test.click(20.0, 20.0);
    test.frame(Input {
        key: Some(KeyInput {
            key: Key::Escape,
            pressed: true,
            repeat: false,
            shift: false,
        }),
        ..Input::default()
    });
    assert!(test.left && !test.state.is_open());
    for _ in 0..3 {
        test.frame(Input::default());
    }
    assert!(!test.ui.needs_redraw(), "it rests afterwards");
}
