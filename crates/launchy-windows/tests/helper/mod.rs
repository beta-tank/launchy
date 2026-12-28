//! Test-only Win32 process. Include this module in a `harness = false` test and
//! call `run_if_helper()` before running the test's own main.
#![allow(dead_code)]

use std::{
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    mem,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_NO_MORE_FILES, HANDLE, HANDLE_FLAG_INHERIT, HINSTANCE, HWND, LPARAM, LRESULT,
            SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
        },
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            LibraryLoader::GetModuleHandleW,
            Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
                QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, Error, PWSTR, w},
};

const EXE_NAME: &str = "launchy-helper.exe";
const CONTROL_DIR: &str = "LAUNCHY_TEST_HELPER_DIR";
const CLI_TIMEOUT: Duration = Duration::from_secs(25);
pub const READY_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(20);
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(3);
static REFUSE: AtomicBool = AtomicBool::new(false);
static CLOSE_RECEIVED: AtomicBool = AtomicBool::new(false);
static DESTROYED: AtomicBool = AtomicBool::new(false);
static DESTROYED_AFTER_CLOSE: AtomicBool = AtomicBool::new(false);

/// The mode file is shared by instances of one copied executable. Configure it
/// before starting instances; use another `Fixture` for a different mode.
#[derive(Clone, Copy)]
pub enum Mode {
    Normal,
    Delayed,
    Refuse,
    NoWindow,
}

pub struct Fixture {
    dir: tempfile::TempDir,
    pub exe: PathBuf,
    image: PathBuf,
}

impl Fixture {
    pub fn new(mode: Mode) -> io::Result<Self> {
        Self::create(mode, Path::new(""))
    }

    pub fn long_path() -> io::Result<Self> {
        let part = "nested".repeat(24);
        Self::create(Mode::Normal, &Path::new(&part).join(&part))
    }

    fn create(mode: Mode, subdir: &Path) -> io::Result<Self> {
        let dir = tempfile::Builder::new().prefix("launchy окно-").tempdir()?;
        let parent = dir.path().join(subdir);
        fs::create_dir_all(&parent)?;
        let exe = parent.join(EXE_NAME);
        fs::copy(std::env::current_exe()?, &exe)?;
        let image = fs::canonicalize(&exe)?;
        let value = match mode {
            Mode::Normal => "normal",
            Mode::Delayed => "delayed",
            Mode::Refuse => "refuse",
            Mode::NoWindow => "no-window",
        };
        // Keep the control files outside the long EXE path. Pass the exact
        // same directory to the manual helper and through the CLI to its child.
        fs::write(dir.path().join("mode"), value)?;
        Ok(Self { dir, exe, image })
    }

    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    pub fn spawn(&self) -> io::Result<OwnedHelper> {
        self.spawn_manual(&self.exe)
    }

    fn spawn_manual(&self, path: &Path) -> io::Result<OwnedHelper> {
        let child = Command::new(path)
            .env(CONTROL_DIR, self.dir())
            .stdin(Stdio::null())
            .spawn()?;
        Ok(OwnedHelper(child))
    }

    pub fn cli_output(&self, command: &mut Command) -> io::Result<Output> {
        let output = cli_output(command.env(CONTROL_DIR, self.dir()));
        if !matches!(&output, Ok(out) if out.status.success()) {
            self.log_diagnostics();
        }
        output
    }

