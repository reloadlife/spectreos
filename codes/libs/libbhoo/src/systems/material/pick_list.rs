//! A desktop list: one stop for the keyboard, rows that the app paints itself, and a scrollbar.
use crate::*;

/// Room for the scrollbar, and the width of it.
const GUTTER: f32 = 12.0;
const BAR: f32 = 6.0;

/// What a list remembers between frames. The app keeps it.
#[derive(Default)]
pub struct PickListState {
    selected: Option<usize>,
    offset: f32,
    /// How far it could scroll in the last frame.
    max: f32,
    /// The row to bring into view in the next frame.
    reveal: Option<usize>,
    bar: ScrollbarDragState,
}

impl PickListState {
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    /// Select a row, and scroll to it when it can't be seen.
    pub fn select(&mut self, row: Option<usize>) {
        (self.selected, self.reveal) = (row, row);
    }
    /// Say where the selected row is now, after the rows changed. Nothing scrolls.
    pub fn move_selection(&mut self, row: Option<usize>) {
        self.selected = row;
    }
    pub fn scroll_to_top(&mut self) {
        (self.offset, self.reveal) = (0.0, None);
    }
}

/// How a list looks, and how many rows it has.
#[derive(Clone, Copy, Debug, Default)]
pub struct PickList<'a> {
    /// What the list is of, for those who can't see it.
    pub label: &'a str,
    pub height: f32,
    pub row_height: f32,
    pub count: usize,
    /// For rows of different heights, instead of `row_height`: how far down each one begins, and
    /// at last where the list ends. That is one more than there are rows.
    pub tops: &'a [f32],
    /// Rows that are only titles, in order. They can't be selected.
    pub headings: &'a [usize],
    /// Empty room on both sides of the rows, for a list that scrolls with the whole page.
    pub margin: f32,
    /// The app shows by itself which row is selected, and which is under the pointer.
    pub plain: bool,
}

impl PickList<'_> {
    fn top(&self, row: usize) -> f32 {
        match self.tops.get(row) {
            Some(top) => *top,
            None => row as f32 * self.row_height,
        }
    }
    /// The row at this height, counted from the first one's top.
    fn at(&self, y: f32) -> Option<usize> {
        let row = if self.tops.is_empty() {
            (y / self.row_height).floor() as isize
        } else {
            self.tops.partition_point(|top| *top <= y) as isize - 1
        };
        (y >= 0.0 && row >= 0 && (row as usize) < self.count).then_some(row as usize)
    }
    fn is_heading(&self, row: usize) -> bool {
        self.headings.binary_search(&row).is_ok()
    }
    /// The nearest row from here on, or back from here, that can be selected.
    fn from(&self, row: usize, forward: bool) -> Option<usize> {
        if forward {
            (row..self.count).find(|&row| !self.is_heading(row))
        } else {
            (0..=row).rev().find(|&row| !self.is_heading(row))
        }
    }
}

