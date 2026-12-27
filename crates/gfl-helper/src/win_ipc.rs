//! Hardened Windows reverse-verified Named Pipe IPC for `gfl-helper.exe`.
//!
//! Security invariants:
//! - Strict SDDL DACL **`D:P(A;;GA;;;SY)(A;;GA;;;BA)`** — ZERO `OW` (no Medium-IL client can open
//!   the pipe) and ZERO `%TEMP%\auth.tok` files on disk!
//! - Single-instance `FILE_FLAG_FIRST_PIPE_INSTANCE | PIPE_REJECT_REMOTE_CLIENTS`.
//! - Kernel peer identity verification via `GetNamedPipeServerProcessId` -> `ProcessIdToSessionId`
//!   (compatible with Over-the-Shoulder UAC in the same interactive session) + same-directory
//!   executable check (`QueryFullProcessImageNameW`) + dual-mode `WinVerifyTrust` Authenticode
//!   check + CryptoAPI signer certificate SHA-256 thumbprint pinning (`peer_signer == self_signer`).

#![cfg(windows)]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED, FreeLibrary, GetLastError, HANDLE,
    HMODULE,
};
use windows_sys::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_FIND_SUBJECT_CERT, CERT_INFO, CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
    CERT_QUERY_FORMAT_FLAG_BINARY, CERT_QUERY_OBJECT_FILE, CMSG_SIGNER_INFO,
    CMSG_SIGNER_INFO_PARAM, CertCloseStore, CertFindCertificateInStore, CertFreeCertificateContext,
    CryptMsgClose, CryptMsgGetParam, CryptQueryObject, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Pipes::{GetNamedPipeServerProcessId, PeekNamedPipe};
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
const ALLOWED_PEER_EXES: &[&str] = &[
    "goforlinux-desktop.exe",
    "goforlinux-portable-x64.exe",
    "gfl.exe",
    "gfl-helper.exe",
];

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

