use launchy_core::{
    Action, Direction, IfRunning, OnError, Origin, Profile, Uuid, Wait, validate_path,
};
use std::collections::{BTreeSet, HashMap, HashSet};

const APP: &str = r"C:\Apps\Player.exe";
const MOVED_APP: &str = r"D:\New Location\Player.EXE";
const CUSTOM_APP: &str = r"C:/Apps/Custom.exe";

fn start(path: &str) -> Action {
    Action::StartApp {
        path: path.into(),
        if_running: IfRunning::Skip,
        wait: Wait::None,
    }
}

fn close(path: &str) -> Action {
    Action::CloseApp { path: path.into() }
}

#[test]
fn c1_unchanged_close_stays_linked_and_invalid_links_cannot_be_erased() {
    use Direction::{Launch, Shutdown};
    let mut profile = Profile::new("Player").unwrap();
    let source = profile.add(Launch, start(APP)).unwrap();
    let id = profile.shutdown[0].id;
    let before = profile.clone();
    profile.edit(Shutdown, id, close(APP)).unwrap();
    assert_eq!(profile, before);
    profile.edit(Launch, source, start(MOVED_APP)).unwrap();
    assert_eq!(profile.shutdown[0].action, close(MOVED_APP));
    profile.shutdown[0].action = close(CUSTOM_APP);
    let malformed = profile.clone();
    assert!(profile.remove(Launch, source).is_err());
    assert_eq!(profile, malformed);
}

fn round_trip(profile: &Profile) -> Profile {
    let data = serde_json::to_vec(profile).unwrap();
    let loaded: Profile = serde_json::from_slice(&data).unwrap();
    loaded.validate().unwrap();
    assert_eq!(&loaded, profile);
    loaded
}

#[test]
fn c1_changes_follow_source_ids_and_preserve_manual_edits_and_order() {
    use Direction::{Launch, Shutdown};

    let mut profile = Profile::new("  Player  ").unwrap();
    let first = profile.add(Launch, start(APP)).unwrap();
    let delay = profile.add(Launch, Action::Delay { ms: 500 }).unwrap();
    let second = profile.add(Launch, start(APP)).unwrap();
    let manual = profile.add(Shutdown, close(APP)).unwrap();
    assert_eq!(profile.name, "Player");
    assert_eq!(profile.shutdown.len(), 3);
    let first_close = profile.shutdown[0].id;
    let second_close = profile.shutdown[1].id;
    assert_eq!(profile.shutdown[0].origin, Origin::Auto(first));
    assert_eq!(profile.shutdown[1].origin, Origin::Auto(second));
    assert_eq!(profile.shutdown[2].origin, Origin::Manual);

    profile.move_to(Launch, second, 0).unwrap();
    profile.move_to(Shutdown, first_close, 2).unwrap();
    profile.edit(Launch, first, start(MOVED_APP)).unwrap();
    assert_eq!(profile.launch[0].id, second);
    assert_eq!(profile.shutdown[0].id, second_close);
    assert_eq!(profile.shutdown[0].action, close(APP));
    assert_eq!(profile.shutdown[1].id, manual);
    assert_eq!(profile.shutdown[1].action, close(APP));
    assert_eq!(profile.shutdown[2].id, first_close);
    assert_eq!(profile.shutdown[2].action, close(MOVED_APP));
    assert_eq!(profile.shutdown[2].origin, Origin::Auto(first));

    profile
        .edit(Shutdown, first_close, close(CUSTOM_APP))
        .unwrap();
    profile.edit(Shutdown, manual, start(CUSTOM_APP)).unwrap();
    profile.edit(Launch, first, start(APP)).unwrap();
    assert_eq!(profile.shutdown[1].origin, Origin::Manual);
    assert_eq!(profile.shutdown[2].origin, Origin::Edited(first));
    assert_eq!(profile.shutdown[2].action, close(CUSTOM_APP));

    let before = profile.clone();
    assert!(profile.restore(first, false).is_err());
    assert_eq!(profile, before);
    profile.restore(first, true).unwrap();
    assert_eq!(profile.shutdown[2].id, first_close);
    assert_eq!(profile.shutdown[2].origin, Origin::Auto(first));
    assert_eq!(profile.shutdown[2].action, close(APP));
    let before = profile.clone();
    profile.restore(first, false).unwrap();
    assert_eq!(profile, before);

    profile.remove(Shutdown, second_close).unwrap();
    profile.edit(Launch, second, start(MOVED_APP)).unwrap();
    profile = round_trip(&round_trip(&profile));
    assert_eq!(
        profile.suppressed.iter().copied().collect::<Vec<_>>(),
        [second]
    );
    assert_eq!(profile.shutdown.len(), 2);
    profile.restore(second, false).unwrap();
    assert!(profile.suppressed.is_empty());
    assert_eq!(profile.shutdown.len(), 3);
    assert_ne!(profile.shutdown[2].id, second_close);
    assert_eq!(profile.shutdown[2].origin, Origin::Auto(second));
    assert_eq!(profile.shutdown[2].action, close(MOVED_APP));

    profile
        .edit(Shutdown, first_close, Action::Delay { ms: 42 })
        .unwrap();
    profile.remove(Launch, first).unwrap();
    assert_eq!(profile.shutdown[0].id, manual);
    assert_eq!(profile.shutdown[1].id, first_close);
    assert_eq!(profile.shutdown[1].origin, Origin::Manual);
    assert_eq!(profile.shutdown[1].action, Action::Delay { ms: 42 });
    profile
        .edit(Launch, second, Action::Delay { ms: 1 })
        .unwrap();
    assert_eq!(profile.shutdown.len(), 2);
    profile.edit(Launch, delay, start(APP)).unwrap();
    assert_eq!(profile.shutdown[2].origin, Origin::Auto(delay));

    let auto = profile.shutdown[2].id;
    profile.edit(Shutdown, auto, close(CUSTOM_APP)).unwrap();
    profile.remove(Shutdown, auto).unwrap();
    assert!(profile.suppressed.contains(&delay));
    profile.edit(Launch, delay, close(APP)).unwrap();
    assert!(profile.suppressed.is_empty());
    assert!(profile.restore(delay, true).is_err());
    assert_eq!(profile.shutdown.len(), 2);
    profile.validate().unwrap();
}

