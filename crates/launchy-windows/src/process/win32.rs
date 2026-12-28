use super::lifecycle::{Adapter, AppPath, Candidate, Image, Scope, System, Window};
use launchy_core::{Change, Code, Failure, Processes};
use std::{
    fs, io, mem,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    process::{Command, Stdio},
    slice,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_ELEVATION_REQUIRED, ERROR_INSUFFICIENT_BUFFER,
            ERROR_NO_MORE_FILES, HANDLE, HWND, LPARAM, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT,
            WPARAM,
        },
        Globalization::{CSTR_EQUAL, CompareStringOrdinal},
        Security::{
            GetLengthSid, GetTokenInformation, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER,
            TokenSessionId, TokenUser,
        },
        Storage::FileSystem::GetDriveTypeW,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                GetCurrentProcess, GetExitCodeProcess, OpenProcess, OpenProcessToken,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                QueryFullProcessImageNameW, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GA_ROOT, GW_OWNER, GetAncestor, GetWindow, GetWindowThreadProcessId,
            IsWindowVisible, PostMessageW, WM_CLOSE,
        },
    },
    core::{BOOL, Error, PCWSTR, PWSTR},
};

/// Windows process adapter. Use from a worker thread for discovery and shutdown.
pub struct WindowsProcesses(Adapter<Win32>);

impl Default for WindowsProcesses {
    fn default() -> Self {
        Self(Adapter::new(Win32(Instant::now())))
    }
}

impl Processes for WindowsProcesses {
    fn running(&mut self) -> Result<Vec<String>, Failure> {
        self.0.running()
    }

    fn start(&mut self, path: &str, another: bool) -> Result<Change, Failure> {
        self.0.start(path, another)
    }

    fn window_ready(&mut self) -> Result<bool, Failure> {
        self.0.window_ready()
    }

    fn close(&mut self, path: &str, timeout: Duration) -> Result<Change, Failure> {
        self.0.close(path, timeout)
    }
}

struct Win32(Instant);

struct Process {
    handle: OwnedHandle,
    wait_error: Option<Failure>,
}

impl System for Win32 {
    type Process = Process;
    type Window = HWND;

    fn scope(&mut self) -> Result<Scope, Failure> {
        // SAFETY: the pseudo-handle belongs to the current process; it is not closed.
        scope(unsafe { GetCurrentProcess() }).map_err(|error| {
            win_failure(&error, "Could not identify the current user and session.")
        })
    }