/// Open a Named Pipe client handle with `SECURITY_ANONYMOUS` (`security_qos_flags(0)`) so an
/// untrusted server can never impersonate our elevated High-IL token.
pub fn open_pipe_client(pipe_name: &str, duplex: bool) -> Result<std::fs::File, String> {
    if !is_valid_helper_pipe_name(pipe_name) {
        return Err(format!("refusing invalid helper pipe name `{pipe_name}`"));
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).security_qos_flags(0);
    if duplex {
        opts.read(true);
    }
    opts.open(pipe_name).map_err(|e| {
        format!("failed to connect to helper pipe (SDDL {RESTRICTED_HELPER_SDDL}): {e}")
    })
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

/// Extract the SHA-256 thumbprint of the primary embedded Authenticode signer's X.509 DER
/// certificate via `CryptQueryObject` + `CryptMsgGetParam` + `CertFindCertificateInStore`.
pub fn extract_authenticode_signer_sha256(exe_path: &Path) -> Result<Option<[u8; 32]>, String> {
    struct CertStoreGuard(*mut core::ffi::c_void);
    impl Drop for CertStoreGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CertCloseStore(self.0, 0);
                }
            }
        }
    }
    struct CryptMsgGuard(*mut core::ffi::c_void);
    impl Drop for CryptMsgGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CryptMsgClose(self.0);
                }
            }
        }
    }
    struct CertCtxGuard(*const CERT_CONTEXT);
    impl Drop for CertCtxGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CertFreeCertificateContext(self.0);
                }
            }
        }
    }

    let path_w = wide_nul(&exe_path.to_string_lossy());
    let mut encoding = 0u32;
    let mut content_type = 0u32;
    let mut format_type = 0u32;
    let mut h_store: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut h_msg: *mut core::ffi::c_void = std::ptr::null_mut();

    let ok = unsafe {
        CryptQueryObject(
            CERT_QUERY_OBJECT_FILE,
            path_w.as_ptr().cast(),
            CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            &raw mut encoding,
            &raw mut content_type,
            &raw mut format_type,
            &raw mut h_store,
            &raw mut h_msg,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || h_store.is_null() || h_msg.is_null() {
        return Ok(None);
    }
    let _store = CertStoreGuard(h_store);
    let _msg = CryptMsgGuard(h_msg);

    let mut signer_size = 0u32;
    let ok_sz = unsafe {
        CryptMsgGetParam(
            h_msg,
            CMSG_SIGNER_INFO_PARAM,
            0,
            std::ptr::null_mut(),
            &raw mut signer_size,
        )
    };
    if ok_sz == 0 || signer_size == 0 || signer_size > 1_048_576 {
        return Err("CryptMsgGetParam(CMSG_SIGNER_INFO_PARAM) size query failed".into());
    }
    let mut signer_buf = vec![0u8; signer_size as usize];
    let ok_info = unsafe {
        CryptMsgGetParam(
            h_msg,
            CMSG_SIGNER_INFO_PARAM,
            0,
            signer_buf.as_mut_ptr().cast(),
            &raw mut signer_size,
        )
    };
    if ok_info == 0 {
        return Err("CryptMsgGetParam(CMSG_SIGNER_INFO_PARAM) read failed".into());
    }
    if signer_buf.len() < std::mem::size_of::<CMSG_SIGNER_INFO>() {
        return Err("CMSG_SIGNER_INFO buffer truncated".into());
    }
    let signer_info = unsafe { &*(signer_buf.as_ptr().cast::<CMSG_SIGNER_INFO>()) };
    let mut lookup_info: CERT_INFO = unsafe { std::mem::zeroed() };
    lookup_info.Issuer = signer_info.Issuer;
    lookup_info.SerialNumber = signer_info.SerialNumber;

    let cert_ctx = unsafe {
        CertFindCertificateInStore(
            h_store,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            0,
            CERT_FIND_SUBJECT_CERT,
            (&raw const lookup_info).cast(),
            std::ptr::null(),
        )
    };
    if cert_ctx.is_null() {
        return Err("signer certificate missing from embedded PKCS#7 store".into());
    }
    let _cert = CertCtxGuard(cert_ctx);
    let cert_ref = unsafe { &*cert_ctx };
    if cert_ref.pbCertEncoded.is_null() || cert_ref.cbCertEncoded == 0 {
        return Err("signer certificate DER buffer empty".into());
    }
    let der = unsafe {
        std::slice::from_raw_parts(cert_ref.pbCertEncoded, cert_ref.cbCertEncoded as usize)
    };
    let digest = Sha256::digest(der);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Ok(Some(out))
}

/// Open an executable with `FILE_SHARE_READ` (`0x1`) ONLY so no unprivileged same-user process
/// can modify, replace, or delete the binary between `WinVerifyTrust` and signer thumbprint
/// extraction (eliminating TOCTOU in `currentUser` install directories).
fn open_locked_exe_for_verify(exe_path: &Path) -> Result<std::fs::File, String> {
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x0000_0001)
        .open(exe_path)
        .map_err(|e| {
            format!(
                "failed to open `{}` with FILE_SHARE_READ for Authenticode verification: {e}",
                exe_path.display()
            )
        })
}

