//! Lines of editable text: wrapping, where the caret goes, and what the pointer hits. Positions
//! come from the shaped glyphs the backend draws, so they also hold for ligatures, Arabic and
//! Persian joining, mixed directions and emoji.
use crate::{TextMetrics, TextStyle, text_edit::EditField};
use std::{ops::Range, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

/// A piece of a shaped line: one glyph, or several that belong together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextCluster {
    /// Byte offset of its first character in the line.
    pub start: usize,
    /// Width in logical pixels, with letter spacing.
    pub advance: f32,
    pub rtl: bool,
}

/// Tells editable text how the backend shapes a line.
pub trait TextShaper {
    /// Append the clusters of a line of text from left to right, as they are drawn. Returns
    /// whether the line as a whole runs from right to left.
    fn shape(&mut self, text: &Arc<str>, style: TextStyle, clusters: &mut Vec<TextCluster>)
    -> bool;
    /// A number that changes when the same text may come out differently, as with a new scale.
    fn generation(&self) -> u64 {
        0
    }
}

/// Estimates for backends that don't shape: left to right, one cluster for each grapheme.
pub(crate) struct MetricShaper(pub TextMetrics);

impl TextShaper for MetricShaper {
    fn shape(
        &mut self,
        text: &Arc<str>,
        style: TextStyle,
        clusters: &mut Vec<TextCluster>,
    ) -> bool {
        clusters.extend(
            text.grapheme_indices(true)
                .map(|(start, grapheme)| TextCluster {
                    start,
                    advance: self.0.width(grapheme, style) + style.letter_spacing,
                    rtl: false,
                }),
        );
        false
    }
}

/// A cluster with its place in the line.
#[derive(Clone, Copy, Debug)]
struct Placed {
    start: usize,
    end: usize,
    x: f32,
    width: f32,
    rtl: bool,
}

#[derive(Debug)]
struct Line {
    /// Bytes of the paragraph.
    range: Range<usize>,
    /// What is drawn: those bytes, sometimes after a mark that gives the direction.
    text: Arc<str>,
    mark: usize,
    /// Filled when first needed, which for long text is when it scrolls into view.
    placed: Option<Vec<Placed>>,
    width: f32,
}

#[derive(Debug)]
struct Paragraph {
    start: usize,
    first_line: usize,
    text: Arc<str>,
    rtl: bool,
    lines: Vec<Line>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    /// Where lines wrap, if they do.
    wrap: Option<f32>,
    style: TextStyle,
    generation: u64,
}

/// Wrapped text. Offsets are bytes of the whole text and x starts at the line's left edge.
#[derive(Debug, Default)]
pub(crate) struct TextLayout {
    key: Option<Key>,
    paragraphs: Vec<Paragraph>,
}

impl TextLayout {
    /// Bring the lines up to date. Paragraphs that stayed the same keep theirs.
    pub fn update(
        &mut self,
        text: &str,
        wrap: Option<f32>,
        style: TextStyle,
        shaper: &mut dyn TextShaper,
    ) {
        let key = Some(Key {
            wrap,
            style,
            generation: shaper.generation(),
        });
        let mut old = std::mem::take(&mut self.paragraphs);
        if self.key != key {
            old.clear();
            self.key = key;
        }
        let parts: Vec<&str> = text.split('\n').collect();
        let same = |(paragraph, part): &(&Paragraph, &&str)| *paragraph.text == ***part;
        let front = old.iter().zip(&parts).take_while(same).count();
        let back = old[front..]
            .iter()
            .rev()
            .zip(parts[front..].iter().rev())
            .take_while(same)
            .count();
        let changed = front..parts.len() - back;
        let tail = old.split_off(old.len() - back);
        old.truncate(front);
        self.paragraphs = old;
        self.paragraphs.extend(
            parts[changed]
                .iter()
                .map(|part| paragraph(part, wrap, style, shaper)),
        );
        self.paragraphs.extend(tail);
        let (mut start, mut first_line) = (0, 0);
        for paragraph in &mut self.paragraphs {
            paragraph.start = start;
            paragraph.first_line = first_line;
            start += paragraph.text.len() + 1;
            first_line += paragraph.lines.len();
        }
    }

    /// Whether the lines still suit the field, if the text is the same.
    pub fn is_current(&self, field: &EditField<'_>) -> bool {
        self.key
            == Some(Key {
                wrap: field.wrap,
                style: field.style,
                generation: field.shaper.generation(),
            })
    }

    pub fn line_count(&self) -> usize {
        self.paragraphs
            .last()
            .map_or(0, |last| last.first_line + last.lines.len())
    }

    fn find(&self, line: usize) -> (usize, usize) {
        let index = self
            .paragraphs
            .partition_point(|paragraph| paragraph.first_line <= line)
            .saturating_sub(1);
        (index, line - self.paragraphs[index].first_line)
    }

    fn line(&self, line: usize) -> (&Paragraph, &Line) {
        let (paragraph, line) = self.find(line);
        let paragraph = &self.paragraphs[paragraph];
        (paragraph, &paragraph.lines[line])
    }

