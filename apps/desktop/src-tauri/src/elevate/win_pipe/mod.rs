//! Hardened Windows Named Pipe elevation transport (`ShellExecuteExW("runas")`) with:
//! - Explicit SDDL DACL (`D:(A;;GA;;;OW)(A;;GA;;;SY)(A;;GA;;;BA)` — Owner + SYSTEM + Admins ONLY)
//! - Private owner-only `auth.tok` file (never exposing the 128-bit auth token on `argv`)
//! - `GetNamedPipeClientProcessId` verification ensuring only the spawned elevated PID connects
//! - `SECURITY_ANONYMOUS` client QoS and pinned `System32` working directory
//! - Live cancellation propagation terminating the helper on user cancel.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_CANCELLED, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_OPERATION_ABORTED, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_WRITE,
    GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY,
    TokenElevation,
};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_NORMAL,
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_OVERLAPPED,
    PIPE_ACCESS_INBOUND, ReadFile, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, PeekNamedPipe,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetExitCodeProcess, GetProcessId, INFINITE, OpenProcessToken,
    ResetEvent, SetEvent, TerminateProcess, WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

use crate::elevate::protocol::{
    HelperControlCmd, HelperEnvelope, quote_windows_arg, verify_cancel_control_line,
};
#[cfg(test)]
use crate::elevate::protocol::{
    HelperProgress, MAX_FLASH_REQUEST_BYTES, ValidatedStreamEvent, parse_validated_stream_line,
    verify_client_hello_line,
};
#[cfg(test)]
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;

/// Restrictive SDDL DACL for standalone `gfl-helper.exe`: ONLY LocalSystem (`SY`) and Built-in
/// Admins (`BA`) — ZERO `OW` (no unprivileged Medium-IL process can open client handles to the
/// pipe) and ZERO `%TEMP%\auth.tok` files on disk!
pub(super) const RESTRICTED_STANDALONE_HELPER_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)";

/// Legacy SDDL DACL used ONLY when falling back to self-exe `--gfl-helper` in dev/test builds.
const RESTRICTED_IPC_SDDL: &str = "D:P(A;;GA;;;OW)(A;;GA;;;SY)(A;;GA;;;BA)";

pub fn is_current_process_elevated() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) };
    if ok == 0 || token.is_null() {
        return false;
    }
    let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut ret_len = 0u32;
    let info_ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elev).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &raw mut ret_len,
        )
    };
    unsafe {
        CloseHandle(token);
    }
    info_ok != 0 && elev.TokenIsElevated != 0
}

fn encode_wide_nul(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn trusted_system32_wide() -> Option<Vec<u16>> {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let mut out = Vec::with_capacity(len + 1);
    out.extend_from_slice(&buf[..len]);
    out.push(0);
    Some(out)
}

struct OwnedSecurityDescriptor(PSECURITY_DESCRIPTOR);

impl OwnedSecurityDescriptor {
    fn from_sddl(sddl: &str) -> Result<Self, String> {
        let wide = encode_wide_nul(sddl);
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &raw mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || sd.is_null() {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "Failed to build restricted SDDL security descriptor (Win32 error {err})"
            ));
        }
        Ok(Self(sd))
    }

    fn as_security_attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}

impl Drop for OwnedSecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

/// Private per-invocation token file on Windows so `auth_token` is never exposed on command-line `argv`.
struct WinTokenFileGuard {
    dir_path: PathBuf,
    tok_path: PathBuf,
}

impl WinTokenFileGuard {
    fn create(pipe_id: &str, token: &str) -> Result<Self, String> {
        use std::os::windows::io::{FromRawHandle, RawHandle};

        let sd = OwnedSecurityDescriptor::from_sddl(RESTRICTED_IPC_SDDL)?;
        let mut sa = sd.as_security_attributes();

        let dir_path = std::env::temp_dir().join(format!("gfl-elev-{pipe_id}"));
        let dir_w = encode_wide_nul(&dir_path.to_string_lossy());
        let mk_ok = unsafe { CreateDirectoryW(dir_w.as_ptr(), &raw mut sa) };
        if mk_ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "failed to create Windows elevation directory `{}` (Win32 error {err})",
                dir_path.display()
            ));
        }

        let tok_path = dir_path.join("auth.tok");
        let tok_w = encode_wide_nul(&tok_path.to_string_lossy());
        let h = unsafe {
            CreateFileW(
                tok_w.as_ptr(),
                GENERIC_WRITE,
                0,
                &raw mut sa,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            let err = unsafe { GetLastError() };
            let _ = std::fs::remove_dir(&dir_path);
            return Err(format!(
                "failed to create private Windows elevation token file (Win32 error {err})"
            ));
        }
        let mut f = unsafe { std::fs::File::from_raw_handle(h as RawHandle) };
        let write_res = f.write_all(token.as_bytes()).and_then(|_| f.flush());
        drop(f);
        if let Err(e) = write_res {
            let _ = std::fs::remove_file(&tok_path);
            let _ = std::fs::remove_dir(&dir_path);
            return Err(format!("failed to write Windows elevation token file: {e}"));
        }
        Ok(Self { dir_path, tok_path })
    }
}

impl Drop for WinTokenFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.tok_path, [0u8; 32]);
        let _ = std::fs::remove_file(&self.tok_path);
        let _ = std::fs::remove_dir(&self.dir_path);
    }
}

pub fn open_pipe_client_anonymous(pipe_path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true);
    opts.security_qos_flags(0);
    opts.open(pipe_path)
}

pub fn open_pipe_client_duplex_anonymous(pipe_path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true);
    opts.security_qos_flags(0);
    opts.open(pipe_path)
}

