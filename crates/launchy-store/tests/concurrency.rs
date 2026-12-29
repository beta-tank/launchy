use launchy_core::*;
use launchy_store::{Config, Error, Store};
use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const DEADLINE: Duration = Duration::from_secs(8);

struct Holder(Child);
impl Drop for Holder {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
fn lock_holder() {
    let Some(dir) = std::env::var_os("LAUNCHY_CHILD_TEST_LOCK") else {
        return;
    };
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(std::path::PathBuf::from(dir).join("run.lock"))
        .unwrap();
    file.try_lock().unwrap();
    println!("LOCKED");
    std::io::stdout().flush().unwrap();
    let mut input = String::new();
    std::io::stdin().read_line(&mut input).unwrap();
    if input.trim() == "exit" {
        // Bypass destructors; the OS must release the held lock.
        std::process::exit(17);
    }
}

#[test]
fn os_releases_lock_after_process_exit() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let profile = Profile::new("Lock").unwrap();
    let id = profile.id;
    store
        .save(&Config {
            profiles: vec![profile],
            ..Config::default()
        })
        .unwrap();
    let attempt = move |store: Store| {
        store.run(
            id,
            Direction::Launch,
            &Default::default(),
            None,
            None,
            &mut |_| panic!(),
        )
    };
    for abrupt in [false, true] {
        let mut child = Holder(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "lock_holder", "--nocapture"])
                .env("LAUNCHY_CHILD_TEST_LOCK", dir.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let reader = BufReader::new(child.0.stdout.take().unwrap());
        let (send, ready) = mpsc::channel();
        std::thread::spawn(move || {
            for line in reader.lines() {
                if line.unwrap().contains("LOCKED") {
                    let _ = send.send(());
                    // Keep draining libtest output until the holder exits.
                }
            }
        });
        ready
            .recv_timeout(DEADLINE)
            .expect("holder did not lock run.lock");
        let start = Instant::now();
        let (send, receive) = mpsc::channel();
        let competitor = store.clone();
        std::thread::spawn(move || {
            let _ = send.send(attempt(competitor));
        });
        assert!(matches!(
            receive.recv_timeout(DEADLINE),
            Ok(Err(Error::Busy))
        ));
        assert!(start.elapsed() < Duration::from_secs(1));
        writeln!(
            child.0.stdin.take().unwrap(),
            "{}",
            if abrupt { "exit" } else { "return" }
        )
        .unwrap();
        let end = Instant::now() + DEADLINE;
        while child.0.try_wait().unwrap().is_none() {
            assert!(Instant::now() < end, "holder did not exit");
            std::thread::yield_now();
        }
        assert_eq!(
            child.0.wait().unwrap().code(),
            Some(if abrupt { 17 } else { 0 })
        );
        assert!(matches!(
            attempt(store.clone()),
            Err(Error::UnsupportedPlatform)
        ));
    }
}
