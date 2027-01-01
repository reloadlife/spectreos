//! Icons drawn with lines, such as Lucide's or Feather's, from their SVG files.
use crate::Image;
use zeno::{Command, PathData, Vector};

/// Pixels along each side. The distances between them keep edges sharp at any size.
const SIZE: usize = 48;
/// How far from a line distances are told apart, in those pixels.
const RANGE: f32 = 6.0;
/// Straight pieces a curve is made of. At the size of an icon nobody sees them.
const PIECES: usize = 10;

impl Image {
    /// An icon that is drawn with lines: an SVG with a `viewBox`, a `stroke-width`, and paths,
    /// circles, rectangles and lines. Paint it with [`crate::Frame::paint_tinted_image`], at any
    /// size and in any color.
    ///
    /// Lines get round ends, and nothing is filled. `None` when it isn't such a file.
    pub fn line_icon(svg: &str) -> Option<Self> {
        let tags = || svg.split('<').skip(1).map(|tag| tag.trim_start());
        let root = tags().find(|tag| tag.starts_with("svg"))?;
        let view: Vec<f32> = attribute(root, "viewBox")?
            .split([' ', ','])
            .filter(|number| !number.is_empty())
            .map(|number| number.parse().ok())
            .collect::<Option<_>>()?;
        let &[left, top, width, height] = &view[..] else {
            return None;
        };
        let side = width.max(height);
        if !(side.is_finite() && side > 0.0) {
            return None;
        }
        let half = number(root, "stroke-width").unwrap_or(1.0) * 0.5;
        let mut lines = Vec::new();
        for tag in tags() {
            add(tag, &mut lines)?;
        }
        if lines.is_empty() {
            return None;
        }
        let scale = SIZE as f32 / side;
        let corner = Vector::new(left + (width - side) * 0.5, top + (height - side) * 0.5);
        let mut pixels = Vec::with_capacity(SIZE * SIZE * 4);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let at = corner + Vector::new(x as f32 + 0.5, y as f32 + 0.5) / scale;
                let nearest = lines
                    .iter()
                    .map(|&line| distance(at, line))
                    .fold(f32::INFINITY, f32::min);
                let inside = (half - nearest) * scale;
                let value = ((0.5 + inside / RANGE) * 255.0).round().clamp(0.0, 255.0) as u8;
                pixels.extend([value, value, value, 255]);
            }
        }
        Self::msdf(SIZE as u32, SIZE as u32, RANGE, pixels)
    }
}

type Line = [Vector; 2];

fn distance(at: Vector, [from, to]: Line) -> f32 {
    let (along, offset) = (to - from, at - from);
    let length = along.dot(along);
    let share = if length > 0.0 {
        (offset.dot(along) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (offset - along * share).length()
}

fn attribute<'t>(tag: &'t str, name: &str) -> Option<&'t str> {
    let mut rest = tag;
    loop {
        let at = rest.find(name)?;
        let (before, after) = (&rest[..at], &rest[at + name.len()..]);
        // `d` is also the end of `id`, and `x` the start of `xmlns`.
        if before.ends_with(char::is_whitespace)
            && let Some(value) = after.trim_start().strip_prefix('=')
        {
            let value = value.trim_start();
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            return value[1..].split(quote).next();
        }
        rest = after;
    }
}

fn number(tag: &str, name: &str) -> Option<f32> {
    let value: f32 = attribute(tag, name)?.trim().parse().ok()?;
    value.is_finite().then_some(value)
}

/// The path with every command written out. The letter can be left out where it repeats, and zeno
/// reads such arcs wrong. `None` for what isn't a path.
fn written_out(path: &str) -> Option<String> {
    use std::fmt::Write;
    let mut text = String::new();
    let mut rest = path.trim_start();
    let mut command = ' ';
    while let Some(first) = rest.chars().next() {
        let repeats = !first.is_ascii_alphabetic();
        if !repeats {
            (command, rest) = (first, &rest[1..]);
        }
        let count = match command.to_ascii_lowercase() {
            'z' if !repeats => 0,
            'h' | 'v' => 1,
            'm' | 'l' | 't' => 2,
            's' | 'q' => 4,
            'c' => 6,
            'a' => 7,
            _ => return None,
        };
        text.push(command);
        for index in 0..count {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
            let is_flag = count == 7 && (index == 3 || index == 4);
            let length = if is_flag { 1 } else { number_length(rest) };
            let number: f32 = rest.get(..length)?.parse().ok()?;
            if !number.is_finite() {
                return None;
            }
            let _ = write!(text, " {number}");
            rest = &rest[length..];
        }
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        // More points after the first are lines.
        command = match command {
            'm' => 'l',
            'M' => 'L',
            same => same,
        };
    }
    Some(text)
}

