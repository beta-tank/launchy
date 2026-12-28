use super::lifecycle::{Adapter, AppPath, Candidate, Image, Scope, System, Window};
use launchy_core::{Change, Code, Failure, Processes};
use std::{
    fs, io, mem,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    slice,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_ELEVATION_REQUIRED, ERROR_INSUFFICIENT_BUFFER,
            ERROR_NO_MORE_FILES, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND, LPARAM, STILL_ACTIVE,
            WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
        },
        Globalization::{CSTR_EQUAL, CompareStringOrdinal},
        Security::{
            GetLengthSid, GetTokenInformation, SECURITY_ATTRIBUTES, SECURITY_MAX_SID_SIZE,
            TOKEN_QUERY, TOKEN_USER, TokenSessionId, TokenUser,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, GetDriveTypeW, GetFullPathNameW, OPEN_EXISTING,
        },
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
                EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess,
                InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
                OpenProcessToken, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                QueryFullProcessImageNameW, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
                UpdateProcThreadAttribute, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GA_ROOT, GW_OWNER, GetAncestor, GetWindow, GetWindowThreadProcessId,
            IsWindowVisible, PostMessageW, WM_CLOSE,
        },
    },
    core::{BOOL, Error, PCWSTR, PWSTR, w},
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
        spawn_isolated(&executable)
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

fn spawn_isolated(executable: &Path) -> Result<Candidate<Process>, Failure> {
    const MESSAGE: &str = "Could not start the executable.";
    let (application, mut command_line) =
        spawn_paths(executable).map_err(|error| io_failure(&error, MESSAGE))?;
    let stdin = open_null(GENERIC_READ.0)
        .map_err(|error| win_failure(&error, "Could not open NUL for standard input."))?;
    let stdout = open_null(GENERIC_WRITE.0)
        .map_err(|error| win_failure(&error, "Could not open NUL for standard output."))?;
    let stderr = open_null(GENERIC_WRITE.0)
        .map_err(|error| win_failure(&error, "Could not open NUL for standard error."))?;
    let handles = [raw(&stdin), raw(&stdout), raw(&stderr)];
    let mut attributes = ProcessAttributes::new().map_err(|error| {
        win_failure(
            &error,
            "Could not initialize the child process attribute list.",
        )
    })?;
    let list = attributes.as_ptr();
    // SAFETY: the initialized list has room for one attribute. The handle array and its
    // owned handles outlive the list.
    unsafe {
        UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            Some(handles.as_ptr().cast()),
            mem::size_of_val(&handles),
            None,
            None,
        )
    }
    .map_err(|error| win_failure(&error, "Could not set the child process handle list."))?;

    let startup = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: mem::size_of::<STARTUPINFOEXW>() as u32,
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: handles[0],
            hStdOutput: handles[1],
            hStdError: handles[2],
            ..Default::default()
        },
        lpAttributeList: list,
    };
    let mut child = PROCESS_INFORMATION::default();
    // SAFETY: both UTF-16 buffers are NUL-terminated, the command line is writable,
    // and startup points to a live extended struct with the initialized handle list.
    // Win32 requires TRUE for the list and inherits only its NUL handles.
    unsafe {
        CreateProcessW(
            PCWSTR(application.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            None,
            PCWSTR::null(),
            (&raw const startup).cast::<STARTUPINFOW>(),
            &mut child,
        )
    }
    .map_err(|error| {
        let code = error.code().0 as u32;
        // Decode HRESULT_FROM_WIN32 to keep the existing spawn error classification.
        if code >> 16 == 0x8007 {
            io_failure(
                &io::Error::from_raw_os_error((code & 0xffff) as i32),
                MESSAGE,
            )
        } else {
            win_failure(&error, MESSAGE)
        }
    })?;
    // SAFETY: on success Win32 returns two newly owned handles. Only the process
    // handle is needed for lifecycle checks.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(child.hProcess.0),
            OwnedHandle::from_raw_handle(child.hThread.0),
        )
    };
    drop(thread);
    Ok(Candidate {
        pid: child.dwProcessId,
        process: Process {
            handle: process,
            wait_error: None,
        },
    })
}

