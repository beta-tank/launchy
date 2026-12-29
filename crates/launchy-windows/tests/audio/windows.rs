use std::{
    env,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    thread,
    time::{Duration, Instant},
};

use launchy_core::{
    Action, Clock, Direction, Event, OnError, Origin, Outcome, Ports, Processes, Profile,
    Step as ProfileStep, Uuid, run,
};
use windows::Win32::Media::Audio::{eCommunications, eConsole, eMultimedia};

use super::{
    Apartment, Audio, Change, Code, ComAudio, ComFailure, ERole, Endpoint, Failure, Flow, Policy,
    Step, WindowsAudio, check,
};

const FLOWS: [Flow; 2] = [Flow::Playback, Flow::Recording];
const ROLES: [ERole; 3] = [eConsole, eMultimedia, eCommunications];

#[test]
fn a2_enumerates_both_flows_and_activates_policy_without_writing() {
    let writes = Policy::test_write_calls();
    let _apartment = Apartment::enter().expect("A2: initialize COM");
    let enumerator = ComAudio::open();
    let policy = check(Step::ActivatePolicy, Policy::activate());
    let mut blocked = Vec::new();
    let mut failures = Vec::new();
    let mut inspect = |operation, result: Result<(), &ComFailure>| match result {
        Ok(()) => eprintln!("A2: {operation} succeeded"),
        Err(error) if error.service_unavailable() => {
            let failure = Failure::from(ComFailure::new(error.step, error.hr));
            assert_eq!(failure.code, Code::AudioService);
            blocked.push(format!("{operation}: {failure}"));
        }
        Err(error) => failures.push(format!("{operation}: {error:?}")),
    };
    match &enumerator {
        Ok(audio) => {
            for (flow, label) in FLOWS.into_iter().zip(["Playback", "Recording"]) {
                let list = audio.list(flow);
                if let Ok(endpoints) = &list {
                    eprintln!("A2: {label} active endpoints: {}", endpoints.len());
                }
                inspect(label, list.as_ref().map(|_| ()));
            }
        }
        Err(error) => inspect("MMDevice activation", Err(error)),
    }
    inspect("policy activation", policy.as_ref().map(|_| ()));
    assert_eq!(Policy::test_write_calls(), writes);
    assert!(failures.is_empty(), "A2 FAIL: {}", failures.join("; "));
    assert!(
        blocked.is_empty(),
        "A2 BLOCKED (audio service/RPC unavailable): {}",
        blocked.join("; ")
    );
}

type Snapshot = [[Option<String>; 3]; 2];

