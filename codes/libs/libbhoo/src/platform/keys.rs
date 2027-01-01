//! What keys do in editable text on the desktop.
use crate::{Key as UiKey, TextEditCommand as Command, TextMove};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum EditKey {
    Command(Command),
    /// The window has to fetch the clipboard first.
    Paste,
}

/// The effect of a pressed key. `text` is what it types, where that differs from its name.
pub(super) fn edit_key(
    key: &Key,
    physical: PhysicalKey,
    text: Option<&str>,
    held: ModifiersState,
) -> Option<EditKey> {
    let (shift, control) = (held.shift_key(), held.control_key());
    let other = held.alt_key() || held.super_key();
    let moves = |alone: TextMove, with_control: TextMove| {
        let to = if control { with_control } else { alone };
        Some(EditKey::Command(if shift {
            Command::Select(to)
        } else {
            Command::Move(to)
        }))
    };
    let command = |command| Some(EditKey::Command(command));
    if let Key::Named(named) = key
        && !other
    {
        match named {
            NamedKey::ArrowLeft => return moves(TextMove::Left, TextMove::WordLeft),
            NamedKey::ArrowRight => return moves(TextMove::Right, TextMove::WordRight),
            NamedKey::ArrowUp => return moves(TextMove::Up, TextMove::Up),
            NamedKey::ArrowDown => return moves(TextMove::Down, TextMove::Down),
            NamedKey::Home => return moves(TextMove::LineStart, TextMove::Start),
            NamedKey::End => return moves(TextMove::LineEnd, TextMove::End),
            NamedKey::PageUp => return moves(TextMove::PageUp, TextMove::PageUp),
            NamedKey::PageDown => return moves(TextMove::PageDown, TextMove::PageDown),
            NamedKey::Enter => return command(Command::Enter),
            NamedKey::Backspace if control => return command(Command::BackspaceWord),
            NamedKey::Backspace => return command(Command::Backspace),
            NamedKey::Delete if shift && !control => return command(Command::Cut),
            NamedKey::Delete if control => return command(Command::DeleteWord),
            NamedKey::Delete => return command(Command::Delete),
            NamedKey::Insert if shift && !control => return Some(EditKey::Paste),
            NamedKey::Insert if control && !shift => return command(Command::Copy),
            NamedKey::Copy => return command(Command::Copy),
            NamedKey::Cut => return command(Command::Cut),
            NamedKey::Paste => return Some(EditKey::Paste),
            NamedKey::Undo => return command(Command::Undo),
            NamedKey::Redo => return command(Command::Redo),
            _ => {}
        }
    }
    if control && !other {
        return match (shortcut(key, physical)?, shift) {
            ('a', false) => command(Command::SelectAll),
            ('c', false) => command(Command::Copy),
            ('x', false) => command(Command::Cut),
            ('v', _) => Some(EditKey::Paste),
            ('z', false) => command(Command::Undo),
            ('z', true) | ('y', false) => command(Command::Redo),
            _ => None,
        };
    }
    if control || other {
        return None;
    }
    let text: String = text?.chars().filter(|ch| !ch.is_control()).collect();
    (!text.is_empty()).then_some(EditKey::Command(Command::Insert(text)))
}

/// A key that means something in a window, whether or not text is being edited.
pub(super) fn window_key(key: &Key, physical: PhysicalKey, held: ModifiersState) -> Option<UiKey> {
    let only_control = held.control_key() && !held.alt_key() && !held.super_key();
    match key {
        Key::Named(named) => {
            const NAMED: [NamedKey; 24] = [
                NamedKey::F1,
                NamedKey::F2,
                NamedKey::F3,
                NamedKey::F4,
                NamedKey::F5,
                NamedKey::F6,
                NamedKey::F7,
                NamedKey::F8,
                NamedKey::F9,
                NamedKey::F10,
                NamedKey::F11,
                NamedKey::F12,
                NamedKey::F13,
                NamedKey::F14,
                NamedKey::F15,
                NamedKey::F16,
                NamedKey::F17,
                NamedKey::F18,
                NamedKey::F19,
                NamedKey::F20,
                NamedKey::F21,
                NamedKey::F22,
                NamedKey::F23,
                NamedKey::F24,
            ];
            let at = NAMED.iter().position(|one| one == named)?;
            held.is_empty().then_some(UiKey::Function(at as u8 + 1))
        }
        _ if only_control => shortcut(key, physical).map(UiKey::Shortcut),
        _ => None,
    }
}

