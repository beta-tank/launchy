use launchy_core::*;
use std::{collections::HashSet, time::Duration};

#[derive(Default)]
struct Time(std::rc::Rc<std::cell::Cell<Duration>>);
impl Clock for Time {
    fn now(&self) -> Duration {
        self.0.get()
    }
    fn sleep(&mut self, d: Duration) {
        self.0.set(self.now() + d);
    }
}

struct Apps(u32, Option<Time>);
impl Processes for Apps {
    fn start(&mut self, _: &str, another: bool) -> Result<Change, Failure> {
        assert!(!another);
        Ok(Change::AlreadySatisfied)
    }
    fn window_ready(&mut self) -> Result<bool, Failure> {
        self.0 += 1;
        if self.0 == 21
            && let Some(clock) = &mut self.1
        {
            clock.sleep(Duration::from_millis(1));
        }
        Ok(self.0 == 21)
    }
    fn running(&mut self) -> Result<Vec<String>, Failure> {
        unreachable!()
    }
    fn close(&mut self, _: &str, _: Duration) -> Result<Change, Failure> {
        unreachable!()
    }
}

struct NoAudio;
impl Audio for NoAudio {
    fn endpoints(&mut self, _: Flow) -> Result<Vec<Endpoint>, Failure> {
        unreachable!()
    }
    fn set(&mut self, _: Flow, _: &str, _: Option<u8>) -> Result<Change, Failure> {
        unreachable!()
    }
}

#[test]
fn skip_running_still_waits_and_deadline_is_inclusive() {
    let mut profile = Profile::new("Deadline").unwrap();
    let dir = Direction::Launch;
    profile
        .add(
            dir,
            Action::StartApp {
                path: r"C:\Tools\OBS.exe".into(),
                if_running: IfRunning::Skip,
                wait: Wait::Window(1000),
            },
        )
        .unwrap();
    let timeout = Outcome::Failed(Failure::new(
        Code::Timeout,
        "The window did not appear. Increase the timeout or use a delay.",
    ));
    for (initial, late, expected) in [
        (0, false, Outcome::AlreadySatisfied),
        (21, false, timeout.clone()),
        (0, true, timeout),
    ] {
        let mut time = Time::default();
        let mut apps = Apps(initial, late.then(|| Time(time.0.clone())));
        let mut audio = NoAudio;
        let report = run(
            &profile,
            dir,
            &HashSet::new(),
            &mut Ports {
                audio: &mut audio,
                processes: &mut apps,
                clock: &mut time,
            },
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(time.now(), Duration::from_millis(1000 + u64::from(late)));
        assert_eq!(report.steps[0].1, expected);
    }
}
