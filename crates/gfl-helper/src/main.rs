//! `gfl-helper` — minimal standalone privileged helper binary (zero WebView2 / GUI bloat).
//!
//! Exposes strictly audited, scoped privileged primitives with **handshake-before-execution**:
//! whenever `--pipe` is provided, `gfl-helper` connects and verifies the kernel-authenticated peer
//! (Windows Named Pipe PID + session + install directory + Authenticode signer thumbprint; Unix
//! domain socket + `0600 O_NOFOLLOW` token file) BEFORE executing any privileged operation.

mod stream;
#[cfg(windows)]
mod win_ipc;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use gfl_engine::usb::{
    RawIsoFlashSpec, UsbFlashSpec, flash_raw_iso_passthrough, flash_usb_direct_cancellable,
    restore_usb_full_capacity, verify_usb_device_checked,
};
use gfl_platform::{
    fix_uefi_boot_order, native_disk_service, native_host_service, set_fast_startup,
};
use gfl_schema::GeneratedPayload;
use gfl_usb::EfiBootBinaries;
use serde::Serialize;

use crate::stream::HelperEnvelope;

#[derive(Debug, Parser)]
#[command(
    name = "gfl-helper",
    version,
    about = "GoForLinux minimal standalone privileged storage & dual-boot helper"
)]
struct Cli {
    /// Optional kernel-verified IPC endpoint (`\\.\pipe\gfl-elev-<hex>` on Windows,
    /// `/tmp/gfl-elev-<hex>/ipc.sock` on Unix) verified BEFORE any privileged primitive runs.
    #[arg(long, global = true)]
    pipe: Option<String>,
    /// Optional `0600 O_NOFOLLOW` auth token file (used on Unix `pkexec`/`osascript`; omitted on
    /// Windows standalone `D:P(A;;GA;;;SY)(A;;GA;;;BA)` reverse-verified pipes).
    #[arg(long, global = true)]
    token_file: Option<String>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FlashMode {
    Gpt3,
    Gpt4L2g,
    RawIso,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum StreamKind {
    FlashUsbRaw,
    FlashRawIso,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Read-only hardware, ESP free-space (30/40 MiB), and internal disk serial/WWN anchor scan.
    ProbePreflight,
    /// Read active host Wi-Fi SSID & PSK (simple `Option<WifiConfig>`).
    ReadWifi,
    /// Read active host Wi-Fi SSID & PSK with detailed Enterprise / Location Services diagnostics.
    ReadWifiDetailed,
    /// Flash GPT 3-Partition or Raw ISO Pass-Through onto a verified USB drive with fake-capacity
    /// probe and cache-bypassed SHA-256 read-back verification.
    FlashAndVerify {
        #[arg(long, value_enum, default_value = "gpt3")]
        mode: FlashMode,
        #[arg(long)]
        disk: String,
        #[arg(long)]
        iso: PathBuf,
        #[arg(long)]
        payload_json: Option<PathBuf>,
        /// Directory containing verified paired `BOOTX64.EFI` and `grubx64.efi` (required for
        /// `gpt3` mode unless `--allow-iso-efi-fallback` is explicitly set).
        #[arg(long)]
        efi_dir: Option<PathBuf>,
        /// Explicitly allow falling back to ISO-embedded EFI binaries instead of paired APT EFI.
        #[arg(long)]
        allow_iso_efi_fallback: bool,
        #[arg(long)]
        offline_cache: Option<PathBuf>,
        #[arg(long)]
        allow_fixed_usb: bool,
        #[arg(long)]
        expected_size: Option<u64>,
        #[arg(long)]
        expected_serial: Option<String>,
    },
    /// Restore a USB drive to full-capacity single-partition FAT32 (<= 32 GiB) or exFAT (> 32 GiB).
    RestoreUsb {
        #[arg(long)]
        disk: String,
        #[arg(long, default_value = "USB_DRIVE")]
        label: String,
        #[arg(long)]
        allow_fixed_usb: bool,
        #[arg(long)]
        expected_size: Option<u64>,
        #[arg(long)]
        expected_serial: Option<String>,
    },
    /// Read-only cryptographic verification of a GoForLinux GPT-3 or GPT-4 Linux To Go USB drive.
    VerifyUsb {
        #[arg(long)]
        disk: String,
        #[arg(long)]
        allow_fixed_usb: bool,
        #[arg(long)]
        expected_size: Option<u64>,
        #[arg(long)]
        expected_serial: Option<String>,
    },
    /// Repair UEFI NVRAM boot order (`bcdedit /enum firmware` on Windows, `efibootmgr` on Linux).
    FixUefiBootOrder {
        /// Place Windows Boot Manager first instead of Ubuntu.
        #[arg(long)]
        prefer_windows: bool,
    },
    /// Disable or enable Windows Fast Startup (`HiberbootEnabled`).
    SetFastStartup {
        /// Enable Fast Startup instead of disabling it (default disables Fast Startup).
        #[arg(long)]
        enable: bool,
    },
    /// Serve a duplex NDJSON streaming flash job over a verified `--pipe` IPC channel.
    ServeStream {
        #[arg(long, value_enum)]
        kind: StreamKind,
    },
}

pub enum IpcChannel {
    #[cfg(windows)]
    WinPipe(std::fs::File),
    #[cfg(unix)]
    UnixSock(std::os::unix::net::UnixStream),
    Stdout,
}

fn is_valid_hex_128(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(unix)]
fn is_valid_unix_sock_path(s: &str) -> bool {
    s.strip_prefix("/tmp/gfl-elev-")
        .and_then(|rest| rest.strip_suffix("/ipc.sock"))
        .is_some_and(is_valid_hex_128)
}

#[cfg(unix)]
fn unix_expected_caller_uid_from_env() -> Result<Option<u32>, String> {
    if let Ok(raw) = std::env::var("PKEXEC_UID") {
        let uid = raw
            .trim()
            .parse::<u32>()
            .map_err(|_| "invalid PKEXEC_UID environment variable".to_string())?;
        return Ok(Some(uid));
    }
    if let Ok(raw) = std::env::var("SUDO_UID")
        && let Ok(uid) = raw.trim().parse::<u32>()
    {
        return Ok(Some(uid));
    }
    Ok(None)
}

#[cfg(unix)]
fn unix_stream_peer_uid(stream: &std::os::unix::net::UnixStream) -> Result<u32, String> {
    use std::os::fd::AsRawFd;
    let fd = stream.as_raw_fd();

    #[cfg(target_os = "linux")]
    {
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &raw mut len,
            )
        };
        if rc != 0 || len as usize != std::mem::size_of::<libc::ucred>() {
            return Err("getsockopt(SO_PEERCRED) failed on Unix helper socket".into());
        }
        Ok(cred.uid)
    }

