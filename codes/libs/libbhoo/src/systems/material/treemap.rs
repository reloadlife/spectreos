//! A treemap: tiles that share an area by their values, such as the folders on a disk.
use crate::*;
use std::borrow::Cow;

/// Empty space between two tiles.
const GAP: f32 = 2.0;
const RADIUS: f32 = 8.0;
const PADDING: f32 = 8.0;
const NAME: TextStyle = TextStyle {
    align: 0,
    padding: 0.0,
    ..TextStyle::LABEL
};
const NAME_LINE: f32 = 20.0;
const DETAIL: TextStyle = TextStyle {
    size: 12.0,
    weight: 400,
    letter_spacing: 0.4,
    ..NAME
};
const DETAIL_LINE: f32 = 16.0;
/// Names narrower than this say nothing.
const MIN_TEXT: f32 = 24.0;

/// One tile. Its size says how much it is of the whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreemapTile<'a> {
    pub label: &'a str,
    /// A second line, such as the size in words. It is never cut: it shows when it fits.
    pub detail: &'a str,
    /// Tiles that aren't above zero take no space.
    pub value: f64,
    /// Color of the tile and of its text. Otherwise bigger tiles are stronger in the theme's
    /// primary color.
    pub colors: Option<(Color, Color)>,
    /// Height of the darker front below its face, which makes it look like a block. None at 0.
    pub front: f32,
    /// Whether it can be pointed at and chosen. Free space, for example, can't.
    pub enabled: bool,
}

impl Default for TreemapTile<'_> {
    fn default() -> Self {
        Self {
            label: "",
            detail: "",
            value: 0.0,
            colors: None,
            front: 0.0,
            enabled: true,
        }
    }
}

/// What happened in a treemap. The numbers are places in its tiles.
#[derive(Clone, Copy, Debug)]
pub struct TreemapResponse {
    pub response: Response,
    /// The tile under the mouse, or else the one the keyboard is on.
    pub pointed: Option<usize>,
    pub clicked: Option<usize>,
    /// Set, with `clicked`, on a double click and on Enter, for maps where a click only selects.
    pub opened: Option<usize>,
}

/// Share out `bounds` by `values`, in any order, as tiles that are as close to squares as they
/// can be. Values that aren't above zero get an empty one.
///
/// This is the squarified layout of Bruls, Huizing and van Wijk.
pub fn treemap_layout(values: &[f64], bounds: Rect) -> Vec<Rect> {
    /// Square pixels. Less than this is nothing, and would only upset the arithmetic.
    const NOTHING: f64 = 1e-6;
    let mut tiles = vec![Rect::default(); values.len()];
    let (mut x, mut y) = (f64::from(bounds.x), f64::from(bounds.y));
    let (mut width, mut height) = (f64::from(bounds.width), f64::from(bounds.height));
    let counts = |value: f64| value.is_finite() && value > 0.0;
    let most = values
        .iter()
        .copied()
        .filter(|&value| counts(value))
        .fold(0.0, f64::max);
    if !(most > 0.0 && width > 0.0 && height > 0.0) {
        return tiles;
    }
    // Next to the biggest, no value or sum can be too large to calculate with.
    let share = |index: usize| values[index] / most;
    let mut order: Vec<usize> = (0..values.len())
        .filter(|&index| counts(values[index]))
        .collect();
    order.sort_by(|&a, &b| values[b].total_cmp(&values[a]));
    let sum: f64 = order.iter().rev().map(|&index| share(index)).sum();
    let scale = width * height / sum;
    order.retain(|&index| share(index) * scale > NOTHING);
    let mut rest = &order[..];
    while let Some(&first) = rest.first() {
        // A row lies along the shorter side, and takes tiles while that makes them squarer.
        let side = width.min(height);
        let biggest = share(first) * scale;
        let (mut area, mut worst, mut count) = (0.0, f64::INFINITY, 0);
        for &index in rest {
            let smallest = share(index) * scale;
            let wider = area + smallest;
            let square = (wider / side).powi(2);
            let ratio = (biggest / square).max(square / smallest);
            if ratio > worst {
                break;
            }
            (area, worst, count) = (wider, ratio, count + 1);
        }
        let (row, others) = rest.split_at(count);
        let depth = if others.is_empty() {
            width.max(height)
        } else {
            (area / side).min(width.max(height))
        };
        let mut along = 0.0;
        for &index in row {
            let length = share(index) * scale / area * side;
            let tile = if width >= height {
                [x, y + along, depth, length]
            } else {
                [x + along, y, length, depth]
            };
            let [x, y, width, height] = tile.map(|edge| edge as f32);
            tiles[index] = Rect {
                x,
                y,
                width,
                height,
            };
            along += length;
        }
        if width >= height {
            x += depth;
            width -= depth;
        } else {
            y += depth;
            height -= depth;
        }
        if width <= 0.0 || height <= 0.0 {
            break;
        }
        rest = others;
    }
    tiles
}

