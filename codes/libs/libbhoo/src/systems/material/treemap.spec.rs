use super::*;

const AREA: Rect = Rect {
    x: 10.0,
    y: 20.0,
    width: 600.0,
    height: 400.0,
};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.02
}

#[test]
fn areas_follow_the_values_and_fill_the_space() {
    let values = [6.0, 1.0, 6.0, 0.0, 4.0, 2.0, -3.0, 3.0, f64::NAN, 2.0];
    let tiles = treemap_layout(&values, AREA);
    assert_eq!(tiles.len(), values.len());
    let scale = 600.0 * 400.0 / 24.0;
    for (value, tile) in values.iter().zip(&tiles) {
        let expected = if *value > 0.0 { value * scale } else { 0.0 };
        let area = f64::from(tile.width) * f64::from(tile.height);
        assert!((area - expected).abs() < 1.0, "{value}: {area}");
        if *value > 0.0 {
            assert!(tile.x >= 9.99 && tile.x + tile.width <= 610.01);
            assert!(tile.y >= 19.99 && tile.y + tile.height <= 420.01);
            // The paper's own example: nothing is thinner than one to three.
            let ratio = (tile.width / tile.height).max(tile.height / tile.width);
            assert!(ratio < 3.0, "{value}: {ratio}");
        }
    }
    for (i, a) in tiles.iter().enumerate() {
        for b in &tiles[i + 1..] {
            let both = a.intersect(*b);
            assert!(both.width < 0.01 || both.height < 0.01, "{a:?} {b:?}");
        }
    }
}

#[test]
fn the_order_of_the_values_changes_nothing() {
    let sorted = treemap_layout(&[9.0, 5.0, 3.0, 1.0], AREA);
    let mixed = treemap_layout(&[3.0, 9.0, 1.0, 5.0], AREA);
    assert_eq!(mixed, [sorted[2], sorted[0], sorted[3], sorted[1]]);
}

#[test]
fn odd_values_and_areas_do_no_harm() {
    assert!(treemap_layout(&[], AREA).is_empty());
    assert_eq!(treemap_layout(&[1.0], AREA), [AREA]);
    assert_eq!(treemap_layout(&[1.0], Rect::default()), [Rect::default()]);
    for values in [
        vec![f64::MIN_POSITIVE, 1e300, 1e300, 1.0],
        vec![f64::MAX, f64::MAX],
        vec![f64::INFINITY, 1.0],
        vec![f64::MIN_POSITIVE; 50],
        (0..20_000).map(|i| f64::from(i % 97)).collect(),
        (0..300).map(|i| 0.5_f64.powi(i)).collect(),
    ] {
        for tile in treemap_layout(&values, AREA) {
            let edges = [tile.x, tile.y, tile.width, tile.height];
            assert!(edges.iter().all(|edge| edge.is_finite()), "{tile:?}");
            assert!(tile.width >= 0.0 && tile.height >= 0.0, "{tile:?}");
            assert!(tile.x + tile.width <= 610.1 && tile.y + tile.height <= 420.1);
        }
    }
}

/// Two halves, the right one in two quarters, and free space that can't be chosen.
fn tiles() -> [TreemapTile<'static>; 4] {
    let tile = |label, value| TreemapTile {
        label,
        detail: "1 GB",
        value,
        ..TreemapTile::default()
    };
    [
        tile("Small", 2.0),
        tile("Big", 6.0),
        TreemapTile {
            enabled: false,
            ..tile("Free", 1.0)
        },
        tile("Middle", 3.0),
    ]
}

fn show(ui: &mut Ui, input: Input) -> (TreemapResponse, Vec<DrawCommand>) {
    let mut seen = None;
    let commands = ui.frame(input, AREA, 0.0, |frame| {
        seen = Some(frame.treemap(1, "Disk", 400.0, &tiles(), None));
    });
    (seen.unwrap(), commands)
}

fn middle(index: usize) -> [f32; 2] {
    let place = treemap_layout(&tiles().map(|tile| tile.value), AREA)[index];
    [place.x + place.width / 2.0, place.y + place.height / 2.0]
}

