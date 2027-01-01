use super::*;

const AREA: Rect = Rect {
    x: 10.0,
    y: 20.0,
    width: 200.0,
    height: 100.0,
};

struct Test {
    ui: Ui,
    state: PickListState,
    count: usize,
    time: f64,
    painted: Vec<PickRow>,
}

impl Test {
    fn new(count: usize) -> Self {
        let mut test = Self {
            ui: Ui::default(),
            state: PickListState::default(),
            count,
            time: 0.0,
            painted: Vec::new(),
        };
        test.frame(Input::default());
        test
    }

    fn frame(&mut self, input: Input) -> PickListResponse {
        self.time += 0.02;
        let input = Input {
            time: self.time,
            ..input
        };
        let list = PickList {
            label: "Folders",
            height: 100.0,
            row_height: 20.0,
            count: self.count,
            ..PickList::default()
        };
        self.painted.clear();
        let (state, painted) = (&mut self.state, &mut self.painted);
        let mut answer = None;
        self.ui.frame(input, AREA, 0.0, |frame| {
            answer = Some(frame.pick_list(1, list, state, |_, row| painted.push(row)));
        });
        answer.unwrap()
    }

    fn click(&mut self, y: f32) -> PickListResponse {
        let pointer = Some([50.0, y]);
        self.frame(Input {
            pointer,
            pressed: true,
            ..Input::default()
        });
        self.frame(Input {
            pointer,
            released: true,
            ..Input::default()
        })
    }

    fn key(&mut self, key: Key) -> PickListResponse {
        let press = |pressed| Input {
            key: Some(KeyInput {
                key,
                pressed,
                repeat: false,
                shift: false,
            }),
            ..Input::default()
        };
        let answer = self.frame(press(true));
        self.frame(press(false));
        answer
    }

    fn rows(&self) -> (usize, usize) {
        let rows: Vec<usize> = self.painted.iter().map(|row| row.index).collect();
        (rows[0], *rows.last().unwrap())
    }
}

#[test]
fn a_click_selects_and_a_double_click_opens() {
    let mut test = Test::new(1000);
    let first = test.click(65.0);
    assert_eq!((first.changed, first.opened), (true, None));
    assert_eq!(test.state.selected(), Some(2));
    assert!(test.painted[2].selected && test.painted[2].hovered);
    assert_eq!(test.click(65.0).opened, Some(2));
    // The third is a new beginning, and so is one that comes late or on another row.
    assert_eq!(test.click(65.0).opened, None);
    test.time += 1.0;
    assert_eq!(test.click(65.0).opened, None);
    assert_eq!(test.click(25.0).opened, None);
    assert_eq!(test.state.selected(), Some(0));
}

#[test]
fn a_press_that_ends_on_another_row_selects_nothing() {
    let mut test = Test::new(10);
    test.frame(Input {
        pointer: Some([50.0, 25.0]),
        pressed: true,
        ..Input::default()
    });
    let answer = test.frame(Input {
        pointer: Some([50.0, 65.0]),
        released: true,
        ..Input::default()
    });
    assert_eq!((answer.changed, test.state.selected()), (false, None));
}

#[test]
fn keys_move_the_selection_and_keep_it_in_view() {
    let mut test = Test::new(1000);
    test.key(Key::Tab);
    assert_eq!(test.ui.focused(), Some(1));
    assert!(test.key(Key::Down).changed);
    assert_eq!(test.state.selected(), Some(0));
    test.key(Key::PageDown);
    assert_eq!(test.state.selected(), Some(4));
    test.key(Key::End);
    assert_eq!(
        (test.state.selected(), test.rows()),
        (Some(999), (995, 999))
    );
    test.key(Key::PageUp);
    test.key(Key::Up);
    assert_eq!(
        (test.state.selected(), test.rows()),
        (Some(994), (994, 998))
    );
    assert_eq!(test.key(Key::Enter).opened, Some(994));
    test.key(Key::Home);
    assert_eq!((test.state.selected(), test.rows()), (Some(0), (0, 4)));
}

