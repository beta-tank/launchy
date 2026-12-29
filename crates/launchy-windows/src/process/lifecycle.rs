use launchy_core::{Change, Code, Failure, Processes, validate_path};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(50);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct AppPath(pub String);

impl AppPath {
    pub fn parse(path: &str) -> Result<Self, Failure> {
        validate_path(path).map_err(|error| Failure::new(Code::ProcessError, error.0))?;
        let mut path = path
            .strip_prefix(r"\\?\")
            .unwrap_or(path)
            .replace('/', "\\");
        // Drive letters are ASCII and case-insensitive independently of the file system.
        path[..1].make_ascii_uppercase();
        Ok(Self(path))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Scope {
    pub sid: Vec<u8>,
    pub session: u32,
}

#[derive(Clone)]
pub(super) struct Image<P> {
    pub pid: u32,
    pub path: AppPath,
    pub scope: Option<Scope>,
    pub process: P,
}

pub(super) struct Candidate<P> {
    pub pid: u32,
    pub process: P,
}

pub(super) struct Window<W> {
    pub pid: u32,
    pub handle: W,
}

pub(super) trait System {
    type Process;
    type Window: Copy;

    fn scope(&mut self) -> Result<Scope, Failure>;
    fn images(&mut self) -> Result<Vec<Image<Self::Process>>, Failure>;
    fn spawn(&mut self, path: &AppPath) -> Result<Candidate<Self::Process>, Failure>;
    fn same_path(&self, left: &AppPath, right: &AppPath) -> bool;
    fn resolved(&self, _path: &AppPath) -> Option<AppPath> {
        None
    }
    fn alive(&mut self, process: &Self::Process) -> Result<bool, Failure>;
    fn windows(&mut self) -> Result<Vec<Window<Self::Window>>, Failure>;
    fn window_owner(&mut self, window: Self::Window) -> Option<u32>;
    fn post_close(&mut self, window: Self::Window, expected_pid: u32) -> Result<bool, Failure>;
    fn now(&self) -> Duration;
    fn sleep(&mut self, duration: Duration);
}

pub(super) struct Adapter<S: System> {
    pub system: S,
    candidates: Vec<Candidate<S::Process>>,
}

impl<S: System> Adapter<S> {
    pub fn new(system: S) -> Self {
        Self {
            system,
            candidates: Vec::new(),
        }
    }

    fn scoped_images(&mut self) -> Result<Vec<Image<S::Process>>, Failure> {
        let scope = self.system.scope()?;
        let mut images = self.system.images()?;
        images.retain(|image| image.scope.as_ref() == Some(&scope));
        Ok(images)
    }

    fn matches(&mut self, path: &AppPath) -> Result<Vec<Candidate<S::Process>>, Failure> {
        let resolved = self.system.resolved(path);
        Ok(self
            .scoped_images()?
            .into_iter()
            .filter(|image| {
                self.system.same_path(path, &image.path)
                    || resolved
                        .as_ref()
                        .is_some_and(|target| self.system.same_path(target, &image.path))
            })
            .map(|image| Candidate {
                pid: image.pid,
                process: image.process,
            })
            .collect())
    }
}

impl<S: System> Processes for Adapter<S> {
    fn running(&mut self) -> Result<Vec<String>, Failure> {
        let mut images = self.scoped_images()?;
        images.sort_by(|left, right| left.path.0.cmp(&right.path.0));
        let mut paths = Vec::new();
        for image in images {
            if self.system.alive(&image.process).unwrap_or(false)
                && !paths
                    .iter()
                    .any(|path| self.system.same_path(path, &image.path))
            {
                paths.push(image.path);
            }
        }
        Ok(paths.into_iter().map(|path| path.0).collect())
    }

    fn start(&mut self, path: &str, another: bool) -> Result<Change, Failure> {
        self.candidates.clear();
        let path = AppPath::parse(path)?;
        if !another {
            let mut failure = None;
            for candidate in self.matches(&path)? {
                match self.system.alive(&candidate.process) {
                    Ok(true) => self.candidates.push(candidate),
                    Ok(false) => {}
                    Err(error) => {
                        failure.get_or_insert(error);
                    }
                }
            }
            if !self.candidates.is_empty() {
                return Ok(Change::AlreadySatisfied);
            }
            if let Some(error) = failure {
                return Err(error);
            }
        }
        self.candidates.push(self.system.spawn(&path)?);
        Ok(Change::Done)
    }

    fn window_ready(&mut self) -> Result<bool, Failure> {
        let windows = self.system.windows()?;
        let mut live = false;
        let mut failure = None;
        self.candidates
            .retain(|candidate| match self.system.alive(&candidate.process) {
                Ok(true) => {
                    live = true;
                    true
                }
                Ok(false) => false,
                Err(error) => {
                    failure.get_or_insert(error);
                    false
                }
            });
        for candidate in &self.candidates {
            for window in windows.iter().filter(|window| window.pid == candidate.pid) {
                if self.system.window_owner(window.handle) == Some(candidate.pid)
                    && self.system.alive(&candidate.process)?
                {
                    return Ok(true);
                }
            }
        }
        if live {
            return Ok(false);
        }
        Err(failure.unwrap_or_else(|| {
            Failure::new(
                Code::ProcessExited,
                "The application exited before its window appeared. Try using a fixed delay.",
            )
        }))
    }

    fn close(&mut self, path: &str, timeout: Duration) -> Result<Change, Failure> {
        self.candidates.clear();
        let start = self.system.now();
        let deadline = start.saturating_add(timeout);
        let path = AppPath::parse(path)?;
        let mut targets: Vec<_> = self
            .matches(&path)?
            .into_iter()
            .map(|candidate| CloseTarget {
                candidate,
                sent: false,
            })
            .collect();
        let mut was_running = false;
        let mut failure = None;
        loop {
            targets.retain(
                |target| match self.system.alive(&target.candidate.process) {
                    Ok(alive) => alive,
                    Err(error) => {
                        failure.get_or_insert(error);
                        false
                    }
                },
            );
            if targets.is_empty() {
                return failure.map_or(
                    Ok(if was_running {
                        Change::Done
                    } else {
                        Change::AlreadySatisfied
                    }),
                    Err,
                );
            }
            was_running = true;
            if self.system.now() < deadline && targets.iter().any(|target| !target.sent) {
                let windows = self.system.windows();
                targets.retain_mut(|target| {
                    if target.sent {
                        return true;
                    }
                    let result = match &windows {
                        Ok(windows) => request_close(&mut self.system, target, windows, deadline),
                        Err(error) => Err(error.clone()),
                    };
                    match result {
                        Ok(()) => true,
                        Err(error) => {
                            failure.get_or_insert(error);
                            target.sent
                        }
                    }
                });
            }
            if targets.is_empty() {
                return failure.map_or(Ok(Change::Done), Err);
            }
            let remaining = timeout.saturating_sub(self.system.now().saturating_sub(start));
            if remaining.is_zero() {
                for target in targets {
                    match self.system.alive(&target.candidate.process) {
                        Ok(true) => {
                            failure.get_or_insert_with(|| {
                                if target.sent {
                                    Failure::new(
                                        Code::Timeout,
                                        "The application did not exit in time. Check for a save prompt.",
                                    )
                                } else {
                                    Failure::new(
                                        Code::ProcessError,
                                        "The running application has no visible window to close.",
                                    )
                                }
                            });
                        }
                        Ok(false) => {}
                        Err(error) => {
                            failure.get_or_insert(error);
                        }
                    }
                }
                return failure.map_or(Ok(Change::Done), Err);
            }
            self.system.sleep(POLL.min(remaining));
        }
    }
}

struct CloseTarget<P> {
    candidate: Candidate<P>,
    sent: bool,
}

fn request_close<S: System>(
    system: &mut S,
    target: &mut CloseTarget<S::Process>,
    windows: &[Window<S::Window>],
    deadline: Duration,
) -> Result<(), Failure> {
    let candidate = &target.candidate;
    let mut failure = None;
    for window in windows.iter().filter(|window| window.pid == candidate.pid) {
        if !system.alive(&candidate.process)? {
            break;
        }
        if system.window_owner(window.handle) != Some(candidate.pid) {
            continue;
        }
        if system.now() >= deadline {
            failure.get_or_insert_with(|| {
                Failure::new(
                    Code::Timeout,
                    "Timed out identifying application windows. Try closing the app manually.",
                )
            });
            break;
        }
        match system.post_close(window.handle, candidate.pid) {
            Ok(sent) => target.sent |= sent,
            Err(error) => {
                if !system.alive(&candidate.process)? {
                    break;
                }
                if system.window_owner(window.handle) == Some(candidate.pid) {
                    failure.get_or_insert(error);
                }
            }
        }
    }
    failure.map_or(Ok(()), Err)
}