    pub fn log_diagnostics(&self) {
        // Fail-fast can end a helper without an error file, even before the
        // CLI sees a window. Its stderr is NUL, so include the last phase.
        if let Ok(entries) = fs::read_dir(self.dir()) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .is_some_and(|ext| ext == "error" || ext == "phase")
                {
                    eprintln!("{:?}: {:?}", entry.file_name(), fs::read_to_string(path));
                }
            }
        }
    }

    /// Compare the module path and argv seen inside each ready helper with
    /// Rust's Command given the same canonical executable as Launchy.
    pub fn compare_with_command(&self, pids: &[u32]) -> io::Result<OwnedHelper> {
        let mut reference = self.spawn_manual(&self.image)?;
        let pid = reference.0.id();
        self.wait_ready(pid, || reference.0.try_wait())?;
        let expected = fs::read_to_string(self.started(pid))?;
        for &child in pids {
            assert_eq!(
                fs::read_to_string(self.started(child))?,
                expected,
                "helper {child}"
            );
        }
        Ok(reference)
    }

    pub fn wait_ready<T: std::fmt::Debug>(
        &self,
        pid: u32,
        mut status: impl FnMut() -> io::Result<Option<T>>,
    ) -> io::Result<()> {
        let deadline = Instant::now() + READY_TIMEOUT;
        let ready = self.ready(pid);
        loop {
            let exit = status()?;
            if exit.is_some() || Instant::now() >= deadline {
                let started = fs::read_to_string(self.started(pid));
                let error = fs::read_to_string(self.dir().join(format!("{pid}.error")));
                let phase = fs::read_to_string(self.dir().join(format!("{pid}.phase")));
                return Err(io::Error::new(
                    if exit.is_some() {
                        io::ErrorKind::Other
                    } else {
                        io::ErrorKind::TimedOut
                    },
                    format!(
                        "helper {pid} not ready: exit={exit:?}, phase={phase:?}, ready={:?}, started={started:?}, error={error:?}",
                        marker_exists(&ready)
                    ),
                ));
            }
            if marker_exists(&ready)? {
                return Ok(());
            }
            thread::sleep(POLL);
        }
    }

    pub fn ready(&self, pid: u32) -> PathBuf {
        self.dir().join(format!("{pid}.ready"))
    }

    pub fn started(&self, pid: u32) -> PathBuf {
        self.dir().join(format!("{pid}.started"))
    }

    pub fn exited(&self, pid: u32) -> PathBuf {
        self.dir().join(format!("{pid}.exited"))
    }

    pub fn close_received(&self, pid: u32) -> PathBuf {
        self.dir().join(format!("{pid}.close-received"))
    }

    pub fn matches_image(&self, path: &Path) -> bool {
        path.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(EXE_NAME))
            && fs::canonicalize(path).is_ok_and(|image| image == self.image)
    }

    pub fn processes(&self) -> io::Result<Vec<HelperProcess>> {
        // SAFETY: Win32 returns a new snapshot handle. No process is modified.
        let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })
            .map_err(io::Error::other)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut processes = Vec::new();
        // SAFETY: The snapshot is live and the output struct is initialized with its size.
        let mut next = unsafe { Process32FirstW(raw(&snapshot), &mut entry) };
        loop {
            match next {
                Ok(()) => {
                    let name = entry.szExeFile.split(|&unit| unit == 0).next().unwrap();
                    if OsString::from_wide(name).eq_ignore_ascii_case(EXE_NAME)
                        && let Some(process) = self.open_process(entry.th32ProcessID)
                    {
                        processes.push(process);
                    }
                }
                Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => {
                    return Ok(processes);
                }
                Err(error) => return Err(io::Error::other(error)),
            }
            // SAFETY: The same snapshot and output struct are valid for the next entry.
            next = unsafe { Process32NextW(raw(&snapshot), &mut entry) };
        }
    }

    fn open_process(&self, pid: u32) -> Option<HelperProcess> {
        // SAFETY: Open a non-inheritable handle, then verify the image on that
        // handle before using it. A PID from the snapshot can have been recycled.
        let handle = owned(unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE,
                false,
                pid,
            )
        })
        .ok()?;
        let mut image = vec![0; 32_768];
        let mut len = image.len() as u32;
        // SAFETY: The handle has query rights and the buffer is live and sized in UTF-16 units.
        unsafe {
            QueryFullProcessImageNameW(
                raw(&handle),
                PROCESS_NAME_WIN32,
                PWSTR(image.as_mut_ptr()),
                &mut len,
            )
        }
        .ok()?;
        let path = PathBuf::from(OsString::from_wide(&image[..len as usize]));
        self.matches_image(&path)
            .then_some(HelperProcess { pid, handle })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // A failed CLI invocation may have started a helper before emitting its
        // marker. Find it by the fixture's unique image, independently of Launchy.
        if let Ok(processes) = self.processes() {
            for process in &processes {
                if process.exit_code().ok() == Some(None) {
                    // SAFETY: This handle was verified against our private test image.
                    let _ = unsafe { TerminateProcess(raw(&process.handle), 1) };
                }
            }
            let deadline = Instant::now() + CLEANUP_TIMEOUT;
            for process in &processes {
                let timeout = deadline.saturating_duration_since(Instant::now());
                let _ = process.wait(timeout.as_millis() as u32);
            }
        }
    }
}

pub struct HelperProcess {
    pub pid: u32,
    handle: OwnedHandle,
}

impl HelperProcess {
    pub fn exit_code(&self) -> io::Result<Option<u32>> {
        if !self.wait(0)? {
            return Ok(None);
        }
        let mut code = 0;
        // SAFETY: The handle has query rights and points to the process just observed exiting.
        unsafe { GetExitCodeProcess(raw(&self.handle), &mut code) }.map_err(io::Error::other)?;
        Ok(Some(code))
    }

