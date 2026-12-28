#[cfg(windows)]
#[path = "../../launchy-windows/tests/helper/mod.rs"]
mod helper;

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use helper::{Fixture, Mode, bounded_output, run_if_helper, wait_for_file};
    use launchy_core::{Action, Direction, IfRunning, Processes, Profile, Wait};
    use launchy_store::{Config, Store};
    use launchy_windows::WindowsProcesses;
    use std::{
        fs,
        os::windows::process::CommandExt,
        path::Path,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    if run_if_helper() {
        return;
    }
    let packaged = std::env::var_os("LAUNCHY_PACKAGED_CLI");
    let cli = packaged
        .as_deref()
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_launchy").as_ref());
    assert!(Path::new(cli).is_absolute() && Path::new(cli).is_file());
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().join("Launchy"));
    let target = Fixture::new(Mode::Normal).unwrap();
    let other = Fixture::new(Mode::Normal).unwrap();
    let path = target.exe.to_str().unwrap();
    let junction = root.path().join("helper junction");
    let link = bounded_output(
        Command::new("cmd.exe")
            .args(["/D", "/V:OFF", "/C"])
            .raw_arg(r#"mklink /J "%LAUNCHY_TEST_LINK%" "%LAUNCHY_TEST_TARGET%""#)
            .env("LAUNCHY_TEST_LINK", &junction)
            .env("LAUNCHY_TEST_TARGET", target.dir())
            .stdin(Stdio::null()),
        Duration::from_secs(15),
    )
    .expect("run mklink /J");
    assert!(link.status.success(), "mklink /J: {link:?}");
    let alias = junction.join(target.exe.file_name().unwrap());
    assert!(target.matches_image(&alias));
    let alias = alias.to_str().unwrap();
    let mut bystander = other.spawn().unwrap();
    let deadline = || Instant::now() + Duration::from_secs(15);
    wait_for_file(&other.ready(bystander.0.id()), deadline()).unwrap();
    let mut profile = Profile::new("K2").unwrap();
    let step = profile
        .add(
            Direction::Launch,
            Action::StartApp {
                path: path.into(),
                if_running: IfRunning::Skip,
                wait: Wait::Window(12000),
            },
        )
        .unwrap();
    let shutdown_step = profile.shutdown[0].id;
    let invoke = |cmd: &str, expected: &str| {
        let out = bounded_output(
            Command::new(cli)
                .args([cmd, &profile.id.to_string()])
                .env("LOCALAPPDATA", root.path())
                .stdin(Stdio::null()),
            Duration::from_secs(25),
        )
        .unwrap_or_else(|error| panic!("{cmd}: {error}"));
        assert!(out.status.success(), "{cmd}: {out:?}");
        assert!(out.stderr.is_empty(), "{cmd}: {out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(!stdout.contains("HELPER_STDOUT"), "{cmd}: {stdout}");
        let id = if cmd == "launch" { step } else { shutdown_step };
        let line = format!("{id}  {expected}");
        assert!(
            stdout.lines().eq([line.as_str(), "Finished: 0 failed"]),
            "{cmd}: {stdout}"
        );
    };
    let mut config = store
        .save(&Config {
            profiles: vec![profile.clone()],
            ..Config::default()
        })
        .unwrap();
    let pids = || {
        fs::read_dir(target.dir())
            .unwrap()
            .filter_map(|file| {
                file.unwrap()
                    .file_name()
                    .to_str()?
                    .strip_suffix(".started")?
                    .parse::<u32>()
                    .ok()
            })
            .collect::<Vec<_>>()
    };
    let assert_running = |expected_target| {
        let paths = WindowsProcesses::default().running().unwrap();
        let count = |fixture: &Fixture| {
            paths
                .iter()
                .filter(|path| fixture.matches_image(Path::new(path.as_str())))
                .count()
        };
        assert_eq!(count(&target), expected_target, "running(): {paths:?}");
        assert_eq!(count(&other), 1, "running(): {paths:?}");
    };
    assert_running(0);
    invoke("launch", "Done");
    let mut running = target.processes().unwrap();
    assert_eq!(running.len(), 1);
    let first = running.pop().unwrap();
    assert_eq!(pids(), [first.pid]);
    wait_for_file(&target.ready(first.pid), deadline()).unwrap();
    assert_eq!(first.exit_code().unwrap(), None);
    config.profiles[0]
        .edit(
            Direction::Launch,
            step,
            Action::StartApp {
                path: alias.into(),
                if_running: IfRunning::Skip,
                wait: Wait::Window(12000),
            },
        )
        .unwrap();
    config = store.save(&config).unwrap();
    invoke("launch", "AlreadySatisfied");
    assert_eq!(pids(), [first.pid]);
    assert_eq!(first.exit_code().unwrap(), None);
    assert_running(1);
    config.profiles[0]
        .edit(
            Direction::Launch,
            step,
            Action::StartApp {
                path: alias.into(),
                if_running: IfRunning::StartAnother,
                wait: Wait::Window(12000),
            },
        )
        .unwrap();
    store.save(&config).unwrap();
    invoke("launch", "Done");
    let running = target.processes().unwrap();
    assert_eq!(running.len(), 2);
    let second = running
        .into_iter()
        .find(|process| process.pid != first.pid)
        .unwrap();
    let mut started = pids();
    started.sort_unstable();
    let mut expected = [first.pid, second.pid];
    expected.sort_unstable();
    assert_eq!(started, expected);
    wait_for_file(&target.ready(second.pid), deadline()).unwrap();
    assert_eq!(first.exit_code().unwrap(), None);
    assert_eq!(second.exit_code().unwrap(), None);
    let mut manual = target.spawn().unwrap();
    let manual_pid = manual.0.id();
    wait_for_file(&target.ready(manual_pid), deadline()).unwrap();
    assert_running(1);
    invoke("shutdown", "Done");
    let mut started = pids();
    started.sort_unstable();
    let mut expected = [first.pid, second.pid, manual_pid];
    expected.sort_unstable();
    assert_eq!(started, expected);
    for pid in expected {
        assert!(target.exited(pid).is_file());
    }
    assert_eq!(first.exit_code().unwrap(), Some(0), "first CLI helper");
    assert_eq!(second.exit_code().unwrap(), Some(0), "second CLI helper");
    assert!(manual.0.try_wait().unwrap().unwrap().success());
    assert_running(0);
    invoke("shutdown", "AlreadySatisfied");
    assert!(bystander.0.try_wait().unwrap().is_none());
    println!("K2 and P2 passed");
    if packaged.is_some() {
        println!("Packaged K2 passed: {}", Path::new(cli).display());
    }
    p3();
}

#[cfg(windows)]
fn p3() {
    use helper::{Fixture, Mode, wait_for_file};
    use launchy_core::{
        Action, Change, Code, Direction, Failure, IfRunning, Outcome, Ports, Processes, Profile,
        Wait, run,
    };
    use launchy_windows::{SystemClock, WindowsAudio, WindowsProcesses};
    use std::time::{Duration, Instant};
    for mode in [Mode::Delayed, Mode::Refuse, Mode::NoWindow] {
        let fixture = Fixture::new(mode).unwrap();
        let mut helper = fixture.spawn().unwrap();
        let pid = helper.0.id();
        let deadline = Instant::now() + Duration::from_secs(12);
        wait_for_file(&fixture.started(pid), deadline).unwrap();
        let path = fixture.exe.to_str().unwrap();
        let mut apps = WindowsProcesses::default();
        assert_eq!(apps.start(path, false).unwrap(), Change::AlreadySatisfied);
        if matches!(mode, Mode::Delayed) {
            assert!(!apps.window_ready().unwrap());
            std::fs::write(fixture.dir().join("show"), b"ready").unwrap();
        }
        wait_for_file(&fixture.ready(pid), deadline).unwrap();
        assert_eq!(
            apps.window_ready().unwrap(),
            !matches!(mode, Mode::NoWindow)
        );
        if matches!(mode, Mode::NoWindow) {
            let mut profile = Profile::new("No window").unwrap();
            let step = profile
                .add(
                    Direction::Launch,
                    Action::StartApp {
                        path: path.into(),
                        if_running: IfRunning::Skip,
                        wait: Wait::Window(1000),
                    },
                )
                .unwrap();
            let report = run(
                &profile,
                Direction::Launch,
                &Default::default(),
                &mut Ports {
                    audio: &mut WindowsAudio,
                    processes: &mut apps,
                    clock: &mut SystemClock::default(),
                },
                &mut |_| {},
            )
            .unwrap();
            assert!(
                matches!(
                    report.steps.as_slice(),
                    [(id, Outcome::Failed(Failure { code: Code::Timeout, .. }))] if *id == step
                ),
                "{report:?}"
            );
            assert!(helper.0.try_wait().unwrap().is_none());
        }
        let start = Instant::now();
        let timeout = Duration::from_secs(2);
        let result = apps.close(path, timeout);
        match mode {
            Mode::Delayed => {
                assert_eq!(result.unwrap(), Change::Done);
                assert!(helper.0.try_wait().unwrap().unwrap().success());
            }
            Mode::Refuse => {
                assert_eq!(result.unwrap_err().code, Code::Timeout);
                assert!(start.elapsed() >= timeout);
                wait_for_file(&fixture.close_received(pid), start + Duration::from_secs(5))
                    .expect("refusing helper received WM_CLOSE");
                assert!(helper.0.try_wait().unwrap().is_none());
                assert!(start.elapsed() < Duration::from_secs(5));
            }
            Mode::NoWindow => {
                assert_eq!(result.unwrap_err().code, Code::ProcessError);
                assert!(start.elapsed() >= timeout);
                assert!(helper.0.try_wait().unwrap().is_none());
                assert!(start.elapsed() < Duration::from_secs(5));
            }
            Mode::Normal => unreachable!(),
        }
    }
    close_during_window_creation();
    println!("P3 passed");
}

#[cfg(windows)]
fn close_during_window_creation() {
    use helper::{Fixture, Mode, wait_for_file};
    use launchy_core::{Change, Processes};
    use launchy_windows::WindowsProcesses;
    use std::time::{Duration, Instant};

    let fixture = Fixture::new(Mode::Normal).unwrap();
    let mut first = fixture.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(12);
    wait_for_file(&fixture.ready(first.0.id()), deadline).unwrap();
    // Each process reads the mode once, before signalling startup.
    std::fs::write(fixture.dir().join("mode"), "delayed").unwrap();
    let mut late = fixture.spawn().unwrap();
    wait_for_file(&fixture.started(late.0.id()), deadline).unwrap();
    assert!(!fixture.ready(late.0.id()).exists());

    // The first process exiting proves that Shutdown already enumerated windows.
    // Its sibling can only receive WM_CLOSE if Shutdown enumerates them again.
    let exited = fixture.exited(first.0.id());
    let path = fixture.exe.to_str().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            wait_for_file(&exited, deadline).unwrap();
            std::fs::write(fixture.dir().join("show"), "ready").unwrap();
        });
        let result = WindowsProcesses::default().close(path, Duration::from_secs(10));
        assert_eq!(result.unwrap(), Change::Done);
    });
    assert!(fixture.ready(late.0.id()).is_file());
    for child in [&mut first, &mut late] {
        assert!(child.0.try_wait().unwrap().unwrap().success());
        assert!(fixture.exited(child.0.id()).is_file());
    }
}
