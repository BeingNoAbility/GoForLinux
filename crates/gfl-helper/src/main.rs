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
    restore_usb_full_capacity,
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
    ProbePreflight {
        /// Optional path to write `preflight-report.json`.
        #[arg(long)]
        write_report: Option<PathBuf>,
    },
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
        /// Optional directory containing verified paired `BOOTX64.EFI` and `grubx64.efi`.
        #[arg(long)]
        efi_dir: Option<PathBuf>,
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

fn read_verified_token_file(path_str: &str) -> Result<String, String> {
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
    let mut raw = String::new();
    f.read_to_string(&mut raw)
        .map_err(|e| format!("failed reading --token-file: {e}"))?;
    let tok = raw.trim().to_string();
    if !is_valid_hex_128(&tok) {
        return Err("malformed token in --token-file".into());
    }
    Ok(tok)
}

/// Connect and verify the IPC peer BEFORE executing any privileged primitive!
fn connect_and_verify_ipc(
    pipe: Option<&str>,
    token_file: Option<&str>,
    duplex: bool,
) -> Result<(IpcChannel, String), String> {
    let token = match token_file {
        Some(tf) => read_verified_token_file(tf)?,
        None => String::new(),
    };
    let Some(pipe_name) = pipe else {
        return Ok((IpcChannel::Stdout, token));
    };

    #[cfg(windows)]
    {
        let file = win_ipc::open_pipe_client(pipe_name, duplex)?;
        win_ipc::verify_pipe_server_peer(&file)?;
        Ok((IpcChannel::WinPipe(file), token))
    }

    #[cfg(unix)]
    {
        let _ = duplex;
        if !is_valid_unix_sock_path(pipe_name) {
            return Err(format!("refusing invalid Unix helper socket `{pipe_name}`"));
        }
        if token.is_empty() {
            return Err("Unix --pipe requires --token-file".into());
        }
        let sock_path = Path::new(pipe_name);
        let parent = sock_path
            .parent()
            .ok_or_else(|| "missing socket directory".to_string())?;
        let pmeta =
            std::fs::symlink_metadata(parent).map_err(|e| format!("stat socket directory: {e}"))?;
        if pmeta.file_type().is_symlink() || !pmeta.file_type().is_dir() {
            return Err("refusing symlinked elevation socket directory".into());
        }
        let stream = std::os::unix::net::UnixStream::connect(sock_path)
            .map_err(|e| format!("connect Unix helper socket: {e}"))?;
        Ok((IpcChannel::UnixSock(stream), token))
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
        Commands::ProbePreflight { write_report } => {
            let report = native_host_service().run_preflight_scan();
            if let Some(dest) = write_report {
                match serde_json::to_vec_pretty(&report) {
                    Ok(bytes) => {
                        if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if let Err(e) = std::fs::write(&dest, bytes) {
                            return deliver_result::<()>(
                                channel,
                                token,
                                Err(format!("write {}: {e}", dest.display())),
                            );
                        }
                    }
                    Err(e) => {
                        return deliver_result::<()>(
                            channel,
                            token,
                            Err(format!("serialize preflight report: {e}")),
                        );
                    }
                }
            }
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
                FlashMode::Gpt3 => {
                    let res = (|| -> Result<serde_json::Value, String> {
                        let p_path = payload_json.ok_or_else(|| {
                            "--payload-json is required for gpt3 mode".to_string()
                        })?;
                        let raw = std::fs::read(&p_path)
                            .map_err(|e| format!("read {}: {e}", p_path.display()))?;
                        let payload: GeneratedPayload = serde_json::from_slice(&raw)
                            .map_err(|e| format!("parse payload json: {e}"))?;
                        let efi_binaries = match efi_dir {
                            Some(ref dir) => Some(load_efi_dir(dir)?),
                            None => None,
                        };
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