    fn wait(&self, millis: u32) -> io::Result<bool> {
        // SAFETY: The handle owns a process object with synchronize rights.
        match unsafe { WaitForSingleObject(raw(&self.handle), millis) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

fn owned(result: Result<HANDLE, Error>) -> Result<OwnedHandle, Error> {
    // SAFETY: These Win32 calls return a newly owned handle on success.
    result.map(|handle| unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// Owns only a process started directly by this test. Drop is a last-resort
/// cleanup; never use it for processes discovered by enumeration.
pub struct OwnedHelper(pub Child);

impl Drop for OwnedHelper {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None) | Err(_)) {
            let _ = self.0.kill();
            let _ = wait_for_child(&mut self.0, Instant::now() + CLEANUP_TIMEOUT);
        }
    }
}

/// Give the CLI nonempty stdin and a separate inheritable pipe. A launched
/// helper must see EOF on stdin and must not keep the unrelated pipe open.
fn cli_output(command: &mut Command) -> io::Result<Output> {
    let deadline = Instant::now() + CLI_TIMEOUT;
    let (stdin, mut input) = io::pipe()?;
    input.write_all(b"CLI input")?;
    drop(input);
    command.stdin(stdin);

    let (reader, writer) = io::pipe()?;
    // SAFETY: writer owns the live handle. This single-threaded test harness
    // spawns only the CLI while the writer is inheritable.
    unsafe {
        SetHandleInformation(
            HANDLE(writer.as_raw_handle()),
            HANDLE_FLAG_INHERIT.0,
            HANDLE_FLAG_INHERIT,
        )
    }
    .map_err(io::Error::other)?;
    let child = spawn_piped(command)?;
    drop(writer);
    let probe = PipeCapture::start(reader);
    let output = capture_output(child, deadline)?;
    probe.wait_for_eof(deadline).map_err(|error| {
        io::Error::new(error.kind(), format!("unrelated inherited pipe: {error}"))
    })?;
    Ok(output)
}

pub fn bounded_output(command: &mut Command, timeout: Duration) -> io::Result<Output> {
    let deadline = Instant::now() + timeout;
    capture_output(spawn_piped(command)?, deadline)
}

fn spawn_piped(command: &mut Command) -> io::Result<OwnedHelper> {
    Ok(OwnedHelper(
        command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    ))
}

fn capture_output(mut child: OwnedHelper, deadline: Instant) -> io::Result<Output> {
    // Read both pipes concurrently so neither can block CLI exit. A descendant
    // inheriting even one pipe must not make the test wait indefinitely for EOF.
    let pid = child.0.id();
    let stdout = PipeCapture::start(child.0.stdout.take().unwrap());
    let stderr = PipeCapture::start(child.0.stderr.take().unwrap());
    let status = wait_for_child(&mut child.0, deadline).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "{error}; stdout: {}; stderr: {}",
                stdout.snapshot(),
                stderr.snapshot()
            ),
        )
    })?;
    let stdout_result = stdout.wait_for_eof(deadline);
    let stderr_result = stderr.wait_for_eof(deadline);
    if let Some(error) = stdout_result
        .as_ref()
        .err()
        .or(stderr_result.as_ref().err())
    {
        return Err(io::Error::new(
            error.kind(),
            format!(
                "process {pid} exited with {status}; stdout: {}; stderr: {}",
                stdout.describe(stdout_result),
                stderr.describe(stderr_result)
            ),
        ));
    }
    Ok(Output {
        status,
        stdout: stdout.into_bytes(),
        stderr: stderr.into_bytes(),
    })
}

struct PipeCapture {
    // Keep bytes available while the reader is blocked waiting for EOF.
    bytes: Arc<Mutex<Vec<u8>>>,
    finished: Receiver<io::Result<()>>,
}

