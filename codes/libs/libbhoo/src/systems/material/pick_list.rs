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
    pub fn scroll_to_top(&mut self) {
        (self.offset, self.reveal) = (0.0, None);
    }
}

/// How a list looks, and how many rows it has.
#[derive(Clone, Copy, Debug)]
pub struct PickList<'a> {
    /// What the list is of, for those who can't see it.
    pub label: &'a str,
    pub height: f32,
    pub row_height: f32,
    pub count: usize,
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
    /// The row of a double click, or the selected one on Enter.
    pub opened: Option<usize>,
}

impl Frame<'_> {
    /// Rows of one height, of which only those in view are painted, so it can have any number.
    ///
    /// A click selects, and a double click or Enter opens. It takes one stop with Tab; arrow keys,
    /// Page Up, Page Down, Home and End then move the selection. Rows aren't controls of their
    /// own, so `row` only paints.
    pub fn pick_list(
        &mut self,
        id: u64,
        list: PickList<'_>,
        state: &mut PickListState,
        mut row: impl FnMut(&mut Self, PickRow),
    ) -> PickListResponse {
        let bounds = self.allocate(list.height.max(0.0));
        let (count, row_height) = (list.count, list.row_height.max(1.0));
        let content = count as f32 * row_height;
        let max = (content - bounds.height).max(0.0);
        let area = Rect {
            width: (bounds.width - if max > 0.0 { GUTTER } else { 0.0 }).max(0.0),
            ..bounds
        };
        let last = count.checked_sub(1);
        let before = state.selected;
        state.selected = state.selected.and_then(|at| Some(at.min(last?)));
        if max < state.max || !state.offset.is_finite() {
            // It got shorter, or taller. Otherwise only a finger can pull it past its end.
            state.offset = state.offset.max(0.0).min(max);
        }
        state.max = max;

        let drawn = state.offset;
        let at = move |point: [f32; 2]| {
            let index = ((point[1] - area.y + drawn) / row_height).floor();
            (index >= 0.0 && index < count as f32).then_some(index as usize)
        };
        // A finger that scrolls doesn't click.
        self.scroll_viewport(id, area, &mut state.offset, max);
        let response = self.interact(id, area, count > 0);
        let under = self
            .input
            .pointer
            .filter(|&point| area.intersect(self.clip).contains(point))
            .and_then(at);
        let by_pointer = self.pointer_activation == Some(id);
        if self.input.pressed && self.ui.active == Some(id) {
            // A click belongs to the row it began on, or to none.
            self.ui.part_focus.insert(id, under.unwrap_or(usize::MAX));
        }
        let mut opened = None;
        if response.clicked && by_pointer {
            let clicked = under.filter(|&row| self.ui.part_focus.get(&id) == Some(&row));
            state.selected = clicked.or(state.selected);
            if self.double_clicked(response, clicked.unwrap_or(usize::MAX)) {
                opened = clicked;
            }
        } else if response.clicked && self.pressed_key(Key::Enter) {
            opened = state.selected;
        }
        let page = ((area.height / row_height).floor() as usize)
            .saturating_sub(1)
            .max(1);
        let key = self.input.key.filter(|key| key.pressed).map(|key| key.key);
        let to = last.and_then(|last| {
            let from = state.selected;
            Some(match key? {
                Key::Down => from.map_or(0, |at| (at + 1).min(last)),
                Key::Up => from.map_or(last, |at| at.saturating_sub(1)),
                Key::PageDown => from.map_or(0, |at| (at + page).min(last)),
                Key::PageUp => from.map_or(last, |at| at.saturating_sub(page)),
                Key::Home => 0,
                Key::End => last,
                _ => return None,
            })
        });
        // Other keys stay for the app.
        if let Some(to) = to
            && self.key_for(response).is_some()
        {
            state.select(Some(to));
        }
        if let Some(row) = state.reveal.take().filter(|&row| row < count) {
            let top = row as f32 * row_height;
            let to = state
                .offset
                .clamp((top + row_height - area.height).min(top), top)
                .clamp(0.0, max);
            if to != state.offset {
                self.cancel_scroll(id);
                state.offset = to;
            }
        }
        self.semantic(response, Role::ListBox, list.label, false, None, None, None);

        let theme = self.ui.theme;
        let hovered = under.filter(|_| response.hovered);
        let first = (state.offset.max(0.0) / row_height).floor() as usize;
        let end = ((state.offset + area.height).max(0.0) / row_height).ceil() as usize;
        let selected = state.selected;
        self.within(area, |frame| {
            for index in first..end.min(count) {
                let bounds = Rect {
                    y: area.y + index as f32 * row_height - state.offset,
                    height: row_height,
                    ..area
                };
                let part = PickRow {
                    index,
                    bounds,
                    selected: selected == Some(index),
                    hovered: hovered == Some(index),
                };
                if part.selected || part.hovered {
                    let strength = if part.selected { 0.16 } else { 0.08 };
                    frame.rect(bounds, theme.radius, theme.text.opacity(strength));
                }
                row(frame, part);
            }
        });
        if response.focused && self.ui.keyboard_focus {
            // Around the row that the keys move, or the whole list until there is one.
            let ring = selected.map_or(area, |index| Rect {
                y: area.y + index as f32 * row_height - state.offset,
                height: row_height,
                ..area
            });
            let ring = ring.intersect(area);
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
            opened,
        }
    }
}

#[cfg(test)]
#[path = "pick_list.spec.rs"]
mod tests;
