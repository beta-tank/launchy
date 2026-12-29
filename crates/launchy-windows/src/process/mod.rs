//! Windows executable discovery, launch and graceful shutdown.
//!
//! Window readiness includes splash screens and only follows the chosen process IDs.
//! Use a fixed delay for applications whose launcher delegates to another process.

#[cfg(any(windows, test))]
mod lifecycle;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod win32;

#[cfg(windows)]
pub use win32::WindowsProcesses;