    /// The line that shows the caret at this offset.
    pub fn line_at(&self, offset: usize) -> usize {
        let index = self
            .paragraphs
            .partition_point(|paragraph| paragraph.start <= offset)
            .saturating_sub(1);
        let paragraph = &self.paragraphs[index];
        let within = offset - paragraph.start;
        let line = paragraph
            .lines
            .partition_point(|line| line.range.start <= within)
            .saturating_sub(1);
        paragraph.first_line + line
    }

    /// Where a line starts, and the last place in it for the caret. The end of a wrapped line is
    /// the start of the next, so there the caret stays one character before it.
    pub fn caret_range(&self, line: usize) -> Range<usize> {
        let (paragraph, line) = self.line(line);
        let text = &paragraph.text[line.range.clone()];
        let last = if line.range.end == paragraph.text.len() {
            text.len()
        } else {
            text.grapheme_indices(true)
                .next_back()
                .map_or(0, |(at, _)| at)
        };
        let start = paragraph.start + line.range.start;
        start..start + last
    }

    /// The bytes a line shows, and whether a line break follows them.
    pub fn bytes(&self, line: usize) -> (Range<usize>, bool) {
        let (paragraph, line) = self.line(line);
        (
            paragraph.start + line.range.start..paragraph.start + line.range.end,
            line.range.end == paragraph.text.len(),
        )
    }

    pub fn rtl(&self, line: usize) -> bool {
        self.line(line).0.rtl
    }

    pub fn width(&self, line: usize) -> f32 {
        self.line(line).1.width
    }

    /// What to draw for a line.
    pub fn text(&self, line: usize) -> &Arc<str> {
        &self.line(line).1.text
    }

    /// The clusters of a line, with offsets in the whole text.
    fn placed(&mut self, line: usize, shaper: &mut dyn TextShaper) -> (usize, &[Placed]) {
        let (paragraph, line) = self.find(line);
        let paragraph = &mut self.paragraphs[paragraph];
        let line = &mut paragraph.lines[line];
        let style = self.key.as_ref().expect("the text was laid out").style;
        if line.placed.is_none() {
            let (placed, width) = place_line(line, paragraph.rtl, style, shaper);
            line.placed = Some(placed);
            line.width = width;
        }
        (
            paragraph.start + line.range.start,
            line.placed.as_deref().unwrap_or_default(),
        )
    }

    /// Every place for the caret in a line with its x, in no particular order.
    fn carets(
        &mut self,
        line: usize,
        shaper: &mut dyn TextShaper,
        mut each: impl FnMut(usize, f32),
    ) {
        let range = self.caret_range(line);
        let end = self.bytes(line).0.end;
        let text = self.text(line).clone();
        let mark = self.line(line).1.mark;
        let (start, placed) = self.placed(line, shaper);
        for cluster in placed {
            let part = &text[mark + cluster.start..mark + cluster.end];
            let count = part.graphemes(true).count().max(1) as f32;
            for (index, (at, _)) in part.grapheme_indices(true).enumerate() {
                let offset = start + cluster.start + at;
                if offset <= range.end {
                    let along = cluster.width * index as f32 / count;
                    each(
                        offset,
                        if cluster.rtl {
                            cluster.x + cluster.width - along
                        } else {
                            cluster.x + along
                        },
                    );
                }
            }
        }
        if range.end == end {
            let last = placed.iter().max_by_key(|cluster| cluster.end);
            each(
                end,
                last.map_or(0.0, |last| {
                    if last.rtl {
                        last.x
                    } else {
                        last.x + last.width
                    }
                }),
            );
        }
    }

    /// Where the caret stands at an offset.
    pub fn x(&mut self, line: usize, offset: usize, shaper: &mut dyn TextShaper) -> f32 {
        let (mut best, mut x) = (usize::MAX, 0.0);
        self.carets(line, shaper, |at, caret| {
            if at.abs_diff(offset) < best {
                best = at.abs_diff(offset);
                x = caret;
            }
        });
        x
    }

    /// The place for the caret closest to x.
    pub fn hit(&mut self, line: usize, x: f32, shaper: &mut dyn TextShaper) -> usize {
        let (mut best, mut offset) = (f32::INFINITY, self.caret_range(line).start);
        self.carets(line, shaper, |at, caret| {
            if (caret - x).abs() < best {
                best = (caret - x).abs();
                offset = at;
            }
        });
        offset
    }

    /// The next place for the caret to the left or right of an offset, if the line has one.
    pub fn beside(
        &mut self,
        line: usize,
        offset: usize,
        right: bool,
        shaper: &mut dyn TextShaper,
    ) -> Option<usize> {
        let from = self.x(line, offset, shaper);
        let mut best = None;
        self.carets(line, shaper, |at, caret| {
            let distance = if right { caret - from } else { from - caret };
            if distance > 0.01 && best.is_none_or(|(_, least)| distance < least) {
                best = Some((at, distance));
            }
        });
        best.map(|(at, _)| at)
    }