#[test]
fn malformed_profiles_are_rejected_after_decoding() {
    use Direction::{Launch, Shutdown};

    let mut valid = Profile::new("Validation").unwrap();
    let source = valid.add(Launch, start(APP)).unwrap();
    let manual = valid.add(Launch, Action::Delay { ms: 1 }).unwrap();
    valid.add(Shutdown, close(APP)).unwrap();

    type Corruption = fn(&mut Profile, Uuid, Uuid);
    let corruptions: [Corruption; 11] = [
        |p, _, _| p.name = " ".into(),
        |p, _, _| p.launch[0].id = p.id,
        |p, _, _| p.shutdown[0].id = p.launch[0].id,
        |p, _, _| p.launch[0].origin = Origin::Auto(p.launch[0].id),
        |p, _, _| {
            p.shutdown.remove(0);
        },
        |p, _, _| p.shutdown[0].action = close(CUSTOM_APP),
        |p, _, _| p.shutdown[0].origin = Origin::Edited(Uuid::nil()),
        |p, _, manual| p.shutdown[0].origin = Origin::Auto(manual),
        |p, source, _| {
            let last = p.shutdown.last_mut().unwrap();
            last.origin = Origin::Edited(source);
        },
        |p, source, _| {
            p.suppressed.insert(source);
        },
        |p, _, manual| {
            p.suppressed.insert(manual);
        },
    ];
    for (index, corrupt) in corruptions.into_iter().enumerate() {
        let mut profile = valid.clone();
        corrupt(&mut profile, source, manual);
        let data = serde_json::to_vec(&profile).unwrap();
        assert!(
            profile.validate().is_err(),
            "corruption {index}: {profile:?}"
        );
        assert!(
            serde_json::from_slice::<Profile>(&data).is_err(),
            "decoded corruption {index}"
        );
    }
}

#[test]
fn invalid_commands_are_atomic_and_timing_bounds_apply_in_both_directions() {
    use Direction::{Launch, Shutdown};

    let mut profile = Profile::new("  Device setup  ").unwrap();
    let source = profile.add(Launch, start(APP)).unwrap();
    let before = profile.clone();
    assert_eq!(profile.on_error, OnError::Continue);
    assert!(profile.rename("    ").is_err());
    assert!(profile.rename("Ж".repeat(81)).is_err());
    assert!(profile.duplicate("").is_err());
    assert!(profile.move_to(Launch, source, 1).is_err());
    assert!(profile.remove(Shutdown, source).is_err());
    assert!(profile.restore(Uuid::nil(), true).is_err());
    assert!(
        profile
            .edit(Launch, source, close(r"C:\AUX\valid.exe"))
            .is_err()
    );
    for direction in [Launch, Shutdown] {
        for ms in [0, 3_600_001] {
            assert!(profile.add(direction, Action::Delay { ms }).is_err());
            assert!(
                profile
                    .add(direction, app_with_wait(Wait::Delay(ms)))
                    .is_err()
            );
        }
        for ms in [0, 999, 300_001] {
            assert!(
                profile
                    .add(direction, app_with_wait(Wait::Window(ms)))
                    .is_err()
            );
        }
    }
    assert_eq!(profile, before);
    profile.rename("Ж".repeat(80)).unwrap();
    for direction in [Launch, Shutdown] {
        for ms in [1, 3_600_000] {
            profile.add(direction, Action::Delay { ms }).unwrap();
            profile
                .add(direction, app_with_wait(Wait::Delay(ms)))
                .unwrap();
        }
        for ms in [1_000, 300_000] {
            profile
                .add(direction, app_with_wait(Wait::Window(ms)))
                .unwrap();
        }
        profile
            .add(
                direction,
                Action::SetPlayback {
                    endpoint_id: "output".into(),
                    label: "Speakers".into(),
                    volume_percent: Some(0),
                },
            )
            .unwrap();
        profile
            .add(
                direction,
                Action::SetRecording {
                    endpoint_id: "input".into(),
                    label: "Микрофон".into(),
                    volume_percent: Some(100),
                },
            )
            .unwrap();
    }
    round_trip(&profile);
}

