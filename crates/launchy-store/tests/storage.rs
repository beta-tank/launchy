use launchy_core::{Action, Direction::*, IfRunning, OnError, Profile, Uuid, Wait};
use launchy_store::{Config, Error, Store, Theme};
use serde_json::json;
use std::{fs, sync::Barrier, thread};

fn profile() -> Profile {
    let mut profile = Profile::new("Трансляция 🎙").unwrap();
    profile.on_error = OnError::Stop;
    for (path, wait) in [
        (r"C:\Программы\Видео.exe", Wait::Window(30_000)),
        (r"D:\配信\チャット.exe", Wait::Delay(2_000)),
        (r"D:\配信\タイマー.exe", Wait::None),
    ] {
        profile
            .add(
                Launch,
                Action::StartApp {
                    path: path.into(),
                    if_running: IfRunning::StartAnother,
                    wait,
                },
            )
            .unwrap();
    }
    profile
        .edit(Shutdown, profile.shutdown[1].id, Action::Delay { ms: 1 })
        .unwrap();
    profile.remove(Shutdown, profile.shutdown[2].id).unwrap();
    profile
        .add(
            Launch,
            Action::SetPlayback {
                endpoint_id: "fake-playback-1".into(),
                label: "Écouteurs".into(),
                volume_percent: Some(35),
            },
        )
        .unwrap();
    profile
        .add(
            Shutdown,
            Action::SetRecording {
                endpoint_id: "fake-recording-1".into(),
                label: "桌面麦克风".into(),
                volume_percent: None,
            },
        )
        .unwrap();
    profile
}

#[test]
fn missing_file_is_empty_and_version_one_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Настройки");
    let store = Store::new(&root);
    assert_eq!(store.path(), root.join("config.json"));
    let mut draft = store.load().unwrap();
    assert_eq!(draft, Config::default());
    assert_eq!(draft.schema_version, 1);
    assert_eq!(draft.revision, 0);
    assert_eq!(draft.settings.theme, Theme::Dark);
    assert!(draft.profiles.is_empty());
    assert!(!store.path().exists());

    draft.profiles = vec![profile(), Profile::new("Focus").unwrap()];
    for (revision, theme) in [(1, Theme::Dark), (2, Theme::Light)] {
        draft.settings.theme = theme;
        let saved = store.save(&draft).unwrap();
        assert_eq!(saved.revision, revision);
        draft.revision = revision;
        assert_eq!(saved, draft);
        assert_eq!(Store::new(&root).load().unwrap(), saved);
        let text = fs::read_to_string(store.path()).unwrap();
        assert!(text.contains("Трансляция 🎙"));
        assert!(text.contains("チャット.exe"));
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["schema_version"], 1);
        assert_eq!(json["revision"], revision);
        assert_eq!(json["settings"]["theme"], format!("{theme:?}"));
        assert_eq!(
            json["profiles"][0]["launch"][3]["action"]["volume_percent"],
            35
        );
        assert!(
            json["profiles"][0]["shutdown"][2]["action"]
                .get("volume_percent")
                .is_none()
        );
        assert_eq!(
            json["profiles"][0]["launch"][0]["action"]["type"],
            "StartApp"
        );
    }
}

#[test]
fn damaged_future_and_invalid_documents_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let config = Config {
        profiles: vec![profile()],
        ..Default::default()
    };
    let valid = serde_json::to_value(&config).unwrap();
    let mut invalid = vec![
        ("empty", vec![]),
        ("malformed", b"{".to_vec()),
        ("invalid UTF-8", vec![0xff]),
        (
            "future version with different structure",
            br#"{"schema_version":2,"other_format":true}"#.to_vec(),
        ),
    ];
    for (name, path, replacement) in [
        ("malformed UUID", "/profiles/0/id", json!("not-a-uuid")),
        ("nil UUID", "/profiles/0/id", json!(Uuid::nil())),
        (
            "duplicate step UUID",
            "/profiles/0/launch/1/id",
            valid["profiles"][0]["launch"][0]["id"].clone(),
        ),
        (
            "dangling Shutdown source",
            "/profiles/0/shutdown/0/origin/Auto",
            json!(Uuid::new_v4()),
        ),
        (
            "unknown action",
            "/profiles/0/launch/0/action/type",
            json!("Unknown"),
        ),
        (
            "timeout outside supported range",
            "/profiles/0/launch/0/action/wait/Window",
            json!(999),
        ),
        ("unknown theme", "/settings/theme", json!("Unknown")),
        (
            "excessive volume",
            "/profiles/0/launch/3/action/volume_percent",
            json!(101),
        ),
        (
            "negative volume",
            "/profiles/0/launch/3/action/volume_percent",
            json!(-1),
        ),
        (
            "fractional volume",
            "/profiles/0/launch/3/action/volume_percent",
            json!(1.5),
        ),
        ("settings tuple", "/settings", json!(["Dark"])),
        (
            "step tuple",
            "/profiles/0/launch/0",
            json!([
                valid["profiles"][0]["launch"][0]["id"],
                valid["profiles"][0]["launch"][0]["action"],
                "Manual"
            ]),
        ),
    ] {
        let mut document = valid.clone();
        *document.pointer_mut(path).unwrap() = replacement;
        invalid.push((name, serde_json::to_vec(&document).unwrap()));
    }
    for (name, contents) in invalid {
        fs::write(store.path(), &contents).unwrap();
        let error = store.load().expect_err(name).to_string();
        assert!(
            error.contains(&store.path().display().to_string()),
            "{name}: {error}"
        );
        if name.starts_with("future version") {
            assert!(error.contains("version 2"), "{error}");
        }
        assert!(store.save(&Config::default()).is_err(), "{name}");
        assert_eq!(fs::read(store.path()).unwrap(), contents, "{name}");
    }
}

