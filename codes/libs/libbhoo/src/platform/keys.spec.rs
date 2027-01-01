use super::*;

fn press(key: Key, code: KeyCode, text: Option<&str>, held: ModifiersState) -> Option<EditKey> {
    edit_key(&key, PhysicalKey::Code(code), text, held)
}

fn letter(typed: &str, code: KeyCode, held: ModifiersState) -> Option<EditKey> {
    press(Key::Character(typed.into()), code, Some(typed), held)
}

#[test]
fn shortcuts_work_on_any_layout() {
    let control = ModifiersState::CONTROL;
    assert_eq!(letter("v", KeyCode::KeyV, control), Some(EditKey::Paste));
    // Persian types a letter of its own there.
    assert_eq!(letter("ر", KeyCode::KeyV, control), Some(EditKey::Paste));
    assert_eq!(
        letter("ز", KeyCode::KeyC, control),
        Some(EditKey::Command(Command::Copy))
    );
    // On a German keyboard the keys of Z and Y are swapped, and what they say counts.
    assert_eq!(
        letter("z", KeyCode::KeyY, control),
        Some(EditKey::Command(Command::Undo))
    );
    assert_eq!(
        letter("Z", KeyCode::KeyZ, control | ModifiersState::SHIFT),
        Some(EditKey::Command(Command::Redo))
    );
}

#[test]
fn keys_type_what_they_say_and_shortcuts_type_nothing() {
    let none = ModifiersState::empty();
    assert_eq!(
        letter("س", KeyCode::KeyS, none),
        Some(EditKey::Command(Command::Insert("س".into())))
    );
    // Windows types an accent that fits no letter together with the letter.
    assert_eq!(
        press(Key::Character("x".into()), KeyCode::KeyX, Some("´x"), none),
        Some(EditKey::Command(Command::Insert("´x".into())))
    );
    assert_eq!(
        press(Key::Named(NamedKey::Space), KeyCode::Space, Some(" "), none),
        Some(EditKey::Command(Command::Insert(" ".into())))
    );
    for held in [
        ModifiersState::CONTROL,
        ModifiersState::ALT,
        ModifiersState::SUPER,
    ] {
        assert_eq!(letter("s", KeyCode::KeyS, held), None);
    }
    let escape = Key::Named(NamedKey::Escape);
    assert_eq!(press(escape, KeyCode::Escape, Some("\u{1b}"), none), None);
}

#[test]
fn moving_by_words_and_selecting() {
    let arrow = |held| {
        press(
            Key::Named(NamedKey::ArrowLeft),
            KeyCode::ArrowLeft,
            None,
            held,
        )
    };
    assert_eq!(
        arrow(ModifiersState::empty()),
        Some(EditKey::Command(Command::Move(TextMove::Left)))
    );
    assert_eq!(
        arrow(ModifiersState::CONTROL | ModifiersState::SHIFT),
        Some(EditKey::Command(Command::Select(TextMove::WordLeft)))
    );
    // Alt and an arrow is for the window manager or for going back.
    assert_eq!(arrow(ModifiersState::ALT), None);
}

#[test]
fn window_shortcuts_need_ctrl_alone_and_work_on_any_layout() {
    let (none, control) = (ModifiersState::empty(), ModifiersState::CONTROL);
    let press = |typed: &str, code, held| {
        window_key(&Key::Character(typed.into()), PhysicalKey::Code(code), held)
    };
    assert_eq!(
        press("f", KeyCode::KeyF, control),
        Some(UiKey::Shortcut('f'))
    );
    assert_eq!(
        press("ب", KeyCode::KeyF, control),
        Some(UiKey::Shortcut('f'))
    );
    assert_eq!(
        press("۲", KeyCode::Digit2, control),
        Some(UiKey::Shortcut('2'))
    );
    assert_eq!(press("f", KeyCode::KeyF, none), None);
    // AltGr arrives as Ctrl and Alt together, and types.
    assert_eq!(
        press("f", KeyCode::KeyF, control | ModifiersState::ALT),
        None
    );
    let named = |key, held| window_key(&Key::Named(key), PhysicalKey::Code(KeyCode::F5), held);
    assert_eq!(named(NamedKey::F5, none), Some(UiKey::Function(5)));
    assert_eq!(named(NamedKey::F4, ModifiersState::ALT), None);
}
