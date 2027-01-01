use super::{TextEditCommand as Command, *};
use crate::text_layout::tests::Fake;

struct Test {
    editor: TextEditor,
    wrap: Option<f32>,
    secret: bool,
    read_only: bool,
    clipboard: Option<String>,
}

impl Test {
    fn new(text: &str) -> Self {
        Self {
            editor: TextEditor::new(text),
            wrap: None,
            secret: false,
            read_only: false,
            clipboard: None,
        }
    }
    fn lines(text: &str, wrap: f32) -> Self {
        Self {
            wrap: Some(wrap),
            ..Self::new(text)
        }
    }
    fn run(&mut self, command: Command) -> Applied {
        self.editor.apply(
            command,
            &mut EditField {
                shaper: &mut Fake,
                style: TextStyle::default(),
                wrap: self.wrap,
                multiline: self.wrap.is_some(),
                secret: self.secret,
                read_only: self.read_only,
                page: 3,
                clipboard: &mut self.clipboard,
            },
        )
    }
    fn at(mut self, caret: usize) -> Self {
        self.editor.select(caret, caret);
        self
    }
    fn go(&mut self, to: TextMove) -> usize {
        self.run(Command::Move(to));
        self.editor.caret()
    }
    fn kind(&mut self, text: &str) {
        for ch in text.chars() {
            self.run(Command::Insert(ch.into()));
        }
    }
}

#[test]
fn typing_replaces_the_selection_and_undo_goes_by_words() {
    let mut test = Test::new("");
    test.kind("hello big world");
    assert_eq!(test.editor.text(), "hello big world");
    test.run(Command::Undo);
    assert_eq!(test.editor.text(), "hello big ");
    test.run(Command::Undo);
    assert_eq!(test.editor.text(), "hello ");
    test.run(Command::Redo);
    assert_eq!(test.editor.text(), "hello big ");
    test.editor.select(0, 5);
    test.kind("bye");
    assert_eq!(test.editor.text(), "bye big ");
    assert!(!test.editor.can_redo());
    test.run(Command::Undo);
    assert_eq!(test.editor.text(), "hello big ");
    assert_eq!(test.editor.selection(), 0..5, "the selection comes back");
}

#[test]
fn erasing_takes_whole_characters_and_undoes_together() {
    // A family emoji, a flag, and a letter with a combining accent.
    let text = "a👨‍👩‍👧🇮🇷e\u{301}";
    let mut test = Test::new(text);
    test.run(Command::Backspace);
    assert_eq!(test.editor.text(), "a👨‍👩‍👧🇮🇷");
    test.run(Command::Backspace);
    assert_eq!(test.editor.text(), "a👨‍👩‍👧");
    test.run(Command::Backspace);
    assert_eq!(test.editor.text(), "a");
    test.run(Command::Undo);
    assert_eq!(test.editor.text(), text);
    let mut test = Test::new("one two").at(0);
    test.run(Command::Delete);
    test.run(Command::Delete);
    assert_eq!(test.editor.text(), "e two");
    test.run(Command::DeleteWord);
    test.run(Command::Undo);
    test.run(Command::Undo);
    assert_eq!(test.editor.text(), "one two");
}

#[test]
fn undo_forgets_the_oldest_changes() {
    let mut test = Test::new("");
    let large = "x".repeat(UNDO_BYTES / 4);
    for _ in 0..10 {
        test.run(Command::Paste(large.clone()));
    }
    assert!(test.editor.undo_bytes <= UNDO_BYTES);
    assert_eq!(test.editor.undo.len(), 4);
    for _ in 0..UNDO_STEPS + 50 {
        test.run(Command::Paste("y".into()));
    }
    assert!(test.editor.undo.len() <= UNDO_STEPS);
    while test.editor.undo() {}
    assert_eq!(test.editor.undo_bytes, 0);
}

#[test]
fn words() {
    let mut test = Test::new("one, two three");
    assert_eq!(test.go(TextMove::WordLeft), 9);
    assert_eq!(test.go(TextMove::WordLeft), 5);
    assert_eq!(
        test.go(TextMove::WordRight),
        if cfg!(windows) { 9 } else { 8 }
    );
    test.run(Command::BackspaceWord);
    assert!(!test.editor.text().contains("two"));
    assert_eq!(test.editor.word_at(1), 0..3);
    assert_eq!(Test::new("").editor.word_at(0), 0..0);
}

#[test]
fn arrows_step_to_the_side_they_point_to() {
    let mut test = Test::new("abc").at(1);
    test.run(Command::Select(TextMove::Right));
    assert_eq!(test.editor.selected_text(), "b");
    assert_eq!(test.go(TextMove::Left), 1, "to the start of the selection");
    // Hebrew: left is forward.
    let mut test = Test::new("אבג").at(0);
    assert_eq!(test.go(TextMove::Left), 2);
    assert_eq!(test.go(TextMove::Right), 0);
    assert_eq!(test.go(TextMove::Right), 0);
    test.run(Command::SelectAll);
    assert_eq!(test.go(TextMove::Left), 6);
}

