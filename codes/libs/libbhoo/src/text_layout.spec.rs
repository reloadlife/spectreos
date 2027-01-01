use super::*;

/// Every character is 10 wide, `ffi` is one glyph of 20, and Hebrew runs from right to left.
pub(crate) struct Fake;

fn hebrew(ch: char) -> bool {
    ('\u{590}'..'\u{600}').contains(&ch)
}

impl TextShaper for Fake {
    fn shape(&mut self, text: &Arc<str>, _: TextStyle, clusters: &mut Vec<TextCluster>) -> bool {
        let strong = text
            .chars()
            .find(|ch| hebrew(*ch) || ch.is_alphabetic() || matches!(ch, '\u{200e}' | '\u{200f}'));
        let line = strong.is_some_and(|ch| hebrew(ch) || ch == '\u{200f}');
        let mut runs: Vec<(bool, Vec<TextCluster>)> = Vec::new();
        let mut skip = 0;
        for (start, grapheme) in text.grapheme_indices(true) {
            if start < skip {
                continue;
            }
            let ch = grapheme.chars().next().unwrap();
            let rtl = if ch.is_alphabetic() { hebrew(ch) } else { line };
            let ligature = text[start..].starts_with("ffi");
            if ligature {
                skip = start + 3;
            }
            let cluster = TextCluster {
                start,
                advance: match ch {
                    '\u{200e}' | '\u{200f}' => 0.0,
                    _ if ligature => 20.0,
                    _ => 10.0,
                },
                rtl,
            };
            match runs.last_mut() {
                Some((same, run)) if *same == rtl => run.push(cluster),
                _ => runs.push((rtl, vec![cluster])),
            }
        }
        if line {
            runs.reverse();
        }
        for (rtl, mut run) in runs {
            if rtl {
                run.reverse();
            }
            clusters.extend(run);
        }
        line
    }
}

fn lay_out(text: &str, wrap: Option<f32>) -> TextLayout {
    let mut layout = TextLayout::default();
    layout.update(text, wrap, TextStyle::default(), &mut Fake);
    layout
}

fn lines(layout: &TextLayout) -> Vec<Range<usize>> {
    (0..layout.line_count())
        .map(|line| layout.bytes(line).0)
        .collect()
}

#[test]
fn empty_text_has_a_line_for_the_caret() {
    let mut layout = lay_out("", Some(100.0));
    assert_eq!(layout.line_count(), 1);
    assert_eq!(layout.x(0, 0, &mut Fake), 0.0);
    assert_eq!(layout.hit(0, 50.0, &mut Fake), 0);
    assert_eq!(lines(&lay_out("a\n", None)), [0..1, 2..2]);
}

#[test]
fn lines_wrap_between_words_and_keep_every_byte() {
    let text = "one two  three\nfour";
    let layout = lay_out(text, Some(70.0));
    assert_eq!(lines(&layout), [0..9, 9..14, 15..19]);
    // Spaces hang over the edge, and a word that is too long is cut.
    assert_eq!(
        lines(&lay_out("aaaaaaaa b", Some(30.0))),
        [0..3, 3..6, 6..9, 9..10]
    );
    assert_eq!(layout.line_at(8), 0);
    assert_eq!(layout.line_at(9), 1);
    assert_eq!(layout.line_at(14), 1);
    assert_eq!(layout.line_at(15), 2);
    // The end of a wrapped line belongs to the next one.
    assert_eq!(layout.caret_range(0), 0..8);
    assert_eq!(layout.caret_range(1), 9..14);
}

#[test]
fn a_ligature_holds_a_caret_for_each_of_its_letters() {
    let mut layout = lay_out("offi", None);
    assert_eq!(layout.width(0), 30.0);
    let places: Vec<f32> = (0..=4).map(|at| layout.x(0, at, &mut Fake)).collect();
    for (place, expected) in places.iter().zip([0.0, 10.0, 16.67, 23.33, 30.0]) {
        assert!((place - expected).abs() < 0.01, "{places:?}");
    }
    assert_eq!(layout.hit(0, 17.0, &mut Fake), 2);
    let part = layout.spans(0, 1..2, &mut Fake);
    assert!((part[0].end - 16.67).abs() < 0.01, "{part:?}");
}

#[test]
fn right_to_left_text_starts_at_the_right() {
    let text = "אבג";
    let mut layout = lay_out(text, None);
    assert!(layout.rtl(0));
    assert_eq!(layout.x(0, 0, &mut Fake), 30.0);
    assert_eq!(layout.x(0, 2, &mut Fake), 20.0);
    assert_eq!(layout.x(0, 6, &mut Fake), 0.0);
    assert_eq!(layout.hit(0, 1.0, &mut Fake), 6);
    assert_eq!(layout.beside(0, 2, false, &mut Fake), Some(4));
    assert_eq!(layout.beside(0, 2, true, &mut Fake), Some(0));
    assert_eq!(layout.beside(0, 0, true, &mut Fake), None);
}

#[test]
fn mixed_directions_split_a_selection() {
    // Shown as: ab, then the Hebrew letters in reverse.
    let text = "abאבג";
    let mut layout = lay_out(text, None);
    let spans = layout.spans(0, 1..4, &mut Fake);
    assert_eq!(spans, [10.0..20.0, 40.0..50.0]);
    assert_eq!(
        layout.spans(0, 0..text.len(), &mut Fake),
        [0.0..50.0],
        "all of it is one piece"
    );
}

#[test]
fn a_wrapped_line_keeps_the_direction_of_its_paragraph() {
    let text = "אבג abcd אב";
    let mut layout = lay_out(text, Some(50.0));
    assert_eq!(layout.line_count(), 3);
    // The second line starts with Latin letters, and its space still goes to their left.
    assert_eq!(layout.x(1, 7, &mut Fake), 10.0);
    assert_eq!(layout.x(1, 11, &mut Fake), 10.0);
    assert!(layout.text(1).starts_with('\u{200f}'));
    assert_eq!(layout.spans(1, 7..11, &mut Fake), [10.0..50.0]);
}

#[test]
fn only_changed_paragraphs_are_shaped_again() {
    struct Counting(usize);
    impl TextShaper for Counting {
        fn shape(&mut self, text: &Arc<str>, style: TextStyle, to: &mut Vec<TextCluster>) -> bool {
            self.0 += 1;
            Fake.shape(text, style, to)
        }
    }
    let mut shaper = Counting(0);
    let mut layout = TextLayout::default();
    let style = TextStyle::default();
    layout.update("a\nb\nc\nd", None, style, &mut shaper);
    assert_eq!(shaper.0, 4);
    layout.update("a\nbb\nnew\nc\nd", None, style, &mut shaper);
    assert_eq!(shaper.0, 6);
    assert_eq!(lines(&layout), [0..1, 2..4, 5..8, 9..10, 11..12]);
    layout.update("a", None, style, &mut shaper);
    layout.update("a\na\na", None, style, &mut shaper);
    assert_eq!(layout.line_count(), 3);
    layout.update("a\na", None, style, &mut shaper);
    assert_eq!(lines(&layout), [0..1, 2..3]);
}