impl PipeCapture {
    fn start(mut pipe: impl Read + Send + 'static) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&bytes);
        let (send, finished) = mpsc::channel();
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            let result = loop {
                match pipe.read(&mut buffer) {
                    Ok(0) => break Ok(()),
                    Ok(len) => captured.lock().unwrap().extend_from_slice(&buffer[..len]),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => break Err(error),
                }
            };
            let _ = send.send(result);
        });
        Self { bytes, finished }
    }

    fn wait_for_eof(&self, deadline: Instant) -> io::Result<()> {
        self.finished
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => {
                    io::Error::new(io::ErrorKind::TimedOut, "pipe did not close")
                }
                mpsc::RecvTimeoutError::Disconnected => io::Error::other(error),
            })?
    }

    fn describe(&self, result: io::Result<()>) -> String {
        let state = match result {
            Ok(()) => "EOF".to_owned(),
            Err(error) => error.to_string(),
        };
        format!("{state}, {}", self.snapshot())
    }

    fn snapshot(&self) -> String {
        let bytes = self.bytes.lock().unwrap();
        format!("captured {:?}", String::from_utf8_lossy(&bytes))
    }

    fn into_bytes(self) -> Vec<u8> {
        mem::take(&mut self.bytes.lock().unwrap())
    }
}

fn wait_for_child(child: &mut Child, deadline: Instant) -> io::Result<ExitStatus> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("process {} did not exit", child.id()),
            ));
        }
        thread::sleep(POLL.min(remaining));
    }
}

fn marker_exists(path: &Path) -> io::Result<bool> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("expected file: {}", path.display()),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io::Error::new(
            error.kind(),
            format!("checking {}: {error}", path.display()),
        )),
    }
}

pub fn wait_for_file(path: &Path, deadline: Instant) -> io::Result<()> {
    while Instant::now() < deadline {
        if marker_exists(path)? {
            return Ok(());
        }
        thread::sleep(POLL);
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        format!("waiting for {}", path.display()),
    ))
}

/// Returns true only in the copied executable. No command-line arguments are
/// needed, so the same executable can be started by the application under test.
pub fn run_if_helper() -> bool {
    let exe = std::env::current_exe().expect("helper executable path");
    if !exe
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(EXE_NAME))
    {
        return false;
    }
    let dir = std::env::var_os(CONTROL_DIR)
        .map(PathBuf::from)
        .unwrap_or_else(|| exe.parent().expect("helper has a parent").to_owned());
    if let Err(error) = run_helper(&exe, &dir) {
        let _ = fs::write(
            dir.join(format!("{}.error", std::process::id())),
            format!("{error:?}"),
        );
        panic!("helper failed: {error}");
    }
    true
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLOSE {
        CLOSE_RECEIVED.store(true, Ordering::Relaxed);
        if REFUSE.load(Ordering::Relaxed) {
            return LRESULT(0);
        }
    }
    if msg == WM_DESTROY {
        DESTROYED_AFTER_CLOSE.store(CLOSE_RECEIVED.load(Ordering::Relaxed), Ordering::Relaxed);
        DESTROYED.store(true, Ordering::Relaxed);
    }
    // SAFETY: Windows invokes this callback with the original window and
    // message parameters; forwarding them is the documented default handler.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn run_helper(exe: &Path, dir: &Path) -> io::Result<()> {
    let mode = fs::read_to_string(dir.join("mode"))?;
    if !matches!(mode.as_str(), "normal" | "delayed" | "refuse" | "no-window") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid helper mode",
        ));
    }
    REFUSE.store(mode == "refuse", Ordering::Relaxed);
    let start = Instant::now();
    // The bystander in K2 must outlive five CLI calls and four readiness
    // waits. This is an orphan guard, independent of the test's own deadlines.
    let guard = if mode == "normal" {
        CLI_TIMEOUT * 5 + READY_TIMEOUT * 4 + Duration::from_secs(15)
    } else {
        Duration::from_secs(60)
    };
    let deadline = start + guard;
    let pid = std::process::id();
    {
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "HELPER_STDOUT pid={pid}")?;
        stdout.flush()?;
    }
    {
        let mut stderr = io::stderr().lock();
        writeln!(stderr, "HELPER_STDERR pid={pid}")?;
        stderr.flush()?;
    }
    let args = std::env::args_os().collect::<Vec<_>>();
    if args.len() != 1 {
        return Err(io::Error::other(format!(
            "expected only argv[0], got {args:?}"
        )));
    }
    if io::stdin().read(&mut [0])? != 0 {
        return Err(io::Error::other("helper inherited CLI input"));
    }
    fs::write(
        dir.join(format!("{pid}.started")),
        format!("{exe:?} {args:?}"),
    )?;
    let mut window = None;
    if mode != "no-window" {
        if mode == "delayed" {
            wait_for_file(&dir.join("show"), start + Duration::from_secs(15))?;
        }
        // For long images keep the visible, unowned top-level window out of
        // taskbar and focus handling. The same message loop must still handle
        // WM_CLOSE and WM_DESTROY for both Launchy and Command launches.
        let long_path = exe.as_os_str().encode_wide().count() > 260;
        let (extended, style) = if long_path {
            (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_POPUP | WS_VISIBLE)
        } else {
            (WINDOW_EX_STYLE::default(), WS_OVERLAPPEDWINDOW | WS_VISIBLE)
        };
        let phase = |name: &str| fs::write(dir.join(format!("{pid}.phase")), name);
        phase("RegisterClassW")?;
        // SAFETY: The class name is static, the callback has the Win32 ABI,
        // and the class structure lives through registration. This process owns
        // the resulting window and pumps its messages on this same thread.
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None).map_err(io::Error::other)?.0);
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                lpszClassName: w!("LaunchyTestHelperWindow"),
                hInstance: instance,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(io::Error::other("RegisterClassW failed"));
            }
            phase("CreateWindowExW")?;
            let hwnd = CreateWindowExW(
                extended,
                w!("LaunchyTestHelperWindow"),
                w!("Launchy test helper"),
                style,
                0,
                0,
                240,
                120,
                None,
                None,
                Some(instance),
                None,
            )
            .map_err(io::Error::other)?;
            window = Some(hwnd);
        }
        phase("window created")?;
    }
    fs::write(dir.join(format!("{pid}.ready")), mode.as_bytes())?;
    let mut close_reported = false;
    'messages: while Instant::now() < deadline && !DESTROYED.load(Ordering::Relaxed) {
        // SAFETY: MSG is initialized and only accessed on the owning GUI
        // thread. PeekMessageW writes it before the message is dispatched.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'messages;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if mode == "refuse" && !close_reported && CLOSE_RECEIVED.load(Ordering::Relaxed) {
            fs::write(dir.join(format!("{pid}.close-received")), b"WM_CLOSE")?;
            close_reported = true;
        }
        thread::sleep(POLL);
    }
    // Cleanup can itself send WM_DESTROY, so record the result first.
    let closed = DESTROYED_AFTER_CLOSE.load(Ordering::Relaxed);
    let timed_out = Instant::now() >= deadline;
    if let Some(hwnd) = window.filter(|_| !DESTROYED.load(Ordering::Relaxed)) {
        // SAFETY: This thread created the window and it has not been destroyed.
        unsafe { DestroyWindow(hwnd) }.map_err(io::Error::other)?;
    }
    if matches!(mode.as_str(), "normal" | "delayed") && !closed {
        let (kind, reason) = if timed_out {
            (io::ErrorKind::TimedOut, "lifetime expired")
        } else {
            (io::ErrorKind::Other, "message loop ended")
        };
        return Err(io::Error::new(
            kind,
            format!("helper {pid} ({mode}): {reason} without WM_CLOSE followed by WM_DESTROY"),
        ));
    }
    fs::write(dir.join(format!("{pid}.exited")), b"exiting")?;
    Ok(())
}

