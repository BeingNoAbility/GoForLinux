//! Hardened Windows reverse-verified Named Pipe IPC for `gfl-helper.exe`.
//!
//! Security invariants:
//! - Strict SDDL DACL **`D:P(A;;GA;;;SY)(A;;GA;;;BA)`** — ZERO `OW` (no Medium-IL client can open
//!   the pipe) and ZERO `%TEMP%\auth.tok` files on disk!
//! - Single-instance `FILE_FLAG_FIRST_PIPE_INSTANCE | PIPE_REJECT_REMOTE_CLIENTS`.
//! - Kernel peer identity verification via `GetNamedPipeServerProcessId` -> `ProcessIdToSessionId`
//!   (compatible with Over-the-Shoulder UAC in the same interactive session) + same-directory
//!   executable check (`QueryFullProcessImageNameW`) + dual-mode `WinVerifyTrust` Authenticode
//!   check (hard-enforced under `--features require-authenticode`).

#![cfg(windows)]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{CloseHandle, FreeLibrary, GetLastError, HANDLE, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};

/// Protected DACL granting access exclusively to LocalSystem (`SY`) and Built-in Admins (`BA`).
/// Omits `OW` intentionally so unprivileged Medium-IL same-user processes cannot open client
/// handles to the pipe.
pub const RESTRICTED_HELPER_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)";

/// Allowed peer executable filenames residing in the same install directory as `gfl-helper.exe`.
const ALLOWED_PEER_EXES: &[&str] = &["goforlinux-desktop.exe", "gfl.exe", "gfl-helper.exe"];

fn wide_nul(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct OwnedLib(HMODULE);
impl Drop for OwnedLib {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }
}

/// Validate a Windows elevation pipe path (`\\.\pipe\gfl-elev-<32 hex chars>`).
pub fn is_valid_helper_pipe_name(pipe: &str) -> bool {
    let Some(suffix) = pipe.strip_prefix(r"\\.\pipe\gfl-elev-") else {
        return false;
    };
    suffix.len() == 32 && suffix.bytes().all(|b| b.is_ascii_hexdigit())
}

fn query_process_image_path(pid: u32) -> Result<PathBuf, String> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        let code = unsafe { GetLastError() };
        return Err(format!("OpenProcess({pid}) failed (Win32 error {code})"));
    }
    let _guard = OwnedHandle(h);
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &raw mut len)
    };
    if ok == 0 || len == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "QueryFullProcessImageNameW({pid}) failed (Win32 error {code})"
        ));
    }
    Ok(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
}