/// The letter of a shortcut. On layouts without Latin letters, such as Persian, Arabic or
/// Russian, it is the one in the same place on a US keyboard.
fn shortcut(key: &Key, physical: PhysicalKey) -> Option<char> {
    if let Key::Character(typed) = key
        && let Some(letter) = typed.chars().next()
        && letter.is_ascii()
    {
        return Some(letter.to_ascii_lowercase());
    }
    match physical {
        PhysicalKey::Code(KeyCode::KeyA) => Some('a'),
        PhysicalKey::Code(KeyCode::KeyB) => Some('b'),
        PhysicalKey::Code(KeyCode::KeyC) => Some('c'),
        PhysicalKey::Code(KeyCode::KeyD) => Some('d'),
        PhysicalKey::Code(KeyCode::KeyE) => Some('e'),
        PhysicalKey::Code(KeyCode::KeyF) => Some('f'),
        PhysicalKey::Code(KeyCode::KeyG) => Some('g'),
        PhysicalKey::Code(KeyCode::KeyH) => Some('h'),
        PhysicalKey::Code(KeyCode::KeyI) => Some('i'),
        PhysicalKey::Code(KeyCode::KeyJ) => Some('j'),
        PhysicalKey::Code(KeyCode::KeyK) => Some('k'),
        PhysicalKey::Code(KeyCode::KeyL) => Some('l'),
        PhysicalKey::Code(KeyCode::KeyM) => Some('m'),
        PhysicalKey::Code(KeyCode::KeyN) => Some('n'),
        PhysicalKey::Code(KeyCode::KeyO) => Some('o'),
        PhysicalKey::Code(KeyCode::KeyP) => Some('p'),
        PhysicalKey::Code(KeyCode::KeyQ) => Some('q'),
        PhysicalKey::Code(KeyCode::KeyR) => Some('r'),
        PhysicalKey::Code(KeyCode::KeyS) => Some('s'),
        PhysicalKey::Code(KeyCode::KeyT) => Some('t'),
        PhysicalKey::Code(KeyCode::KeyU) => Some('u'),
        PhysicalKey::Code(KeyCode::KeyV) => Some('v'),
        PhysicalKey::Code(KeyCode::KeyW) => Some('w'),
        PhysicalKey::Code(KeyCode::KeyX) => Some('x'),
        PhysicalKey::Code(KeyCode::KeyY) => Some('y'),
        PhysicalKey::Code(KeyCode::KeyZ) => Some('z'),
        PhysicalKey::Code(KeyCode::Digit0) => Some('0'),
        PhysicalKey::Code(KeyCode::Digit1) => Some('1'),
        PhysicalKey::Code(KeyCode::Digit2) => Some('2'),
        PhysicalKey::Code(KeyCode::Digit3) => Some('3'),
        PhysicalKey::Code(KeyCode::Digit4) => Some('4'),
        PhysicalKey::Code(KeyCode::Digit5) => Some('5'),
        PhysicalKey::Code(KeyCode::Digit6) => Some('6'),
        PhysicalKey::Code(KeyCode::Digit7) => Some('7'),
        PhysicalKey::Code(KeyCode::Digit8) => Some('8'),
        PhysicalKey::Code(KeyCode::Digit9) => Some('9'),
        _ => None,
    }
}

#[cfg(test)]
#[path = "keys.spec.rs"]
mod tests;