    fn images(&mut self) -> Result<Vec<Image<Process>>, Failure> {
        const MESSAGE: &str = "Could not enumerate running applications.";
        // SAFETY: this requests only the system process list; no inheritable handle is requested.
        let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })
            .map_err(|error| win_failure(&error, MESSAGE))?;
        let mut entry = PROCESSENTRY32W {
            dwSize: mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut images = Vec::new();
        let current_pid = std::process::id();
        // SAFETY: the live snapshot handle is valid and entry has the size required by Win32.
        let mut next = unsafe { Process32FirstW(raw(&snapshot), &mut entry) };
        loop {
            match next {
                Ok(()) => {
                    let pid = entry.th32ProcessID;
                    if pid != 0
                        && pid != current_pid
                        && let Some(image) = inspect(pid)
                    {
                        images.push(image);
                    }
                }
                Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => {
                    return Ok(images);
                }
                Err(error) => return Err(win_failure(&error, MESSAGE)),
            }
            // SAFETY: the same live snapshot and initialized entry remain valid.
            next = unsafe { Process32NextW(raw(&snapshot), &mut entry) };
        }
    }

    fn spawn(&mut self, path: &AppPath) -> Result<Candidate<Process>, Failure> {
        if !local_drive(path) {
            return Err(Failure::new(
                Code::ProcessError,
                "Choose an executable on a local drive.",
            ));
        }
        let executable = fs::canonicalize(verbatim_path(path)).map_err(|error| {
            io_failure(
                &error,
                "Could not resolve the executable. Check its location.",
            )
        })?;
        let canonical = AppPath::parse(executable.to_str().unwrap_or_default())?;
        if !local_drive(&canonical) {
            return Err(Failure::new(
                Code::ProcessError,
                "Choose an executable on a local drive.",
            ));
        }
        let metadata = fs::metadata(&executable).map_err(|error| {
            io_failure(
                &error,
                "Could not read the executable. Check its location and permissions.",
            )
        })?;
        if !metadata.is_file() {
            return Err(Failure::new(
                Code::AppMissing,
                "The executable is not a file.",
            ));
        }
        if std::env::current_exe()
            .and_then(fs::canonicalize)
            .is_ok_and(|current| current == executable)
        {
            return Err(Failure::new(
                Code::ProcessError,
                "Launchy cannot start its own executable.",
            ));
        }
        let child = Command::new(&executable)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| io_failure(&error, "Could not start the executable."))?;
        Ok(Candidate {
            pid: child.id(),
            process: Process {
                handle: child.into(),
                wait_error: None,
            },
        })
    }

    fn resolved(&self, path: &AppPath) -> Option<AppPath> {
        if !local_drive(path) {
            return None;
        }
        // Use the same path as spawn, including local junctions and 8.3 aliases.
        let canonical = fs::canonicalize(verbatim_path(path)).ok()?;
        let resolved = AppPath::parse(canonical.to_str()?).ok()?;
        (resolved != *path && local_drive(&resolved)).then_some(resolved)
    }

    fn same_path(&self, left: &AppPath, right: &AppPath) -> bool {
        if left == right {
            return true;
        }
        // A spelling that differs only by case may refer to a different entry in an
        // NTFS case-sensitive directory. Confirm the normalized directory-entry spelling.
        // Exact spellings still match when the file cannot be opened or was removed.
        let left_wide: Vec<_> = left.0.encode_utf16().collect();
        let right_wide: Vec<_> = right.0.encode_utf16().collect();
        // SAFETY: both slices are live UTF-16 buffers and supply their own lengths.
        let case_variant =
            unsafe { CompareStringOrdinal(&left_wide, &right_wide, true) } == CSTR_EQUAL;
        case_variant
            && local_drive(left)
            && local_drive(right)
            && fs::canonicalize(verbatim_path(left)).is_ok_and(|left| {
                fs::canonicalize(verbatim_path(right)).is_ok_and(|right| left == right)
            })
    }

    fn alive(&mut self, process: &Process) -> Result<bool, Failure> {
        let handle = raw(&process.handle);
        if let Some(error) = &process.wait_error {
            let mut code = 0;
            // SAFETY: the fallback handle has query rights and code is writable.
            if unsafe { GetExitCodeProcess(handle, &mut code) }.is_ok()
                && code != STILL_ACTIVE.0 as u32
            {
                return Ok(false);
            }
            return Err(error.clone());
        }
        // SAFETY: this owned process handle has SYNCHRONIZE rights, and the wait cannot block.
        match unsafe { WaitForSingleObject(handle, 0) } {
            WAIT_OBJECT_0 => Ok(false),
            WAIT_TIMEOUT => Ok(true),
            _ => Err(win_failure(
                &Error::from_thread(),
                "Could not check if the application is still running.",
            )),
        }
    }

    fn windows(&mut self) -> Result<Vec<Window<HWND>>, Failure> {
        let mut windows = Vec::new();
        // SAFETY: the callback runs synchronously; its only context is this live, exclusive Vec.
        unsafe { EnumWindows(Some(collect_window), LPARAM(&raw mut windows as isize)) }
            .map_err(|error| win_failure(&error, "Could not enumerate application windows."))?;
        Ok(windows)
    }

    fn window_owner(&mut self, window: HWND) -> Option<u32> {
        eligible_owner(window)
    }

    fn post_close(&mut self, window: HWND, expected_pid: u32) -> Result<bool, Failure> {
        // Win32 offers no atomic conditional PostMessage. Recheck immediately
        // at the FFI boundary to minimize the handle reuse window.
        let mut pid = 0;
        // SAFETY: the API accepts stale HWNDs and pid is a valid output slot.
        if unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) } == 0 || pid != expected_pid {
            return Ok(false);
        }
        // SAFETY: window is a concrete HWND obtained from enumeration and just rechecked
        // against the retained process. WM_CLOSE has no pointer payload.
        unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }
            .map(|()| true)
            .map_err(|error| {
                win_failure(
                    &error,
                    "The application would not accept the close request.",
                )
            })
    }

    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn sleep(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

fn inspect(pid: u32) -> Option<Image<Process>> {
    // SAFETY: pid is from the process snapshot. All checks use the resulting object, not
    // the snapshot's executable name. Process handles are never inheritable.
    let (handle, wait_error) = match owned(unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }) {
        Ok(handle) => (handle, None),
        Err(error) => {
            // SAFETY: query-only fallback lets us establish identity without assuming access.
            let handle =
                owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
                    .ok()?;
            let error = win_failure(
                &error,
                "Could not wait for the application to exit with the current permissions.",
            );
            (handle, Some(error))
        }
    };
    let path = image_path(raw(&handle)).ok()?;
    if !local_drive(&path) {
        return None;
    }
    Some(Image {
        pid,
        path,
        scope: scope(raw(&handle)).ok(),
        process: Process { handle, wait_error },
    })
}

