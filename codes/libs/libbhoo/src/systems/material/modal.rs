//! A question over a window, in the app's own looks.
use crate::*;

/// What a dialog remembers between frames. The app keeps it.
#[derive(Debug, Default)]
pub struct ModalState {
    open: bool,
    was_open: bool,
    /// What had the keyboard before, and whether that could be seen.
    before: Option<u64>,
    by_keyboard: bool,
}

impl ModalState {
    pub fn is_open(&self) -> bool {
        self.open
    }
    /// The keyboard goes back to where it was.
    pub fn close(&mut self) {
        self.open = false;
    }
}

/// A dialog's size and colors.
#[derive(Clone, Copy, Debug)]
pub struct ModalLook {
    pub size: [f32; 2],
    pub radius: f32,
    pub background: Color,
    pub border: Color,
    /// Over everything else.
    pub scrim: Color,
}

impl Frame<'_> {
    /// Open a dialog in the next frame, and take the keyboard from what has it now.
    pub fn open_modal(&mut self, state: &mut ModalState) {
        if !state.open {
            state.open = true;
            (state.before, state.by_keyboard) = (self.ui.focused, self.ui.keyboard_focus);
            self.ui.focused = None;
            self.ui.continuous = true;
        }
    }

    /// A panel in the middle of the window while `state` is open, for a question that has to be
    /// answered first. Returns true when it was left with Escape or a click beside it, which
    /// closes it.
    ///
    /// Build what is under it before this, and within `with_enabled(!state.is_open(), …)`. Tab
    /// then stays in the dialog. Nothing in it has the keyboard until then, so that a key meant
    /// for what was there before answers nothing.
    pub fn modal(
        &mut self,
        state: &mut ModalState,
        label: &str,
        look: ModalLook,
        build: impl FnOnce(&mut Self),
    ) -> bool {
        if !state.open {
            if std::mem::take(&mut state.was_open) {
                self.ui.pending_focus = state.before.take();
                self.ui.pending_focus_keyboard = state.by_keyboard;
                self.ui.continuous = true;
            }
            return false;
        }
        let window = self.viewport();
        let [width, height] = [
            look.size[0].min(window.width),
            look.size[1].min(window.height),
        ];
        let bounds = Rect {
            x: (window.x + (window.width - width) * 0.5).round(),
            y: (window.y + (window.height - height) * 0.5).round(),
            width,
            height,
        };
        // The press that opened it isn't one beside it.
        let beside = state.was_open
            && self.input.pressed
            && self.input.pointer.is_some_and(|at| !bounds.contains(at));
        state.was_open = true;
        if beside || self.pressed_key(Key::Escape) {
            state.close();
            self.ui.active = None;
            self.ui.continuous = true;
            return true;
        }
        self.ui.overlay_active = true;
        self.paint_rect(window, 0.0, look.scrim);
        self.paint_rect(bounds, look.radius, look.background);
        self.paint_outline(bounds, look.radius, 1.0, look.border);
        let node = Response {
            bounds,
            enabled: true,
            ..Response::default()
        };
        self.semantic(node, Role::Dialog, label, false, None, None, None);
        self.within(bounds, build);
        false
    }
}

#[cfg(test)]
#[path = "modal.spec.rs"]
mod tests;