#[test]
fn only_rows_in_view_are_painted_and_the_app_can_lead_there() {
    let mut test = Test::new(1_000_000);
    assert_eq!(test.rows(), (0, 4));
    test.state.select(Some(700_000));
    test.frame(Input::default());
    assert!(test.painted.len() <= 6);
    assert!(test.painted.iter().any(|row| row.selected));
    test.state.scroll_to_top();
    test.frame(Input::default());
    assert_eq!(test.rows(), (0, 4));
}

#[test]
fn a_wheel_scrolls_and_stops_at_the_end() {
    let mut test = Test::new(10);
    let scroll = |test: &mut Test, by| {
        test.frame(Input {
            pointer: Some([50.0, 50.0]),
            scroll: [0.0, by],
            ..Input::default()
        })
    };
    scroll(&mut test, 30.0);
    assert_eq!(test.rows(), (1, 6));
    scroll(&mut test, 900.0);
    assert_eq!(test.rows(), (5, 9));
    // The click goes to what is under the pointer now.
    test.click(25.0);
    assert_eq!(test.state.selected(), Some(5));
}

#[test]
fn a_list_that_shrinks_keeps_a_row_that_exists() {
    let mut test = Test::new(1000);
    test.state.select(Some(999));
    test.frame(Input::default());
    test.count = 3;
    test.frame(Input::default());
    assert_eq!((test.state.selected(), test.rows()), (Some(2), (0, 2)));
    test.count = 1000;
    test.state.select(Some(999));
    test.frame(Input::default());
    test.state.select(None);
    test.count = 20;
    test.frame(Input::default());
    assert_eq!(test.rows(), (15, 19));
    test.count = 0;
    test.frame(Input::default());
    assert_eq!(test.state.selected(), None);
    assert!(test.painted.is_empty());
}

/// Titles at 0 and 3, rows of three heights, and a control at the right of each row.
struct Mixed {
    ui: Ui,
    state: PickListState,
    time: f64,
    ticked: Vec<usize>,
}

const TOPS: [f32; 7] = [0.0, 30.0, 50.0, 90.0, 120.0, 180.0, 200.0];

impl Mixed {
    fn new() -> Self {
        let mut test = Self {
            ui: Ui::default(),
            state: PickListState::default(),
            time: 0.0,
            ticked: Vec::new(),
        };
        test.frame(Input::default());
        test
    }

    fn frame(&mut self, input: Input) -> PickListResponse {
        self.time += 0.02;
        let input = Input {
            time: self.time,
            ..input
        };
        let list = PickList {
            label: "Found",
            height: 100.0,
            count: 6,
            tops: &TOPS,
            headings: &[0, 3],
            ..PickList::default()
        };
        let (state, ticked) = (&mut self.state, &mut self.ticked);
        let mut answer = None;
        self.ui.frame(input, AREA, 0.0, |frame| {
            answer = Some(frame.pick_list(1, list, state, |frame, row| {
                let place = Rect {
                    x: row.bounds.x + 150.0,
                    width: 20.0,
                    ..row.bounds
                };
                let options = ControlOptions {
                    role: Role::Checkbox,
                    checked: Some(CheckState::Unchecked),
                    tab_stop: false,
                    ..ControlOptions::default()
                };
                let id = 100 + row.index as u64;
                if frame.control(id, place, "Tick", options).clicked {
                    ticked.push(row.index);
                }
            }));
        });
        answer.unwrap()
    }

    fn click(&mut self, x: f32, y: f32) -> PickListResponse {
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
        })
    }

    fn key(&mut self, key: Key) -> Option<usize> {
        let press = |pressed| Input {
            key: Some(KeyInput {
                key,
                pressed,
                repeat: false,
                shift: false,
            }),
            ..Input::default()
        };
        self.frame(press(true));
        self.frame(press(false)).toggled
    }
}

