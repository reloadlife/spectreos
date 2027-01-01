//! Editable text without a widget: the text, its selection, undo, and the commands that change
//! them. `Frame::text_edit_at` and `Frame::text_edit_field` show it.
use crate::{
    Key, KeyInput, TextStyle,
    text_layout::{TextLayout, TextShaper},
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// What to do with the text, as the window's keys, input method and clipboard ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextEditCommand {
    /// Typed text. Replaces the selection.
    Insert(String),
    /// Text from the clipboard, which undo takes back in one step.
    Paste(String),
    /// Text the input method is still working on, and the part of it to mark, in bytes. Empty
    /// when it is done.
    Compose(String, Option<(usize, usize)>),
    /// Starts a line, or submits a field that has just one.
    Enter,
    Backspace,
    Delete,
    BackspaceWord,
    DeleteWord,
    Move(TextMove),
    /// Move the caret and leave the other end of the selection where it is.
    Select(TextMove),
    SelectAll,
    Copy,
    Cut,
    Undo,
    Redo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextMove {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Up,
    Down,
    PageUp,
    PageDown,
    Start,
    End,
}

impl TextEditCommand {
    /// The command for a key, for hosts that send only keys.
    pub fn from_key(key: KeyInput) -> Option<Self> {
        if !key.pressed {
            return None;
        }
        let to = match key.key {
            Key::Character('\u{8}') => return Some(Self::Backspace),
            Key::Character('\u{7f}') => return Some(Self::Delete),
            Key::Character(ch) => return Some(Self::Insert(ch.into())),
            Key::Space => return Some(Self::Insert(" ".into())),
            Key::Enter => return Some(Self::Enter),
            Key::Left => TextMove::Left,
            Key::Right => TextMove::Right,
            Key::Up => TextMove::Up,
            Key::Down => TextMove::Down,
            Key::Home => TextMove::LineStart,
            Key::End => TextMove::LineEnd,
            Key::PageUp => TextMove::PageUp,
            Key::PageDown => TextMove::PageDown,
            Key::Tab | Key::Escape | Key::Menu | Key::Shortcut(_) | Key::Function(_) => return None,
        };
        Some(if key.shift {
            Self::Select(to)
        } else {
            Self::Move(to)
        })
    }

    /// Whether every editable field makes use of this, so that several can go into one frame.
    /// Others, such as moving up, can also be meant for a list next to the field.
    #[cfg(any(feature = "wayland", test))]
    pub(crate) fn always_used(&self) -> bool {
        !matches!(
            self,
            Self::Enter
                | Self::Move(TextMove::Up | TextMove::Down | TextMove::PageUp | TextMove::PageDown)
                | Self::Select(
                    TextMove::Up | TextMove::Down | TextMove::PageUp | TextMove::PageDown
                )
        )
    }
}

/// Undo keeps this much at most, and then forgets the oldest changes.
const UNDO_STEPS: usize = 1000;
const UNDO_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Typing,
    Erasing,
    Other,
}

struct Change {
    at: usize,
    removed: String,
    inserted: String,
    /// The selection before it, as anchor and caret.
    before: (usize, usize),
    kind: Kind,
}

impl Change {
    fn bytes(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }
}

/// Text being edited, which the application keeps: `editor.text()` has the current value.
#[derive(Default)]
pub struct TextEditor {
    text: String,
    anchor: usize,
    caret: usize,
    compose: String,
    compose_mark: Option<(usize, usize)>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    undo_bytes: usize,
    /// Whether typing may still join the last undo step.
    joining: bool,
    /// The x that moving up and down keeps to.
    goal: Option<f32>,
    laid_out: Option<(u64, bool)>,
    revision: u64,
    pub(crate) layout: TextLayout,
    pub(crate) scroll: [f32; 2],
    pub(crate) focused: bool,
    /// When something last happened here, which is when the caret starts to blink anew.
    pub(crate) active_at: f64,
    pub(crate) clicks: u32,
    pub(crate) clicked_at: f64,
    pub(crate) click_position: [f32; 2],
    /// What the press that started a drag picked: a place, a word or a line.
    pub(crate) picked: Option<Range<usize>>,
}

