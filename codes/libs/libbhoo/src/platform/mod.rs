//! Native platform windowing and GPU renderer backends.
#[cfg(feature = "gles")]
pub mod gles;
#[cfg(feature = "wayland")]
mod clipboard;
#[cfg(feature = "desktop")]
#[cfg_attr(windows, path = "color_scheme/windows.rs")]
#[cfg_attr(not(windows), path = "color_scheme/linux.rs")]
mod color_scheme;
#[cfg(feature = "wayland")]
mod context;
#[cfg(feature = "desktop")]
mod file_dialog;
#[cfg(feature = "wayland")]
mod keys;
#[cfg(feature = "wayland")]
mod pacing;
#[cfg(feature = "wayland")]
mod profile;
#[cfg(feature = "wayland")]
pub mod window;