struct Search {
    pid: u32,
    found: Option<HWND>,
}

unsafe extern "system" fn find_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: EnumWindows receives a pointer to a live Search for the duration
    // of the synchronous call, and callbacks execute on the calling thread.
    let search = unsafe { &mut *(lparam.0 as *mut Search) };
    let mut pid = 0;
    // SAFETY: hwnd comes from EnumWindows and pid points to writable storage.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // SAFETY: hwnd is the handle supplied by EnumWindows.
    if pid == search.pid && unsafe { IsWindowVisible(hwnd) }.as_bool() {
        search.found = Some(hwnd);
    }
    BOOL(1)
}

/// Probe only: find a visible top-level window belonging to `pid` and post
/// WM_CLOSE. The caller must retain and monitor its own child process handle.
pub fn post_close(pid: u32) -> io::Result<bool> {
    let mut search = Search { pid, found: None };
    // SAFETY: The pointer stays valid until the synchronous enumeration returns.
    unsafe {
        EnumWindows(
            Some(find_window),
            LPARAM(&mut search as *mut Search as isize),
        )
    }
    .map_err(io::Error::other)?;
    if let Some(hwnd) = search.found {
        let mut actual = 0;
        // SAFETY: hwnd came from enumeration and actual is writable. Recheck
        // ownership immediately before posting because windows can disappear.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut actual)) };
        if actual == pid {
            // SAFETY: Posting scalar WM_CLOSE parameters requires no borrowed
            // memory; the OS validates the window handle.
            unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }
                .map_err(io::Error::other)?;
            return Ok(true);
        }
    }
    Ok(false)
}