#[test]
fn rows_have_their_own_heights_and_titles_are_passed_over() {
    let mut test = Mixed::new();
    test.click(50.0, 20.0 + 75.0);
    assert_eq!(test.state.selected(), Some(2));
    test.click(50.0, 20.0 + 10.0);
    assert_eq!(test.state.selected(), Some(2), "a title isn't selected");
    for (key, row) in [
        (Key::Up, 1),
        (Key::Up, 1),
        (Key::Down, 2),
        (Key::Down, 4),
        (Key::End, 5),
        (Key::PageUp, 4),
        (Key::PageUp, 2),
        (Key::Home, 1),
        (Key::PageDown, 4),
        (Key::PageDown, 5),
    ] {
        test.key(key);
        assert_eq!(test.state.selected(), Some(row), "after {key:?}");
        let (top, end) = (TOPS[row], TOPS[row + 1]);
        let offset = test.state.offset;
        assert!(offset <= top && end <= offset + 100.0, "{row} is in view");
    }
    test.key(Key::Home);
    assert_eq!(test.state.offset, 0.0, "its title shows too");
}

#[test]
fn a_control_in_a_row_is_clicked_instead_of_the_row() {
    let mut test = Mixed::new();
    let answer = test.click(160.0, 20.0 + 60.0);
    assert_eq!(test.ticked, [2]);
    assert!(!answer.response.clicked && test.state.selected().is_none());
    // The keys belong to the list all the same, and Tab doesn't stop at the control.
    assert_eq!(test.key(Key::Down), None);
    assert_eq!(test.state.selected(), Some(1));
    assert_eq!(test.key(Key::Space), Some(1));
    // The scrollbar is the only other stop.
    test.key(Key::Tab);
    test.key(Key::Tab);
    assert_eq!(test.ui.focused(), Some(1));
}

#[test]
fn a_margin_scrolls_with_the_list_and_selects_nothing() {
    let mut ui = Ui::default();
    let mut state = PickListState::default();
    let (mut rows, mut time) = (Vec::new(), 0.0);
    let mut frame = |state: &mut PickListState, input: Input| {
        time += 0.02;
        rows.clear();
        let mut answer = None;
        let drawn = ui.frame(Input { time, ..input }, AREA, 0.0, |frame| {
            let list = PickList {
                height: 100.0,
                row_height: 20.0,
                count: 50,
                margin: 30.0,
                plain: true,
                ..PickList::default()
            };
            answer = Some(frame.pick_list(1, list, state, |_, row| rows.push(row.bounds)));
        });
        let tinted = drawn
            .iter()
            .filter(|command| matches!(command, DrawCommand::RoundedRect { bounds, .. } if bounds.x == rows[0].x))
            .count();
        (answer.unwrap(), rows[0], tinted)
    };
    let (_, first, _) = frame(&mut state, Input::default());
    assert_eq!((first.x, first.width), (AREA.x + 30.0, AREA.width - 60.0));
    let mut click = |state: &mut PickListState, x| {
        let pointer = Some([x, first.y + 30.0]);
        frame(
            state,
            Input {
                pointer,
                pressed: true,
                ..Input::default()
            },
        );
        frame(
            state,
            Input {
                pointer,
                released: true,
                ..Input::default()
            },
        )
    };
    assert_eq!(click(&mut state, AREA.x + 10.0).0.clicked, None);
    assert_eq!(state.selected(), None);
    for _ in 0..2 {
        let (answer, _, tinted) = click(&mut state, AREA.x + 50.0);
        assert_eq!((answer.clicked, tinted), (Some(1), 0));
    }
    let scroll = Input {
        pointer: Some([AREA.x + 10.0, first.y + 30.0]),
        scroll: [0.0, 40.0],
        ..Input::default()
    };
    frame(&mut state, scroll);
    assert!(state.offset > 0.0);
    // What was selected has another place now, which isn't a reason to go there.
    state.move_selection(Some(0));
    frame(&mut state, Input::default());
    assert!(state.offset > 0.0 && state.selected() == Some(0));
}