fn image_path(process: HANDLE) -> Result<AppPath, Failure> {
    let mut buffer = vec![0u16; 260];
    loop {
        let mut len = buffer.len() as u32;
        // SAFETY: process is live as a handle and len is the capacity in wide characters.
        match unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut len,
            )
        } {
            Ok(()) => {
                let path = String::from_utf16(&buffer[..len as usize]).map_err(|_| {
                    Failure::new(
                        Code::ProcessError,
                        "The executable path is not valid Unicode.",
                    )
                })?;
                return AppPath::parse(&path);
            }
            Err(error)
                if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                    && buffer.len() < 32_768 =>
            {
                buffer.resize((buffer.len() * 2).min(32_768), 0);
            }
            Err(error) => return Err(win_failure(&error, "Could not read the executable path.")),
        }
    }
}

fn scope(process: HANDLE) -> Result<Scope, Error> {
    let mut token = HANDLE::default();
    // SAFETY: process is an owned process handle or the current process pseudo-handle;
    // token is a writable output slot.
    let token =
        owned(unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.map(|()| token))?;
    let mut session = 0u32;
    let mut bytes = 0;
    // SAFETY: TokenSessionId outputs one DWORD, and bytes receives the number written.
    unsafe {
        GetTokenInformation(
            raw(&token),
            TokenSessionId,
            Some((&raw mut session).cast()),
            mem::size_of_val(&session) as u32,
            &mut bytes,
        )
    }?;
    // TOKEN_USER contains a pointer, so give its buffer pointer alignment.
    const WORDS: usize = (mem::size_of::<TOKEN_USER>() + SECURITY_MAX_SID_SIZE as usize)
        .div_ceil(mem::size_of::<usize>());
    let mut user = [0usize; WORDS];
    // SAFETY: TokenUser outputs an aligned header and SID which fit in this live buffer.
    let sid = unsafe {
        GetTokenInformation(
            raw(&token),
            TokenUser,
            Some(user.as_mut_ptr().cast()),
            mem::size_of_val(&user) as u32,
            &mut bytes,
        )?;
        let sid = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        slice::from_raw_parts(sid.0.cast::<u8>(), GetLengthSid(sid) as usize).to_vec()
    };
    Ok(Scope { sid, session })
}

fn eligible_owner(window: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: these APIs take an HWND by value, accept a stale window handle, and return
    // failure if it disappeared. The PID out-parameter is valid and initialized.
    unsafe {
        if GetAncestor(window, GA_ROOT) != window
            || !IsWindowVisible(window).as_bool()
            || GetWindow(window, GW_OWNER).is_ok()
            || GetWindowThreadProcessId(window, Some(&mut pid)) == 0
        {
            return None;
        }
    }
    Some(pid)
}

unsafe extern "system" fn collect_window(window: HWND, context: LPARAM) -> BOOL {
    if let Some(pid) = eligible_owner(window) {
        // SAFETY: EnumWindows calls synchronously with the original pointer to the Vec.
        let windows = unsafe { &mut *(context.0 as *mut Vec<Window<HWND>>) };
        windows.push(Window {
            pid,
            handle: window,
        });
    }
    true.into()
}

fn verbatim_path(path: &AppPath) -> PathBuf {
    PathBuf::from(format!(r"\\?\{}", path.0))
}

fn local_drive(path: &AppPath) -> bool {
    let root = [
        u16::from(path.0.as_bytes()[0]),
        b':' as u16,
        b'\\' as u16,
        0,
    ];
    // SAFETY: root is a NUL-terminated drive root. The result codes below denote
    // removable, fixed, optical and RAM drives, respectively.
    matches!(
        unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) },
        2 | 3 | 5 | 6
    )
}

fn owned(result: Result<HANDLE, Error>) -> Result<OwnedHandle, Error> {
    // SAFETY: at every call site successful results contain newly owned, closable handles.
    result.map(|handle| unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn win_failure(error: &Error, message: &str) -> Failure {
    let code = if [ERROR_ACCESS_DENIED, ERROR_ELEVATION_REQUIRED]
        .iter()
        .any(|denied| error.code() == denied.to_hresult())
    {
        Code::AccessDenied
    } else {
        Code::ProcessError
    };
    Failure::new(code, format!("{message} (0x{:08X})", error.code().0 as u32))
}

fn io_failure(error: &io::Error, message: &str) -> Failure {
    let code = match error.kind() {
        io::ErrorKind::NotFound => Code::AppMissing,
        io::ErrorKind::PermissionDenied => Code::AccessDenied,
        _ if error.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED.0 as i32) => Code::AccessDenied,
        _ => Code::ProcessError,
    };
    Failure::new(
        code,
        match error.raw_os_error() {
            Some(number) => format!("{message} (Windows error {number})"),
            None => message.into(),
        },
    )
}
