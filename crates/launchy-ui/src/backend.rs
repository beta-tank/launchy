use launchy_core::{
    Audio, Clock, Direction, Endpoint, Event, Flow, Ports, Processes, Report, Uuid,
};
use launchy_store::{Error, Store};
use std::{collections::HashSet, path::PathBuf};

/// Construct OS objects on the thread doing the work. No COM object crosses threads.
pub struct Devices {
    pub audio: Box<dyn Audio>,
    pub apps: Box<dyn Processes>,
    pub clock: Box<dyn Clock>,
}

pub trait Platform: Send + Sync {
    fn devices(&self) -> Option<Devices>;
    /// Outer None delegates to GPUI. Some(None) represents cancellation.
    fn browse_result(&self) -> Option<Option<PathBuf>> {
        None
    }
}

pub struct Native;
impl Platform for Native {
    #[cfg(windows)]
    fn devices(&self) -> Option<Devices> {
        use launchy_windows::{SystemClock, WindowsAudio, WindowsProcesses};
        Some(Devices {
            audio: Box::<WindowsAudio>::default(),
            apps: Box::<WindowsProcesses>::default(),
            clock: Box::<SystemClock>::default(),
        })
    }
    #[cfg(not(windows))]
    fn devices(&self) -> Option<Devices> {
        None
    }
}

pub(crate) struct Request {
    pub profile: Uuid,
    pub direction: Direction,
    pub skip: HashSet<Uuid>,
    pub revision: u64,
}

impl Request {
    pub fn execute(
        self,
        store: &Store,
        platform: &dyn Platform,
        events: &mut dyn FnMut(Event),
    ) -> Result<Report, Error> {
        let mut devices = platform.devices();
        let mut ports = devices.as_mut().map(|devices| Ports {
            processes: devices.apps.as_mut(),
            audio: devices.audio.as_mut(),
            clock: devices.clock.as_mut(),
        });
        store.run(
            self.profile,
            self.direction,
            &self.skip,
            Some(self.revision),
            ports.as_mut(),
            events,
        )
    }
}

/// For the app picker the endpoint ID is the complete path, not a process ID.
pub(crate) fn options(
    platform: &dyn Platform,
    flow: Option<Flow>,
) -> Result<Vec<Endpoint>, String> {
    let mut devices = platform
        .devices()
        .ok_or("Device and app discovery requires Windows.")?;
    if let Some(flow) = flow {
        return devices.audio.endpoints(flow).map_err(|error| error.message);
    }
    devices
        .apps
        .running()
        .map(|paths| {
            paths
                .into_iter()
                .map(|path| Endpoint {
                    label: path
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    id: path,
                })
                .collect()
        })
        .map_err(|error| error.message)
}