/// Non-blocking check used inside the elevated High-IL helper to detect either an explicit
/// `{"cmd":"cancel","token":"..."}` control frame or a broken/disconnected parent pipe.
pub fn poll_pipe_cancelled_or_broken(file: &std::fs::File, expected_token: &str) -> bool {
    use std::os::windows::io::AsRawHandle;
    let h = file.as_raw_handle() as HANDLE;
    let mut peek_buf = [0u8; 256];
    let mut bytes_read = 0u32;
    let mut total_avail = 0u32;
    let mut bytes_left = 0u32;
    let ok = unsafe {
        PeekNamedPipe(
            h,
            peek_buf.as_mut_ptr().cast(),
            peek_buf.len() as u32,
            &raw mut bytes_read,
            &raw mut total_avail,
            &raw mut bytes_left,
        )
    };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        return err == ERROR_BROKEN_PIPE || err == ERROR_PIPE_NOT_CONNECTED;
    }
    if bytes_read > 0 {
        // Consume only the bytes already proven buffered by `PeekNamedPipe` on this single
        // reader thread so synchronous `ReadFile` never blocks waiting for more data.
        let to_read = (bytes_read.min(total_avail) as usize).min(peek_buf.len()) as u32;
        let mut got = 0u32;
        if to_read > 0 {
            let _ = unsafe {
                ReadFile(
                    h,
                    peek_buf.as_mut_ptr().cast(),
                    to_read,
                    &raw mut got,
                    std::ptr::null_mut(),
                )
            };
        }
        let slice_len = if got > 0 {
            got as usize
        } else {
            bytes_read as usize
        };
        if let Ok(text) = std::str::from_utf8(&peek_buf[..slice_len]) {
            for line in text.lines() {
                if verify_cancel_control_line(line, expected_token) {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) struct OwnedEvent(isize);

impl OwnedEvent {
    pub(super) fn new_manual_reset() -> Result<Self, String> {
        let h = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if h.is_null() {
            let err = unsafe { GetLastError() };
            return Err(format!("CreateEventW failed (Win32 error {err})"));
        }
        Ok(Self(h as isize))
    }

    pub(super) fn handle(&self) -> HANDLE {
        self.0 as HANDLE
    }

    pub(super) fn set(&self) {
        unsafe {
            let _ = SetEvent(self.handle());
        }
    }

    pub(super) fn reset(&self) {
        unsafe {
            let _ = ResetEvent(self.handle());
        }
    }
}

impl Drop for OwnedEvent {
    fn drop(&mut self) {
        let h = self.0 as HANDLE;
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(h);
            }
        }
    }
}

/// Race-free manual-reset Win32 event + atomic flag used to wake overlapped Named Pipe I/O
/// deterministically even if triggered BEFORE the worker thread enters `ConnectNamedPipe`.
pub(super) struct AbortSignal {
    flag: AtomicBool,
    event: OwnedEvent,
}

impl AbortSignal {
    pub(super) fn new() -> Result<Self, String> {
        Ok(Self {
            flag: AtomicBool::new(false),
            event: OwnedEvent::new_manual_reset()?,
        })
    }

    pub(super) fn trigger(&self) {
        self.flag.store(true, Ordering::SeqCst);
        self.event.set();
    }

    pub(super) fn is_triggered(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    pub(super) fn event_handle(&self) -> HANDLE {
        self.event.handle()
    }
}

fn finish_cancelled_overlapped(h: HANDLE, ov: &mut OVERLAPPED) {
    unsafe {
        let _ = CancelIoEx(h, ov);
        let mut dummy = 0u32;
        let _ = GetOverlappedResult(h, ov, &raw mut dummy, 1);
    }
}

pub(super) fn overlapped_connect_named_pipe(
    h: HANDLE,
    abort: &AbortSignal,
    io_event: &OwnedEvent,
) -> Result<bool, String> {
    if abort.is_triggered() {
        return Ok(false);
    }
    io_event.reset();
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.hEvent = io_event.handle();
    let rc = unsafe { ConnectNamedPipe(h, &raw mut ov) };
    if rc != 0 {
        return Ok(true);
    }
    let err = unsafe { GetLastError() };
    match err {
        ERROR_PIPE_CONNECTED | ERROR_NO_DATA => Ok(true),
        ERROR_OPERATION_ABORTED => Ok(false),
        ERROR_IO_PENDING => {
            let handles = [abort.event_handle(), io_event.handle()];
            let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
            if wait == WAIT_OBJECT_0 {
                finish_cancelled_overlapped(h, &mut ov);
                return Ok(false);
            }
            if wait == WAIT_OBJECT_0 + 1 {
                let mut transferred = 0u32;
                let ok = unsafe { GetOverlappedResult(h, &raw const ov, &raw mut transferred, 0) };
                if ok != 0 {
                    return Ok(true);
                }
                let res_err = unsafe { GetLastError() };
                if res_err == ERROR_PIPE_CONNECTED || res_err == ERROR_NO_DATA {
                    return Ok(true);
                }
                if res_err == ERROR_OPERATION_ABORTED || abort.is_triggered() {
                    return Ok(false);
                }
                return Err(format!(
                    "ConnectNamedPipe overlapped completion failed (Win32 error {res_err})"
                ));
            }
            finish_cancelled_overlapped(h, &mut ov);
            Err(format!(
                "WaitForMultipleObjects on ConnectNamedPipe failed (rc {wait})"
            ))
        }
        other if abort.is_triggered() => {
            let _ = other;
            Ok(false)
        }
        other => Err(format!("ConnectNamedPipe failed (Win32 error {other})")),
    }
}

/// Overlapped `ReadFile` returning `Ok(None)` when aborted, `Ok(Some(0))` on EOF/broken pipe,
/// or `Ok(Some(n))` bytes read.
pub(super) fn overlapped_read_file(
    h: HANDLE,
    buf: &mut [u8],
    abort: &AbortSignal,
    io_event: &OwnedEvent,
) -> Result<Option<usize>, String> {
    if abort.is_triggered() {
        return Ok(None);
    }
    io_event.reset();
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.hEvent = io_event.handle();
    let mut got = 0u32;
    let rc = unsafe {
        ReadFile(
            h,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &raw mut got,
            &raw mut ov,
        )
    };
    if rc != 0 {
        return Ok(Some(got as usize));
    }
    let err = unsafe { GetLastError() };
    match err {
        ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED => Ok(Some(0)),
        ERROR_OPERATION_ABORTED => {
            if abort.is_triggered() {
                Ok(None)
            } else {
                Ok(Some(0))
            }
        }
        ERROR_IO_PENDING => {
            let handles = [abort.event_handle(), io_event.handle()];
            let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
            if wait == WAIT_OBJECT_0 {
                finish_cancelled_overlapped(h, &mut ov);
                return Ok(None);
            }
            if wait == WAIT_OBJECT_0 + 1 {
                let ok = unsafe { GetOverlappedResult(h, &raw const ov, &raw mut got, 0) };
                if ok != 0 {
                    return Ok(Some(got as usize));
                }
                let res_err = unsafe { GetLastError() };
                if res_err == ERROR_BROKEN_PIPE || res_err == ERROR_PIPE_NOT_CONNECTED {
                    return Ok(Some(0));
                }
                if res_err == ERROR_OPERATION_ABORTED || abort.is_triggered() {
                    return Ok(None);
                }
                return Err(format!(
                    "ReadFile overlapped completion failed (Win32 error {res_err})"
                ));
            }
            finish_cancelled_overlapped(h, &mut ov);
            Err(format!(
                "WaitForMultipleObjects on ReadFile failed (rc {wait})"
            ))
        }
        other if abort.is_triggered() => {
            let _ = other;
            Ok(None)
        }
        other => Err(format!(
            "ReadFile on helper pipe failed (Win32 error {other})"
        )),
    }
}

pub(super) fn overlapped_write_all(
    h: HANDLE,
    data: &[u8],
    chunk_limit: usize,
    abort: &AbortSignal,
    io_event: &OwnedEvent,
) -> Result<bool, String> {
    let mut written_total = 0usize;
    while written_total < data.len() {
        if abort.is_triggered() {
            return Ok(false);
        }
        let rem = &data[written_total..];
        let to_write = rem.len().min(chunk_limit) as u32;
        io_event.reset();
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = io_event.handle();
        let mut wrote = 0u32;
        let rc = unsafe {
            WriteFile(
                h,
                rem.as_ptr().cast(),
                to_write,
                &raw mut wrote,
                &raw mut ov,
            )
        };
        if rc == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_IO_PENDING {
                let handles = [abort.event_handle(), io_event.handle()];
                let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                if wait == WAIT_OBJECT_0 {
                    finish_cancelled_overlapped(h, &mut ov);
                    return Ok(false);
                }
                if wait == WAIT_OBJECT_0 + 1 {
                    let ok = unsafe { GetOverlappedResult(h, &raw const ov, &raw mut wrote, 0) };
                    if ok == 0 {
                        let res_err = unsafe { GetLastError() };
                        if res_err == ERROR_OPERATION_ABORTED || abort.is_triggered() {
                            return Ok(false);
                        }
                        return Err(format!(
                            "WriteFile overlapped completion failed (Win32 error {res_err})"
                        ));
                    }
                } else {
                    finish_cancelled_overlapped(h, &mut ov);
                    return Err(format!(
                        "WaitForMultipleObjects on WriteFile failed (rc {wait})"
                    ));
                }
            } else if err == ERROR_OPERATION_ABORTED || abort.is_triggered() {
                return Ok(false);
            } else {
                return Err(format!(
                    "WriteFile on helper duplex pipe failed (Win32 error {err})"
                ));
            }
        }
        if wrote == 0 {
            return Err("WriteFile wrote 0 bytes to helper duplex pipe".into());
        }
        written_total += wrote as usize;
    }
    Ok(true)
}

fn send_win_cancel_and_disconnect(h: HANDLE, token: &str) {
    if let Ok(mut bytes) = serde_json::to_vec(&HelperControlCmd::Cancel {
        token: token.to_string(),
    }) {
        bytes.push(b'\n');
        if let Ok(io_event) = OwnedEvent::new_manual_reset() {
            let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
            ov.hEvent = io_event.handle();
            let mut wrote = 0u32;
            let rc = unsafe {
                WriteFile(
                    h,
                    bytes.as_ptr().cast(),
                    bytes.len() as u32,
                    &raw mut wrote,
                    &raw mut ov,
                )
            };
            if rc == 0 && unsafe { GetLastError() } == ERROR_IO_PENDING {
                let w = unsafe { WaitForSingleObject(io_event.handle(), 200) };
                if w != WAIT_OBJECT_0 {
                    finish_cancelled_overlapped(h, &mut ov);
                } else {
                    let _ = unsafe { GetOverlappedResult(h, &raw const ov, &raw mut wrote, 0) };
                }
            }
        }
        // Give the helper's 80ms poller a brief window to observe the cancel frame before tearing
        // down the pipe (which also triggers `ERROR_BROKEN_PIPE`).
        std::thread::sleep(Duration::from_millis(120));
    }
    unsafe {
        DisconnectNamedPipe(h);
    }
}

struct SendPipeHandle(isize);

impl Drop for SendPipeHandle {
    fn drop(&mut self) {
        let h = self.0 as HANDLE;
        if h != INVALID_HANDLE_VALUE && !h.is_null() {
            unsafe {
                CloseHandle(h);
            }
        }
    }
}

fn verify_connected_client_pid(pipe_handle: HANDLE, expected_pid: &AtomicU32) -> bool {
    let mut client_pid = 0u32;
    let ok = unsafe { GetNamedPipeClientProcessId(pipe_handle, &raw mut client_pid) };
    if ok == 0 || client_pid == 0 {
        return false;
    }
    // Wait briefly if `ShellExecuteExW` hasn't published the child PID yet (sub-millisecond race).
    let start = Instant::now();
    loop {
        let want = expected_pid.load(Ordering::SeqCst);
        if want != 0 {
            return client_pid == want;
        }
        if start.elapsed() > Duration::from_secs(2) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

const MAX_PIPE_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_PIPE_AUTH_ATTEMPTS: usize = 8;

pub fn invoke_elevated_helper<T: DeserializeOwned>(helper_args: &[String]) -> Result<T, String> {
    invoke_elevated_helper_with_timeout(helper_args, Duration::from_secs(180))
}

pub fn invoke_elevated_helper_with_timeout<T: DeserializeOwned>(
    helper_args: &[String],
    timeout: Duration,
) -> Result<T, String> {
    let mut pipe_rand = [0u8; 16];
    getrandom::fill(&mut pipe_rand).map_err(|e| format!("RNG failure: {e}"))?;
    let pipe_id = hex::encode(pipe_rand);
    let pipe_name = format!(r"\\.\pipe\gfl-elev-{pipe_id}");
    let pipe_w = encode_wide_nul(&pipe_name);

    let standalone_helper = crate::elevate::resolve_standalone_helper_binary();
    let is_standalone = standalone_helper.is_some();

    // Standalone `gfl-helper.exe` uses `D:P(A;;GA;;;SY)(A;;GA;;;BA)` (ZERO `OW`, ZERO `%TEMP%\auth.tok`)
    // paired with kernel `GetNamedPipeClientProcessId` + helper-side `GetNamedPipeServerProcessId` +
    // same-session + install-dir + Authenticode signer certificate pinning.
    let (auth_token, tok_guard, sddl) = if is_standalone {
        (String::new(), None, RESTRICTED_STANDALONE_HELPER_SDDL)
    } else {
        let mut tok_rand = [0u8; 16];
        getrandom::fill(&mut tok_rand).map_err(|e| format!("RNG failure: {e}"))?;
        let tok = hex::encode(tok_rand);
        let guard = WinTokenFileGuard::create(&pipe_id, &tok)?;
        (tok, Some(guard), RESTRICTED_IPC_SDDL)
    };

    let sd = OwnedSecurityDescriptor::from_sddl(sddl)?;
    let sa = sd.as_security_attributes();

    let raw_pipe = unsafe {
        CreateNamedPipeW(
            pipe_w.as_ptr(),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            MAX_PIPE_RESPONSE_BYTES as u32,
            MAX_PIPE_RESPONSE_BYTES as u32,
            5_000,
            &raw const sa,
        )
    };
    if raw_pipe == INVALID_HANDLE_VALUE || raw_pipe.is_null() {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "Failed to create secure IPC pipe (Win32 error {code})"
        ));
    }
    let send_pipe = Arc::new(SendPipeHandle(raw_pipe as isize));
    let send_pipe_reader = Arc::clone(&send_pipe);
    let expected_pid = Arc::new(AtomicU32::new(0));
    let expected_pid_reader = Arc::clone(&expected_pid);

    let (exe_str, full_args) = if let Some(helper_exe) = standalone_helper {
        let mut args = crate::elevate::translate_to_standalone_helper_args(helper_args);
        args.push("--pipe".to_string());
        args.push(pipe_name.clone());
        (helper_exe.to_string_lossy().into_owned(), args)
    } else {
        let exe = std::env::current_exe().map_err(|e| format!("cannot locate current exe: {e}"))?;
        let mut args = Vec::with_capacity(helper_args.len() + 5);
        args.push("--gfl-helper".to_string());
        args.extend(helper_args.iter().cloned());
        args.push("--pipe".to_string());
        args.push(pipe_name.clone());
        args.push("--token-file".to_string());
        args.push(
            tok_guard
                .as_ref()
                .expect("legacy mode creates tok_guard")
                .tok_path
                .to_string_lossy()
                .into_owned(),
        );
        (exe.to_string_lossy().into_owned(), args)
    };

    if full_args.iter().any(|a| a.contains('\0')) {
        return Err("NUL byte prohibited in Windows elevation helper argument".into());
    }
    let params_joined = full_args
        .iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ");

    let abort = Arc::new(AbortSignal::new()?);
    let abort_reader = Arc::clone(&abort);
    let connected = Arc::new(AtomicBool::new(false));
    let connected_reader = Arc::clone(&connected);
    let reader_done = Arc::new(AtomicBool::new(false));
    let reader_done_worker = Arc::clone(&reader_done);

    let reader = std::thread::spawn(move || -> Result<Vec<u8>, String> {
        struct DoneFlag(Arc<AtomicBool>);
        impl Drop for DoneFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let _done_guard = DoneFlag(reader_done_worker);
        run_win_non_stream_pipe_reader(
            send_pipe_reader.0 as HANDLE,
            &expected_pid_reader,
            &abort_reader,
            &connected_reader,
        )
    });

    let verb_w = encode_wide_nul("runas");
    let file_w = encode_wide_nul(&exe_str);
    let params_w = encode_wide_nul(&params_joined);
    let sys32_dir = trusted_system32_wide();

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    sei.lpVerb = verb_w.as_ptr();
    sei.lpFile = file_w.as_ptr();
    sei.lpParameters = params_w.as_ptr();
    sei.lpDirectory = sys32_dir.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
    sei.nShow = SW_HIDE;

    let ok = unsafe { ShellExecuteExW(&raw mut sei) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        abort.trigger();
        let _ = reader.join();
        drop(send_pipe);
        drop(tok_guard);
        if err == ERROR_CANCELLED {
            return Err("Administrator permission (UAC) was declined.".into());
        }
        return Err(format!(
            "Failed to launch elevated helper (Win32 error {err})"
        ));
    }

    if !sei.hProcess.is_null() {
        let pid = unsafe { GetProcessId(sei.hProcess) };
        expected_pid.store(pid, Ordering::SeqCst);
    }

    let mut exit_code = 0u32;
    let mut timed_out = false;
    if !sei.hProcess.is_null() {
        let timeout_ms = timeout.as_millis().min(u32::MAX as u128 - 1) as u32;
        let wait_rc = unsafe { WaitForSingleObject(sei.hProcess, timeout_ms) };
        if wait_rc != WAIT_OBJECT_0 {
            timed_out = true;
            abort.trigger();
            unsafe {
                TerminateProcess(sei.hProcess, 1);
            }
        }
        unsafe {
            GetExitCodeProcess(sei.hProcess, &raw mut exit_code);
            CloseHandle(sei.hProcess);
        }
    }

    if !timed_out {
        wait_or_abort_pipe_worker(&connected, &reader_done, &abort);
    }

    let raw = reader
        .join()
        .map_err(|_| "Elevated helper pipe reader panicked".to_string())??;
    drop(send_pipe);
    drop(tok_guard);

    if timed_out {
        return Err("Elevated helper timed out.".into());
    }
    if raw.is_empty() {
        return Err(format!(
            "Elevated helper exited without response (code {exit_code})"
        ));
    }

    let env: HelperEnvelope<T> = serde_json::from_slice(&raw)
        .map_err(|e| format!("Invalid response from elevated helper: {e}"))?;
    match env {
        HelperEnvelope::Ok {
            token: resp_tok,
            data,
        } if resp_tok == auth_token => {
            if exit_code != 0 {
                return Err(format!(
                    "Elevated helper reported non-zero exit code {exit_code}"
                ));
            }
            Ok(data)
        }
        HelperEnvelope::Err {
            token: resp_tok,
            message,
        } if resp_tok == auth_token => Err(message),
        _ => Err("Elevated helper authentication token mismatch".into()),
    }
}

mod stream;
pub use stream::invoke_elevated_stream_helper;

/// Non-streaming overlapped Named Pipe accept + PID verification + bounded read loop with bounded
/// retry on unauthorized same-user clients (`MAX_PIPE_AUTH_ATTEMPTS`) and race-free abort handling.
fn run_win_non_stream_pipe_reader(
    h: HANDLE,
    expected_pid: &AtomicU32,
    abort: &AbortSignal,
    connected: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let io_event = OwnedEvent::new_manual_reset()?;
    let mut authenticated = false;
    for _ in 0..MAX_PIPE_AUTH_ATTEMPTS {
        if !overlapped_connect_named_pipe(h, abort, &io_event)? {
            return Ok(Vec::new());
        }
        if abort.is_triggered() {
            unsafe {
                DisconnectNamedPipe(h);
            }
            return Ok(Vec::new());
        }
        if !verify_connected_client_pid(h, expected_pid) {
            unsafe {
                DisconnectNamedPipe(h);
            }
            continue;
        }
        authenticated = true;
        connected.store(true, Ordering::SeqCst);
        break;
    }

    if !authenticated {
        if abort.is_triggered() {
            return Ok(Vec::new());
        }
        return Err("Rejected unauthorized Named Pipe client PID".into());
    }

    let mut out = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match overlapped_read_file(h, &mut chunk, abort, &io_event)? {
            None | Some(0) => break,
            Some(got) => {
                if out.len() + got > MAX_PIPE_RESPONSE_BYTES {
                    return Err("Elevated helper response exceeded 64 KiB cap".into());
                }
                out.extend_from_slice(&chunk[..got]);
            }
        }
    }
    Ok(out)
}

