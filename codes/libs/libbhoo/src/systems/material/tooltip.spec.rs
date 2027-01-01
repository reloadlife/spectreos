use super::*;

#[test]
fn plain_tooltip_schedules_wakeup_and_appears_after_hover_delay() {
    let mut ui = Ui::default();
    ui.motion_preference = MotionPreference::Reduced;
    let bounds = Rect { x: 0.0, y: 0.0, width: 320.0, height: 160.0 };
    let p = [40.0, 20.0];
    let _ = ui.frame(Input { pointer: Some(p), time: 1.0, ..Input::default() }, bounds, 0.0, |f| {
        let r = f.button(1, "Save");
        f.tooltip(2, r, "Save document");
    });
    assert!(ui.next_wakeup().is_some());
    assert!(!ui.semantics().iter().any(|n| n.role == Role::Tooltip));

    let _ = ui.frame(Input { pointer: Some(p), time: 1.6, ..Input::default() }, bounds, 0.0, |f| {
        let r = f.button(1, "Save");
        f.tooltip(2, r, "Save document");
    });
    assert!(ui.semantics().iter().any(|n| n.role == Role::Tooltip && n.label.as_ref() == "Save document"));
}

#[test]
fn rich_tooltip_shows_after_delay_and_handles_action_click() {
    let mut ui = Ui::default();
    ui.motion_preference = MotionPreference::Reduced;
    let bounds = Rect { x: 0.0, y: 0.0, width: 360.0, height: 260.0 };
    let p = [40.0, 20.0];
    let _ = ui.frame(Input { pointer: Some(p), time: 0.0, ..Input::default() }, bounds, 0.0, |f| {
        let r = f.button(10, "Info");
        f.rich_tooltip(11, r, "Title", "Detailed explanation", Some("Learn more"));
    });
    let _ = ui.frame(Input { pointer: Some(p), time: 0.6, ..Input::default() }, bounds, 0.0, |f| {
        let r = f.button(10, "Info");
        f.rich_tooltip(11, r, "Title", "Detailed explanation", Some("Learn more"));
    });
    let action_node = ui
        .semantics()
        .iter()
        .find(|n| n.role == Role::Button && n.label.as_ref() == "Learn more")
        .expect("rich tooltip action semantic");
    let ap = [action_node.bounds.x + 12.0, action_node.bounds.y + 12.0];
    let _ = ui.frame(Input { pointer: Some(ap), pressed: true, time: 0.7, ..Input::default() }, bounds, 0.0, |f| {
        let r = f.button(10, "Info");
        f.rich_tooltip(11, r, "Title", "Detailed explanation", Some("Learn more"));
    });
    let mut clicked = false;
    let _ = ui.frame(Input { pointer: Some(ap), released: true, time: 0.75, ..Input::default() }, bounds, 0.0, |f| {
        let r = f.button(10, "Info");
        clicked = f.rich_tooltip(11, r, "Title", "Detailed explanation", Some("Learn more"));
    });
    assert!(clicked);
}

#[test]
fn a_plain_tooltip_is_as_wide_as_its_text_and_stays_in_the_window() {
    let mut ui = Ui::default();
    ui.motion_preference = MotionPreference::Reduced;
    let text = "Folders that hold much themselves, wherever they are on this disk";
    let mut shown = |window: f32| {
        let bounds = Rect { x: 0.0, y: 0.0, width: window, height: 160.0 };
        let mut needed = 0.0;
        for time in [1.0, 1.6] {
            let input = Input { pointer: Some([40.0, 20.0]), time, ..Input::default() };
            ui.frame(input, bounds, 0.0, |f| {
                let r = f.button(1, "Hotspots");
                f.tooltip(2, r, text);
                needed = f.text_width(text, TextStyle { size: 12.0, letter_spacing: 0.4, ..TextStyle::default() });
            });
        }
        let tooltip = ui.semantics().iter().find(|n| n.role == Role::Tooltip).unwrap();
        (tooltip.bounds, needed)
    };
    let (bounds, needed) = shown(900.0);
    assert!(needed > 300.0 && bounds.width >= needed + 16.0 && bounds.width < needed + 20.0);
    let (bounds, _) = shown(240.0);
    assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= 240.0);
}