/// Dual-mode Authenticode signature check via `System32\wintrust.dll::WinVerifyTrust`
/// (`WINTRUST_ACTION_GENERIC_VERIFY_V2`), anchored to an already-locked file handle (`h_file`),
/// enforcing primary signature index `0` (`WINTRUST_SIGNATURE_SETTINGS` with
/// `WSS_VERIFY_SPECIFIC`, aligned with `CryptMsgGetParam(..., 0, ...)`) and offline-safe whole-chain
/// cached revocation (`WTD_REVOKE_WHOLECHAIN | WTD_CACHE_ONLY_URL_RETRIEVAL`).
///
/// Returns `Ok(true)` if validly Authenticode-signed, `Ok(false)` if unsigned/untrusted in dev
/// mode, and `Err(...)` whenever compiled with `--features require-authenticode` and verification
/// does not succeed.
pub fn verify_authenticode_signature_handle(
    exe_path: &Path,
    locked_file: &std::fs::File,
) -> Result<bool, String> {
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
    struct WintrustSignatureSettings {
        cb_struct: u32,
        dw_index: u32,
        dw_flags: u32,
        c_secondary_sigs: u32,
        dw_verified_sig_index: u32,
        p_crypto_policy: *mut core::ffi::c_void,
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
        p_signature_settings: *mut WintrustSignatureSettings,
    }
    type FnWinVerifyTrust =
        unsafe extern "system" fn(HANDLE, *mut Guid, *mut core::ffi::c_void) -> i32;

    const WTD_UI_NONE: u32 = 2;
    const WTD_REVOKE_NONE: u32 = 0;
    const WTD_REVOKE_WHOLECHAIN: u32 = 1;
    const WTD_CHOICE_FILE: u32 = 1;
    const WTD_STATEACTION_VERIFY: u32 = 1;
    const WTD_STATEACTION_CLOSE: u32 = 2;
    const WTD_CACHE_ONLY_URL_RETRIEVAL: u32 = 0x0000_1000;
    const WSS_VERIFY_SPECIFIC: u32 = 0x0000_0001;
    const WSS_GET_SECONDARY_SIG_COUNT: u32 = 0x0000_0002;
    const CRYPT_E_REVOCATION_OFFLINE: i32 = 0x8009_2013_u32 as i32;
    const CERT_E_REVOCATION_FAILURE: i32 = 0x8009_2012_u32 as i32;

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

    let path_w = wide_nul(&exe_path.to_string_lossy());
    let run_verify = |revocation_checks: u32| -> i32 {
        // WINTRUST_ACTION_GENERIC_VERIFY_V2: {00AAC56B-CD44-11d0-8CC2-00C04FC295EE}
        let mut action = Guid {
            data1: 0x00AA_C56B,
            data2: 0xCD44,
            data3: 0x11D0,
            data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
        };
        let mut file_info = WintrustFileInfo {
            cb_struct: std::mem::size_of::<WintrustFileInfo>() as u32,
            pcwsz_file_path: path_w.as_ptr(),
            h_file: locked_file.as_raw_handle() as HANDLE,
            pg_known_subject: std::ptr::null(),
        };
        let mut sig_settings = WintrustSignatureSettings {
            cb_struct: std::mem::size_of::<WintrustSignatureSettings>() as u32,
            dw_index: 0,
            dw_flags: WSS_VERIFY_SPECIFIC | WSS_GET_SECONDARY_SIG_COUNT,
            c_secondary_sigs: 0,
            dw_verified_sig_index: 0,
            p_crypto_policy: std::ptr::null_mut(),
        };
        let mut data = WintrustData {
            cb_struct: std::mem::size_of::<WintrustData>() as u32,
            p_policy_callback_data: std::ptr::null_mut(),
            p_sip_client_data: std::ptr::null_mut(),
            dw_ui_choice: WTD_UI_NONE,
            fdw_revocation_checks: revocation_checks,
            dw_union_choice: WTD_CHOICE_FILE,
            p_file: &raw mut file_info,
            dw_state_action: WTD_STATEACTION_VERIFY,
            h_wvt_state_data: std::ptr::null_mut(),
            pwsz_url_reference: std::ptr::null(),
            dw_prov_flags: WTD_CACHE_ONLY_URL_RETRIEVAL,
            dw_ui_context: 0,
            p_signature_settings: &raw mut sig_settings,
        };
        let st = unsafe { verify_fn(-1isize as HANDLE, &raw mut action, (&raw mut data).cast()) };
        data.dw_state_action = WTD_STATEACTION_CLOSE;
        unsafe {
            let _ = verify_fn(-1isize as HANDLE, &raw mut action, (&raw mut data).cast());
        }
        st
    };

    // Always run whole-chain cached revocation first so any known-revoked certificate
    // (`CERT_E_REVOCED`) is rejected immediately. Only when the local Cryptnet CRL/OCSP cache is
    // cold/offline (common on fresh Windows PCs running short-lived Azure Trusted Signing certs)
    // fall back to `WTD_REVOKE_NONE` while preserving full chain, digest, timestamp & thumbprint checks.
    let mut status = run_verify(WTD_REVOKE_WHOLECHAIN);
    if matches!(
        status,
        CRYPT_E_REVOCATION_OFFLINE | CERT_E_REVOCATION_FAILURE
    ) {
        status = run_verify(WTD_REVOKE_NONE);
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

/// Convenience wrapper opening `exe_path` with `FILE_SHARE_READ` before invoking
/// [`verify_authenticode_signature_handle`].
#[cfg(test)]
pub fn verify_authenticode_signature(exe_path: &Path) -> Result<bool, String> {
    let locked = open_locked_exe_for_verify(exe_path)?;
    verify_authenticode_signature_handle(exe_path, &locked)
}

/// Verify the Named Pipe server peer from the elevated `gfl-helper.exe` client side:
/// 1. `GetNamedPipeServerProcessId` retrieves the kernel-verified peer PID.
/// 2. `ProcessIdToSessionId` confirms same interactive session (OTS-UAC compatible!).
/// 3. `QueryFullProcessImageNameW` confirms peer executable is in the exact same directory and
///    matches an allowed GoForLinux binary name.
/// 4. `verify_authenticode_signature` + `extract_authenticode_signer_sha256` pins that the peer
///    binary is signed by the EXACT SAME Authenticode signer certificate as `gfl-helper.exe`
///    whenever `gfl-helper.exe` is signed or compiled with `--features require-authenticode`.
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

    // Hold `FILE_SHARE_READ`-only handles across BOTH `WinVerifyTrust` AND signer certificate
    // extraction so neither binary can be modified or replaced mid-verification (zero TOCTOU).
    let locked_peer = open_locked_exe_for_verify(&peer_exe)?;
    let locked_self = open_locked_exe_for_verify(&self_exe)?;
    let peer_signed = verify_authenticode_signature_handle(&peer_exe, &locked_peer)?;
    let self_signed = verify_authenticode_signature_handle(&self_exe, &locked_self)?;
    if self_signed || cfg!(feature = "require-authenticode") {
        if !peer_signed {
            return Err(format!(
                "SECURITY: unsigned IPC peer `{}` rejected by signed helper",
                peer_exe.display()
            ));
        }
        let self_thumb = extract_authenticode_signer_sha256(&self_exe)?
            .ok_or_else(|| "signed helper missing embedded signer certificate".to_string())?;
        let peer_thumb = extract_authenticode_signer_sha256(&peer_exe)?
            .ok_or_else(|| "signed peer missing embedded signer certificate".to_string())?;
        if peer_thumb != self_thumb {
            return Err(format!(
                "SECURITY: IPC peer `{}` Authenticode signer thumbprint does not match gfl-helper.exe",
                peer_exe.display()
            ));
        }
    }
    drop(locked_peer);
    drop(locked_self);
    Ok(server_pid)
}

/// Non-blocking check used inside `gfl-helper.exe` streaming mode to detect either an explicit
/// `{"cmd":"cancel","token":"..."}` control frame or a broken/disconnected parent pipe.
pub fn poll_pipe_cancelled_or_broken(file: &std::fs::File, expected_token: &str) -> bool {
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
                if crate::stream::verify_cancel_control_line(line, expected_token) {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_sddl_has_no_ow_and_checks_pipe_name_and_authenticode_helper() {
        assert!(!RESTRICTED_HELPER_SDDL.contains("OW"));
        assert!(RESTRICTED_HELPER_SDDL.contains("(A;;GA;;;SY)"));
        assert!(RESTRICTED_HELPER_SDDL.contains("(A;;GA;;;BA)"));
        assert!(ALLOWED_PEER_EXES.contains(&"goforlinux-portable-x64.exe"));
        assert!(ALLOWED_PEER_EXES.contains(&"goforlinux-desktop.exe"));
        assert!(ALLOWED_PEER_EXES.contains(&"gfl.exe"));
        assert!(is_valid_helper_pipe_name(
            r"\\.\pipe\gfl-elev-0123456789abcdef0123456789abcdef"
        ));
        assert!(!is_valid_helper_pipe_name(r"\\.\pipe\evil-pipe"));
        let exe = std::env::current_exe().unwrap();
        // In dev test builds without `require-authenticode`, WinVerifyTrust returns Ok(false) cleanly.
        assert!(verify_authenticode_signature(&exe).is_ok());
        // Unsigned test executable returns Ok(None) cleanly from signer thumbprint extractor.
        assert!(extract_authenticode_signer_sha256(&exe).is_ok());

        // Real embedded-signed Windows inbox PE (`explorer.exe`) must return `Ok(true)` with
        // `h_file` + `WINTRUST_SIGNATURE_SETTINGS` index 0 and cached-revocation / offline fallback.
        let explorer_exe = Path::new(r"C:\Windows\explorer.exe");
        if explorer_exe.is_file() {
            assert_eq!(verify_authenticode_signature(explorer_exe), Ok(true));
            assert!(
                extract_authenticode_signer_sha256(explorer_exe)
                    .unwrap()
                    .is_some()
            );
        }
    }
}
