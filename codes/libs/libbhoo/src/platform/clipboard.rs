//! The system clipboard. Wayland hands it out per window connection, and X11 and Windows per
//! program.
#[cfg(target_os = "linux")]
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::Window;

/// Nothing is opened before a text field is in use: on Linux it takes a thread, which rests
/// until the clipboard is used.
#[derive(Default)]
pub(super) struct Clipboard(Option<System>);

enum System {
    #[cfg(target_os = "linux")]
    Wayland(smithay_clipboard::Clipboard),
    #[cfg(feature = "desktop")]
    Desktop(Box<arboard::Clipboard>),
    /// There is none, or it could not be opened.
    Missing,
}

impl Clipboard {
    /// Get ready. Wayland takes text only from a program that saw the key press, so there this
    /// has to happen before the first one.
    pub fn open(&mut self, window: &Window) {
        if self.0.is_none() {
            self.0 = Some(System::open(window));
        }
    }

    /// Must be called before the window's connection closes.
    pub fn close(&mut self) {
        self.0 = None;
    }

    pub fn read(&mut self) -> Option<String> {
        match self.0.as_mut()? {
            #[cfg(target_os = "linux")]
            System::Wayland(clipboard) => clipboard.load().ok(),
            #[cfg(feature = "desktop")]
            System::Desktop(clipboard) => clipboard.get_text().ok(),
            System::Missing => None,
        }
    }

    pub fn write(&mut self, text: String) {
        match &mut self.0 {
            #[cfg(target_os = "linux")]
            Some(System::Wayland(clipboard)) => clipboard.store(text),
            #[cfg(feature = "desktop")]
            Some(System::Desktop(clipboard)) => {
                // Another program can hold it for a moment. The text stays selected to try again.
                let _ = clipboard.set_text(text);
            }
            Some(System::Missing) | None => {}
        }
    }
}

impl System {
    fn open(window: &Window) -> Self {
        #[cfg(target_os = "linux")]
        if let Ok(display) = window.display_handle()
            && let RawDisplayHandle::Wayland(display) = display.as_raw()
        {
            // SAFETY: winit's display is valid, and `close` runs before the event loop ends it.
            return Self::Wayland(unsafe {
                smithay_clipboard::Clipboard::new(display.display.as_ptr())
            });
        }
        let _ = window;
        #[cfg(feature = "desktop")]
        if let Ok(clipboard) = arboard::Clipboard::new() {
            return Self::Desktop(Box::new(clipboard));
        }
        Self::Missing
    }
}