fn mouse(at: [f32; 2], pressed: bool, released: bool) -> Input {
    Input {
        pointer: Some(at),
        pressed,
        released,
        ..Input::default()
    }
}

fn key(key: Key) -> Input {
    Input {
        key: Some(KeyInput {
            key,
            pressed: true,
            repeat: false,
            shift: false,
        }),
        ..Input::default()
    }
}

#[test]
fn a_click_counts_on_the_tile_it_began_on() {
    let mut ui = Ui::default();
    for index in [3, 0, 1] {
        assert_eq!(
            show(&mut ui, mouse(middle(index), false, false)).0.pointed,
            Some(index)
        );
        assert_eq!(
            show(&mut ui, mouse(middle(index), true, false)).0.clicked,
            None
        );
        assert_eq!(
            show(&mut ui, mouse(middle(index), false, true)).0.clicked,
            Some(index)
        );
    }
    show(&mut ui, mouse(middle(3), true, false));
    assert_eq!(show(&mut ui, mouse(middle(1), false, true)).0.clicked, None);
    show(&mut ui, mouse(middle(2), true, false));
    let free = show(&mut ui, mouse(middle(2), false, true)).0;
    assert_eq!((free.pointed, free.clicked), (None, None));
    // And from free space to a tile.
    show(&mut ui, mouse(middle(2), true, false));
    assert_eq!(show(&mut ui, mouse(middle(1), false, true)).0.clicked, None);
}

#[test]
fn one_press_and_release_in_the_same_frame_is_a_click() {
    let mut ui = Ui::default();
    show(&mut ui, mouse(middle(3), true, false));
    show(&mut ui, mouse(middle(3), false, true));
    // A different tile than the one the keyboard is on.
    assert_eq!(
        show(&mut ui, mouse(middle(0), true, true)).0.clicked,
        Some(0)
    );
}

#[test]
fn arrow_keys_go_to_the_next_tile_and_enter_clicks_it() {
    let mut ui = Ui::default();
    show(&mut ui, Input::default());
    assert_eq!(
        show(&mut ui, key(Key::Tab)).0.pointed,
        Some(1),
        "the biggest first"
    );
    assert_eq!(
        show(&mut ui, key(Key::Left)).0.pointed,
        Some(1),
        "nothing is there"
    );
    assert_eq!(show(&mut ui, key(Key::Right)).0.pointed, Some(3));
    assert_eq!(
        show(&mut ui, key(Key::Down)).0.pointed,
        Some(0),
        "not the free space"
    );
    assert_eq!(show(&mut ui, key(Key::Enter)).0.clicked, Some(0));
    assert_eq!(show(&mut ui, key(Key::Up)).0.pointed, Some(3));
    assert_eq!(show(&mut ui, key(Key::End)).0.pointed, Some(0));
    assert_eq!(show(&mut ui, key(Key::Home)).0.pointed, Some(1));
}

#[test]
fn long_names_are_cut_and_small_tiles_have_none() {
    let mut ui = Ui::default();
    let long = "A very long name ".repeat(40);
    let tiles = [
        TreemapTile {
            label: &long,
            detail: "9 GB",
            value: 1000.0,
            ..TreemapTile::default()
        },
        TreemapTile {
            label: "Tiny",
            value: 0.5,
            ..TreemapTile::default()
        },
    ];
    let commands = ui.frame(Input::default(), AREA, 0.0, |frame| {
        frame.treemap(1, "Disk", 400.0, &tiles, None);
    });
    let texts: Vec<(&str, f32, TextStyle)> = commands
        .iter()
        .filter_map(|command| match command {
            DrawCommand::Text {
                text,
                bounds,
                style,
                ..
            } => Some((&**text, bounds.width, *style)),
            _ => None,
        })
        .collect();
    assert_eq!(texts.len(), 2);
    assert!(texts[0].0.ends_with('…') && !texts[0].0.ends_with(" …"));
    assert!(TextMetrics::default().width(texts[0].0, texts[0].2) <= texts[0].1);
    assert_eq!(texts[1].0, "9 GB");
    let sizes = [TreemapTile {
        label: "Downloads",
        detail: "1,234.5 GB",
        value: 1.0,
        ..TreemapTile::default()
    }];
    let narrow = Rect {
        width: 60.0,
        ..AREA
    };
    let commands = ui.frame(Input::default(), narrow, 0.0, |frame| {
        frame.treemap(1, "Disk", 100.0, &sizes, None);
    });
    let shown = |wanted: &dyn Fn(&str) -> bool| {
        commands
            .iter()
            .any(|command| matches!(command, DrawCommand::Text { text, .. } if wanted(text)))
    };
    assert!(shown(&|text| text.starts_with("Dow")) && !shown(&|text| text.starts_with('1')));
}

