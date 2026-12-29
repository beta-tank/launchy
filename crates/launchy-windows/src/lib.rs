#![deny(unsafe_op_in_unsafe_fn)]
pub mod audio;
pub mod process;
#[cfg(windows)]
pub use process::WindowsProcesses;

#[cfg(windows)]
pub use audio::WindowsAudio;

#[cfg(windows)]
pub struct SystemClock(std::time::Instant);

#[cfg(windows)]
impl Default for SystemClock {
    fn default() -> Self {
        Self(std::time::Instant::now())
    }
}

#[cfg(windows)]
impl launchy_core::Clock for SystemClock {
    fn now(&self) -> std::time::Duration {
        self.0.elapsed()
    }

    fn sleep(&mut self, duration: std::time::Duration) {
        std::thread::sleep(duration);
    }
}