/// What is painted of a tile, which leaves a gap to the next one.
fn painted(tile: Rect) -> Rect {
    let gap = (GAP * 0.5).min(tile.width / 4.0).min(tile.height / 4.0);
    tile.inset(gap)
}

/// The tile an arrow key leads to: the closest one in that direction.
fn neighbor(tiles: &[Rect], can: impl Fn(usize) -> bool, from: usize, key: Key) -> Option<usize> {
    let from_tile = tiles[from];
    let middle = |tile: Rect| [tile.x + tile.width * 0.5, tile.y + tile.height * 0.5];
    let [x, y] = middle(from_tile);
    // Rounding must not turn a tile that touches this one into one that overlaps it.
    const TOUCH: f32 = 0.01;
    let apart = |start: f32, end: f32, at: f32| (start - at).max(at - end).max(0.0);
    tiles
        .iter()
        .enumerate()
        .filter(|&(index, tile)| {
            index != from && tile.width > 0.0 && tile.height > 0.0 && can(index)
        })
        .filter_map(|(index, &tile)| {
            let (ahead, aside) = match key {
                Key::Right => (
                    tile.x - (from_tile.x + from_tile.width),
                    apart(tile.y, tile.y + tile.height, y),
                ),
                Key::Left => (
                    from_tile.x - (tile.x + tile.width),
                    apart(tile.y, tile.y + tile.height, y),
                ),
                Key::Down => (
                    tile.y - (from_tile.y + from_tile.height),
                    apart(tile.x, tile.x + tile.width, x),
                ),
                Key::Up => (
                    from_tile.y - (tile.y + tile.height),
                    apart(tile.x, tile.x + tile.width, x),
                ),
                _ => return None,
            };
            (ahead >= -TOUCH).then_some((index, ahead.max(0.0) + aside * 2.0))
        })
        .min_by(|a, b| {
            // Between two that are as close, the bigger one is what people look at.
            let area = |index: usize| tiles[index].width * tiles[index].height;
            a.1.total_cmp(&b.1).then(area(b.0).total_cmp(&area(a.0)))
        })
        .map(|(index, _)| index)
}

