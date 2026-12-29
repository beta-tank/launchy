use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Playback,
    Recording,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    DeviceUnavailable,
    AudioService,
    AudioPartial,
    Unsupported,
    AccessDenied,
    AppMissing,
    ProcessExited,
    ProcessError,
    Timeout,
}

/// Messages are displayed in both clients. Keep identifiers and absolute paths out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Failure {
    pub code: Code,
    pub message: String,
}

impl Failure {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Done,
    AlreadySatisfied,
}

pub trait Audio {
    fn endpoints(&mut self, flow: Flow) -> Result<Vec<Endpoint>, Failure>;
    /// Select the endpoint, optionally setting its master volume (0–100%).
    fn set(&mut self, flow: Flow, id: &str, volume_percent: Option<u8>) -> Result<Change, Failure>;
}

pub trait Processes {
    fn running(&mut self) -> Result<Vec<String>, Failure>;
    /// Retain only the candidates for this step, or just the new process when starting.
    fn start(&mut self, path: &str, another: bool) -> Result<Change, Failure>;
    fn window_ready(&mut self) -> Result<bool, Failure>;
    fn close(&mut self, path: &str, timeout: Duration) -> Result<Change, Failure>;
}

pub trait Clock {
    fn now(&self) -> Duration;
    fn sleep(&mut self, duration: Duration);
}

pub struct Ports<'a> {
    pub audio: &'a mut dyn Audio,
    pub processes: &'a mut dyn Processes,
    pub clock: &'a mut dyn Clock,
}