fn spawn_paths(executable: &Path) -> io::Result<(Vec<u16>, Vec<u16>)> {
    // The canonical .exe path was validated: no quotes, embedded NUL, or trailing
    // slash. As in Command, argv[0] is quoted and uses the original path spelling.
    let mut application: Vec<_> = executable.as_os_str().encode_wide().chain([0]).collect();
    let quote = u16::from(b'"');
    let command_line = [quote]
        .into_iter()
        .chain(application[..application.len() - 1].iter().copied())
        .chain([quote, 0])
        .collect();

    // Match Rust 1.101's from_wide_to_user_path for local drive paths: the
    // limit includes the verbatim prefix and NUL; only an exact match may lose the prefix.
    const LEGACY_MAX_PATH: usize = 260;
    const SEP: u16 = b'\\' as u16;
    const COLON: u16 = b':' as u16;
    const VERBATIM_PREFIX: &[u16] = &[SEP, SEP, b'?' as u16, SEP];
    if application.len() <= LEGACY_MAX_PATH
        && let Some(dos_path @ [_, COLON, SEP, ..]) = application.strip_prefix(VERBATIM_PREFIX)
    {
        // Use the same initial capacity as std to avoid inaccurate size hints for short paths.
        let mut normalized = [0; 512];
        // SAFETY: dos_path still ends in NUL, and the separate output buffer is writable.
        let len =
            unsafe { GetFullPathNameW(PCWSTR(dos_path.as_ptr()), Some(&mut normalized), None) }
                as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        // A required capacity larger than the buffer also cannot be an exact match.
        if len == dos_path.len() - 1 && normalized[..len] == dos_path[..len] {
            application = dos_path.to_vec();
        }
    }
    Ok((application, command_line))
}

fn open_null(access: u32) -> Result<OwnedHandle, Error> {
    let security = SECURITY_ATTRIBUTES {
        nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        bInheritHandle: true.into(),
        ..Default::default()
    };
    // SAFETY: the device name and initialized security attributes live through the call.
    owned(unsafe {
        CreateFileW(
            w!(r"\\.\NUL"),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            Some(&security),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    })
}

struct ProcessAttributes(Vec<usize>);

impl ProcessAttributes {
    fn new() -> Result<Self, Error> {
        let mut bytes = 0;
        // SAFETY: a null list queries the required byte count and is expected to fail.
        let sizing = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut bytes) };
        if let Err(error) = sizing
            && error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
        {
            return Err(error);
        }
        // Use pointer-aligned storage for the opaque Win32 list.
        let mut buffer = vec![0usize; bytes.div_ceil(mem::size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
        // SAFETY: the writable buffer has the queried size and is initialized in place.
        unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &mut bytes) }?;
        Ok(Self(buffer))
    }

    fn as_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.0.as_mut_ptr().cast())
    }
}

impl Drop for ProcessAttributes {
    fn drop(&mut self) {
        // SAFETY: construction succeeds only for an initialized list, and the
        // backing buffer is still live.
        unsafe { DeleteProcThreadAttributeList(self.as_ptr()) };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_spawn_paths(executable: &str, expected_application: &str) {
        let (application, command_line) = spawn_paths(Path::new(executable)).unwrap();
        assert_eq!(
            application,
            expected_application
                .encode_utf16()
                .chain([0])
                .collect::<Vec<_>>()
        );
        assert_eq!(
            command_line,
            format!("\"{executable}\"")
                .encode_utf16()
                .chain([0])
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn short_executable_drops_prefix_only_for_application_name() {
        assert_spawn_paths(r"\\?\C:\Тест папка\helper.exe", r"C:\Тест папка\helper.exe");
    }

    #[test]
    fn executable_prefix_removal_counts_utf16_including_prefix_and_nul() {
        let dos_path = format!(r"C:\{} 🚀.exe", "a".repeat(245));
        let at_limit = format!(r"\\?\{dos_path}");
        assert_eq!(at_limit.encode_utf16().count() + 1, 260);
        assert_spawn_paths(&at_limit, &dos_path);

        let over_limit = format!(r"\\?\C:\{} 🚀.exe", "a".repeat(246));
        assert_eq!(over_limit.encode_utf16().count() + 1, 261);
        assert_spawn_paths(&over_limit, &over_limit);
    }

    #[test]
    fn non_equivalent_dos_path_keeps_verbatim_prefix() {
        // GetFullPathNameW replaces the slash without changing the length.
        let executable = r"\\?\C:\Apps/tools\helper.exe";
        assert_spawn_paths(executable, executable);
    }
}