fn app_with_wait(wait: Wait) -> Action {
    Action::StartApp {
        path: APP.into(),
        if_running: IfRunning::StartAnother,
        wait,
    }
}

#[test]
fn windows_executables_are_validated_without_host_path_semantics() {
    for valid in [
        r"C:\Program Files\Пример\Music Player.EXE",
        r"z:/Program Files\Пример/Music Player.exe",
        r"\\?\C:\Program Files\Пример\Music Player.exe",
        r"C:\COM10\LPT20\console.exe",
    ] {
        assert!(validate_path(valid).is_ok(), "{valid}");
    }
    let long = format!(r"C:\{}Player.exe", r"Программы 1234567890\".repeat(20));
    assert!(long.len() > 260);
    assert!(validate_path(&long).is_ok());
    assert!(validate_path(&format!(r"\\?\{long}")).is_ok());

    for invalid in [
        "",
        "C:",
        r"C:app.exe",
        r"\app.exe",
        r"1:\app.exe",
        r"/usr/bin/app.exe",
        r"\\server\share\app.exe",
        r"\\?\UNC\server\share\app.exe",
        r"\\.\C:\app.exe",
        r"\\?\Volume{abc}\app.exe",
        r"\\?\C:/app.exe",
        r"C:\App\..\app.exe",
        r"C:\folder.\app.exe",
        r"C:\folder \app.exe",
        r#"C:\folder\"app.exe""#,
        r"C:\folder?\app.exe",
        r"C:\app.exe:stream",
        r"C:\app.exe --arg",
        r"C:\app.cmd",
        r"C:\app.exe\",
        "C:\\folder\u{0000}\\app.exe",
        r"C:\App\NUL.exe",
        r"C:\COM1.anything\app.exe",
        r"C:\App\lpt².exe",
        r"C:\PrN .data\app.exe",
        r"\\?\C:\AUX\app.exe",
        r"C:\App\CONIN$.exe",
        r"D:/App/Launchy.EXE",
        r"\\?\D:\App\launchy-desktop.exe",
    ] {
        assert!(validate_path(invalid).is_err(), "{invalid:?}");
    }
}

#[test]
fn c2_seeded_commands_preserve_invariants_and_copies_are_independent() {
    for seed in [1, 73, 2_026_122_701, 0x42DD_AA18_B7CD_2341] {
        let mut generator = Generator(seed);
        let mut profile = Profile::new("Generated").unwrap();
        for operation in 0..400 {
            let context = format!("seed {seed:#x}, operation {operation}");
            let before = profile.clone();
            let direction = [Direction::Launch, Direction::Shutdown][generator.index(2)];
            let command = generator.index(8);
            let steps = profile.steps(direction);
            if steps.is_empty() || command < 3 {
                let id = profile.add(direction, generator.action()).expect(&context);
                assert!(!ids(&before).contains(&id), "{context}");
                assert_eq!(profile.steps(direction).last().unwrap().id, id, "{context}");
            } else {
                let id = steps[generator.index(steps.len())].id;
                match command {
                    3 => {
                        profile
                            .edit(direction, id, generator.action())
                            .expect(&context);
                        assert!(ids(&profile).contains(&id), "{context}");
                    }
                    4 => {
                        let index = generator.index(steps.len());
                        profile.move_to(direction, id, index).expect(&context);
                        assert_eq!(profile.steps(direction)[index].id, id, "{context}");
                        assert_eq!(ids(&before), ids(&profile), "{context}");
                    }
                    5 => {
                        profile.remove(direction, id).expect(&context);
                        assert!(!ids(&profile).contains(&id), "{context}");
                    }
                    6 => {
                        let mut copy = profile.duplicate("Generated copy").expect(&context);
                        assert_copy(&profile, &copy, &context);
                        copy.remove(direction, copy.steps(direction)[0].id)
                            .expect(&context);
                        assert_invariants(&copy, &context);
                        assert_eq!(profile, before, "{context}");
                    }
                    7 => {
                        let source = profile
                            .launch
                            .iter()
                            .find(|step| matches!(step.action, Action::StartApp { .. }));
                        if let Some(source) = source {
                            profile.restore(source.id, true).expect(&context);
                        }
                    }
                    _ => unreachable!(),
                }
            }
            assert_invariants(&profile, &context);
        }
    }
}

fn ids(profile: &Profile) -> HashSet<Uuid> {
    std::iter::once(profile.id)
        .chain(
            profile
                .launch
                .iter()
                .chain(&profile.shutdown)
                .map(|step| step.id),
        )
        .collect()
}

fn assert_invariants(profile: &Profile, context: &str) {
    profile.validate().expect(context);
    let ids = ids(profile);
    assert_eq!(
        ids.len(),
        1 + profile.launch.len() + profile.shutdown.len(),
        "{context}"
    );
    assert!(!ids.contains(&Uuid::nil()), "{context}");
    let mut linked = HashSet::new();
    for step in &profile.shutdown {
        let source = match step.origin {
            Origin::Auto(id) | Origin::Edited(id) => id,
            Origin::Manual => continue,
        };
        assert!(linked.insert(source), "{context}");
        let source_step = profile
            .launch
            .iter()
            .find(|step| step.id == source)
            .expect(context);
        let Action::StartApp { path, .. } = &source_step.action else {
            panic!("Link to a non-StartApp: {context}");
        };
        if matches!(step.origin, Origin::Auto(_)) {
            assert_eq!(step.action, close(path), "{context}");
        }
    }
    let starts: HashSet<_> = profile
        .launch
        .iter()
        .filter_map(|step| {
            assert_eq!(step.origin, Origin::Manual, "{context}");
            matches!(step.action, Action::StartApp { .. }).then_some(step.id)
        })
        .collect();
    let suppressed = profile.suppressed.iter().copied().collect::<HashSet<_>>();
    assert!(linked.is_disjoint(&suppressed), "{context}");
    assert_eq!(
        starts,
        linked.union(&suppressed).copied().collect(),
        "{context}"
    );
}

fn assert_copy(original: &Profile, copy: &Profile, context: &str) {
    assert_invariants(copy, context);
    assert!(ids(original).is_disjoint(&ids(copy)), "{context}");
    assert_eq!(original.on_error, copy.on_error, "{context}");
    assert_eq!(original.launch.len(), copy.launch.len(), "{context}");
    assert_eq!(original.shutdown.len(), copy.shutdown.len(), "{context}");
    let source_ids: HashMap<_, _> = original
        .launch
        .iter()
        .zip(&copy.launch)
        .map(|(a, b)| (a.id, b.id))
        .collect();
    for (original, copy) in original
        .launch
        .iter()
        .chain(&original.shutdown)
        .zip(copy.launch.iter().chain(&copy.shutdown))
    {
        assert_eq!(original.action, copy.action, "{context}");
        let origin = match original.origin {
            Origin::Auto(id) => Origin::Auto(source_ids[&id]),
            Origin::Edited(id) => Origin::Edited(source_ids[&id]),
            Origin::Manual => Origin::Manual,
        };
        assert_eq!(origin, copy.origin, "{context}");
    }
    let suppressed = original
        .suppressed
        .iter()
        .map(|id| source_ids[id])
        .collect::<BTreeSet<_>>();
    assert_eq!(suppressed, copy.suppressed, "{context}");
}

struct Generator(u64);

impl Generator {
    fn index(&mut self, len: usize) -> usize {
        // Xorshift64: only the generated command sequence needs to be reproducible.
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % len as u64) as usize
    }

    fn action(&mut self) -> Action {
        match self.index(6) {
            0 => start(APP),
            1 => start(MOVED_APP),
            2 => close(CUSTOM_APP),
            3 => Action::Delay {
                ms: 1 + self.index(1000) as u32,
            },
            4 => Action::SetPlayback {
                endpoint_id: "output".into(),
                label: "Speakers".into(),
                volume_percent: None,
            },
            5 => Action::SetRecording {
                endpoint_id: "input".into(),
                label: "Mic".into(),
                volume_percent: Some(65),
            },
            _ => unreachable!(),
        }
    }
}
