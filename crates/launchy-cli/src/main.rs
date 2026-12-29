use std::{collections::HashSet, ffi::OsString, process::ExitCode};

use launchy_core::{Action, Direction, Outcome, Ports, Uuid};
use launchy_store::{Error, Store};

const HELP: &str = "Launchy — profile launcher\n\nUsage:\n  launchy list\n  launchy show <profile-uuid>\n  launchy launch <profile-uuid> [--skip <step-uuid>]...\n  launchy shutdown <profile-uuid> [--skip <step-uuid>]...\n  launchy --help\n  launchy --version\n";

#[derive(Debug)]
enum Command {
    Help,
    Version,
    List,
    Show(Uuid),
    Run(Uuid, Direction, HashSet<Uuid>),
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let args: Vec<String> = args
        .into_iter()
        .map(|s| {
            s.into_string()
                .map_err(|_| "Arguments must be valid Unicode.".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let invalid = || "Invalid arguments. Use --help for usage.".to_owned();
    let uuid = |s: &str| Uuid::parse_str(s).map_err(|_| format!("Invalid UUID: {s}"));
    match args.as_slice() {
        [s] if s == "--help" => Ok(Command::Help),
        [s] if s == "--version" => Ok(Command::Version),
        [s] if s == "list" => Ok(Command::List),
        [s, id] if s == "show" => Ok(Command::Show(uuid(id)?)),
        [s, id, rest @ ..] if s == "launch" || s == "shutdown" => {
            let (pairs, tail) = rest.as_chunks::<2>();
            if !tail.is_empty() {
                return Err(invalid());
            }
            let mut skip = HashSet::new();
            for pair in pairs {
                if pair[0] != "--skip" {
                    return Err(invalid());
                }
                skip.insert(uuid(&pair[1])?);
            }
            Ok(Command::Run(
                uuid(id)?,
                if s == "launch" {
                    Direction::Launch
                } else {
                    Direction::Shutdown
                },
                skip,
            ))
        }
        _ => Err(invalid()),
    }
}

fn printable(text: &str) -> String {
    text.replace(char::is_control, " ")
}

fn execute(
    command: Command,
    store: &Store,
    ports: Option<&mut Ports<'_>>,
) -> Result<(u8, String, String), (u8, String)> {
    let result = match command {
        Command::Help => (0, HELP.to_owned(), String::new()),
        Command::Version => (
            0,
            format!("launchy {}\n", env!("CARGO_PKG_VERSION")),
            String::new(),
        ),
        Command::List => {
            let config = store.load().map_err(map_error)?;
            let mut out = String::new();
            for profile in config.profiles {
                out.push_str(&format!("{}  {}\n", profile.id, printable(&profile.name)));
            }
            (0, out, String::new())
        }
        Command::Show(id) => {
            let config = store.load().map_err(map_error)?;
            let profile = config
                .profiles
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(|| map_error(Error::InvalidInput))?;
            let mut out = format!("{}  {}\n", profile.id, printable(&profile.name));
            for (title, steps) in [("Launch", &profile.launch), ("Shutdown", &profile.shutdown)] {
                out.push_str(&format!("{title}:\n"));
                for (index, step) in steps.iter().enumerate() {
                    let basename = |path: &String| {
                        path.rsplit(['\\', '/'])
                            .next()
                            .unwrap_or_default()
                            .to_string()
                    };
                    let device = |label: &str, volume: Option<u8>| {
                        let label = printable(label);
                        match volume {
                            Some(value) => format!("{label} · {value}%"),
                            None => label,
                        }
                    };
                    let (name, target) = match &step.action {
                        Action::StartApp { path, .. } => ("Start app", basename(path)),
                        Action::CloseApp { path } => ("Close app", basename(path)),
                        Action::Delay { ms } => ("Delay", format!("{ms} ms")),
                        Action::SetPlayback {
                            label,
                            volume_percent,
                            ..
                        } => ("Set playback", device(label, *volume_percent)),
                        Action::SetRecording {
                            label,
                            volume_percent,
                            ..
                        } => ("Set recording", device(label, *volume_percent)),
                    };
                    out.push_str(&format!("  {}. {}  {name}: {target}\n", index + 1, step.id));
                }
            }
            (0, out, String::new())
        }
        Command::Run(id, direction, skip) => {
            let report = store
                .run(id, direction, &skip, None, ports, &mut |_| {})
                .map_err(map_error)?;
            let mut out = String::new();
            let mut err = String::new();
            for (id, outcome) in &report.steps {
                let label = match outcome {
                    Outcome::Done => "Done",
                    Outcome::AlreadySatisfied => "AlreadySatisfied",
                    Outcome::Skipped => "Skipped",
                    Outcome::NotRun => "NotRun",
                    Outcome::Failed(failure) => {
                        err.push_str(&format!(
                            "Step {id}: {:?}: {}\n",
                            failure.code, failure.message
                        ));
                        "Failed"
                    }
                };
                out.push_str(&format!("{id}  {label}\n"));
            }
            let errors = report.errors();
            out.push_str(&format!("Finished: {errors} failed\n"));
            (u8::from(errors > 0), out, err)
        }
    };
    Ok(result)
}

fn map_error(error: Error) -> (u8, String) {
    let code = match error {
        Error::InvalidInput => 2,
        Error::Busy => 3,
        _ => 4,
    };
    (code, error.to_string())
}

fn main() -> ExitCode {
    let command = match parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    // Help and version do not require a configured data directory.
    if matches!(command, Command::Help | Command::Version) {
        let store = Store::new("");
        let (_, out, _) = execute(command, &store, None).expect("help cannot fail");
        print!("{out}");
        return ExitCode::SUCCESS;
    }
    let store = match Store::local() {
        Ok(store) => store,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(4);
        }
    };
    #[cfg(windows)]
    let result = {
        let mut audio = launchy_windows::WindowsAudio;
        let mut processes = launchy_windows::WindowsProcesses::default();
        let mut clock = launchy_windows::SystemClock::default();
        let mut ports = Ports {
            audio: &mut audio,
            processes: &mut processes,
            clock: &mut clock,
        };
        execute(command, &store, Some(&mut ports))
    };
    #[cfg(not(windows))]
    let result = execute(command, &store, None);
    match result {
        Ok((code, out, err)) => {
            print!("{out}");
            eprint!("{err}");
            ExitCode::from(code)
        }
        Err((code, error)) => {
            eprintln!("{error}");
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use launchy_core::{Audio, Change, Clock, Code, Endpoint, Failure, Flow, Processes, Profile};
    use launchy_store::Config;
    use std::time::Duration;

    struct Fake {
        calls: usize,
    }
    impl Audio for Fake {
        fn endpoints(&mut self, _: Flow) -> Result<Vec<Endpoint>, Failure> {
            panic!("unexpected audio call")
        }
        fn set(&mut self, _: Flow, _: &str, volume_percent: Option<u8>) -> Result<Change, Failure> {
            assert_eq!(volume_percent, Some(40));
            self.calls += 1;
            Err(Failure::new(
                Code::DeviceUnavailable,
                "Select an available device.",
            ))
        }
    }
    impl Processes for Fake {
        fn running(&mut self) -> Result<Vec<String>, Failure> {
            panic!("unexpected process call")
        }
        fn start(&mut self, _: &str, _: bool) -> Result<Change, Failure> {
            panic!("unexpected process call")
        }
        fn window_ready(&mut self) -> Result<bool, Failure> {
            panic!("unexpected process call")
        }
        fn close(&mut self, _: &str, _: Duration) -> Result<Change, Failure> {
            panic!("unexpected process call")
        }
    }
    impl Clock for Fake {
        fn now(&self) -> Duration {
            Duration::ZERO
        }
        fn sleep(&mut self, _: Duration) {
            panic!("unexpected clock call")
        }
    }

    #[test]
    fn run_maps_failures_skips_invalid_ids_and_busy() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let mut profile = Profile::new("Test").unwrap();
        let step = profile
            .add(
                Direction::Launch,
                Action::SetPlayback {
                    endpoint_id: "device".into(),
                    label: "Device".into(),
                    volume_percent: Some(40),
                },
            )
            .unwrap();
        let id = profile.id;
        let mut config = Config::default();
        config.profiles.push(profile);
        store.save(&config).unwrap();
        let mut audio = Fake { calls: 0 };
        let mut processes = Fake { calls: 0 };
        let mut clock = Fake { calls: 0 };
        let mut ports = Ports {
            audio: &mut audio,
            processes: &mut processes,
            clock: &mut clock,
        };
        let command = || Command::Run(id, Direction::Launch, HashSet::new());
        let (code, out, err) = execute(command(), &store, Some(&mut ports)).unwrap();
        assert_eq!(code, 1);
        assert!(out.contains("Failed") && err.contains("DeviceUnavailable"));
        let bad = Command::Run(
            id,
            Direction::Launch,
            [Uuid::new_v4()].into_iter().collect(),
        );
        assert_eq!(execute(bad, &store, Some(&mut ports)).unwrap_err().0, 2);
        let skip = Command::Run(id, Direction::Launch, [step].into_iter().collect());
        let (code, out, _) = execute(skip, &store, Some(&mut ports)).unwrap();
        assert_eq!(code, 0);
        assert!(out.contains("Skipped"));
        let lock = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.path().join("run.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        assert_eq!(
            execute(command(), &store, Some(&mut ports)).unwrap_err().0,
            3
        );
        assert_eq!(audio.calls, 1);
    }

    #[test]
    fn parser_rejects_incomplete_and_unexpected_options() {
        for args in [
            vec!["launch"],
            vec!["list", "extra"],
            vec!["launch", "bad", "--skip"],
            vec!["show", "bad"],
        ] {
            assert!(parse(args.into_iter().map(OsString::from)).is_err());
        }
        let id = Uuid::new_v4().to_string();
        let step = Uuid::new_v4().to_string();
        let args = vec!["launch", &id, "--skip", &step, "--skip", &step];
        assert!(
            matches!(parse(args.into_iter().map(OsString::from)), Ok(Command::Run(_, _, skip)) if skip.len() == 1)
        );
    }
}