/// How much of the start is one number: they often follow each other without a space.
fn number_length(text: &str) -> usize {
    let (mut dot, mut exponent, mut last) = (false, false, ' ');
    for (index, c) in text.char_indices() {
        let fits = match c {
            '0'..='9' => true,
            '-' | '+' => index == 0 || matches!(last, 'e' | 'E'),
            '.' => !std::mem::replace(&mut dot, true) && !exponent,
            'e' | 'E' => index > 0 && !std::mem::replace(&mut exponent, true),
            _ => false,
        };
        if !fits {
            return index;
        }
        last = c;
    }
    text.len()
}

/// The lines of one element. Elements that draw nothing add none.
fn add(tag: &str, lines: &mut Vec<Line>) -> Option<()> {
    let name = tag.split(|c: char| !c.is_ascii_alphanumeric()).next()?;
    let get = |name| number(tag, name).unwrap_or(0.0);
    let round = |x: f32, y: f32, rx: f32, ry: f32| {
        format!(
            "M{} {y}a{rx} {ry} 0 1 0 {} 0a{rx} {ry} 0 1 0 {} 0z",
            x - rx,
            rx * 2.0,
            rx * -2.0
        )
    };
    let path = match name {
        "path" => attribute(tag, "d")?.to_owned(),
        "circle" => round(get("cx"), get("cy"), get("r"), get("r")),
        "ellipse" => round(get("cx"), get("cy"), get("rx"), get("ry")),
        "line" => format!("M{} {}L{} {}", get("x1"), get("y1"), get("x2"), get("y2")),
        "polyline" => format!("M{}", attribute(tag, "points")?),
        "polygon" => format!("M{}z", attribute(tag, "points")?),
        "rect" => {
            let (x, y, width, height) = (get("x"), get("y"), get("width"), get("height"));
            let radius = number(tag, "rx").or(number(tag, "ry")).unwrap_or(0.0);
            let r = radius.min(width * 0.5).min(height * 0.5).max(0.0);
            let (w, h) = (width - r * 2.0, height - r * 2.0);
            format!(
                "M{} {y}h{w}a{r} {r} 0 0 1 {r} {r}v{h}a{r} {r} 0 0 1 -{r} {r}\
                 h-{w}a{r} {r} 0 0 1 -{r} -{r}v-{h}a{r} {r} 0 0 1 {r} -{r}z",
                x + r
            )
        }
        _ => return Some(()),
    };
    let path = written_out(&path)?;
    let (mut start, mut at) = (Vector::ZERO, Vector::ZERO);
    let mut to = |from: &mut Vector, point: Vector| {
        lines.push([*from, point]);
        *from = point;
    };
    for command in path.as_str().commands() {
        match command {
            Command::MoveTo(point) => (start, at) = (point, point),
            Command::LineTo(point) => to(&mut at, point),
            Command::QuadTo(control, end) => {
                let from = at;
                for step in 1..=PIECES {
                    let t = step as f32 / PIECES as f32;
                    let (a, b) = (from + (control - from) * t, control + (end - control) * t);
                    to(&mut at, a + (b - a) * t);
                }
            }
            Command::CurveTo(first, second, end) => {
                let from = at;
                for step in 1..=PIECES {
                    let t = step as f32 / PIECES as f32;
                    let mix = |a: Vector, b: Vector| a + (b - a) * t;
                    let (a, b, c) = (mix(from, first), mix(first, second), mix(second, end));
                    to(&mut at, mix(mix(a, b), mix(b, c)));
                }
            }
            Command::Close => to(&mut at, start),
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(content: &str) -> Option<Image> {
        Image::line_icon(&format!(
            "<svg class=\"icon\" viewBox=\"0 0 24 24\" stroke-width=\"2\">{content}</svg>"
        ))
    }

    /// Whether the icon covers this point of its 24 by 24 field.
    fn covers(icon: &Image, x: f32, y: f32) -> bool {
        let [x, y] = [x, y].map(|at| (at * 2.0) as usize);
        icon.pixels()[(y * SIZE + x) * 4] >= 128
    }

    #[test]
    fn lines_have_their_width_and_round_ends() {
        let icon = icon("<path id=\"a\" d=\"M4 12h16\" />").unwrap();
        assert!(covers(&icon, 12.0, 12.0) && covers(&icon, 12.0, 11.2) && covers(&icon, 3.3, 12.0));
        assert!(!covers(&icon, 12.0, 10.4) && !covers(&icon, 2.4, 12.0));
        assert!(!covers(&icon, 3.3, 11.2));
    }

    #[test]
    fn shapes_are_outlines() {
        for shape in [
            "<circle cx=\"12\" cy=\"12\" r=\"8\" />",
            "<rect width=\"16\" height=\"16\" x=\"4\" y=\"4\" rx=\"2\" />",
            "<rect width='16' height='16' x='4' y='4'/>",
            "<polygon points=\"4 4 20 4 20 20 4 20\" />",
            "<ellipse cx=\"12\" cy=\"12\" rx=\"8\" ry=\"8\" />",
        ] {
            let icon = icon(shape).unwrap();
            for (x, y) in [(12.0, 4.2), (4.2, 12.0), (19.8, 12.0), (12.0, 19.8)] {
                assert!(covers(&icon, x, y), "{shape} {x} {y}");
            }
            assert!(
                !covers(&icon, 12.0, 12.0) && !covers(&icon, 1.0, 1.0),
                "{shape}"
            );
        }
        let line = icon(
            "<line x1=\"2\" x2=\"22\" y1=\"12\" y2=\"12\" /><polyline points=\"12 2 12 22\"/>",
        );
        let line = line.unwrap();
        assert!(
            covers(&line, 20.0, 12.0) && covers(&line, 12.0, 20.0) && !covers(&line, 18.0, 18.0)
        );
    }

    #[test]
    fn curves_go_where_they_should() {
        let icon = icon("<path d=\"M4 12C4 1.3 20 1.3 20 12Q12 28 4 12\" />").unwrap();
        assert!(covers(&icon, 12.0, 4.0) && covers(&icon, 12.0, 20.0));
        assert!(!covers(&icon, 12.0, 12.0));
    }

    #[test]
    fn letters_and_spaces_can_be_left_out() {
        // Two arcs of a circle, as Lucide writes them, and the same with every letter.
        let short = written_out("M3 12a9 9 0 0 1 9-9 9.75 9.75 0 016.74 2.74L21 8").unwrap();
        let long = "M 3 12a 9 9 0 0 1 9 -9a 9.75 9.75 0 0 1 6.74 2.74L 21 8";
        assert_eq!(short, long);
        assert_eq!(
            written_out("m1,2 3-.5.5e1.25z").unwrap(),
            "m 1 2l 3 -0.5l 5 0.25z"
        );
        for broken in ["M1", "1 2", "M1 2z3", "M1 x", "k1 2", "a9 9 0 2"] {
            assert_eq!(written_out(broken), None, "{broken}");
        }
        let icon = icon("<path d=\"M3 12a9 9 0 0 1 18 0 9 9 0 0 1-18 0\" />").unwrap();
        assert!(covers(&icon, 12.0, 3.2) && covers(&icon, 12.0, 20.8));
        assert!(!covers(&icon, 12.0, 12.0));
    }

    #[test]
    fn what_is_not_an_icon_is_none() {
        for content in ["", "<path />", "<path d=\"nonsense\" />", "<g></g>"] {
            assert!(icon(content).is_none(), "{content}");
        }
        for file in [
            "",
            "<svg><path d=\"M0 0h9\"/></svg>",
            "<svg viewBox=\"0 0 0 0\"><path d=\"M0 0h9\"/></svg>",
        ] {
            assert!(Image::line_icon(file).is_none(), "{file}");
        }
    }
}
