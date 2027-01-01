//! What keys do in editable text on the desktop.
use crate::{TextEditCommand as Command, TextMove};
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
        PhysicalKey::Code(KeyCode::KeyC) => Some('c'),
        PhysicalKey::Code(KeyCode::KeyV) => Some('v'),
        PhysicalKey::Code(KeyCode::KeyX) => Some('x'),
        PhysicalKey::Code(KeyCode::KeyY) => Some('y'),
        PhysicalKey::Code(KeyCode::KeyZ) => Some('z'),
        _ => None,
    }
}

#[cfg(test)]
#[path = "keys.spec.rs"]
mod tests;
