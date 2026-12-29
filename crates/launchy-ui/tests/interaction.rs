use gpui_kit::{
    AnyWindowHandle, AppContext, Role, TestAppContext,
    base::test_support::texts,
    test::{TestQueryExt, TestWindowExt},
};
use launchy_core::{
    Action, Audio, Change, Clock, Direction, Endpoint, Failure, Flow, IfRunning, Outcome, Ports,
    Processes, Profile, Wait,
};
use launchy_store::{Config, Store, Theme};
use launchy_ui::{
    backend::{Devices, Platform},
    init_studio, open_studio_with, studio_window_options,
};
use std::{
    collections::HashSet,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

mod support;

#[derive(Clone, Default)]
struct Fake {
    log: Arc<Mutex<Vec<String>>>,
    time: Duration,
    missing_mic: Arc<AtomicBool>,
    browse: Arc<Mutex<Option<std::path::PathBuf>>>,
}
impl Fake {
    fn record(&self, value: String) {
        self.log.lock().unwrap().push(value);
    }
}
impl Audio for Fake {
    fn endpoints(&mut self, flow: Flow) -> Result<Vec<Endpoint>, Failure> {
        let items = match flow {
            Flow::Playback => vec![("hp", "Headphones"), ("sp", "Speakers")],
            Flow::Recording => vec![("usb", "USB Mic"), ("desk", "Desk Mic")],
        };
        Ok(items
            .into_iter()
            .filter(|(id, _)| *id != "usb" || !self.missing_mic.load(Ordering::SeqCst))
            .map(|(id, label)| Endpoint {
                id: id.into(),
                label: label.into(),
            })
            .collect())
    }
    fn set(&mut self, flow: Flow, id: &str, volume: Option<u8>) -> Result<Change, Failure> {
        self.record(match volume {
            Some(value) => format!("{flow:?} {id} {value}%"),
            None => format!("{flow:?} {id}"),
        });
        Ok(Change::Done)
    }
}
impl Processes for Fake {
    fn running(&mut self) -> Result<Vec<String>, Failure> {
        Ok(vec![r"C:\Apps\OBS.exe".into(), r"C:\Apps\Chat.exe".into()])
    }
    fn start(&mut self, path: &str, _: bool) -> Result<Change, Failure> {
        self.record(format!("start {path}"));
        Ok(Change::Done)
    }
    fn window_ready(&mut self) -> Result<bool, Failure> {
        self.record("window".into());
        Ok(true)
    }
    fn close(&mut self, path: &str, _: Duration) -> Result<Change, Failure> {
        self.record(format!("close {path}"));
        Ok(Change::Done)
    }
}
impl Clock for Fake {
    fn now(&self) -> Duration {
        self.time
    }
    fn sleep(&mut self, duration: Duration) {
        self.time += duration;
        self.record(format!("wait {}", duration.as_millis()));
    }
}
impl Platform for Fake {
    fn devices(&self) -> Option<Devices> {
        Some(Devices {
            audio: Box::new(self.clone()),
            apps: Box::new(self.clone()),
            clock: Box::new(self.clone()),
        })
    }
    fn browse_result(&self) -> Option<Option<std::path::PathBuf>> {
        Some(self.browse.lock().unwrap().clone())
    }
}

fn open(cx: &mut TestAppContext, store: Store, fake: Fake) -> AnyWindowHandle {
    cx.executor().allow_parking();
    let opening = cx.update(|cx| {
        init_studio(cx);
        open_studio_with(studio_window_options(cx), store, Arc::new(fake), cx)
    });
    cx.run_until_parked();
    support::ready(opening).expect("open studio")
}
fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(gpui_kit::SharedString::from(id.to_owned()), cx);
    })
    .unwrap();
    cx.run_until_parked();
}
fn visible(cx: &mut TestAppContext, window: AnyWindowHandle, expected: &str) -> bool {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        texts(window)
            .iter()
            .any(|text| text.visible() && text.text() == expected)
    })
    .unwrap()
}
fn wait_text(cx: &mut TestAppContext, window: AnyWindowHandle, expected: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if visible(cx, window, expected) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {expected:?}"
        );
        std::thread::yield_now();
    }
}
fn seed(store: &Store, profile: Profile) {
    store
        .save(&Config {
            profiles: vec![profile],
            ..Default::default()
        })
        .unwrap();
}