#[test]
#[ignore = "A3 changes audio defaults on an explicitly opted-in physical test PC"]
fn a3_hardware_switch_repeat_unplug_and_explicit_shutdown() {
    assert!(
        env::var_os("CI").is_none() && env::var_os("GITHUB_ACTIONS").is_none(),
        "A3 must not run in CI"
    );
    assert_eq!(
        env::var("LAUNCHY_TEST_AUDIO_HARDWARE").as_deref(),
        Ok("1"),
        "A3 SKIP: hardware (requires explicit opt-in)"
    );

    let monitor = ComAudio::open().expect("A3: open MMDevice");
    let policy = Policy::activate().expect("A3: activate policy");
    let initial = snapshot(&monitor).expect("A3: read all six initial defaults");
    let setup = |index: usize| {
        let endpoints = monitor.list(FLOWS[index]).expect("A3: enumerate endpoints");
        assert!(
            endpoints.len() >= 2,
            "A3 requires two active devices per flow"
        );
        let [console, multimedia, communications] = &initial[index];
        assert!(
            endpoints
                .iter()
                .any(|endpoint| multimedia.as_ref() == Some(&endpoint.id)),
            "A3: the initial Multimedia default must be active"
        );
        let primary = endpoints
            .iter()
            .find(|endpoint| console.as_ref() == Some(&endpoint.id))
            .expect("A3: the initial Console default must be active");
        assert!(
            endpoints
                .iter()
                .any(|endpoint| communications.as_ref() == Some(&endpoint.id)),
            "A3: the original Communications default must be active"
        );
        let alternate = endpoints
            .iter()
            .find(|endpoint| endpoint.id != primary.id)
            .expect("A3: an alternate endpoint is required");
        (primary.clone(), alternate.clone())
    };
    let (original_playback, alternate_playback) = setup(0);
    let (original_recording, alternate_recording) = setup(1);

    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut audio = WindowsAudio;
        for (index, endpoint) in [&alternate_playback, &alternate_recording]
            .into_iter()
            .enumerate()
        {
            assert_eq!(apply(&monitor, &mut audio, index, endpoint), Change::Done);
        }
        for (index, endpoint) in [&alternate_playback, &alternate_recording]
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                apply(&monitor, &mut audio, index, endpoint),
                Change::AlreadySatisfied
            );
        }

        let before_unplug = snapshot(&monitor).unwrap();
        eprintln!(
            "A3: unplug or disable only the playback endpoint {:?} within 60 seconds.",
            alternate_playback.label
        );
        wait_for(
            "playback endpoint to disappear",
            Duration::from_secs(60),
            || !is_active(&monitor, 0, &alternate_playback),
        );
        let unavailable = snapshot(&monitor).unwrap();
        assert_eq!(
            unavailable[1], before_unplug[1],
            "A recording default changed when the output was removed"
        );
        let writes = Policy::test_write_calls();
        assert_eq!(
            audio
                .set(Flow::Playback, &alternate_playback.id, None)
                .unwrap_err()
                .code,
            Code::DeviceUnavailable
        );
        assert_eq!(Policy::test_write_calls(), writes);
        assert_same_defaults(
            &unavailable,
            &snapshot(&monitor).unwrap(),
            "attempt using unplugged device",
        );

        eprintln!("A3: reconnect or enable the same endpoint within 60 seconds.");
        wait_for(
            "playback endpoint to return",
            Duration::from_secs(60),
            || is_active(&monitor, 0, &alternate_playback),
        );
        // Windows may choose a fallback on removal. Reestablish the alternate before Shutdown.
        apply(&monitor, &mut audio, 0, &alternate_playback);
        apply(&monitor, &mut audio, 1, &alternate_recording);
        shutdown(&monitor, &original_playback, &original_recording);
    }));

    eprintln!("A3: restoring the original defaults; ensure all original devices are connected.");
    let restored = restore(&monitor, &policy, &initial);
    if let Err(error) = restored {
        panic!(
            "A3: could not restore all original defaults: {error}; scenario failed: {}",
            result.is_err()
        );
    }
    if let Err(panic) = result {
        resume_unwind(panic);
    }
}

fn snapshot(monitor: &ComAudio) -> Result<Snapshot, ComFailure> {
    let mut result: Snapshot = Default::default();
    for (flow, defaults) in FLOWS.into_iter().zip(&mut result) {
        for (role, id) in ROLES.into_iter().zip(defaults) {
            *id = monitor.read_default(flow, role)?;
        }
    }
    Ok(result)
}

fn assert_same_defaults(expected: &Snapshot, actual: &Snapshot, step: &str) {
    for (index, flow) in FLOWS.into_iter().enumerate() {
        for (role_index, name) in ["Console", "Multimedia", "Communications"]
            .into_iter()
            .enumerate()
        {
            assert!(
                actual[index][role_index] == expected[index][role_index],
                "{step}: unexpected {flow:?} {name} default",
            );
        }
    }
}

fn desired(mut state: Snapshot, index: usize, endpoint: &Endpoint) -> Snapshot {
    state[index][0] = Some(endpoint.id.clone());
    state[index][1] = Some(endpoint.id.clone());
    state
}

fn apply(
    monitor: &ComAudio,
    audio: &mut WindowsAudio,
    index: usize,
    endpoint: &Endpoint,
) -> Change {
    let before = snapshot(monitor).unwrap();
    let expected_writes = before[index][..2]
        .iter()
        .filter(|previous| previous.as_deref() != Some(endpoint.id.as_str()))
        .count();
    let writes = Policy::test_write_calls();
    let result = audio.set(FLOWS[index], &endpoint.id, None).unwrap();
    assert_eq!(Policy::test_write_calls() - writes, expected_writes);
    assert_same_defaults(
        &desired(before, index, endpoint),
        &snapshot(monitor).unwrap(),
        "set default",
    );
    result
}