impl Frame<'_> {
    /// Tiles that fill `height` and share it by their values, in any order. `label` names the
    /// whole. The caller keeps which tile is `selected`, and decides what a click does.
    ///
    /// It takes one stop with Tab. The arrow keys then go from tile to tile, and Enter or Space
    /// clicks. Tiles that are too small to read have no text, so show `pointed` somewhere.
    pub fn treemap(
        &mut self,
        id: u64,
        label: &str,
        height: f32,
        tiles: &[TreemapTile<'_>],
        selected: Option<usize>,
    ) -> TreemapResponse {
        let bounds = self.allocate(height);
        let values: Vec<f64> = tiles.iter().map(|tile| tile.value).collect();
        let places = treemap_layout(&values, bounds);
        let can = |index: usize| {
            tiles.get(index).is_some_and(|tile| tile.enabled) && places[index].width > 0.0
        };
        let biggest = (0..tiles.len())
            .filter(|&index| can(index))
            .max_by(|&a, &b| values[a].total_cmp(&values[b]).then(b.cmp(&a)));
        let response = self.interact(id, bounds, biggest.is_some());
        let under = self
            .input
            .pointer
            .filter(|&at| bounds.intersect(self.clip).contains(at))
            .and_then(|at| places.iter().position(|place| place.contains(at)))
            .filter(|&index| can(index));
        let by_pointer = self.ui.capture == Capture::Pointer;
        let before = self.ui.part_focus.get(&id).copied();
        let mut place = before;
        if by_pointer && self.input.pressed && self.ui.active == Some(id) {
            // Free space has no place, and a click that begins there is none.
            place = Some(under.unwrap_or(usize::MAX));
        }
        let begun = place.filter(|&index| can(index));
        let mut current = begun.or(selected.filter(|&index| can(index))).or(biggest);
        let clicked = if !response.clicked {
            None
        } else if by_pointer && self.input.released {
            under.filter(|_| under == begun)
        } else {
            current
        };
        let twice = self.double_clicked(response, clicked.unwrap_or(usize::MAX));
        let opened = clicked.filter(|_| twice || self.pressed_key(Key::Enter));
        if let Some(key) = self.key_for(response) {
            let next = match key {
                Key::Home => biggest,
                Key::End => (0..tiles.len())
                    .filter(|&index| can(index))
                    .min_by(|&a, &b| values[a].total_cmp(&values[b])),
                key => current.and_then(|from| neighbor(&places, can, from, key)),
            };
            current = next.or(current);
            place = current;
        }
        if place != before
            && let Some(place) = place
            && (before.is_some() || self.ui.part_focus.len() < 4096)
        {
            self.ui.part_focus.insert(id, place);
        }
        let keyboard = response.focused && self.ui.keyboard_focus;
        let hovered = under.filter(|_| response.hovered);
        if hovered.is_some() {
            self.ui.pointer_shape = PointerShape::Hand;
        }
        let pointed = hovered.or(current.filter(|_| keyboard));
        let name = pointed.map_or(label, |index| tiles[index].label);
        self.semantic(response, Role::ListBox, name, false, None, None, None);

        let theme = self.ui.theme;
        let most = biggest.map_or(1.0, |index| values[index]);
        for (index, (tile, &place)) in tiles.iter().zip(&places).enumerate() {
            let shape = painted(place);
            let seen = shape.intersect(self.clip);
            if seen.width <= 0.0 || seen.height <= 0.0 {
                continue;
            }
            let (color, content) = tile.colors.unwrap_or_else(|| {
                if !tile.enabled {
                    return (theme.surface_low, theme.on_surface_variant);
                }
                // Areas differ far more than colors can, and the root brings them closer.
                let strength = (tile.value / most).clamp(0.0, 1.0).sqrt() as f32;
                (
                    theme.surface_highest.mix(theme.primary_container, strength),
                    theme.text.mix(theme.on_primary_container, strength),
                )
            });
            let radius = RADIUS
                .min(theme.radius)
                .min(shape.width.min(shape.height) / 4.0);
            let front = tile.front.clamp(0.0, shape.height / 4.0);
            if front > 0.0 {
                self.rect(shape, radius, color.mix(Color(0, 0, 0, color.3), 0.42));
            }
            let shape = Rect {
                height: shape.height - front,
                ..shape
            };
            self.rect(shape, radius, color);
            let on_it = keyboard && current == Some(index);
            if on_it || hovered == Some(index) {
                self.rect(
                    shape,
                    radius,
                    content.opacity(if on_it { 0.12 } else { 0.08 }),
                );
            }
            if current == Some(index) {
                let part = Response {
                    bounds: shape,
                    ..response
                };
                self.ink_part(part, 0, radius, content, false);
            }
            self.tile_text(shape, tile, content);
            if on_it || selected == Some(index) {
                let width = 3.0_f32.min(shape.width.min(shape.height) / 2.0);
                self.commands.push(DrawCommand::Outline {
                    bounds: shape,
                    radius,
                    width,
                    color: if on_it { theme.text } else { theme.primary },
                });
            }
        }
        TreemapResponse {
            response,
            pointed,
            clicked,
            opened,
        }
    }

    fn tile_text(&mut self, shape: Rect, tile: &TreemapTile<'_>, color: Color) {
        let width = shape.width - PADDING * 2.0;
        let mut left = shape.height - PADDING;
        let mut y = shape.y + PADDING / 2.0;
        for (text, style, line) in [
            (tile.label, NAME, NAME_LINE),
            (tile.detail, DETAIL, DETAIL_LINE),
        ] {
            if text.is_empty() {
                continue;
            }
            if width < MIN_TEXT || left < line {
                return;
            }
            let place = Rect {
                x: shape.x + PADDING,
                y,
                width,
                height: line,
            };
            let shown = self.shortened_text(text, width, style);
            // Half a number would be a wrong one.
            if style == DETAIL && shown != text {
                return;
            }
            self.styled_text(place, &shown, color, style);
            y += line;
            left -= line;
        }
    }

    /// The text, or as much of its start as fits in `width` before an ellipsis.
    pub fn shortened_text<'t>(&self, text: &'t str, width: f32, style: TextStyle) -> Cow<'t, str> {
        let metrics = &self.ui.text_metrics;
        // A name can be as long as the system allows, and this runs for every tile.
        let fits = text.len() <= 64 || text.len() <= width as usize;
        if fits && metrics.width(text, style) <= width {
            return Cow::Borrowed(text);
        }
        let mut left = width - metrics.width("…", style);
        let mut end = 0;
        for (start, part) in text.grapheme_indices(true) {
            left -= metrics.width(part, style) + style.letter_spacing;
            if left < 0.0 {
                break;
            }
            end = start + part.len();
        }
        if end == text.len() {
            return Cow::Borrowed(text);
        }
        Cow::Owned(format!("{}…", text[..end].trim_end()))
    }
}

#[cfg(test)]
#[path = "treemap.spec.rs"]
mod tests;
