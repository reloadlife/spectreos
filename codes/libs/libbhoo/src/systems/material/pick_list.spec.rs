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
