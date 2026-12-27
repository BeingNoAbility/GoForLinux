//! Windows Restart Manager (`rstrtmgr.dll` `RmGetList`) file/volume lock diagnostics.
//!
//! When `FSCTL_LOCK_VOLUME` fails because Explorer, VS Code, an editor, or antivirus holds a file
//! handle open on the target USB drive, queries `rstrtmgr.dll` dynamically (zero extra crate deps)
//! to identify the exact locking process names & PIDs for actionable user guidance.

#![cfg(windows)]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

const CCH_RM_SESSION_KEY: usize = 32;
const CCH_RM_MAX_APP_NAME: usize = 255;
const CCH_RM_MAX_SVC_NAME: usize = 63;

#[repr(C)]
#[derive(Clone, Copy)]
struct RmUniqueProcess {
    dw_process_id: u32,
    process_start_time: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RmProcessInfo {
    process: RmUniqueProcess,
    str_app_name: [u16; CCH_RM_MAX_APP_NAME + 1],
    str_service_short_name: [u16; CCH_RM_MAX_SVC_NAME + 1],
    application_type: u32,
    app_status: u32,
    ts_session_id: u32,
    b_restartable: i32,
}

type FnRmStartSession = unsafe extern "system" fn(*mut u32, u32, *mut u16) -> u32;
type FnRmRegisterResources = unsafe extern "system" fn(
    u32,
    u32,
    *const *const u16,
    u32,
    *const core::ffi::c_void,
    u32,
    *const *const u16,
) -> u32;
type FnRmGetList =
    unsafe extern "system" fn(u32, *mut u32, *mut u32, *mut RmProcessInfo, *mut u32) -> u32;
type FnRmEndSession = unsafe extern "system" fn(u32) -> u32;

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

fn wide_nul(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn utf16_nul_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

/// Query Windows Restart Manager for processes currently holding open handles to any file or
/// volume path in `paths`. Returns human-readable descriptors such as `"Code.exe (PID 4120)"`.
pub fn find_locking_processes(paths: &[&Path]) -> Vec<String> {
    if paths.is_empty() {
        return Vec::new();
    }
    let dll_w = wide_nul("rstrtmgr.dll");
    let lib_h = unsafe {
        LoadLibraryExW(
            dll_w.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if lib_h.is_null() {
        return Vec::new();
    }
    let _lib = OwnedLib(lib_h);

    type RawFarProc = unsafe extern "system" fn() -> isize;
    let (start_fn, reg_fn, list_fn, end_fn) = unsafe {
        let p_start = GetProcAddress(lib_h, c"RmStartSession".as_ptr().cast());
        let p_reg = GetProcAddress(lib_h, c"RmRegisterResources".as_ptr().cast());
        let p_list = GetProcAddress(lib_h, c"RmGetList".as_ptr().cast());
        let p_end = GetProcAddress(lib_h, c"RmEndSession".as_ptr().cast());
        let (Some(a), Some(b), Some(c), Some(d)) = (p_start, p_reg, p_list, p_end) else {
            return Vec::new();
        };
        (
            std::mem::transmute::<RawFarProc, FnRmStartSession>(a),
            std::mem::transmute::<RawFarProc, FnRmRegisterResources>(b),
            std::mem::transmute::<RawFarProc, FnRmGetList>(c),
            std::mem::transmute::<RawFarProc, FnRmEndSession>(d),
        )
    };

    let mut session: u32 = 0;
    let mut key_buf = [0u16; CCH_RM_SESSION_KEY + 1];
    if unsafe { start_fn(&raw mut session, 0, key_buf.as_mut_ptr()) } != ERROR_SUCCESS {
        return Vec::new();
    }

    let wide_paths: Vec<Vec<u16>> = paths
        .iter()
        .map(|p| wide_nul(&p.to_string_lossy()))
        .collect();
    let ptrs: Vec<*const u16> = wide_paths.iter().map(|w| w.as_ptr()).collect();

    let mut result = Vec::new();
    let reg_rc = unsafe {
        reg_fn(
            session,
            ptrs.len() as u32,
            ptrs.as_ptr(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
        )
    };
    if reg_rc == ERROR_SUCCESS {
        let mut needed: u32 = 0;
        let mut count: u32 = 0;
        let mut reboot_reasons: u32 = 0;
        let rc = unsafe {
            list_fn(
                session,
                &raw mut needed,
                &raw mut count,
                std::ptr::null_mut(),
                &raw mut reboot_reasons,
            )
        };
        if rc == ERROR_MORE_DATA && needed > 0 && needed <= 128 {
            let mut infos: Vec<RmProcessInfo> =
                vec![unsafe { std::mem::zeroed() }; needed as usize];
            count = needed;
            let rc2 = unsafe {
                list_fn(
                    session,
                    &raw mut needed,
                    &raw mut count,
                    infos.as_mut_ptr(),
                    &raw mut reboot_reasons,
                )
            };
            if rc2 == ERROR_SUCCESS {
                for info in infos.into_iter().take(count as usize) {
                    let app = utf16_nul_to_string(&info.str_app_name);
                    let pid = info.process.dw_process_id;
                    let label = if app.is_empty() {
                        format!("PID {pid}")
                    } else {
                        format!("{app} (PID {pid})")
                    };
                    if !result.contains(&label) {
                        result.push(label);
                    }
                }
            }
        }
    }

    unsafe {
        let _ = end_fn(session);
    }
    result
}

/// Bounded symlink-safe walk collecting up to `max_files` concrete regular files (depth `<= max_depth`)
/// under a mounted volume root (`E:\`), because Windows Restart Manager (`RmRegisterResources`)
/// expects concrete file paths rather than bare volume root directories.
pub fn collect_volume_probe_files(
    volume_root: &Path,
    max_files: usize,
    max_depth: usize,
) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, max_depth: usize, max_files: usize, out: &mut Vec<PathBuf>) {
        if out.len() >= max_files {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut subdirs = Vec::new();
        for ent in entries.flatten() {
            if out.len() >= max_files {
                break;
            }
            let p = ent.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.file_type().is_file() {
                out.push(p);
            } else if meta.file_type().is_dir() && depth < max_depth {
                subdirs.push(p);
            }
        }
        for sub in subdirs {
            if out.len() >= max_files {
                break;
            }
            walk(&sub, depth + 1, max_depth, max_files, out);
        }
    }

    let mut files = Vec::new();
    walk(volume_root, 0, max_depth, max_files, &mut files);
    if files.is_empty() {
        files.push(volume_root.to_path_buf());
    }
    files
}

/// Query Windows Restart Manager for processes holding open handles to concrete files under
/// a locked volume root (`E:\`).
pub fn find_locking_processes_under_volume(volume_root: &Path) -> Vec<String> {
    let probe_files = collect_volume_probe_files(volume_root, 256, 4);
    let refs: Vec<&Path> = probe_files.iter().map(PathBuf::as_path).collect();
    find_locking_processes(&refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_manager_queries_locked_temp_file_without_crashing() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let lockers = find_locking_processes(&[tmp.path()]);
        // Should cleanly succeed (typically reporting the test runner process itself).
        assert!(lockers.len() <= 128);
    }
}
