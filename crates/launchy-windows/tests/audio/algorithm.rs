use std::collections::VecDeque;
use std::time::Duration;

use super::{Backend, Role, set_device};
use launchy_core::{Change, Code, Endpoint, Failure, Flow};

const PLAYBACK: Flow = Flow::Playback;
const RECORDING: Flow = Flow::Recording;
const CONSOLE: Role = Role::Console;
const MULTIMEDIA: Role = Role::Multimedia;
const OLD: &str = "old";
const TARGET: &str = "target";
const OTHER: &str = "other";

#[derive(Debug)]
enum Call {
    List(Flow, Result<Vec<Endpoint>, Failure>),
    Read(Flow, Role, Result<Option<String>, Failure>),
    Prepare(Result<(), Failure>),
    Write(Role, &'static str, Result<(), Failure>),
    Volume(&'static str, f32, Result<Change, Failure>),
}

struct Fake {
    calls: VecDeque<Call>,
    waits: Vec<Duration>,
}

impl Fake {
    fn new(calls: impl IntoIterator<Item = Call>) -> Self {
        Self {
            calls: calls.into_iter().collect(),
            waits: Vec::new(),
        }
    }

    fn set(&mut self, flow: Flow, id: &str) -> Result<Change, Failure> {
        self.select(flow, id, None)
    }

    fn select(&mut self, flow: Flow, id: &str, volume: Option<u8>) -> Result<Change, Failure> {
        let mut waits = Vec::new();
        let result = set_device(self, flow, id, volume, |delay| waits.push(delay));
        self.waits.extend(waits);
        assert!(self.calls.is_empty(), "uncalled: {:?}", self.calls);
        result
    }
}

impl Backend for Fake {
    fn endpoints(&mut self, flow: Flow) -> Result<Vec<Endpoint>, Failure> {
        match self.calls.pop_front() {
            Some(Call::List(expected, result)) if expected == flow => result,
            other => panic!("unexpected list of {flow:?}: {other:?}"),
        }
    }

    fn default_id(&mut self, flow: Flow, role: Role) -> Result<Option<String>, Failure> {
        match self.calls.pop_front() {
            Some(Call::Read(expected_flow, expected_role, result))
                if expected_flow == flow && expected_role == role =>
            {
                result
            }
            other => panic!("unexpected read of {flow:?} {role:?}: {other:?}"),
        }
    }

    fn prepare_write(&mut self) -> Result<(), Failure> {
        match self.calls.pop_front() {
            Some(Call::Prepare(result)) => result,
            other => panic!("unexpected activation: {other:?}"),
        }
    }

    fn write_default(&mut self, role: Role, id: &str) -> Result<(), Failure> {
        match self.calls.pop_front() {
            Some(Call::Write(expected_role, expected_id, result))
                if expected_role == role && expected_id == id =>
            {
                result
            }
            other => panic!("unexpected write of {role:?}: {other:?}"),
        }
    }

    fn set_volume(&mut self, id: &str, scalar: f32) -> Result<Change, Failure> {
        match self.calls.pop_front() {
            Some(Call::Volume(expected_id, expected, result))
                if expected_id == id && scalar == expected =>
            {
                result
            }
            other => panic!("unexpected volume of {id} at {scalar}: {other:?}"),
        }
    }
}

fn list(flow: Flow, ids: &[&str]) -> Call {
    Call::List(
        flow,
        Ok(ids
            .iter()
            .map(|id| Endpoint {
                id: (*id).into(),
                label: "Same name".into(),
            })
            .collect()),
    )
}

fn read(flow: Flow, role: Role, id: Option<&str>) -> Call {
    Call::Read(flow, role, Ok(id.map(str::to_owned)))
}

#[test]
fn a1_switching_uses_ids_even_if_reading_friendly_names_would_fail() {
    let denied = || Err::<String, _>(Failure::new(Code::AccessDenied, "Properties denied."));
    let other = super::active_endpoint(OTHER.into(), false, denied).unwrap();
    let target = super::active_endpoint(TARGET.into(), false, denied).unwrap();
    assert!(super::active_endpoint(OTHER.into(), true, denied).is_err());
    let mut fake = Fake::new([
        Call::List(PLAYBACK, Ok(vec![other, target])),
        read(PLAYBACK, CONSOLE, Some(OTHER)),
        read(PLAYBACK, MULTIMEDIA, Some(TARGET)),
        Call::Prepare(Ok(())),
        Call::Write(CONSOLE, TARGET, Ok(())),
        read(PLAYBACK, CONSOLE, Some(TARGET)),
        read(PLAYBACK, MULTIMEDIA, Some(TARGET)),
    ]);
    assert_eq!(fake.set(PLAYBACK, TARGET), Ok(Change::Done));
}

#[test]
fn a1_selects_exact_id_among_duplicate_names_and_polls_both_roles() {
    let mut fake = Fake::new([
        list(PLAYBACK, &[OTHER, TARGET]),
        read(PLAYBACK, CONSOLE, Some(OLD)),
        read(PLAYBACK, MULTIMEDIA, Some(OTHER)),
        Call::Prepare(Ok(())),
        Call::Write(CONSOLE, TARGET, Ok(())),
        Call::Write(MULTIMEDIA, TARGET, Ok(())),
        read(PLAYBACK, CONSOLE, Some(TARGET)),
        read(PLAYBACK, MULTIMEDIA, Some(OTHER)),
        read(PLAYBACK, CONSOLE, Some(TARGET)),
        read(PLAYBACK, MULTIMEDIA, Some(TARGET)),
    ]);
    assert_eq!(fake.set(PLAYBACK, TARGET), Ok(Change::Done));
    assert_eq!(fake.waits.len(), 1);
}

#[test]
fn a1_rejects_saved_id_in_other_flow_or_removed_from_active_list() {
    let mut fake = Fake::new([
        list(PLAYBACK, &[TARGET]),
        list(RECORDING, &[OTHER]),
        list(PLAYBACK, &[]),
    ]);
    assert_eq!(fake.endpoints(PLAYBACK).unwrap()[0].id, TARGET);
    assert_eq!(
        set_device(&mut fake, RECORDING, TARGET, Some(40), |_| unreachable!())
            .unwrap_err()
            .code,
        Code::DeviceUnavailable
    );
    assert_eq!(
        fake.set(PLAYBACK, TARGET).unwrap_err().code,
        Code::DeviceUnavailable
    );
}

#[test]
fn a1_applies_volume_after_selection_even_for_an_existing_default() {
    let denied = Failure::new(Code::AccessDenied, "Volume access denied.");
    for (percent, scalar, result) in [
        (0, 0.0, Ok(Change::Done)),
        (100, 1.0, Ok(Change::AlreadySatisfied)),
        (35, 0.35, Err(denied.clone())),
    ] {
        let mut fake = Fake::new([
            list(RECORDING, &[OTHER, TARGET]),
            read(RECORDING, CONSOLE, Some(TARGET)),
            read(RECORDING, MULTIMEDIA, Some(TARGET)),
            Call::Volume(TARGET, scalar, result.clone()),
        ]);
        assert_eq!(fake.select(RECORDING, TARGET, Some(percent)), result);
    }

    for result in [Ok(Change::AlreadySatisfied), Err(denied)] {
        let mut fake = Fake::new([
            list(PLAYBACK, &[OTHER, TARGET]),
            read(PLAYBACK, CONSOLE, Some(OTHER)),
            read(PLAYBACK, MULTIMEDIA, Some(TARGET)),
            Call::Prepare(Ok(())),
            Call::Write(CONSOLE, TARGET, Ok(())),
            read(PLAYBACK, CONSOLE, Some(TARGET)),
            read(PLAYBACK, MULTIMEDIA, Some(TARGET)),
            Call::Volume(TARGET, 0.45, result.clone()),
        ]);
        let actual = fake.select(PLAYBACK, TARGET, Some(45));
        if result.is_ok() {
            assert_eq!(actual, Ok(Change::Done));
        } else {
            let error = actual.unwrap_err();
            assert_eq!(error.code, Code::AudioPartial);
            assert!(error.message.contains("Volume access denied"));
        }
    }
}

#[test]
fn a1_propagates_listing_and_read_failures_before_writes() {
    let down = Failure::new(Code::AudioService, "Audio service is unavailable.");
    let mut fake = Fake::new([Call::List(PLAYBACK, Err(down.clone()))]);
    assert_eq!(fake.set(PLAYBACK, TARGET), Err(down.clone()));

    let mut fake = Fake::new([
        list(PLAYBACK, &[TARGET]),
        read(PLAYBACK, CONSOLE, Some(OLD)),
        Call::Read(PLAYBACK, MULTIMEDIA, Err(down.clone())),
    ]);
    assert_eq!(fake.set(PLAYBACK, TARGET), Err(down));
}

#[test]
fn a1_reports_unavailable_policy_and_denied_first_write() {
    let prefix = || {
        [
            list(PLAYBACK, &[TARGET]),
            read(PLAYBACK, CONSOLE, Some(OLD)),
            read(PLAYBACK, MULTIMEDIA, Some(OLD)),
        ]
    };
    let unsupported = Failure::new(Code::Unsupported, "Policy interface is unavailable.");
    let mut fake = Fake::new(
        prefix()
            .into_iter()
            .chain([Call::Prepare(Err(unsupported.clone()))]),
    );
    assert_eq!(fake.set(PLAYBACK, TARGET), Err(unsupported));

    let denied = Failure::new(Code::AccessDenied, "Access denied.");
    let mut fake = Fake::new(prefix().into_iter().chain([
        Call::Prepare(Ok(())),
        Call::Write(CONSOLE, TARGET, Err(denied.clone())),
    ]));
    assert_eq!(fake.set(PLAYBACK, TARGET), Err(denied));
}

#[test]
fn a1_writes_only_mismatching_role_and_does_not_activate_when_satisfied() {
    let mut fake = Fake::new([
        list(RECORDING, &[TARGET]),
        read(RECORDING, CONSOLE, Some(TARGET)),
        read(RECORDING, MULTIMEDIA, None),
        Call::Prepare(Ok(())),
        Call::Write(MULTIMEDIA, TARGET, Ok(())),
        read(RECORDING, CONSOLE, Some(TARGET)),
        read(RECORDING, MULTIMEDIA, Some(TARGET)),
    ]);
    assert_eq!(fake.set(RECORDING, TARGET), Ok(Change::Done));

    let mut fake = Fake::new([
        list(RECORDING, &[TARGET]),
        read(RECORDING, CONSOLE, Some(TARGET)),
        read(RECORDING, MULTIMEDIA, Some(TARGET)),
    ]);
    assert_eq!(fake.set(RECORDING, TARGET), Ok(Change::AlreadySatisfied));
}

#[test]
fn a1_reports_partial_when_second_role_fails() {
    let mut fake = Fake::new([
        list(PLAYBACK, &[TARGET]),
        read(PLAYBACK, CONSOLE, Some(OLD)),
        read(PLAYBACK, MULTIMEDIA, Some(OLD)),
        Call::Prepare(Ok(())),
        Call::Write(CONSOLE, TARGET, Ok(())),
        Call::Write(
            MULTIMEDIA,
            TARGET,
            Err(Failure::new(Code::AccessDenied, "Access denied.")),
        ),
    ]);
    let error = fake.set(PLAYBACK, TARGET).unwrap_err();
    assert_eq!(error.code, Code::AudioPartial);
    assert!(error.message.contains("Console"));
    assert!(error.message.contains("Multimedia"));
    assert!(error.message.contains("Access denied"));
}

#[test]
fn a1_reports_partial_if_verification_read_fails_or_never_converges() {
    let prefix = || {
        [
            list(PLAYBACK, &[TARGET]),
            read(PLAYBACK, CONSOLE, Some(OLD)),
            read(PLAYBACK, MULTIMEDIA, Some(TARGET)),
            Call::Prepare(Ok(())),
            Call::Write(CONSOLE, TARGET, Ok(())),
        ]
    };
    let mut fake = Fake::new(prefix().into_iter().chain([Call::Read(
        PLAYBACK,
        CONSOLE,
        Err(Failure::new(Code::AudioService, "Audio service stopped.")),
    )]));
    assert_eq!(
        fake.set(PLAYBACK, TARGET).unwrap_err().code,
        Code::AudioPartial
    );

    let reads = (0..=10).flat_map(|_| {
        [
            read(PLAYBACK, CONSOLE, Some(OLD)),
            read(PLAYBACK, MULTIMEDIA, Some(TARGET)),
        ]
    });
    let mut fake = Fake::new(prefix().into_iter().chain(reads));
    let error = fake.set(PLAYBACK, TARGET).unwrap_err();
    assert_eq!(error.code, Code::AudioPartial);
    assert!(error.message.contains("Console"));
    assert_eq!(
        fake.waits.iter().sum::<Duration>(),
        Duration::from_millis(500)
    );
}