#[test]
fn invalid_drafts_and_stale_revisions_cannot_replace_current_config() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let mut first = store.load().unwrap();
    let mut second = store.load().unwrap();
    first.profiles.push(profile());
    let saved = store.save(&first).unwrap();
    let bytes = fs::read(store.path()).unwrap();

    second.settings.theme = Theme::Light;
    assert!(matches!(store.save(&second), Err(Error::Conflict)));
    let mut invalid = saved.clone();
    invalid.profiles.push(invalid.profiles[0].clone());
    assert!(store.save(&invalid).is_err());
    assert_eq!(fs::read(store.path()).unwrap(), bytes);

    let mut current = store.load().unwrap();
    current.settings = second.settings;
    let updated = store.save(&current).unwrap();
    assert_eq!(updated.revision, saved.revision + 1);
    assert_eq!(updated.profiles, saved.profiles);
    assert_eq!(updated.settings.theme, Theme::Light);
}

#[test]
fn racing_readers_see_an_entire_committed_revision() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let template = profile();
    let version = |revision| Config {
        revision,
        profiles: vec![{
            let mut profile = template.clone();
            profile.rename(format!("Version {revision}")).unwrap();
            profile
        }],
        ..Default::default()
    };
    let gate = Barrier::new(2);
    const WRITES: u64 = 24;
    store
        .save(&Config {
            revision: 0,
            ..version(1)
        })
        .unwrap();
    thread::scope(|scope| {
        let reader = scope.spawn(|| {
            (2..=WRITES + 1)
                .map(|revision| {
                    gate.wait();
                    (revision, store.load())
                })
                .collect::<Vec<_>>()
        });
        let writes: Vec<_> = (2..=WRITES + 1)
            .map(|revision| {
                gate.wait();
                store.save(&Config {
                    revision: revision - 1,
                    ..version(revision)
                })
            })
            .collect();
        for (revision, saved) in (2..=WRITES + 1).zip(writes) {
            assert_eq!(saved.unwrap(), version(revision));
        }
        for (revision, observed) in reader.join().unwrap() {
            let observed = observed.unwrap();
            assert!((revision - 1..=revision).contains(&observed.revision));
            assert_eq!(observed, version(observed.revision));
        }
    });
    assert_eq!(store.load().unwrap(), version(WRITES + 1));
}

#[test]
fn same_revision_writers_cannot_both_commit() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let gate = Barrier::new(2);
    thread::scope(|scope| {
        let save = |theme| {
            let mut draft = store.load().unwrap();
            draft.settings.theme = theme;
            gate.wait();
            store.save(&draft)
        };
        let first = scope.spawn(move || save(Theme::Dark));
        let second = save(Theme::Light);
        let winner = match (first.join().unwrap(), second) {
            (Ok(saved), Err(Error::Conflict)) | (Err(Error::Conflict), Ok(saved)) => saved,
            results => panic!("expected one writer to win: {results:?}"),
        };
        assert_eq!(winner.revision, 1);
        assert_eq!(store.load().unwrap(), winner);
    });
}

#[test]
fn unlocked_readers_never_see_a_partial_replacement() {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let mut draft = store
        .save(&Config {
            profiles: vec![profile()],
            ..Default::default()
        })
        .unwrap();
    // Hold an ordinary reader through the first replacement, independent of scheduling.
    let mut reader = fs::File::open(store.path()).unwrap();
    let initial = draft.clone();
    let gate = Barrier::new(2);
    thread::scope(|scope| {
        let reader = scope.spawn(|| {
            gate.wait();
            for _ in 0..200 {
                let bytes = fs::read(store.path()).unwrap();
                let observed: Config = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(observed.profiles.len(), 1);
                assert_eq!(
                    observed.settings.theme == Theme::Light,
                    observed.revision.is_multiple_of(2)
                );
            }
        });
        gate.wait();
        for _ in 0..20 {
            draft.settings.theme = if draft.revision.is_multiple_of(2) {
                Theme::Dark
            } else {
                Theme::Light
            };
            draft = store.save(&draft).unwrap();
        }
        reader.join().unwrap();
    });
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert_eq!(serde_json::from_slice::<Config>(&bytes).unwrap(), initial);
    assert_eq!(store.load().unwrap(), draft);
}

#[cfg(windows)]
#[test]
fn s2_long_directory_and_locked_destination() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = (0..10).fold(dir.path().to_owned(), |path, _| {
        path.join("long directory with spaces 123456")
    });
    let store = Store::new(root);
    let mut draft = store.save(&Config::default()).unwrap();
    let bytes = fs::read(store.path()).unwrap();
    let held = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(store.path())
        .unwrap();
    draft.settings.theme = Theme::Light;
    assert!(matches!(store.save(&draft), Err(Error::Io { .. })));
    assert_eq!(fs::read(store.path()).unwrap(), bytes);
    let directory = store.path().parent().unwrap().to_owned();
    assert_eq!(fs::read_dir(directory).unwrap().count(), 2);
    drop(held);
    let saved = store.save(&draft).unwrap();
    assert_eq!(saved.revision, 2);
    assert_eq!(store.load().unwrap(), saved);
}