    #[cfg(target_os = "macos")]
    {
        let mut euid: libc::uid_t = u32::MAX;
        let mut egid: libc::gid_t = u32::MAX;
        let rc = unsafe { libc::getpeereid(fd, &raw mut euid, &raw mut egid) };
        if rc != 0 {
            return Err("getpeereid failed on Unix helper socket".into());
        }
        Ok(euid)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = fd;
        Err("peer UID verification unsupported on this Unix platform".into())
    }
}

#[cfg(unix)]
struct VerifiedTokenFile {
    token: String,
    owner_uid: u32,
    parent_dir: PathBuf,
}

#[cfg(not(unix))]
struct VerifiedTokenFile {
    token: String,
}

fn read_verified_token_file(
    path_str: &str,
    #[cfg(unix)] expected_uid: Option<u32>,
) -> Result<VerifiedTokenFile, String> {
    if path_str.contains("..") || path_str.chars().any(char::is_control) {
        return Err("invalid --token-file path".into());
    }
    #[cfg(unix)]
    {
        let valid_unix = path_str
            .strip_prefix("/tmp/gfl-elev-")
            .and_then(|rest| rest.strip_suffix("/auth.tok"))
            .is_some_and(is_valid_hex_128);
        if !valid_unix {
            return Err("invalid Unix --token-file path".into());
        }
    }
    let p = Path::new(path_str);
    let parent = p
        .parent()
        .ok_or_else(|| "missing token directory".to_string())?;
    let pmeta = std::fs::symlink_metadata(parent)
        .map_err(|e| format!("unreadable token directory: {e}"))?;
    if pmeta.file_type().is_symlink() || !pmeta.file_type().is_dir() {
        return Err("refusing symlinked token directory".into());
    }
    #[cfg(unix)]
    let dir_uid = {
        use std::os::unix::fs::MetadataExt;
        let mode = pmeta.mode() & 0o777;
        if mode != 0o700 {
            return Err(format!(
                "refusing token directory with mode {mode:04o} (expected 0700)"
            ));
        }
        let uid = pmeta.uid();
        if let Some(exp) = expected_uid
            && uid != exp
        {
            return Err(format!(
                "token directory owner UID {uid} does not match expected caller UID {exp}"
            ));
        }
        uid
    };
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut f = opts
        .open(p)
        .map_err(|e| format!("cannot open --token-file: {e}"))?;
    let meta = f
        .metadata()
        .map_err(|e| format!("cannot stat --token-file: {e}"))?;
    if !meta.file_type().is_file() || meta.len() > 128 {
        return Err("invalid --token-file metadata".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mode = meta.mode() & 0o777;
        if mode != 0o600 {
            return Err(format!(
                "refusing --token-file with mode {mode:04o} (expected 0600)"
            ));
        }
        if meta.uid() != dir_uid {
            return Err(format!(
                "--token-file owner UID {} does not match directory owner UID {dir_uid}",
                meta.uid()
            ));
        }
    }
    let mut raw = String::new();
    f.read_to_string(&mut raw)
        .map_err(|e| format!("failed reading --token-file: {e}"))?;
    let tok = raw.trim().to_string();
    if !is_valid_hex_128(&tok) {
        return Err("malformed token in --token-file".into());
    }
    #[cfg(unix)]
    {
        Ok(VerifiedTokenFile {
            token: tok,
            owner_uid: dir_uid,
            parent_dir: parent.to_path_buf(),
        })
    }
    #[cfg(not(unix))]
    {
        Ok(VerifiedTokenFile { token: tok })
    }
}

#[cfg(unix)]
fn connect_and_verify_unix_socket(
    pipe_name: &str,
    tok_info: &VerifiedTokenFile,
    expected_uid: Option<u32>,
) -> Result<std::os::unix::net::UnixStream, String> {
    use std::os::unix::fs::MetadataExt;
    if !is_valid_unix_sock_path(pipe_name) {
        return Err(format!("refusing invalid Unix helper socket `{pipe_name}`"));
    }
    let sock_path = Path::new(pipe_name);
    let parent = sock_path
        .parent()
        .ok_or_else(|| "missing socket directory".to_string())?;
    if parent != tok_info.parent_dir {
        return Err("Unix --pipe and --token-file must reside in the same 0700 directory".into());
    }
    let pmeta =
        std::fs::symlink_metadata(parent).map_err(|e| format!("stat socket directory: {e}"))?;
    if pmeta.file_type().is_symlink() || !pmeta.file_type().is_dir() {
        return Err("refusing symlinked elevation socket directory".into());
    }
    let mode = pmeta.mode() & 0o777;
    if mode != 0o700 {
        return Err(format!(
            "refusing elevation socket directory with mode {mode:04o} (expected 0700)"
        ));
    }
    if pmeta.uid() != tok_info.owner_uid {
        return Err("socket directory owner UID mismatch".into());
    }
    let stream = std::os::unix::net::UnixStream::connect(sock_path)
        .map_err(|e| format!("connect Unix helper socket: {e}"))?;
    let peer_uid = unix_stream_peer_uid(&stream)?;
    if peer_uid != tok_info.owner_uid {
        return Err(format!(
            "Unix helper socket peer UID {peer_uid} does not match directory/token owner UID {}",
            tok_info.owner_uid
        ));
    }
    if let Some(exp) = expected_uid
        && peer_uid != exp
    {
        return Err(format!(
            "Unix helper socket peer UID {peer_uid} does not match PKEXEC_UID/caller UID {exp}"
        ));
    }
    Ok(stream)
}

/// Connect and verify the IPC peer BEFORE executing any privileged primitive!
fn connect_and_verify_ipc(
    pipe: Option<&str>,
    token_file: Option<&str>,
    duplex: bool,
) -> Result<(IpcChannel, String), String> {
    #[cfg(unix)]
    {
        let _ = duplex;
        let euid = unsafe { libc::geteuid() };
        let pkexec_present = std::env::var_os("PKEXEC_UID").is_some();
        let expected_uid = unix_expected_caller_uid_from_env()?;
        if (euid == 0 || pkexec_present) && (pipe.is_none() || token_file.is_none()) {
            return Err(
                "SECURITY: privileged Unix gfl-helper requires authenticated --pipe and --token-file"
                    .into(),
            );
        }
        let Some(pipe_name) = pipe else {
            let tok = match token_file {
                Some(tf) => read_verified_token_file(tf, expected_uid)?.token,
                None => String::new(),
            };
            return Ok((IpcChannel::Stdout, tok));
        };
        let tf = token_file.ok_or_else(|| "Unix --pipe requires --token-file".to_string())?;
        let tok_info = read_verified_token_file(tf, expected_uid)?;
        let stream = connect_and_verify_unix_socket(pipe_name, &tok_info, expected_uid)?;
        Ok((IpcChannel::UnixSock(stream), tok_info.token))
    }

    #[cfg(windows)]
    {
        let token = match token_file {
            Some(tf) => read_verified_token_file(tf)?.token,
            None => String::new(),
        };
        let Some(pipe_name) = pipe else {
            return Ok((IpcChannel::Stdout, token));
        };
        let file = win_ipc::open_pipe_client(pipe_name, duplex)?;
        win_ipc::verify_pipe_server_peer(&file)?;
        Ok((IpcChannel::WinPipe(file), token))
    }
}

fn deliver_result<T: Serialize>(
    channel: IpcChannel,
    token: String,
    res: Result<T, String>,
) -> ExitCode {
    let (exit_code, env) = match res {
        Ok(data) => (ExitCode::SUCCESS, HelperEnvelope::Ok { token, data }),
        Err(message) => (ExitCode::FAILURE, HelperEnvelope::Err { token, message }),
    };
    let Ok(bytes) = serde_json::to_vec(&env) else {
        return ExitCode::from(2);
    };
    match channel {
        #[cfg(windows)]
        IpcChannel::WinPipe(mut f) => {
            if f.write_all(&bytes).is_ok() && f.flush().is_ok() {
                exit_code
            } else {
                ExitCode::from(2)
            }
        }
        #[cfg(unix)]
        IpcChannel::UnixSock(mut s) => {
            if s.write_all(&bytes).is_ok() && s.flush().is_ok() {
                exit_code
            } else {
                ExitCode::from(2)
            }
        }
        IpcChannel::Stdout => {
            let text = String::from_utf8_lossy(&bytes);
            if exit_code == ExitCode::SUCCESS {
                println!("{text}");
            } else {
                eprintln!("{text}");
            }
            exit_code
        }
    }
}

fn load_efi_dir(dir: &Path) -> Result<EfiBootBinaries, String> {
    let shim_x64 = std::fs::read(dir.join("BOOTX64.EFI"))
        .map_err(|e| format!("read {}/BOOTX64.EFI: {e}", dir.display()))?;
    let grub_x64 = std::fs::read(dir.join("grubx64.efi"))
        .map_err(|e| format!("read {}/grubx64.efi: {e}", dir.display()))?;
    let mm_x64 = std::fs::read(dir.join("mmx64.efi")).unwrap_or_default();
    if !shim_x64.starts_with(b"MZ") || !grub_x64.starts_with(b"MZ") {
        return Err("EFI binaries in --efi-dir must be valid PE/COFF MZ executables".into());
    }
    if !mm_x64.is_empty() && !mm_x64.starts_with(b"MZ") {
        return Err("mmx64.efi in --efi-dir must be a valid PE/COFF MZ executable".into());
    }
    Ok(EfiBootBinaries {
        shim_x64,
        mm_x64,
        grub_x64,
    })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let is_stream = matches!(cli.command, Commands::ServeStream { .. });

    // Security invariant: authenticate & verify the IPC channel BEFORE executing any primitive!
    let (channel, token) =
        match connect_and_verify_ipc(cli.pipe.as_deref(), cli.token_file.as_deref(), is_stream) {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("gfl-helper IPC verification failed: {e}");
                return ExitCode::from(2);
            }
        };

    match cli.command {
        Commands::ServeStream { kind } => stream::run_serve_stream(channel, kind, &token),
        Commands::ProbePreflight => {
            let report = native_host_service().run_preflight_scan();
            deliver_result(channel, token, Ok(report))
        }
        Commands::ReadWifi => {
            let res = native_host_service()
                .read_current_wifi()
                .map_err(|e| e.to_string());
            deliver_result(channel, token, res)
        }
        Commands::ReadWifiDetailed => {
            let res = native_host_service()
                .read_current_wifi_detailed()
                .map_err(|e| e.to_string());
            deliver_result(channel, token, res)
        }
        Commands::FlashAndVerify {
            mode,
            disk,
            iso,
            payload_json,
            efi_dir,
            allow_iso_efi_fallback,
            offline_cache,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        } => {
            let svc = native_disk_service();
            match mode {
                FlashMode::RawIso => {
                    let res = flash_raw_iso_passthrough(
                        svc.as_ref(),
                        RawIsoFlashSpec {
                            disk_id: &disk,
                            iso: &iso,
                            allow_fixed_usb,
                            expected_size,
                            expected_serial: expected_serial.as_deref(),
                            cancel: None,
                        },
                        &mut |_| {},
                    )
                    .map(|(disk_id, report)| {
                        serde_json::json!({
                            "disk_id": disk_id,
                            "layout": report.layout,
                            "iso_sha256": report.iso_sha256,
                            "bytes_written": report.bytes_written,
                        })
                    })
                    .map_err(|e| e.to_string());
                    deliver_result(channel, token, res)
                }
                FlashMode::Gpt3 | FlashMode::Gpt4L2g => {
                    let require_l2g = matches!(mode, FlashMode::Gpt4L2g);
                    let res = (|| -> Result<serde_json::Value, String> {
                        let p_path = payload_json.ok_or_else(|| {
                            "--payload-json is required for gpt3 / gpt4-l2g mode".to_string()
                        })?;
                        let raw = std::fs::read(&p_path)
                            .map_err(|e| format!("read {}: {e}", p_path.display()))?;
                        let payload: GeneratedPayload = serde_json::from_slice(&raw)
                            .map_err(|e| format!("parse payload json: {e}"))?;
                        if require_l2g && payload.l2g.is_none() {
                            return Err(
                                "--mode gpt4-l2g requires a Linux To Go payload (`l2g` metadata missing)"
                                    .into(),
                            );
                        }
                        if !require_l2g && payload.l2g.is_some() {
                            return Err(
                                "Linux To Go payload requires `--mode gpt4-l2g` (refusing gpt3 mode)"
                                    .into(),
                            );
                        }
                        let efi_binaries = match efi_dir {
                            Some(ref dir) => Some(load_efi_dir(dir)?),
                            None if allow_iso_efi_fallback => None,
                            None => {
                                return Err(
                                    "--efi-dir is required to guarantee paired Secure Boot EFI binaries (pass --allow-iso-efi-fallback only for explicit debugging)"
                                        .into(),
                                );
                            }
                        };
                        if let Some(ref cache_dir) = offline_cache {
                            gfl_engine::offline::verify_offline_cache_against_payload(
                                cache_dir, &payload,
                            )
                            .map_err(|e| e.to_string())?;
                        }
                        let rep = flash_usb_direct_cancellable(
                            svc.as_ref(),
                            UsbFlashSpec {
                                disk_id: &disk,
                                iso: &iso,
                                payload: &payload,
                                allow_fixed_usb,
                                expected_size,
                                expected_serial: expected_serial.as_deref(),
                                efi_binaries,
                                offline_cache_dir: offline_cache,
                                cancel: None,
                            },
                            &mut |_| {},
                        )
                        .map_err(|e| e.to_string())?;
                        Ok(serde_json::json!({
                            "disk_id": rep.disk_id,
                            "layout": rep.write.layout,
                            "iso_sha256": rep.write.iso_sha256,
                            "files_written": rep.write.files_written,
                            "bytes_written": rep.write.bytes_written,
                            "verified_files_count": rep.verified.verified_files_count,
                        }))
                    })();
                    deliver_result(channel, token, res)
                }
            }
        }
        Commands::RestoreUsb {
            disk,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        } => {
            let svc = native_disk_service();
            let res = restore_usb_full_capacity(
                svc.as_ref(),
                &disk,
                &label,
                allow_fixed_usb,
                expected_size,
                expected_serial.as_deref(),
            )
            .map_err(|e| e.to_string());
            deliver_result(channel, token, res)
        }
        Commands::VerifyUsb {
            disk,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        } => {
            let svc = native_disk_service();
            let res = verify_usb_device_checked(
                svc.as_ref(),
                &disk,
                allow_fixed_usb,
                expected_size,
                expected_serial.as_deref(),
            )
            .map_err(|e| e.to_string());
            deliver_result(channel, token, res)
        }
        Commands::FixUefiBootOrder { prefer_windows } => {
            let res = fix_uefi_boot_order(!prefer_windows).map_err(|e| e.to_string());
            deliver_result(channel, token, res)
        }
        Commands::SetFastStartup { enable } => {
            let res = set_fast_startup(enable).map_err(|e| e.to_string());
            deliver_result(channel, token, res)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_preflight_refuses_removed_write_report_flag() {
        let res = Cli::try_parse_from([
            "gfl-helper",
            "probe-preflight",
            "--write-report",
            "/etc/shadow",
        ]);
        assert!(res.is_err(), "--write-report must not exist on gfl-helper");
        assert!(Cli::try_parse_from(["gfl-helper", "probe-preflight"]).is_ok());
        assert!(
            Cli::try_parse_from([
                "gfl-helper",
                "verify-usb",
                "--disk",
                "/dev/sdb",
                "--allow-fixed-usb",
                "--expected-size",
                "68719476736",
                "--expected-serial",
                "SN123",
            ])
            .is_ok()
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_socket_and_token_enforce_0700_0600_same_dir_and_peer_uid() {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        use std::os::unix::net::UnixListener;

        let id = "0123456789abcdef0123456789abcdef";
        let dir = PathBuf::from(format!("/tmp/gfl-elev-{id}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let tok_path = dir.join("auth.tok");
        let sock_path = dir.join("ipc.sock");
        std::fs::write(&tok_path, "fedcba9876543210fedcba9876543210").unwrap();
        std::fs::set_permissions(&tok_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let _listener = UnixListener::bind(&sock_path).unwrap();

        let self_uid = unsafe { libc::geteuid() };
        let tok_info =
            read_verified_token_file(tok_path.to_str().unwrap(), Some(self_uid)).unwrap();
        assert_eq!(tok_info.owner_uid, self_uid);
        assert!(
            connect_and_verify_unix_socket(sock_path.to_str().unwrap(), &tok_info, Some(self_uid))
                .is_ok()
        );
        // Mismatched expected PKEXEC_UID must fail closed!
        assert!(
            connect_and_verify_unix_socket(
                sock_path.to_str().unwrap(),
                &tok_info,
                Some(self_uid.wrapping_add(1)),
            )
            .is_err()
        );
        // Permissive 0644 token file must fail closed!
        std::fs::set_permissions(&tok_path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_verified_token_file(tok_path.to_str().unwrap(), Some(self_uid)).is_err());
        // Permissive 0755 directory must fail closed!
        std::fs::set_permissions(&tok_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(read_verified_token_file(tok_path.to_str().unwrap(), Some(self_uid)).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
