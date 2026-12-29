use launchy_core::*;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Default, Clone)]
pub struct System {
    pub log: Arc<Mutex<Vec<String>>>,
    pub missing_mic: bool,
    pub chat_open: bool,
    time: Duration,
}

impl System {
    fn record(&self, line: String) {
        self.log.lock().unwrap().push(line);
    }
    pub fn drain(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

impl Clock for System {
    fn now(&self) -> Duration {
        self.time
    }
    fn sleep(&mut self, d: Duration) {
        self.time += d;
        self.record(format!("wait {}", d.as_millis()));
    }
}

impl Processes for System {
    fn running(&mut self) -> Result<Vec<String>, Failure> {
        Ok(vec![
            r"C:\Apps\OBS Studio.exe".into(),
            r"C:\Apps\Chat.exe".into(),
        ])
    }
    fn start(&mut self, path: &str, another: bool) -> Result<Change, Failure> {
        self.record(format!("open {path} {another}"));
        Ok(Change::Done)
    }
    fn window_ready(&mut self) -> Result<bool, Failure> {
        self.record("window".into());
        Ok(true)
    }
    fn close(&mut self, path: &str, timeout: Duration) -> Result<Change, Failure> {
        assert_eq!(timeout, Duration::from_secs(10));
        self.record(format!("close {path}"));
        if self.chat_open && path == r"C:\Apps\Chat.exe" {
            self.chat_open = false;
            Ok(Change::Done)
        } else {
            Ok(Change::AlreadySatisfied)
        }
    }
}

impl Audio for System {
    fn endpoints(&mut self, flow: Flow) -> Result<Vec<Endpoint>, Failure> {
        let choices = match flow {
            Flow::Playback => [("hp", "Headphones"), ("sp", "Speakers")],
            Flow::Recording => [("usb", "USB Mic"), ("desk", "Desk Mic")],
        };
        Ok(choices
            .into_iter()
            .filter(|(id, _)| !self.missing_mic || *id != "usb")
            .map(|(id, label)| Endpoint {
                id: id.into(),
                label: label.into(),
            })
            .collect())
    }
    fn set(&mut self, flow: Flow, id: &str, _: Option<u8>) -> Result<Change, Failure> {
        self.record(format!("{flow:?} {id}"));
        if !self.endpoints(flow)?.iter().any(|e| e.id == id) {
            return Err(Failure::new(
                Code::DeviceUnavailable,
                "USB Mic is unavailable. Reconnect it or choose another input.",
            ));
        }
        Ok(Change::Done)
    }
}

pub fn live() -> Profile {
    let mut profile = Profile::new("Live stream").unwrap();
    let mut system = System::default();
    for (dir, index) in [(Direction::Launch, 0), (Direction::Shutdown, 1)] {
        let Endpoint {
            id: endpoint_id,
            label,
        } = system.endpoints(Flow::Playback).unwrap().remove(index);
        profile
            .add(
                dir,
                Action::SetPlayback {
                    endpoint_id,
                    label,
                    volume_percent: None,
                },
            )
            .unwrap();
        let Endpoint {
            id: endpoint_id,
            label,
        } = system.endpoints(Flow::Recording).unwrap().remove(index);
        profile
            .add(
                dir,
                Action::SetRecording {
                    endpoint_id,
                    label,
                    volume_percent: None,
                },
            )
            .unwrap();
        if dir == Direction::Launch {
            for (i, path) in system.running().unwrap().into_iter().enumerate() {
                if i == 1 {
                    profile.add(dir, Action::Delay { ms: 2000 }).unwrap();
                }
                profile
                    .add(
                        dir,
                        Action::StartApp {
                            path,
                            if_running: IfRunning::Skip,
                            wait: if i == 0 {
                                Wait::Window(30_000)
                            } else {
                                Wait::None
                            },
                        },
                    )
                    .unwrap();
            }
        }
    }
    profile
}