fn is_active(monitor: &ComAudio, index: usize, endpoint: &Endpoint) -> bool {
    monitor
        .list(FLOWS[index])
        .unwrap()
        .iter()
        .any(|item| item.id == endpoint.id)
}

fn wait_for(label: &str, timeout: Duration, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "A3: timed out waiting for {label}"
        );
        thread::sleep(Duration::from_millis(200));
    }
}

fn shutdown(monitor: &ComAudio, playback: &Endpoint, recording: &Endpoint) {
    let profile = Profile {
        id: Uuid::new_v4(),
        name: "A3 explicit audio Shutdown".into(),
        on_error: OnError::Stop,
        launch: Vec::new(),
        shutdown: [
            Action::SetPlayback {
                endpoint_id: playback.id.clone(),
                label: playback.label.clone(),
                volume_percent: None,
            },
            Action::SetRecording {
                endpoint_id: recording.id.clone(),
                label: recording.label.clone(),
                volume_percent: None,
            },
        ]
        .into_iter()
        .map(|action| ProfileStep {
            id: Uuid::new_v4(),
            action,
            origin: Origin::Manual,
        })
        .collect(),
        suppressed: Default::default(),
    };
    let mut expected = snapshot(monitor).unwrap();
    let mut steps = 0;
    let mut writes = Policy::test_write_calls();
    let report = run(
        &profile,
        Direction::Shutdown,
        &Default::default(),
        &mut Ports {
            audio: &mut WindowsAudio,
            processes: &mut UnusedPort,
            clock: &mut UnusedPort,
        },
        &mut |event| {
            if let Event::StepFinished { outcome, .. } = event {
                assert_eq!(outcome, Outcome::Done);
                assert_eq!(Policy::test_write_calls() - writes, 2);
                writes = Policy::test_write_calls();
                expected = desired(expected.clone(), steps, [playback, recording][steps]);
                assert_same_defaults(&expected, &snapshot(monitor).unwrap(), "explicit Shutdown");
                steps += 1;
            }
        },
    )
    .expect("A3: run the explicit Shutdown profile");
    assert_eq!(report.errors(), 0);
    assert_eq!(steps, 2);
}

fn restore(monitor: &ComAudio, policy: &Policy, initial: &Snapshot) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let mut errors = Vec::new();
        for (flow, defaults) in FLOWS.into_iter().zip(initial) {
            for (role, expected) in ROLES.into_iter().zip(defaults) {
                match monitor.read_default(flow, role) {
                    Ok(ref actual) if actual == expected => {}
                    Ok(_) => {
                        // A3 only starts when each of the six initial defaults exists.
                        let id = expected.as_deref().unwrap();
                        if let Err(error) = policy.restore_test_role(role, id) {
                            errors.push(format!("{flow:?} role {}: {:?}", role.0, error.code()));
                        }
                    }
                    Err(error) => errors.push(format!("{flow:?} role {}: {error:?}", role.0)),
                }
            }
        }
        match snapshot(monitor) {
            Ok(current) if &current == initial => return Ok(()),
            Ok(_) => errors.push("restored defaults have not converged".into()),
            Err(error) => errors.push(format!("{error:?}")),
        }
        if Instant::now() >= deadline {
            return Err(errors.join("; "));
        }
        thread::sleep(Duration::from_millis(200));
    }
}

struct UnusedPort;

impl Processes for UnusedPort {
    fn running(&mut self) -> Result<Vec<String>, Failure> {
        unreachable!()
    }
    fn start(&mut self, _: &str, _: bool) -> Result<Change, Failure> {
        unreachable!()
    }
    fn window_ready(&mut self) -> Result<bool, Failure> {
        unreachable!()
    }
    fn close(&mut self, _: &str, _: Duration) -> Result<Change, Failure> {
        unreachable!()
    }
}

impl Clock for UnusedPort {
    fn now(&self) -> Duration {
        unreachable!()
    }
    fn sleep(&mut self, _: Duration) {
        unreachable!()
    }
}