// The text can be a password, so it stays out of logs.
impl std::fmt::Debug for TextEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextEditor")
            .field("bytes", &self.text.len())
            .field("selection", &self.selection())
            .finish_non_exhaustive()
    }
}

/// What commands need to know about the field they are for.
pub(crate) struct EditField<'a> {
    pub shaper: &'a mut dyn TextShaper,
    pub style: TextStyle,
    pub wrap: Option<f32>,
    pub multiline: bool,
    pub secret: bool,
    pub read_only: bool,
    /// Lines that fit in the field.
    pub page: usize,
    pub clipboard: &'a mut Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Applied {
    pub used: bool,
    pub submitted: bool,
}

const USED: Applied = Applied {
    used: true,
    submitted: false,
};
const UNUSED: Applied = Applied {
    used: false,
    submitted: false,
};

impl TextEditor {
    /// Start with some text and the caret at its end.
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            anchor: text.len(),
            caret: text.len(),
            text,
            ..Self::default()
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Replace everything, with the caret at the end. Undo starts over.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let (revision, focused, layout) = (
            self.revision,
            self.focused,
            std::mem::take(&mut self.layout),
        );
        *self = Self {
            revision: revision + 1,
            focused,
            layout,
            active_at: self.active_at,
            ..Self::new(text)
        };
    }

    /// The selected bytes. Empty where the caret is when nothing is selected.
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Select from `anchor` to `caret`. Offsets inside a character move to its start.
    pub fn select(&mut self, anchor: usize, caret: usize) {
        self.anchor = self.boundary(anchor);
        self.caret = self.boundary(caret);
        self.goal = None;
        self.joining = false;
    }

    pub fn select_all(&mut self) {
        self.select(0, self.text.len());
    }

    /// Whether an input method is in the middle of a word.
    pub fn composing(&self) -> bool {
        !self.compose.is_empty()
    }

    pub(crate) fn stop_composing(&mut self) {
        if self.composing() {
            self.compose.clear();
            self.compose_mark = None;
            self.revision += 1;
        }
    }

    fn boundary(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    /// Replace the selection, as typing does.
    pub fn insert(&mut self, text: &str) {
        let range = self.selection();
        self.replace(range, text, Kind::Other);
    }

    fn replace(&mut self, range: Range<usize>, with: &str, kind: Kind) {
        if range.is_empty() && with.is_empty() {
            return;
        }
        let removed = self.text[range.clone()].to_string();
        self.text.replace_range(range.clone(), with);
        let change = Change {
            at: range.start,
            removed,
            inserted: with.to_string(),
            before: (self.anchor, self.caret),
            kind,
        };
        self.caret = range.start + with.len();
        self.anchor = self.caret;
        self.goal = None;
        self.revision += 1;
        self.redo.clear();
        self.remember(change);
    }

    fn remember(&mut self, change: Change) {
        self.undo_bytes += change.bytes();
        if self.joining
            && let Some(last) = self.undo.last_mut()
            && last.kind == change.kind
        {
            match change.kind {
                // A step is a word and the space after it.
                Kind::Typing
                    if change.removed.is_empty()
                        && change.at == last.at + last.inserted.len()
                        && !(last.inserted.ends_with(char::is_whitespace)
                            && !change.inserted.starts_with(char::is_whitespace)) =>
                {
                    last.inserted.push_str(&change.inserted);
                    return;
                }
                Kind::Erasing if change.at + change.removed.len() == last.at => {
                    last.at = change.at;
                    last.removed.insert_str(0, &change.removed);
                    return;
                }
                Kind::Erasing if change.at == last.at => {
                    last.removed.push_str(&change.removed);
                    return;
                }
                _ => {}
            }
        }
        self.joining = change.kind != Kind::Other;
        self.undo.push(change);
        let mut forget = 0;
        while self.undo.len() - forget > UNDO_STEPS
            || (self.undo_bytes > UNDO_BYTES && forget + 1 < self.undo.len())
        {
            self.undo_bytes -= self.undo[forget].bytes();
            forget += 1;
        }
        self.undo.drain(..forget);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(change) = self.undo.pop() else {
            return false;
        };
        self.undo_bytes -= change.bytes();
        self.text.replace_range(
            change.at..change.at + change.inserted.len(),
            &change.removed,
        );
        (self.anchor, self.caret) = change.before;
        self.goal = None;
        self.joining = false;
        self.revision += 1;
        self.redo.push(change);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(change) = self.redo.pop() else {
            return false;
        };
        self.text.replace_range(
            change.at..change.at + change.removed.len(),
            &change.inserted,
        );
        self.caret = change.at + change.inserted.len();
        self.anchor = self.caret;
        self.goal = None;
        self.joining = false;
        self.revision += 1;
        self.undo_bytes += change.bytes();
        self.undo.push(change);
        true
    }

    fn previous(&self, offset: usize) -> usize {
        self.text[..offset]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(at, _)| at)
    }

    fn next(&self, offset: usize) -> usize {
        self.text[offset..]
            .graphemes(true)
            .next()
            .map_or(offset, |grapheme| offset + grapheme.len())
    }

    /// Where the word before an offset starts.
    fn word_before(&self, offset: usize) -> usize {
        self.text[..offset]
            .split_word_bound_indices()
            .rev()
            .find(|(_, word)| word.contains(char::is_alphanumeric))
            .map_or(0, |(at, _)| at)
    }

    /// Where the word after an offset ends, or on Windows where the one after that starts.
    fn word_after(&self, offset: usize) -> usize {
        let mut words = self.text[offset..].split_word_bound_indices();
        let is_word = |word: &str| word.contains(char::is_alphanumeric);
        let found = if cfg!(windows) {
            words
                .skip(1)
                .find(|(_, word)| is_word(word))
                .map(|(at, _)| at)
        } else {
            words
                .find(|(_, word)| is_word(word))
                .map(|(at, word)| at + word.len())
        };
        found.map_or(self.text.len(), |at| offset + at)
    }

    /// The word, or the space between words, at an offset.
    pub(crate) fn word_at(&self, offset: usize) -> Range<usize> {
        self.text
            .split_word_bound_indices()
            .map(|(at, word)| at..at + word.len())
            .find(|word| word.contains(&offset))
            .or_else(|| {
                let (at, word) = self.text.split_word_bound_indices().next_back()?;
                Some(at..at + word.len())
            })
            .unwrap_or(0..0)
    }

    pub(crate) fn paragraph_at(&self, offset: usize) -> Range<usize> {
        let start = self.text[..offset].rfind('\n').map_or(0, |at| at + 1);
        let end = self.text[offset..]
            .find('\n')
            .map_or(self.text.len(), |at| offset + at);
        start..end
    }

    // The field shows something else than the text when the text is secret, or while an input
    // method is at work. These convert between the two.

    fn shown(&self, secret: bool) -> String {
        let mut shown = String::with_capacity(self.text.len() + self.compose.len());
        for part in [
            &self.text[..self.caret],
            &self.compose,
            &self.text[self.caret..],
        ] {
            if secret {
                shown.extend(part.graphemes(true).map(|_| MASK));
            } else {
                shown.push_str(part);
            }
        }
        shown
    }

    pub(crate) fn to_shown(&self, offset: usize, secret: bool) -> usize {
        let length = |part: &str| {
            if secret {
                part.graphemes(true).count() * MASK.len_utf8()
            } else {
                part.len()
            }
        };
        if offset <= self.caret {
            length(&self.text[..offset])
        } else {
            length(&self.text[..self.caret])
                + length(&self.compose)
                + length(&self.text[self.caret..offset])
        }
    }

    pub(crate) fn at_shown(&self, shown: usize, secret: bool) -> usize {
        let caret = self.to_shown(self.caret, secret);
        let composed = if secret {
            self.compose.graphemes(true).count() * MASK.len_utf8()
        } else {
            self.compose.len()
        };
        let (base, rest) = if shown <= caret {
            (0, shown)
        } else {
            (self.caret, (shown - caret).saturating_sub(composed))
        };
        if secret {
            self.text[base..]
                .grapheme_indices(true)
                .nth(rest / MASK.len_utf8())
                .map_or(self.text.len(), |(at, _)| base + at)
        } else {
            base + rest
        }
    }

    /// Where the input method's text is shown, its marked part, and its caret.
    pub(crate) fn composed(&self, secret: bool) -> (Range<usize>, usize) {
        let start = self.to_shown(self.caret, secret);
        let length = |to: usize| {
            let part = self.compose.get(..to).unwrap_or(&self.compose);
            if secret {
                part.graphemes(true).count() * MASK.len_utf8()
            } else {
                part.len()
            }
        };
        let caret = self.compose_mark.map_or(self.compose.len(), |(_, end)| end);
        (
            start..start + length(self.compose.len()),
            start + length(caret),
        )
    }

    pub(crate) fn lay_out(&mut self, field: &mut EditField<'_>) {
        let current = Some((self.revision, field.secret));
        if self.laid_out == current && self.layout.is_current(field) {
            return;
        }
        self.laid_out = current;
        let shown = self.shown(field.secret);
        self.layout
            .update(&shown, field.wrap, field.style, field.shaper);
    }

    /// Where the caret is shown: its line and x.
    pub(crate) fn caret_place(&mut self, field: &mut EditField<'_>) -> (usize, f32) {
        self.lay_out(field);
        let offset = if self.composing() {
            self.composed(field.secret).1
        } else {
            self.to_shown(self.caret, field.secret)
        };
        let line = self.layout.line_at(offset);
        (line, self.layout.x(line, offset, field.shaper))
    }

    fn target(&mut self, to: TextMove, field: &mut EditField<'_>) -> usize {
        self.lay_out(field);
        let shown = self.to_shown(self.caret, field.secret);
        let line = self.layout.line_at(shown);
        let rtl = self.layout.rtl(line);
        let goal = self.goal.take();
        let vertical = |editor: &mut Self, lines: isize, field: &mut EditField<'_>| {
            let next = line as isize + lines;
            // From the first line up is the start of the text, and from the last down its end.
            if lines < 0 && line == 0 {
                return 0;
            }
            if lines > 0 && line + 1 == editor.layout.line_count() {
                return editor.text.len();
            }
            let next = next.clamp(0, editor.layout.line_count() as isize - 1) as usize;
            let left = |layout: &TextLayout, line: usize| match field.wrap {
                Some(wrap) if layout.rtl(line) => wrap - layout.width(line),
                _ => 0.0,
            };
            let goal = goal.unwrap_or_else(|| {
                editor.layout.x(line, shown, field.shaper) + left(&editor.layout, line)
            });
            // Measures the line, whose width was an estimate until now.
            editor.layout.x(next, shown, field.shaper);
            let x = goal - left(&editor.layout, next);
            let hit = editor.layout.hit(next, x, field.shaper);
            editor.goal = Some(goal);
            editor.at_shown(hit, field.secret)
        };
        match to {
            TextMove::Left | TextMove::Right => {
                let right = to == TextMove::Right;
                match self.layout.beside(line, shown, right, field.shaper) {
                    Some(at) => self.at_shown(at, field.secret),
                    None if right != rtl => self.next(self.caret),
                    None => self.previous(self.caret),
                }
            }
            TextMove::WordLeft | TextMove::WordRight => {
                match ((to == TextMove::WordRight) != rtl, field.secret) {
                    // Words would give away what a password is made of.
                    (true, true) => self.text.len(),
                    (false, true) => 0,
                    (true, false) => self.word_after(self.caret),
                    (false, false) => self.word_before(self.caret),
                }
            }
            TextMove::LineStart => self.at_shown(self.layout.caret_range(line).start, field.secret),
            TextMove::LineEnd => self.at_shown(self.layout.caret_range(line).end, field.secret),
            TextMove::Up => vertical(self, -1, field),
            TextMove::Down => vertical(self, 1, field),
            TextMove::PageUp => vertical(self, -(field.page.max(2) as isize - 1), field),
            TextMove::PageDown => vertical(self, field.page.max(2) as isize - 1, field),
            TextMove::Start => 0,
            TextMove::End => self.text.len(),
        }
    }

    /// Carry out a command. Changed text shows in `revision`.
    pub(crate) fn apply(&mut self, command: TextEditCommand, field: &mut EditField<'_>) -> Applied {
        use TextEditCommand as Command;
        let vertical = |to: TextMove| {
            matches!(
                to,
                TextMove::Up | TextMove::Down | TextMove::PageUp | TextMove::PageDown
            )
        };
        match &command {
            Command::Move(to) | Command::Select(to) if vertical(*to) && !field.multiline => {
                return UNUSED;
            }
            Command::Insert(_)
            | Command::Paste(_)
            | Command::Compose(..)
            | Command::Backspace
            | Command::Delete
            | Command::BackspaceWord
            | Command::DeleteWord
            | Command::Undo
            | Command::Redo
                if field.read_only =>
            {
                return USED;
            }
            Command::Enter if field.read_only => return UNUSED,
            Command::Compose(..) => {}
            _ => self.stop_composing(),
        }
        let selection = self.selection();
        let erase = |editor: &mut Self, range: Range<usize>, kind: Kind| {
            if selection.is_empty() {
                editor.replace(range, "", kind);
            } else {
                editor.replace(selection.clone(), "", Kind::Other);
            }
        };
        match command {
            Command::Insert(text) => {
                let text = cleaned(&text, field.multiline);
                self.replace(selection, &text, Kind::Typing);
            }
            Command::Paste(text) => {
                let text = cleaned(&text, field.multiline);
                self.replace(selection, &text, Kind::Other);
            }
            Command::Compose(text, mark) => {
                let text = cleaned(&text, false);
                if !text.is_empty() && !selection.is_empty() {
                    self.replace(selection, "", Kind::Other);
                }
                self.compose_mark = mark;
                self.compose = text;
                self.revision += 1;
            }
            Command::Enter if field.multiline => self.replace(selection, "\n", Kind::Other),
            Command::Enter => {
                return Applied {
                    used: true,
                    submitted: true,
                };
            }
            Command::Backspace => erase(self, self.previous(self.caret)..self.caret, Kind::Erasing),
            Command::Delete => erase(self, self.caret..self.next(self.caret), Kind::Erasing),
            Command::BackspaceWord => {
                let start = if field.secret {
                    0
                } else {
                    self.word_before(self.caret)
                };
                erase(self, start..self.caret, Kind::Other);
            }
            Command::DeleteWord => {
                let end = if field.secret {
                    self.text.len()
                } else {
                    self.word_after(self.caret)
                };
                erase(self, self.caret..end, Kind::Other);
            }
            // Left and right step to that side of a selection.
            Command::Move(to @ (TextMove::Left | TextMove::Right)) if !selection.is_empty() => {
                self.lay_out(field);
                let shown = self.to_shown(self.caret, field.secret);
                let rtl = self.layout.rtl(self.layout.line_at(shown));
                let at = if (to == TextMove::Right) != rtl {
                    selection.end
                } else {
                    selection.start
                };
                self.select(at, at);
            }
            Command::Move(to) => {
                self.caret = self.target(to, field);
                self.anchor = self.caret;
                self.joining = false;
            }
            Command::Select(to) => {
                self.caret = self.target(to, field);
                self.joining = false;
            }
            Command::SelectAll => self.select_all(),
            Command::Copy | Command::Cut => {
                if !selection.is_empty() && !field.secret {
                    *field.clipboard = Some(self.text[selection.clone()].to_string());
                    if command == Command::Cut && !field.read_only {
                        self.replace(selection, "", Kind::Other);
                    }
                }
            }
            Command::Undo => {
                self.undo();
            }
            Command::Redo => {
                self.redo();
            }
        }
        USED
    }

    /// Changes with the text, and with what an input method adds to it.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
}

const MASK: char = '•';

/// Text as the field can hold it: no control characters, and no line breaks in a single line.
fn cleaned(text: &str, multiline: bool) -> String {
    let text = text.replace("\r\n", "\n");
    let mut clean = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\n' | '\r' | '\u{2028}' | '\u{2029}' if multiline => clean.push('\n'),
            '\t' if multiline => clean.push_str("    "),
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => clean.push(' '),
            ch if ch.is_control() => {}
            ch => clean.push(ch),
        }
    }
    clean
}

#[cfg(test)]
#[path = "text_edit.spec.rs"]
mod tests;
