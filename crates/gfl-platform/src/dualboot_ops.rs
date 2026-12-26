//! Scoped non-destructive dual-boot remediation primitives consumed by `gfl-helper`:
//! - `set_fast_startup(enabled: bool)`: toggles Windows `HiberbootEnabled` cleanly via Win32 Registry.
//! - `fix_uefi_boot_order(prefer_ubuntu: bool)`: inspects & repairs UEFI NVRAM `{fwbootmgr}` boot
//!   order (`System32\bcdedit.exe` on Windows, `efibootmgr` on Linux).

use serde::{Deserialize, Serialize};

use crate::PlatformError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UefiBootOrderReport {
    pub repaired: bool,
    pub ubuntu_entry_id: Option<String>,
    pub windows_entry_id: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastStartupResult {
    pub enabled: bool,
    pub previous: Option<bool>,
    pub summary: String,
}

/// Parse `bcdedit /enum firmware` output to extract `(ubuntu_guid, windows_guid)`.
pub fn parse_bcdedit_firmware_entries(output: &str) -> (Option<String>, Option<String>) {
    let mut ubuntu_id: Option<String> = None;
    let mut windows_id: Option<String> = None;

    let mut cur_id: Option<String> = None;
    let mut cur_path = String::new();
    let mut cur_desc = String::new();

    let flush = |id: &Option<String>,
                 path: &str,
                 desc: &str,
                 ub: &mut Option<String>,
                 win: &mut Option<String>| {
        let Some(guid) = id else {
            return;
        };
        let p_low = path.to_ascii_lowercase();
        let d_low = desc.to_ascii_lowercase();
        if (p_low.contains("\\efi\\ubuntu\\shimx64.efi")
            || p_low.contains("\\efi\\ubuntu\\grubx64.efi")
            || d_low.contains("ubuntu"))
            && ub.is_none()
        {
            *ub = Some(guid.clone());
        } else if (p_low.contains("\\efi\\microsoft\\boot\\bootmgfw.efi")
            || guid.eq_ignore_ascii_case("{bootmgr}")
            || d_low.contains("windows boot manager"))
            && win.is_none()
        {
            *win = Some(guid.clone());
        }
    };

    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("---") {
            flush(
                &cur_id,
                &cur_path,
                &cur_desc,
                &mut ubuntu_id,
                &mut windows_id,
            );
            cur_id = None;
            cur_path.clear();
            cur_desc.clear();
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        let rest = parts.collect::<Vec<_>>().join(" ");
        let key_low = key.to_ascii_lowercase();
        if key_low == "identifier" || key_low == "标识符" {
            cur_id = Some(rest);
        } else if key_low == "path" {
            cur_path = rest;
        } else if key_low == "description" {
            cur_desc = rest;
        }
    }
    flush(
        &cur_id,
        &cur_path,
        &cur_desc,
        &mut ubuntu_id,
        &mut windows_id,
    );
    (ubuntu_id, windows_id)
}

/// Parse Linux `efibootmgr` stdout to find `(ubuntu_boot_num, windows_boot_num, current_order)`.
pub fn parse_efibootmgr_entries(output: &str) -> (Option<String>, Option<String>, Vec<String>) {
    let mut ubuntu_num = None;
    let mut windows_num = None;
    let mut order = Vec::new();
    for line in output.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("BootOrder:") {
            order = rest
                .trim()
                .split(',')
                .map(str::trim)
                .filter(|s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(ToOwned::to_owned)
                .collect();
        } else if let Some(rest) = t.strip_prefix("Boot")
            && rest.len() >= 5
            && rest.as_bytes()[..4].iter().all(u8::is_ascii_hexdigit)
        {
            let num = rest[..4].to_string();
            let low = rest.to_ascii_lowercase();
            if (low.contains("ubuntu") || low.contains("shimx64.efi")) && ubuntu_num.is_none() {
                ubuntu_num = Some(num);
            } else if (low.contains("windows boot manager") || low.contains("bootmgfw.efi"))
                && windows_num.is_none()
            {
                windows_num = Some(num);
            }
        }
    }
    (ubuntu_num, windows_num, order)
}

/// Toggle Windows Fast Startup (`HiberbootEnabled` DWORD) via Win32 Registry API (requires Admin).
#[cfg(windows)]
pub fn set_fast_startup(enabled: bool) -> Result<FastStartupResult, PlatformError> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, RegCloseKey,
        RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };

    let subkey: Vec<u16> = r"SYSTEM\CurrentControlSet\Control\Session Manager\Power"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let val_name: Vec<u16> = "HiberbootEnabled"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut hkey: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            &raw mut hkey,
        )
    };
    if rc != ERROR_SUCCESS || hkey.is_null() {
        return Err(PlatformError::Win32 {
            api: "RegOpenKeyExW(HiberbootEnabled)",
            code: rc,
        });
    }

    let mut prev_type = 0u32;
    let mut prev_buf = [0u8; 4];
    let mut prev_len = 4u32;
    let qrc = unsafe {
        RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            std::ptr::null(),
            &raw mut prev_type,
            prev_buf.as_mut_ptr(),
            &raw mut prev_len,
        )
    };
    let previous = (qrc == ERROR_SUCCESS && prev_type == REG_DWORD && prev_len == 4)
        .then(|| u32::from_ne_bytes(prev_buf) != 0);

    let new_val: u32 = u32::from(enabled);
    let src = unsafe {
        RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_DWORD,
            (&raw const new_val).cast(),
            4,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    if src != ERROR_SUCCESS {
        return Err(PlatformError::Win32 {
            api: "RegSetValueExW(HiberbootEnabled)",
            code: src,
        });
    }

    Ok(FastStartupResult {
        enabled,
        previous,
        summary: if enabled {
            "Windows Fast Startup enabled (HiberbootEnabled=1).".into()
        } else {
            "Windows Fast Startup disabled (HiberbootEnabled=0) for safe dual-boot.".into()
        },
    })
}