/// Dual-mode Authenticode signature check via `System32\wintrust.dll::WinVerifyTrust`
/// (`WINTRUST_ACTION_GENERIC_VERIFY_V2`).
///
/// Returns `Ok(true)` if validly Authenticode-signed, `Ok(false)` if unsigned/untrusted in dev
/// mode, and `Err(...)` whenever compiled with `--features require-authenticode` and verification
/// does not succeed.
pub fn verify_authenticode_signature(exe_path: &Path) -> Result<bool, String> {
    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    #[repr(C)]
    struct WintrustFileInfo {
        cb_struct: u32,
        pcwsz_file_path: *const u16,
        h_file: HANDLE,
        pg_known_subject: *const Guid,
    }
    #[repr(C)]
    struct WintrustData {
        cb_struct: u32,
        p_policy_callback_data: *mut core::ffi::c_void,
        p_sip_client_data: *mut core::ffi::c_void,
        dw_ui_choice: u32,
        fdw_revocation_checks: u32,
        dw_union_choice: u32,
        p_file: *mut WintrustFileInfo,
        dw_state_action: u32,
        h_wvt_state_data: HANDLE,
        pwsz_url_reference: *const u16,
        dw_prov_flags: u32,
        dw_ui_context: u32,
        p_signature_settings: *mut core::ffi::c_void,
    }
    type FnWinVerifyTrust =
        unsafe extern "system" fn(HANDLE, *mut Guid, *mut core::ffi::c_void) -> i32;

    const WTD_UI_NONE: u32 = 2;
    const WTD_REVOKE_NONE: u32 = 0;
    const WTD_CHOICE_FILE: u32 = 1;
    const WTD_STATEACTION_VERIFY: u32 = 1;
    const WTD_STATEACTION_CLOSE: u32 = 2;
    const WTD_CACHE_ONLY_URL_RETRIEVAL: u32 = 0x0000_1000;

    let dll_w = wide_nul("wintrust.dll");
    let lib_h = unsafe {
        LoadLibraryExW(
            dll_w.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if lib_h.is_null() {
        if cfg!(feature = "require-authenticode") {
            return Err("failed to load System32\\wintrust.dll for Authenticode check".into());
        }
        return Ok(false);
    }
    let _lib = OwnedLib(lib_h);

    type RawFarProc = unsafe extern "system" fn() -> isize;
    let verify_fn: FnWinVerifyTrust = unsafe {
        let Some(sym) = GetProcAddress(lib_h, c"WinVerifyTrust".as_ptr().cast()) else {
            if cfg!(feature = "require-authenticode") {
                return Err("WinVerifyTrust export missing from wintrust.dll".into());
            }
            return Ok(false);
        };
        std::mem::transmute::<RawFarProc, FnWinVerifyTrust>(sym)
    };

    // WINTRUST_ACTION_GENERIC_VERIFY_V2: {00AAC56B-CD44-11d0-8CC2-00C04FC295EE}
    let mut action = Guid {
        data1: 0x00AA_C56B,
        data2: 0xCD44,
        data3: 0x11D0,
        data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };
    let path_w = wide_nul(&exe_path.to_string_lossy());
    let mut file_info = WintrustFileInfo {
        cb_struct: std::mem::size_of::<WintrustFileInfo>() as u32,
        pcwsz_file_path: path_w.as_ptr(),
        h_file: std::ptr::null_mut(),
        pg_known_subject: std::ptr::null(),
    };
    let mut data = WintrustData {
        cb_struct: std::mem::size_of::<WintrustData>() as u32,
        p_policy_callback_data: std::ptr::null_mut(),
        p_sip_client_data: std::ptr::null_mut(),
        dw_ui_choice: WTD_UI_NONE,
        fdw_revocation_checks: WTD_REVOKE_NONE,
        dw_union_choice: WTD_CHOICE_FILE,
        p_file: &raw mut file_info,
        dw_state_action: WTD_STATEACTION_VERIFY,
        h_wvt_state_data: std::ptr::null_mut(),
        pwsz_url_reference: std::ptr::null(),
        dw_prov_flags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        dw_ui_context: 0,
        p_signature_settings: std::ptr::null_mut(),
    };

    let status = unsafe { verify_fn(-1isize as HANDLE, &raw mut action, (&raw mut data).cast()) };
    data.dw_state_action = WTD_STATEACTION_CLOSE;
    unsafe {
        let _ = verify_fn(-1isize as HANDLE, &raw mut action, (&raw mut data).cast());
    }

    if status == 0 {
        Ok(true)
    } else if cfg!(feature = "require-authenticode") {
        Err(format!(
            "Authenticode WinVerifyTrust failed for `{}` (status 0x{:08X})",
            exe_path.display(),
            status as u32
        ))
    } else {
        Ok(false)
    }
}

/// Verify the Named Pipe server peer from the elevated `gfl-helper.exe` client side:
/// 1. `GetNamedPipeServerProcessId` retrieves the kernel-verified peer PID.
/// 2. `ProcessIdToSessionId` confirms same interactive session (OTS-UAC compatible!).
/// 3. `QueryFullProcessImageNameW` confirms peer executable is in the exact same directory and
///    matches an allowed GoForLinux binary name.
/// 4. `verify_authenticode_signature` checks Authenticode (strict under `require-authenticode`).
pub fn verify_pipe_server_peer(pipe_file: &std::fs::File) -> Result<u32, String> {
    let h = pipe_file.as_raw_handle() as HANDLE;
    let mut server_pid: u32 = 0;
    let ok = unsafe { GetNamedPipeServerProcessId(h, &raw mut server_pid) };
    if ok == 0 || server_pid == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "GetNamedPipeServerProcessId failed (Win32 error {code})"
        ));
    }

    let mut server_sid: u32 = 0;
    let mut self_sid: u32 = 0;
    let self_pid = unsafe { GetCurrentProcessId() };
    let sid_ok1 = unsafe { ProcessIdToSessionId(server_pid, &raw mut server_sid) };
    let sid_ok2 = unsafe { ProcessIdToSessionId(self_pid, &raw mut self_sid) };
    if sid_ok1 == 0 || sid_ok2 == 0 || server_sid != self_sid {
        return Err(format!(
            "IPC peer PID {server_pid} session ({server_sid}) does not match helper session ({self_sid})"
        ));
    }

    let peer_exe = query_process_image_path(server_pid)?;
    let self_exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let peer_dir = peer_exe
        .parent()
        .and_then(|p| std::fs::canonicalize(p).ok());
    let self_dir = self_exe
        .parent()
        .and_then(|p| std::fs::canonicalize(p).ok());
    if peer_dir.is_none() || peer_dir != self_dir {
        return Err(format!(
            "IPC peer `{}` is outside helper install directory",
            peer_exe.display()
        ));
    }
    let peer_name = peer_exe
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if !ALLOWED_PEER_EXES.contains(&peer_name.as_str()) {
        return Err(format!("unexpected IPC peer executable `{peer_name}`"));
    }

    let _signed = verify_authenticode_signature(&peer_exe)?;
    Ok(server_pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_sddl_has_no_ow_and_checks_pipe_name_and_authenticode_helper() {
        assert!(!RESTRICTED_HELPER_SDDL.contains("OW"));
        assert!(RESTRICTED_HELPER_SDDL.contains("(A;;GA;;;SY)"));
        assert!(RESTRICTED_HELPER_SDDL.contains("(A;;GA;;;BA)"));
        assert!(is_valid_helper_pipe_name(
            r"\\.\pipe\gfl-elev-0123456789abcdef0123456789abcdef"
        ));
        assert!(!is_valid_helper_pipe_name(r"\\.\pipe\evil-pipe"));
        let exe = std::env::current_exe().unwrap();
        // In dev test builds without `require-authenticode`, WinVerifyTrust returns Ok(false) cleanly.
        assert!(verify_authenticode_signature(&exe).is_ok());
    }
}