#[gpui_kit::test]
fn empty_state_keyboard_escape_and_theme_persist(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let window = open(cx, store.clone(), Fake::default());
    assert!(visible(cx, window, "Create your first profile"));
    cx.update_window(window, |_, window, cx| {
        let button = window.find_by_label("New profile");
        assert_eq!(button.role(), Some(Role::Button));
        assert!(button.visible());
        window.press("tab", cx);
        assert_eq!(window.find("new-profile").focused(), Some(true));
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(visible(cx, window, "Profile name"));
    cx.update_window(window, |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(visible(cx, window, "Create your first profile"));
    click(cx, window, "theme");
    assert_eq!(store.load().unwrap().settings.theme, Theme::Light);
}

#[gpui_kit::test]
fn tabs_do_not_run_and_shutdown_is_independent(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let mut p = Profile::new("Focus").unwrap();
    p.add(Direction::Launch, Action::Delay { ms: 100 }).unwrap();
    p.add(
        Direction::Shutdown,
        Action::SetPlayback {
            endpoint_id: "speakers".into(),
            label: "Speakers".into(),
            volume_percent: None,
        },
    )
    .unwrap();
    seed(&store, p);
    let fake = Fake::default();
    let window = open(cx, store, fake.clone());
    click(cx, window, "tab-shutdown");
    click(cx, window, "tab-launch");
    assert!(fake.log.lock().unwrap().is_empty());
    click(cx, window, "shutdown");
    wait_text(cx, window, "Shutdown completed · 1 step");
    assert_eq!(*fake.log.lock().unwrap(), ["Playback speakers"]);
}

#[gpui_kit::test]
fn skip_is_consumed_once_and_removed_step_cannot_leave_stale_skip(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let mut p = Profile::new("Focus").unwrap();
    let first = p.add(Direction::Launch, Action::Delay { ms: 100 }).unwrap();
    let second = p.add(Direction::Launch, Action::Delay { ms: 200 }).unwrap();
    seed(&store, p);
    let fake = Fake::default();
    let window = open(cx, store.clone(), fake.clone());
    click(cx, window, &format!("skip-{first}"));
    click(cx, window, "launch");
    wait_text(cx, window, "Launch completed · 2 steps");
    assert_eq!(*fake.log.lock().unwrap(), ["wait 200"]);
    click(cx, window, "launch");
    wait_text(cx, window, "Launch completed · 2 steps");
    assert_eq!(
        *fake.log.lock().unwrap(),
        ["wait 200", "wait 100", "wait 200"]
    );
    click(cx, window, &format!("skip-{second}"));
    click(cx, window, &format!("menu-{second}"));
    click(cx, window, &format!("remove-{second}"));
    click(cx, window, "save");
    assert_eq!(store.load().unwrap().profiles[0].launch.len(), 1);
    click(cx, window, "launch");
    wait_text(cx, window, "Launch completed · 1 step");
    assert_eq!(fake.log.lock().unwrap().last().unwrap(), "wait 100");
}

fn input(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .unwrap();
    cx.run_until_parked();
}

fn add_device(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kind: &str,
    device: &str,
    volume: Option<&str>,
) {
    click(cx, window, "add-step");
    click(cx, window, kind);
    click(cx, window, &format!("editor-device-{device}"));
    if let Some(value) = volume {
        click(cx, window, "editor-volume");
        input(cx, window, value);
    }
    click(cx, window, "confirm");
}

fn status(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str, expected: &str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let element = window.find(gpui_kit::SharedString::from(id.to_owned()));
        assert!(element.visible());
        assert_eq!(element.role(), Some(Role::Status));
        assert_eq!(element.label(), Some(expected));
    })
    .unwrap();
}

#[gpui_kit::test]
fn e1_live_stream_created_in_ui_matches_cli_and_engine_after_reopen(cx: &mut TestAppContext) {
    #[cfg(windows)]
    {
        // The GPUI test context has no production asset source. Exercise the
        // bundle separately so this EXE can verify it after relocation.
        let icon = gpui_kit::assets::Assets::get("icons/plus.svg").expect("New profile icon");
        assert!(icon.data.starts_with(b"<svg"));
    }
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().join("Launchy"));
    let fake = Fake::default();
    let window = open(cx, store.clone(), fake.clone());
    assert!(visible(cx, window, "Create your first profile"));
    click(cx, window, "new-profile");
    input(cx, window, "Live stream");
    click(cx, window, "confirm");

    add_device(cx, window, "editor-playback", "hp", Some("35"));
    add_device(cx, window, "editor-recording", "usb", None);
    click(cx, window, "add-step");
    click(cx, window, r"editor-app-C:\Apps\OBS.exe");
    click(cx, window, "editor-wait-window");
    click(cx, window, "confirm");
    click(cx, window, "add-step");
    click(cx, window, "editor-delay");
    click(cx, window, "confirm");
    click(cx, window, "add-step");
    click(cx, window, r"editor-app-C:\Apps\Chat.exe");
    click(cx, window, "confirm");
    click(cx, window, "tab-shutdown");
    add_device(cx, window, "editor-playback", "sp", None);
    add_device(cx, window, "editor-recording", "desk", Some("0"));

    let profile = store.load().unwrap().profiles.remove(0);
    assert_eq!(profile.name, "Live stream");
    assert_eq!(profile.launch.len(), 5);
    assert_eq!(profile.shutdown.len(), 4);
    assert!(
        matches!(&profile.launch[0].action, Action::SetPlayback { endpoint_id, volume_percent: Some(35), .. } if endpoint_id == "hp")
    );
    assert!(
        matches!(&profile.launch[1].action, Action::SetRecording { endpoint_id, .. } if endpoint_id == "usb")
    );
    assert!(
        matches!(&profile.launch[2].action, Action::StartApp { path, if_running: IfRunning::Skip, wait: Wait::Window(30_000) } if path == r"C:\Apps\OBS.exe")
    );
    assert!(matches!(
        &profile.launch[3].action,
        Action::Delay { ms: 2000 }
    ));
    assert!(
        matches!(&profile.launch[4].action, Action::StartApp { path, wait: Wait::None, .. } if path == r"C:\Apps\Chat.exe")
    );
    let chat = profile.launch[4].id;
    click(cx, window, "tab-launch");
    click(cx, window, &format!("skip-{chat}"));
    click(cx, window, "launch");
    wait_text(cx, window, "Launch completed · 5 steps");
    for step in &profile.launch {
        status(
            cx,
            window,
            &format!("state-{}", step.id),
            if step.id == chat { "Skipped" } else { "Done" },
        );
    }
    let launch_log = fake.log.lock().unwrap().clone();
    assert_eq!(&launch_log[..2], ["Playback hp 35%", "Recording usb"]);
    let mut engine = Fake::default();
    let mut audio = engine.clone();
    let mut processes = engine.clone();
    let report = launchy_core::run(
        &profile,
        Direction::Launch,
        &HashSet::from([chat]),
        &mut Ports {
            audio: &mut audio,
            processes: &mut processes,
            clock: &mut engine,
        },
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        report
            .steps
            .iter()
            .map(|(_, result)| result.clone())
            .collect::<Vec<_>>(),
        vec![
            Outcome::Done,
            Outcome::Done,
            Outcome::Done,
            Outcome::Done,
            Outcome::Skipped
        ]
    );
    assert_eq!(*engine.log.lock().unwrap(), launch_log);

    cx.update_window(window, |_, window, cx| window.press("ctrl-w", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(
        cx.update_window(window, |_, _, _| ()).is_err(),
        "first UI must be closed"
    );
    let cli = std::env::var_os("LAUNCHY_TEST_CLI").map_or_else(
        || {
            let desktop = std::path::Path::new(env!("CARGO_BIN_EXE_launchy-desktop"));
            let cli = desktop.with_file_name(format!("launchy{}", std::env::consts::EXE_SUFFIX));
            if !cli.exists() {
                assert!(
                    Command::new(env!("CARGO"))
                        .args(["build", "--locked", "-p", "launchy-cli"])
                        .status()
                        .unwrap()
                        .success()
                );
            }
            cli
        },
        std::path::PathBuf::from,
    );
    let output = Command::new(cli)
        .env("LOCALAPPDATA", dir.path())
        .arg("show")
        .arg(profile.id.to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut expected = format!("{}  Live stream\n", profile.id);
    for (title, steps, labels) in [
        (
            "Launch",
            &profile.launch,
            &[
                "Set playback: Headphones · 35%",
                "Set recording: USB Mic",
                "Start app: OBS.exe",
                "Delay: 2000 ms",
                "Start app: Chat.exe",
            ][..],
        ),
        (
            "Shutdown",
            &profile.shutdown,
            &[
                "Close app: OBS.exe",
                "Close app: Chat.exe",
                "Set playback: Speakers",
                "Set recording: Desk Mic · 0%",
            ][..],
        ),
    ] {
        expected.push_str(&format!("{title}:\n"));
        for (index, step) in steps.iter().enumerate() {
            let name = labels[index];
            expected.push_str(&format!("  {}. {}  {}\n", index + 1, step.id, name));
        }
    }
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    let opening = cx.update(|cx| {
        open_studio_with(studio_window_options(cx), store, Arc::new(fake.clone()), cx)
    });
    cx.run_until_parked();
    let reopened = support::ready(opening).expect("reopen studio");
    click(cx, reopened, "shutdown");
    wait_text(cx, reopened, "Shutdown completed · 4 steps");
    for step in &profile.shutdown {
        status(cx, reopened, &format!("state-{}", step.id), "Done");
    }
    let shutdown_log = fake.log.lock().unwrap()[launch_log.len()..].to_vec();
    let fresh = Fake::default();
    let mut audio = fresh.clone();
    let mut processes = fresh.clone();
    let mut clock = fresh.clone();
    let report = launchy_core::run(
        &profile,
        Direction::Shutdown,
        &HashSet::new(),
        &mut Ports {
            audio: &mut audio,
            processes: &mut processes,
            clock: &mut clock,
        },
        &mut |_| {},
    )
    .unwrap();
    assert!(
        report
            .steps
            .iter()
            .all(|(_, result)| *result == Outcome::Done)
    );
    assert_eq!(*fresh.log.lock().unwrap(), shutdown_log);
    assert_eq!(
        shutdown_log,
        [
            r"close C:\Apps\OBS.exe",
            r"close C:\Apps\Chat.exe",
            "Playback sp",
            "Recording desk 0%"
        ]
    );
}

#[gpui_kit::test]
fn u3_editor_app_sources_waits_and_separate_device_lists(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    seed(&store, Profile::new("Sources").unwrap());
    let fake = Fake::default();
    let window = open(cx, store.clone(), fake.clone());

    click(cx, window, "add-step");
    input(cx, window, r"C:\Manual.exe");
    click(cx, window, "editor-browse"); // cancellation keeps manual input
    click(cx, window, "editor-start-another");
    click(cx, window, "editor-wait-delay");
    click(cx, window, "confirm");
    assert!(
        matches!(&store.load().unwrap().profiles[0].launch[0].action,
        Action::StartApp { path, if_running: IfRunning::StartAnother, wait: Wait::Delay(2000) } if path == r"C:\Manual.exe")
    );

    *fake.browse.lock().unwrap() = Some(r"C:\Browsed.exe".into());
    click(cx, window, "add-step");
    click(cx, window, "editor-browse");
    click(cx, window, "confirm");
    assert!(
        matches!(&store.load().unwrap().profiles[0].launch[1].action,
        Action::StartApp { path, .. } if path == r"C:\Browsed.exe")
    );
    click(cx, window, "add-step");
    click(cx, window, r"editor-app-C:\Apps\OBS.exe");
    click(cx, window, "editor-wait-window");
    click(cx, window, "confirm");
    assert!(
        matches!(&store.load().unwrap().profiles[0].launch[2].action,
        Action::StartApp { path, wait: Wait::Window(30_000), .. } if path == r"C:\Apps\OBS.exe")
    );

    click(cx, window, "add-step");
    click(cx, window, "editor-playback");
    click(cx, window, "editor-device-hp");
    assert!(visible(cx, window, "Selected: Headphones"));
    click(cx, window, "editor-volume");
    input(cx, window, "101");
    click(cx, window, "confirm");
    assert_eq!(store.load().unwrap().profiles[0].launch.len(), 3);
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        w.click("editor-refresh", cx);
        w.press("ctrl-w", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        cx.update_window(window, |_, w, cx| {
            w.render_frame(cx);
            w.try_find("discard").is_some()
        })
        .unwrap()
    );
    click(cx, window, "cancel");
    assert!(!visible(cx, window, "Loading devices…"));
    assert!(visible(cx, window, "Selected: Headphones"));
    click(cx, window, "editor-recording");
    click(cx, window, "editor-device-usb");
    assert!(visible(cx, window, "Selected: USB Mic"));
    fake.missing_mic.store(true, Ordering::SeqCst);
    click(cx, window, "editor-refresh");
    assert!(visible(
        cx,
        window,
        "USB Mic is unavailable. Reconnect it or choose another device."
    ));
    click(cx, window, "editor-device-desk");
    assert!(visible(cx, window, "Selected: Desk Mic"));
    click(cx, window, "editor-playback");
    assert!(visible(cx, window, "Selected: Headphones"));
    // Queue competing discovery requests before pumping their completions.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("editor-recording", cx);
        window.click("editor-playback", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(visible(cx, window, "Selected: Headphones"));
    click(cx, window, "editor-recording");
    assert!(visible(cx, window, "Selected: Desk Mic"));
    click(cx, window, "confirm");
    assert!(
        matches!(&store.load().unwrap().profiles[0].launch[3].action,
        Action::SetRecording { endpoint_id, volume_percent: None, .. } if endpoint_id == "desk")
    );
    let id = store.load().unwrap().profiles[0].launch[3].id;
    let edit = |cx: &mut TestAppContext| {
        click(cx, window, &format!("menu-{id}"));
        click(cx, window, &format!("edit-{id}"));
    };
    edit(cx);
    click(cx, window, "editor-volume");
    input(cx, window, "100");
    click(cx, window, "editor-refresh");
    click(cx, window, "confirm");
    edit(cx);
    click(cx, window, "confirm");
    assert!(matches!(
        store.load().unwrap().profiles[0].launch[3].action,
        Action::SetRecording {
            volume_percent: Some(100),
            ..
        }
    ));
    edit(cx);
    click(cx, window, "editor-volume");
    cx.update_window(window, |_, w, cx| {
        w.press("ctrl-a", cx);
        w.press("backspace", cx);
    })
    .unwrap();
    click(cx, window, "confirm");
    assert!(matches!(
        store.load().unwrap().profiles[0].launch[3].action,
        Action::SetRecording {
            volume_percent: None,
            ..
        }
    ));
}