#[cfg(not(windows))]
pub fn set_fast_startup(_enabled: bool) -> Result<FastStartupResult, PlatformError> {
    Err(PlatformError::Unsupported(
        "Windows Fast Startup toggle is only applicable on Windows hosts",
    ))
}

/// Inspect and repair UEFI NVRAM boot order cleanly using `System32\bcdedit.exe` (Windows) or
/// `efibootmgr` (Linux).
pub fn fix_uefi_boot_order(prefer_ubuntu: bool) -> Result<UefiBootOrderReport, PlatformError> {
    #[cfg(windows)]
    {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

        let mut buf = [0u16; 1024];
        let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if len == 0 || len >= buf.len() {
            return Err(PlatformError::Command {
                cmd: "bcdedit",
                detail: "failed to resolve System32 directory".into(),
            });
        }
        let bcdedit =
            std::path::PathBuf::from(OsString::from_wide(&buf[..len])).join("bcdedit.exe");
        let out = std::process::Command::new(&bcdedit)
            .args(["/enum", "firmware"])
            .output()
            .map_err(|e| PlatformError::Command {
                cmd: "bcdedit",
                detail: e.to_string(),
            })?;
        if !out.status.success() {
            return Err(PlatformError::Command {
                cmd: "bcdedit",
                detail: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let (ubuntu_id, windows_id) = parse_bcdedit_firmware_entries(&stdout);
        let target = if prefer_ubuntu {
            ubuntu_id.as_deref()
        } else {
            windows_id.as_deref()
        };
        let Some(first_guid) = target else {
            return Ok(UefiBootOrderReport {
                repaired: false,
                ubuntu_entry_id: ubuntu_id,
                windows_entry_id: windows_id,
                summary: if prefer_ubuntu {
                    "No Ubuntu UEFI firmware entry found yet (install Ubuntu first).".into()
                } else {
                    "No Windows Boot Manager UEFI firmware entry found.".into()
                },
            });
        };
        let set_out = std::process::Command::new(&bcdedit)
            .args([
                "/set",
                "{fwbootmgr}",
                "displayorder",
                first_guid,
                "/addfirst",
            ])
            .output()
            .map_err(|e| PlatformError::Command {
                cmd: "bcdedit",
                detail: e.to_string(),
            })?;
        if !set_out.status.success() {
            return Err(PlatformError::Command {
                cmd: "bcdedit",
                detail: String::from_utf8_lossy(&set_out.stderr).trim().to_string(),
            });
        }
        let summary = format!("Moved UEFI firmware boot entry {first_guid} to first priority.");
        Ok(UefiBootOrderReport {
            repaired: true,
            ubuntu_entry_id: ubuntu_id,
            windows_entry_id: windows_id,
            summary,
        })
    }

    #[cfg(target_os = "linux")]
    {
        let out = std::process::Command::new("efibootmgr")
            .output()
            .map_err(|e| PlatformError::Command {
                cmd: "efibootmgr",
                detail: e.to_string(),
            })?;
        if !out.status.success() {
            return Err(PlatformError::Command {
                cmd: "efibootmgr",
                detail: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let (ubuntu_id, windows_id, mut order) = parse_efibootmgr_entries(&stdout);
        let target = if prefer_ubuntu {
            ubuntu_id.clone()
        } else {
            windows_id.clone()
        };
        let Some(first) = target else {
            return Ok(UefiBootOrderReport {
                repaired: false,
                ubuntu_entry_id: ubuntu_id,
                windows_entry_id: windows_id,
                summary: "Target UEFI boot entry not found in efibootmgr output.".into(),
            });
        };
        order.retain(|x| x != &first);
        order.insert(0, first.clone());
        let joined = order.join(",");
        let set_out = std::process::Command::new("efibootmgr")
            .args(["-o", &joined])
            .output()
            .map_err(|e| PlatformError::Command {
                cmd: "efibootmgr",
                detail: e.to_string(),
            })?;
        if !set_out.status.success() {
            return Err(PlatformError::Command {
                cmd: "efibootmgr",
                detail: String::from_utf8_lossy(&set_out.stderr).trim().to_string(),
            });
        }
        Ok(UefiBootOrderReport {
            repaired: true,
            ubuntu_entry_id: ubuntu_id,
            windows_entry_id: windows_id,
            summary: format!("Updated UEFI BootOrder to {joined}."),
        })
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = prefer_ubuntu;
        Err(PlatformError::Unsupported(
            "UEFI NVRAM boot order repair is supported on Windows and Linux hosts",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bcdedit_and_efibootmgr_entries() {
        let bcd = "\
Firmware Application (101fffff)
-------------------------------
identifier              {bootmgr}
device                  partition=\\Device\\HarddiskVolume1
path                    \\EFI\\Microsoft\\Boot\\bootmgfw.efi
description             Windows Boot Manager

Firmware Application (101fffff)
-------------------------------
identifier              {11223344-5566-7788-99aa-bbccddeeff00}
device                  partition=\\Device\\HarddiskVolume1
path                    \\EFI\\ubuntu\\shimx64.efi
description             ubuntu
";
        let (ub, win) = parse_bcdedit_firmware_entries(bcd);
        assert_eq!(
            ub.as_deref(),
            Some("{11223344-5566-7788-99aa-bbccddeeff00}")
        );
        assert_eq!(win.as_deref(), Some("{bootmgr}"));

        let efi = "\
BootCurrent: 0002
BootOrder: 0001,0002,0003
Boot0001* Windows Boot Manager\tHD(1,GPT)/File(\\EFI\\Microsoft\\Boot\\bootmgfw.efi)
Boot0002* ubuntu\tHD(1,GPT)/File(\\EFI\\ubuntu\\shimx64.efi)
";
        let (u2, w2, ord) = parse_efibootmgr_entries(efi);
        assert_eq!(u2.as_deref(), Some("0002"));
        assert_eq!(w2.as_deref(), Some("0001"));
        assert_eq!(ord, vec!["0001", "0002", "0003"]);
    }
}