    /// The parts of a line that hold these bytes, from left to right. Mixed directions can split
    /// them up.
    pub fn spans(
        &mut self,
        line: usize,
        bytes: Range<usize>,
        shaper: &mut dyn TextShaper,
    ) -> Vec<Range<f32>> {
        let text = self.text(line).clone();
        let mark = self.line(line).1.mark;
        let (start, placed) = self.placed(line, shaper);
        let mut spans: Vec<Range<f32>> = Vec::new();
        for cluster in placed {
            let from = bytes.start.max(start + cluster.start);
            let to = bytes.end.min(start + cluster.end);
            if from >= to {
                continue;
            }
            let part = &text[mark + cluster.start..mark + cluster.end];
            let count = part.graphemes(true).count().max(1) as f32;
            let share = |at: usize| {
                let at = at - start - cluster.start;
                let before = part
                    .grapheme_indices(true)
                    .take_while(|(index, _)| *index < at);
                before.count() as f32 / count * cluster.width
            };
            let (a, b) = (share(from), share(to));
            let span = if cluster.rtl {
                cluster.x + cluster.width - b..cluster.x + cluster.width - a
            } else {
                cluster.x + a..cluster.x + b
            };
            match spans.last_mut() {
                Some(last) if (last.end - span.start).abs() < 0.01 => last.end = span.end,
                _ => spans.push(span),
            }
        }
        spans
    }
}

/// Shape some text and put its clusters side by side.
fn place(
    text: &Arc<str>,
    mark: usize,
    style: TextStyle,
    shaper: &mut dyn TextShaper,
) -> (Vec<Placed>, f32, bool) {
    let mut clusters = Vec::new();
    let rtl = shaper.shape(text, style, &mut clusters);
    let mut starts: Vec<usize> = clusters.iter().map(|cluster| cluster.start).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut placed: Vec<Placed> = Vec::with_capacity(starts.len());
    let mut x = 0.0;
    for cluster in clusters {
        // Glyphs of one cluster, such as a letter and its accent, move as one.
        match placed.last_mut() {
            Some(last) if last.start + mark == cluster.start => last.width += cluster.advance,
            _ if cluster.start >= mark => {
                let next = starts.partition_point(|start| *start <= cluster.start);
                placed.push(Placed {
                    start: cluster.start - mark,
                    end: starts.get(next).copied().unwrap_or(text.len()) - mark,
                    x,
                    width: cluster.advance,
                    rtl: cluster.rtl,
                });
            }
            _ => {}
        }
        x += cluster.advance;
    }
    (placed, x, rtl)
}

/// A wrapped line takes the direction of its paragraph, not of its own first word.
fn place_line(
    line: &mut Line,
    rtl: bool,
    style: TextStyle,
    shaper: &mut dyn TextShaper,
) -> (Vec<Placed>, f32) {
    let (placed, width, own) = place(&line.text, 0, style, shaper);
    if own == rtl {
        return (placed, width);
    }
    let mark = if rtl { "\u{200f}" } else { "\u{200e}" };
    line.text = format!("{mark}{}", line.text).into();
    line.mark = mark.len();
    let (placed, width, _) = place(&line.text, line.mark, style, shaper);
    (placed, width)
}

fn paragraph(
    text: &str,
    wrap: Option<f32>,
    style: TextStyle,
    shaper: &mut dyn TextShaper,
) -> Paragraph {
    let text: Arc<str> = text.into();
    let (placed, width, rtl) = place(&text, 0, style, shaper);
    let lines = match wrap {
        Some(wrap) if width > wrap => wrapped(&text, &placed, wrap),
        _ => vec![Line {
            range: 0..text.len(),
            text: text.clone(),
            mark: 0,
            placed: Some(placed),
            width,
        }],
    };
    Paragraph {
        start: 0,
        first_line: 0,
        text,
        rtl,
        lines,
    }
}

fn wrapped(text: &Arc<str>, placed: &[Placed], wrap: f32) -> Vec<Line> {
    let mut clusters = placed.to_vec();
    clusters.sort_unstable_by_key(|cluster| cluster.start);
    let breaks: Vec<usize> = unicode_linebreak::linebreaks(text)
        .map(|(at, _)| at)
        .collect();
    let mut lines = Vec::new();
    let mut push = |range: Range<usize>, width: f32| {
        lines.push(Line {
            text: text[range.clone()].into(),
            range,
            mark: 0,
            placed: None,
            width,
        });
    };
    let (mut first, mut width, mut may_break) = (0, 0.0, None);
    for (index, cluster) in clusters.iter().enumerate() {
        if index > first && breaks.binary_search(&cluster.start).is_ok() {
            may_break = Some(index);
        }
        // Spaces may hang over the edge. They start no line of their own.
        let space = text[cluster.start..cluster.end]
            .chars()
            .all(char::is_whitespace);
        while !space && index > first && width + cluster.width > wrap {
            let next = may_break.take().unwrap_or(index);
            let after: f32 = clusters[next..index].iter().map(|c| c.width).sum();
            push(clusters[first].start..clusters[next].start, width - after);
            (first, width) = (next, after);
        }
        width += cluster.width;
    }
    let start = clusters.get(first).map_or(0, |cluster| cluster.start);
    push(start..text.len(), width);
    lines
}

#[cfg(test)]
#[path = "text_layout.spec.rs"]
pub(crate) mod tests;
