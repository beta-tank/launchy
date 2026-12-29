use super::lifecycle::*;
use launchy_core::{
    Action, Audio, Change, Clock, Code, Direction, Endpoint, Failure, Flow, OnError, Outcome,
    Ports, Processes, Profile, run,
};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const APP: &str = r"C:\Программы\My App\sample.exe";
const OTHER: &str = r"C:\Other\sample.exe";

#[derive(Clone, Copy)]
enum Behavior {
    Exit,
    Refuse,
    Denied,
}

#[derive(Default)]
struct Fake {
    images: Vec<Image<u32>>,
    owners: HashMap<u32, u32>,
    live: HashMap<u32, Behavior>,
    posted: Vec<u32>,
    spawned: Vec<String>,
    now: Duration,
    enumeration_time: Duration,
    second_window: bool,
    replaced: bool,
}

fn current_scope() -> Scope {
    Scope {
        sid: vec![1],
        session: 1,
    }
}

impl Fake {
    fn add(&mut self, pid: u32, path: &str, scope: Option<Scope>, behavior: Behavior) {
        self.images.push(Image {
            pid,
            path: AppPath::parse(path).unwrap(),
            scope,
            process: pid,
        });
        self.live.insert(pid, behavior);
        self.owners.insert(pid, pid);
    }
}

impl System for Fake {
    type Process = u32;
    type Window = u32;

    fn scope(&mut self) -> Result<Scope, Failure> {
        Ok(current_scope())
    }

    fn images(&mut self) -> Result<Vec<Image<u32>>, Failure> {
        Ok(self.images.clone())
    }

    fn spawn(&mut self, path: &AppPath) -> Result<Candidate<u32>, Failure> {
        self.spawned.push(path.0.clone());
        self.live.insert(100, Behavior::Exit);
        Ok(Candidate {
            pid: 100,
            process: 100,
        })
    }

    fn same_path(&self, left: &AppPath, right: &AppPath) -> bool {
        left == right
    }

    fn alive(&mut self, process: &u32) -> Result<bool, Failure> {
        Ok(self.live.contains_key(process))
    }

    fn windows(&mut self) -> Result<Vec<Window<u32>>, Failure> {
        self.now += self.enumeration_time;
        // The snapshot may contain an HWND that disappears or changes owner before use.
        Ok(self
            .images
            .iter()
            .map(|image| Window {
                pid: image.pid,
                handle: image.pid,
            })
            .chain(self.second_window.then_some(Window { pid: 1, handle: 99 }))
            .collect())
    }

    fn window_owner(&mut self, window: u32) -> Option<u32> {
        let current = self.owners.get(&window).copied();
        if self.replaced {
            self.owners.insert(window, 42);
        }
        current
    }

    fn post_close(&mut self, window: u32, expected_pid: u32) -> Result<bool, Failure> {
        let pid = self.owners[&window];
        if pid != expected_pid {
            return Ok(false);
        }
        self.posted.push(pid);
        if window == 99 || pid == 42 {
            return Err(Failure::new(Code::AccessDenied, "Close was denied."));
        }
        match self.live[&pid] {
            Behavior::Exit => {
                self.live.remove(&pid);
                Ok(true)
            }
            Behavior::Refuse => Ok(true),
            Behavior::Denied => Err(Failure::new(Code::AccessDenied, "Close was denied.")),
        }
    }

    fn now(&self) -> Duration {
        self.now
    }

    fn sleep(&mut self, duration: Duration) {
        assert!(!duration.is_zero());
        assert!(duration <= Duration::from_millis(50));
        self.now += duration;
        if self.second_window && self.now >= Duration::from_millis(80) {
            self.live.remove(&1);
        }
    }
}

#[test]
fn expired_enumeration_never_posts_close() {
    let mut os = Fake::default();
    os.add(1, APP, Some(current_scope()), Behavior::Exit);
    os.enumeration_time = Duration::from_secs(2);
    let mut apps = Adapter::new(os);
    assert_eq!(
        apps.close(APP, Duration::from_secs(1)).unwrap_err().code,
        Code::Timeout
    );
    assert!(apps.system.posted.is_empty());
}

#[test]
fn partial_delivery_waits_for_the_process() {
    let mut os = Fake::default();
    os.add(1, APP, Some(current_scope()), Behavior::Refuse);
    os.second_window = true;
    os.owners.insert(99, 1);
    let mut apps = Adapter::new(os);
    assert_eq!(
        apps.close(APP, Duration::from_secs(1)).unwrap_err().code,
        Code::AccessDenied
    );
    assert_eq!(apps.system.posted, [1, 1]);
    assert_eq!(apps.system.now, Duration::from_millis(100));
}

#[test]
fn recheck_at_delivery_avoids_a_reassigned_handle() {
    let mut os = Fake::default();
    os.add(1, APP, Some(current_scope()), Behavior::Exit);
    os.replaced = true;
    let mut apps = Adapter::new(os);
    assert!(apps.close(APP, Duration::from_secs(1)).is_err());
    assert!(apps.system.posted.is_empty());
}

