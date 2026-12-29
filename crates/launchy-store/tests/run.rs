use launchy_core::{
    Action, Audio, Change, Clock, Direction, Endpoint, Event, Failure, Flow, Outcome, Ports,
    Processes, Profile, Uuid,
};
use launchy_store::{Config, Error, Store};
use std::{collections::HashSet, time::Duration};

struct UnusedPort;

impl Audio for UnusedPort {
    fn endpoints(&mut self, _: Flow) -> Result<Vec<Endpoint>, Failure> {
        panic!("unexpected audio enumeration");
    }

    fn set(&mut self, _: Flow, _: &str, _: Option<u8>) -> Result<Change, Failure> {
        panic!("unexpected audio change");
    }
}

impl Processes for UnusedPort {
    fn running(&mut self) -> Result<Vec<String>, Failure> {
        panic!("unexpected process enumeration");
    }

    fn start(&mut self, _: &str, _: bool) -> Result<Change, Failure> {
        panic!("unexpected application start");
    }

    fn window_ready(&mut self) -> Result<bool, Failure> {
        panic!("unexpected window check");
    }

    fn close(&mut self, _: &str, _: Duration) -> Result<Change, Failure> {
        panic!("unexpected application close");
    }
}

#[derive(Default)]
struct ClockLog(Vec<Duration>);

impl Clock for ClockLog {
    fn now(&self) -> Duration {
        self.0.iter().sum()
    }

    fn sleep(&mut self, duration: Duration) {
        self.0.push(duration);
    }
}

#[test]
fn checks_inputs_before_events_ports_or_platform_error() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let mut profile = Profile::new("Validation").unwrap();
    let shutdown = profile
        .add(Direction::Shutdown, Action::Delay { ms: 10 })
        .unwrap();
    let id = profile.id;
    let config = store
        .save(&Config {
            profiles: vec![profile],
            ..Default::default()
        })
        .unwrap();
    let mut clock = ClockLog::default();
    let mut ports = Ports {
        audio: &mut UnusedPort,
        processes: &mut UnusedPort,
        clock: &mut clock,
    };
    let start = |profile, skip, expected, ports| {
        store.run(
            profile,
            Direction::Launch,
            &skip,
            expected,
            ports,
            &mut |_| panic!("unexpected run event"),
        )
    };
    assert!(matches!(
        start(Uuid::new_v4(), HashSet::new(), None, None),
        Err(Error::InvalidInput)
    ));
    assert!(matches!(
        start(id, HashSet::from([shutdown]), None, None),
        Err(Error::InvalidInput)
    ));
    assert!(matches!(
        start(id, HashSet::new(), Some(config.revision - 1), None),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        start(id, HashSet::new(), Some(config.revision), None),
        Err(Error::UnsupportedPlatform)
    ));
    assert!(matches!(
        start(id, HashSet::from([shutdown]), None, Some(&mut ports)),
        Err(Error::InvalidInput)
    ));
    assert!(clock.0.is_empty());
}

#[test]
fn saving_during_execution_updates_the_next_run_only() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let mut profile = Profile::new("Snapshot").unwrap();
    let id = profile.id;
    let direction = Direction::Launch;
    let first = profile.add(direction, Action::Delay { ms: 10 }).unwrap();
    let second = profile.add(direction, Action::Delay { ms: 20 }).unwrap();
    let mut draft = store
        .save(&Config {
            profiles: vec![profile],
            ..Default::default()
        })
        .unwrap();
    let revision = draft.revision;
    draft.profiles[0].remove(direction, second).unwrap();
    let mut clock = ClockLog::default();
    let mut ports = Ports {
        audio: &mut UnusedPort,
        processes: &mut UnusedPort,
        clock: &mut clock,
    };
    let mut saved = None;
    let skip = HashSet::from([first]);
    let report = store
        .run(
            id,
            direction,
            &skip,
            Some(revision),
            Some(&mut ports),
            &mut |event| {
                if matches!(event, Event::StepFinished { step, .. } if step == first) {
                    saved = Some(store.save(&draft).unwrap());
                    assert!(matches!(
                        store.run(id, direction, &skip, None, None, &mut |_| panic!()),
                        Err(Error::Busy)
                    ));
                }
            },
        )
        .unwrap();
    assert_eq!(
        report.steps,
        [(first, Outcome::Skipped), (second, Outcome::Done)]
    );
    let saved = saved.unwrap();
    assert_eq!(saved.revision, revision + 1);
    let report = store
        .run(
            id,
            direction,
            &skip,
            Some(saved.revision),
            Some(&mut ports),
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(report.steps, [(first, Outcome::Skipped)]);
    assert_eq!(clock.0, [Duration::from_millis(20)]);
}