/// A row to paint. The list has already drawn what shows that it is selected or pointed at.
#[derive(Clone, Copy, Debug)]
pub struct PickRow {
    pub index: usize,
    pub bounds: Rect,
    pub selected: bool,
    pub hovered: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PickListResponse {
    pub response: Response,
    /// Another row was selected, with the mouse or the keyboard.
    pub changed: bool,
    /// The row that was clicked, also when it was the selected one already.
    pub clicked: Option<usize>,
    /// The row of a double click, or the selected one on Enter.
    pub opened: Option<usize>,
    /// The selected row, when Space was pressed: to tick it, where rows can be.
    pub toggled: Option<usize>,
}

impl Frame<'_> {
    /// Only the rows in view are painted, so it can have any number.
    ///
    /// A click selects, and a double click or Enter opens. It takes one stop with Tab; arrow keys,
    /// Page Up, Page Down, Home and End then move the selection, and Space is for ticking it.
    /// `row` paints. What it adds with [`Frame::control`] is clicked instead of the row, and needs
    /// `tab_stop: false`, since rows come and go: give the keys above the same to do.
    pub fn pick_list(
        &mut self,
        id: u64,
        list: PickList<'_>,
        state: &mut PickListState,
        mut row: impl FnMut(&mut Self, PickRow),
    ) -> PickListResponse {
        let bounds = self.allocate(list.height.max(0.0));
        let list = PickList {
            row_height: list.row_height.max(1.0),
            count: match list.tops.len() {
                0 => list.count,
                tops => list.count.min(tops - 1),
            },
            ..list
        };
        let count = list.count;
        let content = list.top(count);
        let max = (content - bounds.height).max(0.0);
        let area = Rect {
            width: (bounds.width - if max > 0.0 { GUTTER } else { 0.0 }).max(0.0),
            ..bounds
        };
        // The rows stay in the middle where the margin has room for the scrollbar.
        let right = list.margin.max(bounds.width - area.width);
        let rows = Rect {
            x: bounds.x + list.margin,
            width: (bounds.width - list.margin - right).max(0.0),
            ..bounds
        };
        let last = count.checked_sub(1);
        let before = state.selected;
        state.selected = state
            .selected
            .and_then(|at| Some(at.min(last?)))
            .filter(|&at| !list.is_heading(at));
        if max < state.max || !state.offset.is_finite() {
            // It got shorter, or taller. Otherwise only a finger can pull it past its end.
            state.offset = state.offset.max(0.0).min(max);
        }
        state.max = max;

        let drawn = state.offset;
        let at = move |point: [f32; 2]| {
            list.at(point[1] - area.y + drawn)
                .filter(|&row| !list.is_heading(row))
        };
        // A finger that scrolls doesn't click.
        self.scroll_viewport(id, area, &mut state.offset, max);
        let hover = (self.ui.hover, self.ui.hover_start);
        let response = self.interact(id, area, count > 0);
        if response.hovered {
            // The pointer may be resting on a control in a row, which has a tooltip then.
            (self.ui.hover, self.ui.hover_start) = hover;
        }
        let under = self
            .input
            .pointer
            .filter(|&point| rows.intersect(self.clip).contains(point))
            .and_then(at);
        let by_pointer = self.pointer_activation == Some(id);
        if self.input.pressed && self.ui.active == Some(id) {
            // A click belongs to the row it began on, or to none.
            self.ui.part_focus.insert(id, under.unwrap_or(usize::MAX));
        }
        let (mut clicked, mut opened, mut toggled) = (None, None, None);
        if response.clicked && by_pointer {
            clicked = under.filter(|&row| self.ui.part_focus.get(&id) == Some(&row));
            state.selected = clicked.or(state.selected);
            if self.double_clicked(response, clicked.unwrap_or(usize::MAX)) {
                opened = clicked;
            }
        } else if response.clicked && self.pressed_key(Key::Enter) {
            opened = state.selected;
        } else if response.clicked {
            toggled = state.selected;
        }
        // A page is what fits, less one row to keep one's place by.
        let page_down = |at: usize| {
            let end = list.top(at) + area.height - (list.top(at + 1) - list.top(at));
            list.at(end).unwrap_or(count - 1).max(at + 1)
        };
        let page_up = |at: usize| {
            let start = list.top(at + 1) - area.height;
            let first = list
                .at(start)
                .map_or(0, |row| if list.top(row) < start { row + 1 } else { row });
            first.min(at.saturating_sub(1))
        };
        let key = self.input.key.filter(|key| key.pressed).map(|key| key.key);
        let to = last.and_then(|last| {
            let from = state.selected;
            Some(match key? {
                Key::Down => from.map_or(0, |at| (at + 1).min(last)),
                Key::Up => from.map_or(last, |at| at.saturating_sub(1)),
                Key::PageDown => from.map_or(0, |at| page_down(at).min(last)),
                Key::PageUp => from.map_or(last, page_up),
                Key::Home => 0,
                Key::End => last,
                _ => return None,
            })
        });
        // Other keys stay for the app.
        if let Some(to) = to
            && self.key_for(response).is_some()
        {
            // Past a title, the way it was going, and back again at the end.
            let forward = state.selected.map_or(to == 0, |from| to > from);
            let to = list.from(to, forward).or_else(|| list.from(to, !forward));
            state.select(to);
        }
        if let Some(row) = state.reveal.take().filter(|&row| row < count) {
            // With its title, when that's right above it.
            let first = row
                .checked_sub(1)
                .filter(|&above| list.is_heading(above))
                .unwrap_or(row);
            let (top, end) = (list.top(first), list.top(row + 1));
            let to = state
                .offset
                .clamp((end - area.height).min(top), top)
                .clamp(0.0, max);
            if to != state.offset {
                self.cancel_scroll(id);
                state.offset = to;
            }
        }
        self.semantic(response, Role::ListBox, list.label, false, None, None, None);

        let theme = self.ui.theme;
        let hovered = under.filter(|_| response.hovered);
        let first = list.at(state.offset.max(0.0)).unwrap_or(count);
        let selected = state.selected;
        let place = |index: usize| Rect {
            y: area.y + list.top(index) - state.offset,
            height: list.top(index + 1) - list.top(index),
            ..rows
        };
        // A press belongs to the control under it, and to the list where there is none.
        let pressed = self.input.pressed && self.ui.active == Some(id);
        if pressed {
            self.ui.active = None;
        }
        self.within(area, |frame| {
            for index in first..count {
                let bounds = place(index);
                if bounds.y >= area.y + area.height {
                    break;
                }
                let part = PickRow {
                    index,
                    bounds,
                    selected: selected == Some(index),
                    hovered: hovered == Some(index),
                };
                if !list.plain && (part.selected || part.hovered) {
                    let strength = if part.selected { 0.16 } else { 0.08 };
                    frame.rect(bounds, theme.radius, theme.text.opacity(strength));
                }
                row(frame, part);
            }
        });
        if response.hovered && self.ui.hover.is_none() {
            (self.ui.hover, self.ui.hover_start) = (Some(id), self.ui.time);
        }
        if pressed {
            // The keys go on from here either way.
            self.ui.active = self.ui.active.or(Some(id));
            self.ui.focused = Some(id);
        }
        if response.focused && self.ui.keyboard_focus {
            // Around the row that the keys move, or the whole list until there is one.
            let ring = selected.map_or(area, place).intersect(area);
            if ring.height > 0.0 {
                self.commands.push(DrawCommand::Outline {
                    bounds: ring,
                    radius: theme.radius,
                    width: 2.0,
                    color: theme.primary,
                });
            }
        }
        if max > 0.0 {
            let track = Rect {
                x: bounds.x + bounds.width - (GUTTER + BAR) * 0.5,
                width: BAR,
                ..bounds
            };
            let bar = id.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x7069_636b_5f62_6172;
            let mut offset = state.offset;
            let moved = self.vertical_scrollbar_painted(
                bar,
                track,
                &mut offset,
                area.height,
                content,
                &mut state.bar,
            );
            if moved.changed {
                self.cancel_scroll(id);
                state.offset = offset;
                self.ui.continuous = true;
            }
        }
        PickListResponse {
            response,
            changed: state.selected != before,
            clicked,
            opened,
            toggled,
        }
    }
}

#[cfg(test)]
#[path = "pick_list.spec.rs"]
mod tests;