/// Wait briefly for a pipe worker thread to finish draining after the elevated child process has
/// exited; if the child exited before completing the pipe handshake (or a leaked handle keeps the
/// pipe open past the bounded drain window), signal the manual-reset abort event so overlapped
/// `ConnectNamedPipe` / `ReadFile` wakes deterministically with zero TOCTOU race.
fn wait_or_abort_pipe_worker(
    handshake_complete: &AtomicBool,
    worker_done: &AtomicBool,
    abort: &AbortSignal,
) {
    let pre_handshake_grace = Duration::from_millis(150);
    let post_handshake_grace = Duration::from_secs(5);
    let start = Instant::now();
    loop {
        if worker_done.load(Ordering::SeqCst) {
            return;
        }
        let limit = if handshake_complete.load(Ordering::SeqCst) {
            post_handshake_grace
        } else {
            pre_handshake_grace
        };
        if start.elapsed() >= limit {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    abort.trigger();
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::elevate::protocol::{AuthenticatedStreamRequest, HelperControlCmd, HelperStreamMsg};
    use crate::elevate::worker::run_authenticated_helper_stream_win;
    use gfl_usb::WriteProgress;
    use serde::{Deserialize, Serialize};
    use std::sync::mpsc;

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct DummyJob {
        label: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct DummyOut {
        ok: bool,
    }

    fn create_test_duplex_pipe() -> (String, SendPipeHandle) {
        let mut rand_bytes = [0u8; 16];
        getrandom::fill(&mut rand_bytes).expect("rng");
        let pipe_name = format!(r"\\.\pipe\gfl-test-{}", hex::encode(rand_bytes));
        let pipe_w = encode_wide_nul(&pipe_name);
        let sd = OwnedSecurityDescriptor::from_sddl(RESTRICTED_IPC_SDDL).expect("sddl");
        let sa = sd.as_security_attributes();
        let raw_pipe = unsafe {
            CreateNamedPipeW(
                pipe_w.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64 * 1024,
                64 * 1024,
                5_000,
                &raw const sa,
            )
        };
        assert!(
            raw_pipe != INVALID_HANDLE_VALUE && !raw_pipe.is_null(),
            "CreateNamedPipeW failed: {}",
            unsafe { GetLastError() }
        );
        (pipe_name, SendPipeHandle(raw_pipe as isize))
    }

    fn read_server_line(h: HANDLE, buf: &mut Vec<u8>) -> Result<String, u32> {
        loop {
            if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = buf.drain(..=pos).collect();
                return Ok(String::from_utf8_lossy(&line).to_string());
            }
            let mut chunk = [0u8; 4096];
            let mut got = 0u32;
            let ok = unsafe {
                ReadFile(
                    h,
                    chunk.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &raw mut got,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(unsafe { GetLastError() });
            }
            if got == 0 {
                return Err(ERROR_BROKEN_PIPE);
            }
            buf.extend_from_slice(&chunk[..got as usize]);
        }
    }

    fn write_server_all(h: HANDLE, data: &[u8]) {
        let mut offset = 0usize;
        while offset < data.len() {
            let mut wrote = 0u32;
            let ok = unsafe {
                WriteFile(
                    h,
                    data[offset..].as_ptr().cast(),
                    (data.len() - offset) as u32,
                    &raw mut wrote,
                    std::ptr::null_mut(),
                )
            };
            assert!(ok != 0, "WriteFile failed: {}", unsafe { GetLastError() });
            offset += wrote as usize;
        }
    }

    #[test]
    fn high_frequency_progress_with_concurrent_cancel_never_deadlocks() {
        let (pipe_name, server_pipe) = create_test_duplex_pipe();
        let token = "0123456789abcdef0123456789abcdef";
        let (done_tx, done_rx) = mpsc::channel::<(i32, Duration)>();

        let client_pipe_name = pipe_name.clone();
        let client_handle = std::thread::spawn(move || {
            let client_file = open_pipe_client_duplex_anonymous(Path::new(&client_pipe_name))
                .expect("client connect duplex pipe");
            let start = Instant::now();
            let code = run_authenticated_helper_stream_win::<DummyJob, DummyOut, _>(
                client_file,
                token,
                "win_pipe_cancel_stress",
                |_job, cancel, on_progress| {
                    let mut done = 0u64;
                    while !cancel.load(Ordering::SeqCst) {
                        done += 4096;
                        on_progress(HelperProgress {
                            progress: WriteProgress {
                                current: "streaming".into(),
                                bytes_done: done,
                                bytes_total: 100 * 1024 * 1024,
                            },
                            is_verify: false,
                        });
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err("Build cancelled.".into())
                },
            );
            let _ = done_tx.send((code, start.elapsed()));
        });

        let h = server_pipe.0 as HANDLE;
        let conn_ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
        if conn_ok == 0 {
            let err = unsafe { GetLastError() };
            assert_eq!(err, ERROR_PIPE_CONNECTED, "ConnectNamedPipe failed: {err}");
        }

        let mut pending = Vec::new();
        let hello = read_server_line(h, &mut pending).expect("read client hello");
        assert!(verify_client_hello_line(hello.as_bytes(), token));

        let mut req_bytes = serde_json::to_vec(&AuthenticatedStreamRequest {
            token: token.to_string(),
            job: DummyJob {
                label: "stress".into(),
            },
        })
        .expect("serialize job");
        req_bytes.push(b'\n');
        write_server_all(h, &req_bytes);

        // Wait until at least one progress frame arrives while worker emits rapidly.
        let mut saw_progress = false;
        for _ in 0..20 {
            let line = read_server_line(h, &mut pending).expect("read progress frame");
            if let Ok(HelperStreamMsg::<DummyOut>::Progress { .. }) = serde_json::from_str(&line) {
                saw_progress = true;
                break;
            }
        }
        assert!(
            saw_progress,
            "expected at least one progress frame before cancel"
        );

        // Send cancel control frame mid-stream and time how fast the worker terminates.
        let cancel_sent = Instant::now();
        let mut cancel_bytes = serde_json::to_vec(&HelperControlCmd::Cancel {
            token: token.to_string(),
        })
        .expect("serialize cancel");
        cancel_bytes.push(b'\n');
        write_server_all(h, &cancel_bytes);

        // Drain final Done/Err frame so server pipe doesn't block worker writes.
        let mut saw_cancel_err = false;
        while let Ok(line) = read_server_line(h, &mut pending) {
            if let Ok(HelperStreamMsg::<DummyOut>::Done(HelperEnvelope::Err { message, .. })) =
                serde_json::from_str(&line)
            {
                assert!(
                    message.contains("cancelled"),
                    "unexpected message: {message}"
                );
                saw_cancel_err = true;
                break;
            }
        }
        assert!(saw_cancel_err, "worker must emit Err(Build cancelled.)");

        let (exit_code, _total_elapsed) = done_rx
            .recv_timeout(Duration::from_millis(500))
            .expect("worker deadlocked after cancel frame");
        let cancel_latency = cancel_sent.elapsed();
        assert_eq!(exit_code, 1);
        assert!(
            cancel_latency < Duration::from_millis(500),
            "cancel took too long: {cancel_latency:?}"
        );
        client_handle.join().expect("client thread join");
        unsafe {
            DisconnectNamedPipe(h);
        }
        drop(server_pipe);
    }

    #[test]
    fn broken_parent_pipe_triggers_clean_exit_under_500ms() {
        let (pipe_name, server_pipe) = create_test_duplex_pipe();
        let token = "fedcba9876543210fedcba9876543210";
        let (done_tx, done_rx) = mpsc::channel::<i32>();

        let client_pipe_name = pipe_name.clone();
        let client_handle = std::thread::spawn(move || {
            let client_file = open_pipe_client_duplex_anonymous(Path::new(&client_pipe_name))
                .expect("client connect duplex pipe");
            let code = run_authenticated_helper_stream_win::<DummyJob, DummyOut, _>(
                client_file,
                token,
                "win_pipe_broken_test",
                |_job, cancel, on_progress| {
                    while !cancel.load(Ordering::SeqCst) {
                        on_progress(HelperProgress {
                            progress: WriteProgress {
                                current: "streaming".into(),
                                bytes_done: 1024,
                                bytes_total: 10 * 1024 * 1024,
                            },
                            is_verify: false,
                        });
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err("Build cancelled.".into())
                },
            );
            let _ = done_tx.send(code);
        });

        let h = server_pipe.0 as HANDLE;
        let conn_ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
        if conn_ok == 0 {
            let err = unsafe { GetLastError() };
            assert_eq!(err, ERROR_PIPE_CONNECTED);
        }
        let mut pending = Vec::new();
        let hello = read_server_line(h, &mut pending).expect("hello");
        assert!(verify_client_hello_line(hello.as_bytes(), token));
        let mut req_bytes = serde_json::to_vec(&AuthenticatedStreamRequest {
            token: token.to_string(),
            job: DummyJob {
                label: "broken".into(),
            },
        })
        .expect("serialize job");
        req_bytes.push(b'\n');
        write_server_all(h, &req_bytes);
        let _ = read_server_line(h, &mut pending).expect("first progress");

        // Abruptly disconnect & close server handle to simulate parent crash.
        let closed_at = Instant::now();
        unsafe {
            DisconnectNamedPipe(h);
        }
        drop(server_pipe);

        let exit_code = done_rx
            .recv_timeout(Duration::from_millis(500))
            .expect("worker deadlocked on broken pipe");
        // Server disconnected & dropped `server_pipe` before `send_stream_done`, so writing the
        // terminal `Done` frame fails with broken pipe and `send_stream_done` returns exit code 2.
        assert_eq!(exit_code, 2);
        assert!(closed_at.elapsed() < Duration::from_millis(500));
        client_handle.join().expect("client thread join");
    }

    #[test]
    fn multi_mib_usb_payload_roundtrips_over_windows_duplex_named_pipe() {
        use crate::elevate::protocol::FlashUsbJob;
        use gfl_schema::{BootMenu, GeneratedPayload, OverlayFile};

        let (pipe_name, server_pipe) = create_test_duplex_pipe();
        let token = "11223344556677889900aabbccddeeff";
        let big_agent: Vec<u8> = (0u8..=255).cycle().take(3 * 1024 * 1024).collect();
        let expected_len = big_agent.len();
        let job = FlashUsbJob {
            disk_id: r"\\.\PhysicalDrive9".into(),
            iso_path: PathBuf::from(r"C:\test\ubuntu-26.04.1-desktop-amd64.iso"),
            payload: GeneratedPayload {
                adapter_id: "ubuntu-subiquity-v2".into(),
                distro_id: "ubuntu-26.04-lts-desktop".into(),
                volume_label: "CIDATA".into(),
                overlay_files: vec![
                    OverlayFile::binary("gfl/payload/gfl-agent", big_agent),
                    OverlayFile::text("gfl/payload/00-plan-meta.json", "{}\n"),
                ],
                boot_menu: BootMenu {
                    grub_cfg_paths: vec!["EFI/ubuntu/grub.cfg".into()],
                    timeout_secs: 10,
                    default_kernel: "/casper/vmlinuz".into(),
                    default_initrd: "/casper/initrd".into(),
                    default_base_args: vec![],
                    default_post_args: vec![],
                    uses_triple_dash: true,
                    entries: vec![],
                },
                vm_seed_label: "CIDATA".into(),
                vm_seed_files: vec![],
                vm_seed_kernel_args: vec![],
                l2g: None,
            },
            allow_fixed_usb: true,
            expected_size: Some(36 * 1024 * 1024 * 1024),
            expected_serial: Some("GFL-WIN-PIPE-TEST".into()),
            efi_binaries: None,
            offline_cache_dir: None,
            expected_iso_sha256: None,
        };

        let mut req_bytes = serde_json::to_vec(&AuthenticatedStreamRequest {
            token: token.to_string(),
            job,
        })
        .expect("serialize multi-MiB FlashUsbJob");
        req_bytes.push(b'\n');
        assert!(
            (req_bytes.len() as u64) < MAX_FLASH_REQUEST_BYTES / 4,
            "base64 FlashUsbJob should stay well under IPC cap, got {} bytes",
            req_bytes.len()
        );

        let client_pipe_name = pipe_name.clone();
        let client_handle = std::thread::spawn(move || {
            let client_file = open_pipe_client_duplex_anonymous(Path::new(&client_pipe_name))
                .expect("client connect duplex pipe");
            run_authenticated_helper_stream_win::<FlashUsbJob, usize, _>(
                client_file,
                token,
                "win_pipe_large_usb",
                |received_job, _cancel, _on_progress| {
                    let agent = received_job
                        .payload
                        .overlay_files
                        .iter()
                        .find(|f| f.path == "gfl/payload/gfl-agent")
                        .ok_or_else(|| "missing gfl-agent".to_string())?;
                    Ok(agent.contents.len())
                },
            )
        });

        let h = server_pipe.0 as HANDLE;
        let conn_ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
        if conn_ok == 0 {
            let err = unsafe { GetLastError() };
            assert_eq!(err, ERROR_PIPE_CONNECTED);
        }
        let mut pending = Vec::new();
        let hello = read_server_line(h, &mut pending).expect("hello");
        assert!(verify_client_hello_line(hello.as_bytes(), token));
        write_server_all(h, &req_bytes);

        let done_line = read_server_line(h, &mut pending).expect("done line");
        match parse_validated_stream_line::<usize>(&done_line, token).expect("valid done") {
            ValidatedStreamEvent::Outcome(Ok(len)) => assert_eq!(len, expected_len),
            other => panic!("unexpected stream event: {other:?}"),
        }
        assert_eq!(client_handle.join().expect("client join"), 0);
        unsafe {
            DisconnectNamedPipe(h);
        }
        drop(server_pipe);
    }

    #[test]
    fn early_exit_before_handshake_unblocks_connect_named_pipe_without_deadlock() {
        let mut rand_bytes = [0u8; 16];
        getrandom::fill(&mut rand_bytes).expect("rng");
        let pipe_name = format!(r"\\.\pipe\gfl-test-ov-{}", hex::encode(rand_bytes));
        let pipe_w = encode_wide_nul(&pipe_name);
        let sd = OwnedSecurityDescriptor::from_sddl(RESTRICTED_IPC_SDDL).expect("sddl");
        let sa = sd.as_security_attributes();
        let raw_pipe = unsafe {
            CreateNamedPipeW(
                pipe_w.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64 * 1024,
                64 * 1024,
                5_000,
                &raw const sa,
            )
        };
        assert!(raw_pipe != INVALID_HANDLE_VALUE && !raw_pipe.is_null());
        let server_pipe = Arc::new(SendPipeHandle(raw_pipe as isize));
        let worker_pipe = Arc::clone(&server_pipe);
        let abort = Arc::new(AbortSignal::new().expect("abort event"));
        let abort_w = Arc::clone(&abort);
        let handshake_complete = Arc::new(AtomicBool::new(false));
        let worker_done = Arc::new(AtomicBool::new(false));
        let worker_done_w = Arc::clone(&worker_done);

        let io_worker = std::thread::spawn(move || -> Result<Option<()>, String> {
            struct DoneGuard(Arc<AtomicBool>);
            impl Drop for DoneGuard {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _g = DoneGuard(worker_done_w);
            let io_ev = OwnedEvent::new_manual_reset()?;
            let h = worker_pipe.0 as HANDLE;
            if !overlapped_connect_named_pipe(h, &abort_w, &io_ev)? {
                return Ok(None);
            }
            if abort_w.is_triggered() {
                unsafe {
                    DisconnectNamedPipe(h);
                }
                return Ok(None);
            }
            Ok(Some(()))
        });

        std::thread::sleep(Duration::from_millis(30));
        let t0 = Instant::now();
        wait_or_abort_pipe_worker(&handshake_complete, &worker_done, &abort);
        let res = io_worker.join().expect("worker joined without deadlock");
        assert_eq!(res, Ok(None));
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "abort took too long: {:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn non_stream_pipe_reader_retries_unauthorized_client_and_aborts_cleanly_on_wakeup() {
        let mut rand_bytes = [0u8; 16];
        getrandom::fill(&mut rand_bytes).expect("rng");
        let pipe_name = format!(r"\\.\pipe\gfl-test-ns-{}", hex::encode(rand_bytes));
        let pipe_w = encode_wide_nul(&pipe_name);
        let sd = OwnedSecurityDescriptor::from_sddl(RESTRICTED_IPC_SDDL).expect("sddl");
        let sa = sd.as_security_attributes();
        let raw_pipe = unsafe {
            CreateNamedPipeW(
                pipe_w.as_ptr(),
                PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                MAX_PIPE_RESPONSE_BYTES as u32,
                5_000,
                &raw const sa,
            )
        };
        assert!(raw_pipe != INVALID_HANDLE_VALUE && !raw_pipe.is_null());
        let pipe = Arc::new(SendPipeHandle(raw_pipe as isize));
        let pipe_w_handle = Arc::clone(&pipe);

        // Expect a different PID than ours so our spoof probe is rejected without aborting the loop.
        let expected_pid = Arc::new(AtomicU32::new(std::process::id().wrapping_add(9999)));
        let expected_pid_w = Arc::clone(&expected_pid);
        let abort = Arc::new(AbortSignal::new().expect("abort event"));
        let abort_w = Arc::clone(&abort);
        let connected = Arc::new(AtomicBool::new(false));
        let connected_w = Arc::clone(&connected);
        let reader_done = Arc::new(AtomicBool::new(false));
        let reader_done_w = Arc::clone(&reader_done);

        let reader = std::thread::spawn(move || {
            struct DoneGuard(Arc<AtomicBool>);
            impl Drop for DoneGuard {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _g = DoneGuard(reader_done_w);
            run_win_non_stream_pipe_reader(
                pipe_w_handle.0 as HANDLE,
                &expected_pid_w,
                &abort_w,
                &connected_w,
            )
        });

        std::thread::sleep(Duration::from_millis(30));
        // Unauthorized same-user probe must be rejected WITHOUT aborting the reader thread!
        let _ = open_pipe_client_anonymous(Path::new(&pipe_name));
        std::thread::sleep(Duration::from_millis(40));
        assert!(
            !reader_done.load(Ordering::SeqCst),
            "single unauthorized client should not DoS non-stream pipe reader"
        );

        wait_or_abort_pipe_worker(&connected, &reader_done, &abort);
        let out = reader.join().expect("reader join");
        assert_eq!(out, Ok(Vec::new()));
    }

    #[test]
    fn standalone_zero_ow_overlapped_pipe_abort_before_and_during_connect_never_deadlocks() {
        // Stress 30 iterations covering abort BEFORE thread starts, immediately on spawn,
        // and AFTER entering ConnectNamedPipe — proving zero TOCTOU deadlock under zero-OW SDDL.
        for iter in 0..30u32 {
            let mut rand_bytes = [0u8; 16];
            getrandom::fill(&mut rand_bytes).expect("rng");
            let pipe_name = format!(
                r"\\.\pipe\gfl-test-no-ow-{iter}-{}",
                hex::encode(rand_bytes)
            );
            let pipe_w = encode_wide_nul(&pipe_name);
            let sd = OwnedSecurityDescriptor::from_sddl(RESTRICTED_STANDALONE_HELPER_SDDL)
                .expect("zero-OW SDDL");
            let sa = sd.as_security_attributes();

            let raw_pipe = unsafe {
                CreateNamedPipeW(
                    pipe_w.as_ptr(),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    64 * 1024,
                    64 * 1024,
                    5_000,
                    &raw const sa,
                )
            };
            assert!(
                raw_pipe != INVALID_HANDLE_VALUE && !raw_pipe.is_null(),
                "CreateNamedPipeW with zero-OW overlapped SDDL failed: {}",
                unsafe { GetLastError() }
            );
            let pipe = Arc::new(SendPipeHandle(raw_pipe as isize));
            let worker_pipe = Arc::clone(&pipe);
            let abort = Arc::new(AbortSignal::new().expect("abort event"));
            let abort_w = Arc::clone(&abort);

            // On iteration 0, verify Medium-IL same-user client gets PermissionDenied!
            if iter == 0 && !is_current_process_elevated() {
                let client_err = open_pipe_client_duplex_anonymous(Path::new(&pipe_name))
                    .expect_err("Medium-IL client must NOT open zero-OW SDDL pipe");
                assert_eq!(client_err.kind(), std::io::ErrorKind::PermissionDenied);
            }

            // On even iterations < 10, fire abort BEFORE spawning worker to hammer the old TOCTOU!
            if iter < 10 && iter % 2 == 0 {
                abort.trigger();
            }

            let worker = std::thread::spawn(move || -> Result<bool, String> {
                if iter % 3 == 1 {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let io_ev = OwnedEvent::new_manual_reset()?;
                overlapped_connect_named_pipe(worker_pipe.0 as HANDLE, &abort_w, &io_ev)
            });

            if !(iter < 10 && iter % 2 == 0) {
                if iter >= 20 {
                    std::thread::sleep(Duration::from_millis(10));
                }
                abort.trigger();
            }

            let t0 = Instant::now();
            assert_eq!(worker.join().expect("worker join"), Ok(false));
            assert!(
                t0.elapsed() < Duration::from_millis(500),
                "overlapped abort on iter {iter} took {:?}",
                t0.elapsed()
            );
        }
    }
}
