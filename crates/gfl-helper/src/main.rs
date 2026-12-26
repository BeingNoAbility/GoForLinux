//! `gfl-helper` — minimal standalone privileged helper binary (zero WebView2 / GUI bloat).
//!
//! Exposes strictly 5 audited, scoped privileged primitives:
//! 1. `probe-preflight`: read-only ESP free-space (`30/40 MiB`), BitLocker/VMD/Fast Startup, and
//!    internal disk serial/WWN anchor report (`preflight-report.json`).
//! 2. `flash-and-verify`: GPT 3-Partition or Tier-2 Raw ISO Pass-Through flash with pre-flash
//!    fake-capacity tail-LBA probe and cache-bypassed SHA-256 read-back verification.
//! 3. `restore-usb`: restore any USB drive back to full capacity (FAT32 `<= 32 GiB` / exFAT `> 32 GiB`).
//! 4. `fix-uefi-boot-order`: repair UEFI NVRAM `{fwbootmgr}` boot order (`bcdedit` / `efibootmgr`).
//! 5. `set-fast-startup`: toggle Windows Fast Startup (`HiberbootEnabled=0`) cleanly via Registry.

#[cfg(windows)]
mod win_ipc;

use std::path::PathBuf;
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
use serde::{Deserialize, Serialize};

#[derive(Debug, Parser)]
#[command(
    name = "gfl-helper",
    version,
    about = "GoForLinux minimal standalone privileged storage & dual-boot helper"
)]
struct Cli {
    /// Optional kernel-verified Windows Named Pipe (`\\.\pipe\gfl-elev-...`) to deliver the JSON
    /// response over instead of stdout (peer PID, session ID, install dir, and Authenticode verified).
    #[arg(long, global = true)]
    pipe: Option<String>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FlashMode {
    Gpt3,
    RawIso,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Read-only hardware, ESP free-space (30/40 MiB), and internal disk serial/WWN anchor scan.
    ProbePreflight {
        /// Optional path to write `preflight-report.json`.
        #[arg(long)]
        write_report: Option<PathBuf>,
    },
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
}

#[derive(Debug, Serialize, Deserialize)]
struct HelperResponse<T> {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn deliver_response(pipe: Option<&str>, json: &str, ok: bool) -> ExitCode {
    #[cfg(windows)]
    if let Some(pipe_name) = pipe {
        use std::io::Write;
        use std::os::windows::fs::OpenOptionsExt;

        if !win_ipc::is_valid_helper_pipe_name(pipe_name) {
            eprintln!("refusing invalid helper pipe name");
            return ExitCode::from(2);
        }
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true).write(true).security_qos_flags(0);
        let Ok(mut f) = opts.open(pipe_name) else {
            eprintln!(
                "failed to connect to helper pipe (SDDL {})",
                win_ipc::RESTRICTED_HELPER_SDDL
            );
            return ExitCode::from(2);
        };
        if let Err(e) = win_ipc::verify_pipe_server_peer(&f) {
            eprintln!("helper peer verification failed: {e}");
            return ExitCode::from(2);
        }
        let _ = f.write_all(json.as_bytes());
        let _ = f.write_all(b"\n");
        let _ = f.flush();
        return if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    #[cfg(not(windows))]
    let _ = pipe;

    if ok {
        println!("{json}");
        ExitCode::SUCCESS
    } else {
        eprintln!("{json}");
        ExitCode::FAILURE
    }
}

fn emit_ok<T: Serialize>(pipe: Option<&str>, data: T) -> ExitCode {
    let resp = HelperResponse {
        ok: true,
        data: Some(data),
        error: None,
    };
    let json = serde_json::to_string_pretty(&resp).unwrap_or_else(|_| r#"{"ok":true}"#.into());
    deliver_response(pipe, &json, true)
}

fn emit_err(pipe: Option<&str>, msg: impl Into<String>) -> ExitCode {
    let resp: HelperResponse<()> = HelperResponse {
        ok: false,
        data: None,
        error: Some(msg.into()),
    };
    let json = serde_json::to_string_pretty(&resp).unwrap_or_else(|_| r#"{"ok":false}"#.into());
    deliver_response(pipe, &json, false)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let pipe = cli.pipe.as_deref();
    match cli.command {
        Commands::ProbePreflight { write_report } => {
            let report = native_host_service().run_preflight_scan();
            if let Some(dest) = write_report {
                match serde_json::to_vec_pretty(&report) {
                    Ok(bytes) => {
                        if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if let Err(e) = std::fs::write(&dest, bytes) {
                            return emit_err(pipe, format!("write {}: {e}", dest.display()));
                        }
                    }
                    Err(e) => return emit_err(pipe, format!("serialize preflight report: {e}")),
                }
            }
            emit_ok(pipe, report)
        }
        Commands::FlashAndVerify {
            mode,
            disk,
            iso,
            payload_json,
            offline_cache,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        } => {
            let svc = native_disk_service();
            match mode {
                FlashMode::RawIso => {
                    match flash_raw_iso_passthrough(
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
                    ) {
                        Ok((disk_id, report)) => emit_ok(
                            pipe,
                            serde_json::json!({
                                "disk_id": disk_id,
                                "layout": report.layout,
                                "iso_sha256": report.iso_sha256,
                                "bytes_written": report.bytes_written,
                            }),
                        ),
                        Err(e) => emit_err(pipe, e.to_string()),
                    }
                }
                FlashMode::Gpt3 => {
                    let Some(p_path) = payload_json else {
                        return emit_err(pipe, "--payload-json is required for gpt3 mode");
                    };
                    let raw = match std::fs::read(&p_path) {
                        Ok(b) => b,
                        Err(e) => return emit_err(pipe, format!("read {}: {e}", p_path.display())),
                    };
                    let payload: GeneratedPayload = match serde_json::from_slice(&raw) {
                        Ok(p) => p,
                        Err(e) => return emit_err(pipe, format!("parse payload json: {e}")),
                    };
                    match flash_usb_direct_cancellable(
                        svc.as_ref(),
                        UsbFlashSpec {
                            disk_id: &disk,
                            iso: &iso,
                            payload: &payload,
                            allow_fixed_usb,
                            expected_size,
                            expected_serial: expected_serial.as_deref(),
                            efi_binaries: None,
                            offline_cache_dir: offline_cache,
                            cancel: None,
                        },
                        &mut |_| {},
                    ) {
                        Ok(rep) => emit_ok(
                            pipe,
                            serde_json::json!({
                                "disk_id": rep.disk_id,
                                "layout": rep.write.layout,
                                "iso_sha256": rep.write.iso_sha256,
                                "files_written": rep.write.files_written,
                                "bytes_written": rep.write.bytes_written,
                                "verified_files_count": rep.verified.verified_files_count,
                            }),
                        ),
                        Err(e) => emit_err(pipe, e.to_string()),
                    }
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
            match restore_usb_full_capacity(
                svc.as_ref(),
                &disk,
                &label,
                allow_fixed_usb,
                expected_size,
                expected_serial.as_deref(),
            ) {
                Ok(res) => emit_ok(pipe, res),
                Err(e) => emit_err(pipe, e.to_string()),
            }
        }
        Commands::FixUefiBootOrder { prefer_windows } => {
            match fix_uefi_boot_order(!prefer_windows) {
                Ok(rep) => emit_ok(pipe, rep),
                Err(e) => emit_err(pipe, e.to_string()),
            }
        }
        Commands::SetFastStartup { enable } => match set_fast_startup(enable) {
            Ok(res) => emit_ok(pipe, res),
            Err(e) => emit_err(pipe, e.to_string()),
        },
    }
}
