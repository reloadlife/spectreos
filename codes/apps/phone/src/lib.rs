//! SpectreOS Phone & SIP VoIP Dialer (`spectre-phone`, `org.spectreos.Phone`).
//!
//! Native `libbhoo` Phone application supporting both Cellular SIM (ModemManager)
//! and SIP VoIP powered by `spectre-telephony`.

pub mod app;
pub mod model;
pub mod theme;
#[cfg(target_arch = "wasm32")]
mod wasm_demo;
#[cfg(not(target_arch = "wasm32"))]
pub mod worker;

pub use app::PhoneApp;
pub use model::{
    ActiveCallView, CallHistoryEntry, CallKind, ContactEntry, PhoneAction, PhoneTab,
    RecentsFilter, SipAccountEntry, WorkerEvent,
};
pub use theme::Palette;
