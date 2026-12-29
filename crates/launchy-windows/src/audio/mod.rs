//! Windows Core Audio adapter and platform-independent rules for changing defaults.

#[cfg(any(windows, test))]
mod switch;

#[cfg(windows)]
mod com;

#[cfg(windows)]
pub use com::WindowsAudio;
