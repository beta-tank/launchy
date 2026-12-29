use std::process::{Command, Stdio};

fn cli() -> Command {
    Command::new(
        std::env::var_os("LAUNCHY_TEST_CLI")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_launchy").into()),
    )
}

fn run(argument: &str) -> std::process::Output {
    cli()
        .env_remove("LOCALAPPDATA")
        .arg(argument)
        .stdin(Stdio::null())
        .output()
        .expect("launchy should start")
}

#[test]
fn documented_example_identifies_targets_without_disclosing_paths_or_endpoint_ids() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Launchy");
    std::fs::create_dir(&root).unwrap();
    let json = include_str!("../../../docs/config.md")
        .split("```")
        .nth(1)
        .unwrap()
        .strip_prefix("json")
        .unwrap();
    std::fs::write(root.join("config.json"), json).unwrap();
    let output = cli()
        .env("LOCALAPPDATA", dir.path())
        .args(["show", "11111111-1111-4111-8111-111111111111"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("App.exe") && text.contains("Example speakers · 35%"));
    assert!(!text.contains("example-output-id") && !text.contains("C:\\"));
}

#[test]
fn help_describes_the_cli_on_stdout() {
    let output = run("--help");

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).expect("help should be UTF-8");
    for expected in ["launchy", "list", "show", "launch", "shutdown", "--skip"] {
        assert!(stdout.contains(expected), "help is missing {expected}");
    }
}

#[test]
fn version_reports_the_package_version_on_stdout() {
    let output = run("--version");

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).expect("version should be UTF-8"),
        format!("launchy {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn unknown_option_is_a_syntax_error() {
    let output = run("--not-an-option");

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(!output.stderr.is_empty());
}

#[test]
fn commands_report_results_and_reject_invalid_input() {
    use launchy_core::{Action, Direction, Profile};
    use launchy_store::{Config, Store};

    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().join("Launchy"));
    let mut profile = Profile::new("Example").unwrap();
    let step = profile
        .add(Direction::Launch, Action::Delay { ms: 1 })
        .unwrap();
    let id = profile.id;
    let mut config = Config::default();
    config.profiles.push(profile);
    store.save(&config).unwrap();
    let invoke = |args: &[&str]| {
        cli()
            .env("LOCALAPPDATA", dir.path())
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let id = id.to_string();
    let step = step.to_string();
    let list = invoke(&["list"]);
    assert_eq!(list.status.code(), Some(0));
    assert!(String::from_utf8(list.stdout).unwrap().contains(&id));
    let show = invoke(&["show", &id]);
    let text = String::from_utf8(show.stdout).unwrap();
    assert_eq!(show.status.code(), Some(0));
    assert!(text.contains(&step) && text.contains("Delay") && text.contains("Shutdown"));
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.path().join("Launchy").join("run.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let busy = invoke(&["launch", &id]);
    assert_eq!(busy.status.code(), Some(3));
    assert!(busy.stdout.is_empty());
    assert!(!busy.stderr.is_empty());
    drop(lock);
    for args in [
        vec!["show", "invalid"],
        vec!["show", "00000000-0000-0000-0000-000000000000"],
        vec![
            "launch",
            &id,
            "--skip",
            "00000000-0000-0000-0000-000000000000",
        ],
        vec!["list", "extra"],
    ] {
        let output = invoke(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
    #[cfg(not(windows))]
    assert_eq!(
        invoke(&["launch", &id, "--skip", &step]).status.code(),
        Some(4)
    );
    #[cfg(windows)]
    {
        let output = invoke(&["launch", &id, "--skip", &step, "--skip", &step]);
        assert_eq!(output.status.code(), Some(0));
        assert!(
            String::from_utf8(output.stdout)
                .unwrap()
                .contains("Skipped")
        );
        assert!(output.stderr.is_empty());
    }
    std::fs::write(store.path(), b"broken").unwrap();
    let output = invoke(&["list"]);
    assert_eq!(output.status.code(), Some(4));
    assert!(output.stdout.is_empty());
    assert!(!output.stderr.is_empty());
}