#[test]
fn gaps_are_even_and_nothing_moves_at_rest() {
    let mut ui = Ui::default();
    let (_, commands) = show(&mut ui, Input::default());
    let shapes: Vec<Rect> = commands
        .iter()
        .filter_map(|command| match command {
            DrawCommand::RoundedRect { bounds, .. } => Some(*bounds),
            _ => None,
        })
        .collect();
    assert_eq!(shapes.len(), 4);
    let (big, middle) = (shapes[1], shapes[3]);
    assert!(close(middle.x - (big.x + big.width), GAP), "{shapes:?}");
    assert!(!ui.needs_redraw() && ui.next_wakeup().is_none());
}

#[test]
fn the_arrow_keys_reach_every_tile() {
    let disk = [212.0, 96.0, 74.0, 61.0, 31.0, 18.0, 9.0];
    let even = [1.0; 30];
    let steep: Vec<f64> = (0..20).map(|i| 0.7_f64.powi(i)).collect();
    for values in [&disk[..], &even, &steep] {
        let places = treemap_layout(values, AREA);
        let mut reached = vec![0];
        let mut next = 0;
        while let Some(&from) = reached.get(next) {
            next += 1;
            for key in [Key::Left, Key::Right, Key::Up, Key::Down] {
                let to = neighbor(&places, |_| true, from, key);
                reached.extend(to.filter(|to| !reached.contains(to)));
            }
        }
        assert_eq!(reached.len(), values.len(), "{reached:?}");
    }
}

#[test]
fn a_double_click_or_enter_opens_a_tile() {
    let mut ui = Ui::default();
    let click = |ui: &mut Ui, index| {
        show(ui, mouse(middle(index), true, false));
        let (answer, _) = show(ui, mouse(middle(index), false, true));
        assert_eq!(answer.clicked, Some(index));
        answer.opened
    };
    let answers = [1, 1, 1, 0].map(|index| click(&mut ui, index));
    assert_eq!(answers, [None, Some(1), None, None]);
    assert_eq!(ui.pointer_shape(), PointerShape::Hand);
    show(&mut ui, mouse([5000.0, 5000.0], false, false));
    assert_eq!(ui.pointer_shape(), PointerShape::Default);
    let enter = show(&mut ui, key(Key::Enter)).0;
    assert_eq!((enter.clicked, enter.opened), (Some(0), Some(0)));
    let space = show(&mut ui, key(Key::Space)).0;
    assert_eq!(space.opened, None);
}

#[test]
fn a_block_has_a_darker_front_below_its_face() {
    let mut ui = Ui::default();
    let blocks = [TreemapTile {
        label: "Photos",
        value: 1.0,
        colors: Some((Color(200, 100, 50, 255), Color(0, 0, 0, 255))),
        front: 9.0,
        ..TreemapTile::default()
    }];
    let commands = ui.frame(Input::default(), AREA, 0.0, |frame| {
        frame.treemap(1, "Disk", 100.0, &blocks, None);
    });
    let fills: Vec<(Rect, Color)> = commands
        .iter()
        .filter_map(|command| match command {
            DrawCommand::RoundedRect { bounds, color, .. } => Some((*bounds, *color)),
            _ => None,
        })
        .collect();
    let (front, face) = (fills[0], fills[1]);
    assert!(close(front.0.height - face.0.height, 9.0) && close(front.0.y, face.0.y));
    assert_eq!(face.1, Color(200, 100, 50, 255));
    assert_eq!(front.1, Color(116, 58, 29, 255));
}
