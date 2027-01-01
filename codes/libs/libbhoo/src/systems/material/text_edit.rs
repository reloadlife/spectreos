//! Editable text: a bare one to build other fields from, and the Material field.
use crate::{
    text_edit::{EditField, TextEditCommand, TextEditor},
    text_layout::{MetricShaper, TextShaper},
    *,
};
use std::ops::Range;

/// The caret blinks for this long after the last change. Then it stays on, and the window rests.
const BLINK_FOR: f64 = 10.0;
const CARET_WIDTH: f32 = 2.0;
/// Presses this close together, in seconds and logical pixels, count as a double or triple click.
const CLICK_TIME: f64 = 0.4;
const CLICK_DISTANCE: f32 = 4.0;

#[derive(Clone, Copy, Debug)]
pub struct TextEditOptions<'a> {
    /// Wrap lines, and let Enter start one.
    pub multiline: bool,
    /// Show dots, and keep the text from being copied.
    pub secret: bool,
    /// Text can be selected and copied, and not changed.
    pub read_only: bool,
    /// Shown while there is no text.
    pub placeholder: &'a str,
    pub style: TextStyle,
    pub line_height: f32,
    /// The theme's text color by default.
    pub color: Option<Color>,
}

impl Default for TextEditOptions<'_> {
    fn default() -> Self {
        Self {
            multiline: false,
            secret: false,
            read_only: false,
            placeholder: "",
            style: TextStyle::default(),
            line_height: 24.0,
            color: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TextFieldStyle {
    /// Height of the field, without the space for the next one's label.
    pub height: f32,
    pub filled: bool,
    pub invalid: bool,
    pub required: bool,
}

impl Default for TextFieldStyle {
    fn default() -> Self {
        Self {
            height: 56.0,
            filled: false,
            invalid: false,
            required: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TextEditResponse {
    /// `changed` tells whether the text is different now.
    pub response: Response,
    /// Enter was pressed in a field with one line.
    pub submitted: bool,
}

impl Frame<'_> {
    /// Editable text in these bounds, without a border or label.
    pub fn text_edit_at(
        &mut self,
        id: u64,
        bounds: Rect,
        label: &str,
        editor: &mut TextEditor,
        options: &TextEditOptions<'_>,
    ) -> TextEditResponse {
        let response = self.keeping_keys(id, |f| f.interact(id, bounds, true));
        self.semantic(response, Role::TextField, label, false, None, None, None);
        self.edit_text(response, bounds, editor, options)
    }

    /// A Material text field that edits its own text.
    pub fn text_edit_field(
        &mut self,
        id: u64,
        label: &str,
        editor: &mut TextEditor,
        field: TextFieldStyle,
        options: &TextEditOptions<'_>,
    ) -> TextEditResponse {
        let has_value = !editor.is_empty() || editor.composing();
        let response = self.keeping_keys(id, |f| {
            f.text_field_required(
                id,
                label,
                field.height,
                has_value,
                field.invalid,
                field.filled,
                field.required,
            )
        });
        let b = response.bounds;
        let (top, bottom) = if options.multiline {
            (if field.filled { 24.0 } else { 16.0 }, 8.0)
        } else if field.filled {
            let top = b.height - 8.0 - options.line_height;
            (top.max(0.0), 8.0)
        } else {
            let space = ((b.height - options.line_height) * 0.5).max(0.0);
            (space, space)
        };
        let inner = Rect {
            x: b.x + 16.0,
            y: b.y + top,
            width: (b.width - 32.0).max(0.0),
            height: (b.height - top - bottom).max(0.0),
        };
        // Until the label has moved up, it is where the text goes.
        let placeholder = if response.focused {
            options.placeholder
        } else {
            ""
        };
        self.edit_text(
            response,
            inner,
            editor,
            &TextEditOptions {
                placeholder,
                ..*options
            },
        )
    }

    /// Keys such as Space and Enter press a focused button. A field needs them as text.
    fn keeping_keys(&mut self, id: u64, interact: impl FnOnce(&mut Self) -> Response) -> Response {
        let consumed = self.key_consumed;
        self.key_consumed |= self.ui.focused == Some(id);
        let response = interact(self);
        self.key_consumed = consumed;
        response
    }

    fn edit_text(
        &mut self,
        mut response: Response,
        view: Rect,
        editor: &mut TextEditor,
        options: &TextEditOptions<'_>,
    ) -> TextEditResponse {
        let mut result = TextEditResponse::default();
        if view.width <= CARET_WIDTH || view.height <= 0.0 {
            result.response = response;
            return result;
        }
        let mut own = self.shaper.take();
        let mut estimates;
        let shaper: &mut dyn TextShaper = match own.as_mut() {
            Some(shaper) => &mut **shaper,
            None => {
                estimates = MetricShaper(self.ui.text_metrics);
                &mut estimates
            }
        };
        let line_height = options.line_height.max(1.0);
        let room = view.width - CARET_WIDTH;
        let mut clipboard = None;
        let mut field = EditField {
            shaper,
            style: self.ui.text_metrics.resolve(options.style),
            wrap: options.multiline.then_some(room),
            multiline: options.multiline,
            secret: options.secret,
            read_only: options.read_only,
            page: (view.height / line_height) as usize,
            clipboard: &mut clipboard,
        };
        let now = self.ui.time;
        let (revision, before) = (editor.revision(), (editor.selection(), editor.caret()));

        if response.focused != editor.focused {
            editor.focused = response.focused;
            editor.active_at = now;
            editor.picked = None;
            editor.stop_composing();
            // Tab into a field, and typing replaces what it holds.
            if response.focused && self.ui.keyboard_focus && !options.multiline {
                editor.select_all();
            }
        }
        let outside = self.select_with_pointer(response, view, line_height, editor, &mut field);
        let text_revision = (editor.revision(), editor.composing());
        if response.focused && !self.key_consumed {
            let mut commands = std::mem::take(&mut self.ui.text_edits);
            let sent = !commands.is_empty();
            if !sent {
                commands.extend(self.input.key.and_then(TextEditCommand::from_key));
            }
            for command in commands {
                let was = editor.revision();
                let composing = matches!(command, TextEditCommand::Compose(..));
                let applied = editor.apply(command, &mut field);
                self.key_consumed |= applied.used;
                result.submitted |= applied.submitted;
                response.changed |= editor.revision() != was && !composing;
            }
        }
        let typed = text_revision != (editor.revision(), editor.composing());

        editor.lay_out(&mut field);
        let (caret_line, caret_x) = editor.caret_place(&mut field);
        let lines = editor.layout.line_count();
        let left = |editor: &TextEditor, line: usize| {
            let (rtl, free) = (editor.layout.rtl(line), room - editor.layout.width(line));
            match (rtl, options.multiline) {
                (true, true) => free,
                (true, false) => free.max(0.0),
                _ => 0.0,
            }
        };
        let caret = [
            left(editor, caret_line) + caret_x,
            caret_line as f32 * line_height,
        ];
        let content = if options.multiline {
            [0.0, lines as f32 * line_height]
        } else {
            [editor.layout.width(0) + CARET_WIDTH, line_height]
        };
        let moved = typed || before != (editor.selection(), editor.caret());
        if moved {
            editor.active_at = now;
            let old = editor.scroll;
            for (axis, size, room) in [(0, CARET_WIDTH, view.width), (1, line_height, view.height)]
            {
                let to = editor.scroll[axis];
                editor.scroll[axis] = to.min(caret[axis]).max(caret[axis] + size - room);
            }
            // Keep going while a drag is held past the edge.
            if outside && old != editor.scroll {
                self.ui.continuous = true;
            }
        } else if options.multiline && self.pointer_in(view) && self.enabled {
            let wanted = editor.scroll[1] + self.input.scroll[1];
            editor.scroll[1] = wanted;
        }
        for axis in 0..2 {
            let most = (content[axis] - [view.width, view.height][axis]).max(0.0);
            editor.scroll[axis] = editor.scroll[axis].clamp(0.0, most);
        }

        let color = options.color.unwrap_or(self.ui.theme.text);
        let color = color.opacity(if response.enabled { 1.0 } else { 0.38 });
        let origin = [view.x - editor.scroll[0], view.y - editor.scroll[1]];
        let clip = self.clip.intersect(view);
        self.commands.push(DrawCommand::PushClip(clip));
        if editor.is_empty() && !editor.composing() && !options.placeholder.is_empty() {
            self.styled_text(
                Rect {
                    height: line_height,
                    ..view
                },
                options.placeholder,
                self.ui
                    .theme
                    .on_surface_variant
                    .opacity(if response.enabled { 1.0 } else { 0.38 }),
                options.style,
            );
        }
        let first = (editor.scroll[1] / line_height) as usize;
        let last = ((editor.scroll[1] + view.height) / line_height).ceil() as usize;
        let selection = editor.selection();
        let selection = editor.to_shown(selection.start, options.secret)
            ..editor.to_shown(selection.end, options.secret);
        let show_selection = response.focused && !selection.is_empty() && !editor.composing();
        let composed = editor
            .composing()
            .then(|| editor.composed(options.secret).0);
        for line in first..last.min(lines) {
            // Measures a line that comes into view for the first time.
            editor.layout.x(line, 0, field.shaper);
            let row = Rect {
                x: origin[0] + left(editor, line),
                y: origin[1] + line as f32 * line_height,
                width: editor.layout.width(line) + 1.0,
                height: line_height,
            };
            let mut paint = |bytes: Range<usize>, y: f32, height: f32, color: Color| {
                for span in editor.layout.spans(line, bytes, field.shaper) {
                    self.commands.push(DrawCommand::RoundedRect {
                        bounds: Rect {
                            x: row.x + span.start,
                            y: row.y + y,
                            width: span.end - span.start,
                            height,
                        },
                        radius: 0.0,
                        color,
                    });
                }
            };
            let highlight = self.ui.theme.primary.opacity(0.3);
            if show_selection {
                paint(selection.clone(), 0.0, line_height, highlight);
            }
            if let Some(composed) = composed.clone() {
                paint(composed, line_height - 3.0, 1.0, color);
            }
            let (bytes, breaks) = editor.layout.bytes(line);
            if show_selection && breaks && selection.contains(&bytes.end) {
                // The line break is selected too.
                let x = if editor.layout.rtl(line) {
                    row.x - 4.0
                } else {
                    row.x + row.width - 1.0
                };
                self.rect(
                    Rect {
                        x,
                        width: 4.0,
                        ..row
                    },
                    0.0,
                    highlight,
                );
            }
            let text = editor.layout.text(line);
            if !text.is_empty() {
                self.commands.push(DrawCommand::Text {
                    bounds: row,
                    text: text.clone(),
                    color,
                    style: TextStyle {
                        align: 0,
                        padding: 0.0,
                        ..field.style
                    },
                });
            }
        }
        if response.focused {
            let size = (options.style.size * 1.25).min(line_height);
            let bounds = Rect {
                x: origin[0] + caret[0],
                y: origin[1] + caret[1] + (line_height - size) * 0.5,
                width: CARET_WIDTH,
                height: size,
            };
            if !options.read_only {
                self.ui.editing = Some(Editing {
                    caret: bounds,
                    secret: options.secret,
                });
                if self.caret_shows(now - editor.active_at, now) {
                    self.rect(bounds, 1.0, self.ui.theme.primary);
                }
            }
        }
        self.commands.push(DrawCommand::PopClip);
        if response.hovered && self.pointer_in(view) {
            self.ui.pointer_shape = PointerShape::Text;
        }
        if clipboard.is_some() {
            self.ui.copied = clipboard;
        }
        debug_assert!(editor.revision() >= revision);
        self.shaper = own;
        result.response = response;
        result
    }

    /// Whether a blinking caret is on, and when to look again.
    fn caret_shows(&mut self, age: f64, now: f64) -> bool {
        if self.reduced_motion() || age >= BLINK_FOR {
            return true;
        }
        let phase = (age * 2.0).floor();
        self.wake_at(now - age + (phase + 1.0) * 0.5);
        (phase as u64).is_multiple_of(2)
    }

    /// Place the caret, or select by dragging, by words or by lines. Returns whether a drag is
    /// past the edge.
    fn select_with_pointer(
        &mut self,
        response: Response,
        view: Rect,
        line_height: f32,
        editor: &mut TextEditor,
        field: &mut EditField<'_>,
    ) -> bool {
        let Some(pointer) = self.input.pointer.filter(|_| response.enabled) else {
            return false;
        };
        let touch = self.input.pointer_kind == PointerKind::Touch;
        let pressed = response.pressed && self.input.pressed && !touch;
        let tapped = touch && response.clicked && self.input.released;
        let dragged = response.pressed && !self.input.pressed && editor.picked.is_some();
        if !pressed && !tapped && !dragged {
            if !response.pressed {
                editor.picked = None;
            }
            return false;
        }
        editor.lay_out(field);
        let y = pointer[1] - view.y + editor.scroll[1];
        let lines = editor.layout.line_count();
        let line = ((y / line_height).max(0.0) as usize).min(lines - 1);
        // Measures the line, so that its width is exact.
        editor.layout.x(line, 0, field.shaper);
        let free = view.width - CARET_WIDTH - editor.layout.width(line);
        let left = match (editor.layout.rtl(line), field.multiline) {
            (true, true) => free,
            (true, false) => free.max(0.0),
            _ => 0.0,
        };
        let x = pointer[0] - view.x + editor.scroll[0] - left;
        let shown = editor.layout.hit(line, x, field.shaper);
        let at = editor.at_shown(shown, field.secret);
        if pressed || tapped {
            editor.stop_composing();
            let near = (0..2)
                .all(|axis| (pointer[axis] - editor.click_position[axis]).abs() <= CLICK_DISTANCE);
            let again = near && self.ui.time - editor.clicked_at <= CLICK_TIME;
            editor.clicks = if again { editor.clicks % 3 + 1 } else { 1 };
            editor.clicked_at = self.ui.time;
            editor.click_position = pointer;
            editor.active_at = self.ui.time;
        }
        let unit = |editor: &TextEditor| match (editor.clicks, field.secret) {
            (2.., true) => 0..editor.text().len(),
            (2, _) => editor.word_at(at),
            (3.., _) => editor.paragraph_at(at),
            _ => at..at,
        };
        if pressed && self.ui.shift && editor.clicks == 1 {
            let anchor = if editor.caret() == editor.selection().start {
                editor.selection().end
            } else {
                editor.selection().start
            };
            editor.picked = Some(anchor..anchor);
            editor.select(anchor, at);
        } else if pressed || tapped {
            let unit = unit(editor);
            editor.select(unit.start, unit.end);
            editor.picked = pressed.then_some(unit);
        } else if let Some(picked) = editor.picked.clone() {
            let unit = unit(editor);
            if unit.start < picked.start {
                editor.select(picked.end, unit.start);
            } else {
                editor.select(picked.start, unit.end.max(picked.end));
            }
        }
        dragged && !view.contains(pointer)
    }
}

#[cfg(test)]
#[path = "text_edit.spec.rs"]
mod tests;