#[test]
fn close_only_targets_the_same_path_sid_and_session() {
    let mut os = Fake::default();
    os.add(1, APP, Some(current_scope()), Behavior::Exit);
    os.add(2, OTHER, Some(current_scope()), Behavior::Exit);
    os.add(
        3,
        APP,
        Some(Scope {
            session: 2,
            ..current_scope()
        }),
        Behavior::Exit,
    );
    os.add(
        4,
        APP,
        Some(Scope {
            sid: vec![2],
            ..current_scope()
        }),
        Behavior::Exit,
    );
    os.add(5, APP, None, Behavior::Exit);
    let mut processes = Adapter::new(os);
    assert_eq!(processes.running().unwrap(), [OTHER, APP]);
    assert_eq!(
        processes.close(APP, Duration::from_secs(1)).unwrap(),
        Change::Done
    );
    assert_eq!(processes.system.posted, [1]);
    assert_eq!(
        processes.close(APP, Duration::from_secs(1)).unwrap(),
        Change::AlreadySatisfied
    );
}

#[test]
fn rechecks_liveness_and_window_owner_before_posting() {
    let mut os = Fake::default();
    for pid in 1..=4 {
        os.add(pid, APP, Some(current_scope()), Behavior::Exit);
    }
    os.live.remove(&1);
    os.owners.insert(2, 90);
    os.owners.remove(&3);
    let mut processes = Adapter::new(os);
    assert_eq!(
        processes
            .close(APP, Duration::from_millis(60))
            .unwrap_err()
            .code,
        Code::ProcessError
    );
    assert_eq!(processes.system.posted, [4]);
    assert_eq!(processes.system.now, Duration::from_millis(60));
}

#[test]
fn known_access_denial_does_not_prevent_closing_other_instances() {
    let mut os = Fake::default();
    os.add(1, APP, Some(current_scope()), Behavior::Denied);
    os.add(2, APP, Some(current_scope()), Behavior::Exit);
    let mut processes = Adapter::new(os);
    assert_eq!(
        processes
            .close(APP, Duration::from_secs(1))
            .unwrap_err()
            .code,
        Code::AccessDenied
    );
    assert_eq!(processes.system.posted, [1, 2]);
    assert!(processes.system.live.contains_key(&1));
    assert!(!processes.system.live.contains_key(&2));
}

#[test]
fn skip_waits_for_any_match_and_start_another_tracks_only_the_new_process() {
    let mut os = Fake::default();
    os.add(1, APP, Some(current_scope()), Behavior::Exit);
    os.add(2, APP, Some(current_scope()), Behavior::Exit);
    os.owners.remove(&1);
    let mut processes = Adapter::new(os);
    assert_eq!(
        processes.start(APP, false).unwrap(),
        Change::AlreadySatisfied
    );
    assert!(processes.window_ready().unwrap());
    assert!(processes.system.spawned.is_empty());
    assert_eq!(processes.start(APP, true).unwrap(), Change::Done);
    assert!(!processes.window_ready().unwrap());
    processes.system.live.remove(&100);
    assert_eq!(
        processes.window_ready().unwrap_err().code,
        Code::ProcessExited
    );
}

#[test]
fn path_normalization_preserves_name_and_rejects_unsupported_inputs() {
    assert_eq!(
        AppPath::parse(r"\\?\c:\Программы\My App\sample.exe")
            .unwrap()
            .0,
        APP
    );
    assert_eq!(
        AppPath::parse("c:/Программы/My App/sample.exe").unwrap().0,
        APP
    );
    for path in [
        "sample.exe",
        r"\\host\share\sample.exe",
        r"C:\x.cmd",
        r"C:\launchy-desktop.EXE",
    ] {
        assert!(AppPath::parse(path).is_err(), "{path}");
    }
}

struct UnusedAudio;

impl Audio for UnusedAudio {
    fn endpoints(&mut self, _: Flow) -> Result<Vec<Endpoint>, Failure> {
        unreachable!()
    }

    fn set(&mut self, _: Flow, _: &str, _: Option<u8>) -> Result<Change, Failure> {
        unreachable!()
    }
}

struct UnusedClock;

impl Clock for UnusedClock {
    fn now(&self) -> Duration {
        unreachable!()
    }

    fn sleep(&mut self, _: Duration) {
        unreachable!()
    }
}

#[test]
fn refusal_times_out_after_closing_other_instances_and_stop_applies_to_the_next_step() {
    let mut os = Fake::default();
    os.add(1, APP, Some(current_scope()), Behavior::Refuse);
    os.add(2, APP, Some(current_scope()), Behavior::Exit);
    os.add(3, OTHER, Some(current_scope()), Behavior::Exit);
    let mut processes = Adapter::new(os);
    let mut profile = Profile::new("P1").unwrap();
    profile.on_error = OnError::Stop;
    for path in [APP, OTHER] {
        profile
            .add(Direction::Shutdown, Action::CloseApp { path: path.into() })
            .unwrap();
    }
    let report = run(
        &profile,
        Direction::Shutdown,
        &HashSet::new(),
        &mut Ports {
            audio: &mut UnusedAudio,
            processes: &mut processes,
            clock: &mut UnusedClock,
        },
        &mut |_| {},
    )
    .unwrap();
    assert!(matches!(&report.steps[0].1, Outcome::Failed(error) if error.code == Code::Timeout));
    assert_eq!(report.steps[1].1, Outcome::NotRun);
    assert_eq!(processes.system.posted, [1, 2]);
    assert_eq!(processes.system.now, Duration::from_secs(10));
    assert!(processes.system.live.contains_key(&1));
    assert!(!processes.system.live.contains_key(&2));
    assert!(processes.system.live.contains_key(&3));
}