#[test]
fn up_and_down_keep_to_a_column() {
    let text = "abcdef\nab\nabcdef";
    let mut test = Test::lines(text, 100.0).at(5);
    assert_eq!(test.go(TextMove::Down), 9, "the end of the short line");
    assert_eq!(test.go(TextMove::Down), 15, "the column it came from");
    assert_eq!(test.go(TextMove::Down), text.len());
    assert_eq!(test.go(TextMove::PageUp), 6);
    assert_eq!(test.go(TextMove::Up), 0);
    // Right at the end of a line goes to the next.
    let mut test = test.at(6);
    assert_eq!(test.go(TextMove::Right), 7);
    assert_eq!(test.go(TextMove::Left), 6);
}

#[test]
fn home_and_end_stay_on_a_wrapped_line() {
    let mut test = Test::lines("one two three", 70.0).at(2);
    assert_eq!(test.go(TextMove::LineEnd), 7);
    assert_eq!(test.go(TextMove::Right), 8);
    assert_eq!(test.go(TextMove::LineEnd), 13);
    assert_eq!(test.go(TextMove::LineStart), 8);
}

#[test]
fn a_single_line_leaves_up_and_down_to_others_and_submits() {
    let mut test = Test::new("ab");
    assert!(!test.run(Command::Move(TextMove::Down)).used);
    assert!(test.run(Command::Enter).submitted);
    test.run(Command::Paste("c\r\nd\te\u{7}".into()));
    assert_eq!(test.editor.text(), "abc d e");
    let mut test = Test::lines("ab", 100.0);
    assert!(!test.run(Command::Enter).submitted);
    test.run(Command::Paste("c\r\nd\te".into()));
    assert_eq!(test.editor.text(), "ab\nc\nd    e");
}

#[test]
fn copying() {
    let mut test = Test::new("secret");
    test.run(Command::Copy);
    assert_eq!(test.clipboard, None, "nothing is selected");
    test.run(Command::SelectAll);
    test.run(Command::Cut);
    assert_eq!(test.clipboard.take().as_deref(), Some("secret"));
    assert!(test.editor.is_empty());
    test.run(Command::Undo);
    test.run(Command::SelectAll);
    test.read_only = true;
    test.run(Command::Cut);
    assert_eq!(test.clipboard.take().as_deref(), Some("secret"));
    test.run(Command::Insert("x".into()));
    test.run(Command::Backspace);
    assert_eq!(test.editor.text(), "secret");
}

#[test]
fn a_password_is_shown_as_dots_and_gives_nothing_away() {
    let mut test = Test::new("pässwort eins");
    test.secret = true;
    assert_eq!(test.editor.shown(true), "•".repeat(13));
    for (at, _) in "pässwort eins".char_indices() {
        let shown = test.editor.to_shown(at, true);
        assert_eq!(test.editor.at_shown(shown, true), at);
    }
    assert_eq!(test.go(TextMove::WordLeft), 0, "not where a word starts");
    test.run(Command::SelectAll);
    test.run(Command::Cut);
    assert_eq!(
        (test.clipboard.take(), test.editor.is_empty()),
        (None, false)
    );
    assert!(!format!("{:?}", test.editor).contains("eins"));
}

#[test]
fn an_input_method_composes_without_touching_the_text() {
    let mut test = Test::new("ab").at(1);
    test.run(Command::Compose("にほ".into(), Some((3, 6))));
    assert_eq!(test.editor.text(), "ab");
    assert_eq!(test.editor.shown(false), "aにほb");
    assert_eq!(test.editor.composed(false), (1..7, 7));
    assert_eq!(test.editor.to_shown(2, false), 8);
    assert_eq!(test.editor.at_shown(8, false), 2);
    assert_eq!(test.editor.at_shown(4, false), 1);
    test.run(Command::Compose(String::new(), None));
    test.run(Command::Insert("日本".into()));
    assert_eq!(test.editor.text(), "a日本b");
    assert!(!test.editor.composing());
    test.run(Command::Undo);
    assert_eq!(test.editor.text(), "ab");
    // It replaces the selection when it starts.
    test.run(Command::SelectAll);
    test.run(Command::Compose("x".into(), None));
    assert_eq!(test.editor.shown(false), "x");
}

#[test]
fn offsets_inside_a_character_are_put_right() {
    let mut editor = TextEditor::new("é");
    editor.select(1, 99);
    assert_eq!(editor.selection(), 0..2);
    editor.insert("n");
    assert_eq!(editor.text(), "n");
    editor.set_text("new");
    assert_eq!((editor.caret(), editor.can_undo()), (3, false));
}
