//! On-demand privilege elevation helper for raw USB actions
//! (`flash-usb-raw`, `flash-togo-raw`, `benchmark-usb`, `restore-usb`, `format-usb`, `read-wifi`).
//!
//! Keeps the main Tauri wizard unprivileged (`asInvoker`) so launching GoForLinux never
//! shows a startup UAC/Polkit prompt and Windows Explorer drag-and-drop continues working (UIPI
//! blocks drag-and-drop from Explorer into elevated windows).
//!
//! Security hardening for `--gfl-helper` IPC:
//! - `pipe_id` (`\\.\pipe\gfl-elev-<128-bit-hex>` / `/tmp/gfl-elev-<128-bit-hex>/ipc.sock`) and
//!   `auth_token` (`--token <128-bit-hex>`) are generated from independent CSPRNG draws so
//!   enumerating pipes/sockets never reveals the token.
//! - On Windows, `ShellExecuteExW` pins `lpDirectory` to `GetSystemDirectoryW` (`System32`) so
//!   elevated helper processes never inherit an untrusted `Downloads` working directory, and
//!   client handles open with `SECURITY_ANONYMOUS` QoS so no local pipe server can impersonate
//!   the elevated helper's token.
//! - On Unix, `0700` socket directories reject symlinks, deliver `auth_token` via a `0600`
//!   `O_NOFOLLOW` file (`auth.tok`) instead of world-readable process `argv`, and verify the
//!   connecting peer UID via kernel `SO_PEERCRED` (Linux) / `getpeereid` (macOS), accepting
//!   strictly `root` (`uid == 0`) in production.
//! - `flash-usb-raw` and `flash-togo-raw` use a client-first authentication handshake
//!   (`ClientHello`) over a duplex channel: the parent never transmits `auth_token` or job
//!   secrets (Wi-Fi PSK, proxy credentials, SSH public keys) until the connected client proves
//!   knowledge of `auth_token`, disconnecting any rogue squatter immediately.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gfl_platform_win::{
    FormattedUsb, RestoredUsb, UsbSpeedBenchmarkReport, WifiImportOutcome, native_disk_service,
    native_host_service,
};
use gfl_schema::{GeneratedPayload, OverlayFile, WifiConfig};
use gfl_usb::{LinuxToGoWriteReport, ToGoWriteOptions, UsbLayout, WriteProgress};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Maximum JSON request size (8 MiB) accepted by `--gfl-helper flash-usb-raw` / `flash-togo-raw`.
const MAX_FLASH_REQUEST_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum byte length of the initial `ClientHello` authentication line (`<= 4096` bytes).
#[cfg(any(windows, unix, test))]
const MAX_CLIENT_HELLO_BYTES: usize = 4096;
/// Maximum byte length of a single NDJSON progress/outcome line (`256 KiB`) from `--gfl-helper`.
#[cfg(any(windows, unix, test))]
const MAX_STREAM_LINE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum HelperEnvelope<T> {
    Ok { token: String, data: T },
    Err { token: String, message: String },
}

/// Initial client-first proof-of-token frame sent by `--gfl-helper flash-usb-raw` /
/// `flash-togo-raw` immediately upon connecting, before the parent transmits any secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ClientHello {
    token: String,
}

/// Complete job payload sent over the duplex channel to `--gfl-helper flash-usb-raw`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashUsbJob {
    pub disk_id: String,
    pub iso_path: PathBuf,
    pub payload: GeneratedPayload,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<String>,
    pub max_single_fat32_bytes: Option<u64>,
    #[serde(default)]
    pub offline_cache_dir: Option<PathBuf>,
    #[serde(default)]
    pub expected_iso_sha256: Option<String>,
    #[serde(default)]
    pub expected_offline_direct_sha256: std::collections::BTreeMap<String, String>,
}

/// Verified outcome returned upon completion of raw installer USB flashing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashUsbOutcome {
    pub disk_id: String,
    pub layout: UsbLayout,
    pub files_written: usize,
    pub bytes_written: u64,
    pub grub_cfgs_written: Vec<String>,
    #[serde(default)]
    pub has_offline_cache: bool,
    #[serde(default)]
    pub verified_files_count: usize,
}

/// Complete job payload sent over the duplex channel to `--gfl-helper flash-togo-raw`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashToGoJob {
    pub disk_id: String,
    pub image_path: PathBuf,
    pub seed_files: Vec<OverlayFile>,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<String>,
    #[serde(default)]
    pub expected_compressed_sha256: Option<String>,
    #[serde(default)]
    pub offline_cache_dir: Option<PathBuf>,
    #[serde(default)]
    pub expected_offline_direct_sha256: std::collections::BTreeMap<String, String>,
}

/// Verified outcome returned upon completion of `Linux To Go` portable SSD streaming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashToGoOutcome {
    pub disk_id: String,
    pub report: LinuxToGoWriteReport,
    pub seed_files_written: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct AuthenticatedStreamRequest<J> {
    token: String,
    job: J,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum HelperStreamMsg<O> {
    Progress {
        token: String,
        current: String,
        bytes_done: u64,
        bytes_total: u64,
    },
    Done(HelperEnvelope<O>),
}

#[cfg(any(windows, unix, test))]
#[derive(Debug, PartialEq, Eq)]
enum ValidatedStreamEvent<O> {
    Progress(WriteProgress),
    Outcome(Result<O, String>),
}

#[cfg(any(windows, unix, test))]
fn verify_client_hello_line(line_bytes: &[u8], expected_token: &str) -> bool {
    if line_bytes.len() > MAX_CLIENT_HELLO_BYTES {
        return false;
    }
    let Ok(s) = std::str::from_utf8(line_bytes) else {
        return false;
    };
    let Ok(hello) = serde_json::from_str::<ClientHello>(s.trim_end_matches(['\r', '\n'])) else {
        return false;
    };
    hello.token == expected_token
}

#[cfg(any(windows, unix, test))]
fn parse_validated_stream_line<O: DeserializeOwned>(
    line: &str,
    expected_token: &str,
) -> Result<ValidatedStreamEvent<O>, String> {
    let msg: HelperStreamMsg<O> = serde_json::from_str(line.trim_end_matches(['\r', '\n']))
        .map_err(|e| format!("Invalid stream message from elevated helper: {e}"))?;
    match msg {
        HelperStreamMsg::Progress {
            token,
            current,
            bytes_done,
            bytes_total,
        } => {
            if token != expected_token {
                return Err("Elevated helper authentication token mismatch".into());
            }
            Ok(ValidatedStreamEvent::Progress(WriteProgress {
                bytes_done,
                bytes_total,
                current,
            }))
        }
        HelperStreamMsg::Done(HelperEnvelope::Ok { token, data }) => {
            if token != expected_token {
                return Err("Elevated helper authentication token mismatch".into());
            }
            Ok(ValidatedStreamEvent::Outcome(Ok(data)))
        }
        HelperStreamMsg::Done(HelperEnvelope::Err { token, message }) => {
            if token != expected_token {
                return Err("Elevated helper authentication token mismatch".into());
            }
            Ok(ValidatedStreamEvent::Outcome(Err(message)))
        }
    }
}

#[derive(Debug, Default)]
struct ParsedHelperFlags {
    pipe: Option<String>,
    token: Option<String>,
    token_file: Option<String>,
    disk: Option<String>,
    label: Option<String>,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<String>,
}

/// Intercept `--gfl-helper` before starting the GUI runtime.
/// Returns `Some(exit_code)` if invoked in helper mode, or `None` for normal GUI startup.
pub fn maybe_run_helper_from_env() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some("--gfl-helper") {
        return None;
    }
    Some(run_helper_cli(&args[2..]))
}

pub fn is_valid_hex_128(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn is_valid_elev_pipe_name(s: &str) -> bool {
    s.strip_prefix(r"\\.\pipe\gfl-elev-")
        .is_some_and(is_valid_hex_128)
        || s.strip_prefix("/tmp/gfl-elev-")
            .and_then(|rest| rest.strip_suffix("/ipc.sock"))
            .is_some_and(is_valid_hex_128)
}

pub fn is_valid_elev_token_file_path(s: &str) -> bool {
    s.strip_prefix("/tmp/gfl-elev-")
        .and_then(|rest| rest.strip_suffix("/auth.tok"))
        .is_some_and(is_valid_hex_128)
}

fn read_elev_token_file(path_str: &str) -> Result<String, &'static str> {
    if !is_valid_elev_token_file_path(path_str) {
        return Err("invalid --token-file path");
    }
    let p = Path::new(path_str);
    let parent = p.parent().ok_or("missing token directory")?;
    let parent_meta =
        std::fs::symlink_metadata(parent).map_err(|_| "unreadable token directory")?;
    if parent_meta.file_type().is_symlink() || !parent_meta.file_type().is_dir() {
        return Err("refusing symlinked token directory");
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut f = opts.open(p).map_err(|_| "cannot open --token-file")?;
    let f_meta = f.metadata().map_err(|_| "cannot stat --token-file")?;
    if !f_meta.file_type().is_file() || f_meta.len() > 128 {
        return Err("invalid --token-file metadata");
    }
    let mut raw = String::new();
    f.read_to_string(&mut raw)
        .map_err(|_| "failed reading --token-file")?;
    let tok = raw.trim().to_string();
    if !is_valid_hex_128(&tok) {
        return Err("malformed token in --token-file");
    }
    Ok(tok)
}

fn parse_helper_flags(args: &[String]) -> Result<ParsedHelperFlags, &'static str> {
    let mut out = ParsedHelperFlags::default();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--pipe" => out.pipe = Some(it.next().ok_or("missing --pipe value")?.clone()),
            "--token" => out.token = Some(it.next().ok_or("missing --token value")?.clone()),
            "--token-file" => {
                out.token_file = Some(it.next().ok_or("missing --token-file value")?.clone())
            }
            "--disk" => out.disk = Some(it.next().ok_or("missing --disk value")?.clone()),
            "--label" => out.label = Some(it.next().ok_or("missing --label value")?.clone()),
            "--allow-fixed-usb" => out.allow_fixed_usb = true,
            "--expected-size" => {
                let raw = it.next().ok_or("missing --expected-size value")?;
                out.expected_size =
                    Some(raw.parse::<u64>().map_err(|_| "invalid --expected-size")?);
            }
            "--expected-serial" => {
                out.expected_serial =
                    Some(it.next().ok_or("missing --expected-serial value")?.clone());
            }
            _ => return Err("unknown helper flag"),
        }
    }
    Ok(out)
}

#[cfg(windows)]
fn open_pipe_client_anonymous(pipe_path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true);
    // `security_qos_flags(0)` sets `SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS`, preventing
    // the pipe server from impersonating the elevated helper's token.
    opts.security_qos_flags(0);
    opts.open(pipe_path)
}

#[cfg(windows)]
fn open_pipe_client_duplex_anonymous(pipe_path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true);
    opts.security_qos_flags(0);
    opts.open(pipe_path)
}

#[cfg(unix)]
fn connect_unix_helper_socket(sock_path: &Path) -> std::io::Result<std::os::unix::net::UnixStream> {
    let parent = sock_path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing socket directory")
    })?;
    let meta = std::fs::symlink_metadata(parent)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "refusing symlinked elevation socket directory",
        ));
    }
    std::os::unix::net::UnixStream::connect(sock_path)
}

#[cfg(unix)]
fn verify_unix_peer_uid(stream: &std::os::unix::net::UnixStream) -> bool {
    verify_unix_peer_uid_expected(stream, 0)
}

#[cfg(unix)]
fn verify_unix_peer_uid_expected(
    stream: &std::os::unix::net::UnixStream,
    expected_uid: libc::uid_t,
) -> bool {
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
            return false;
        }
        cred.uid == expected_uid
    }

    #[cfg(target_os = "macos")]
    {
        let mut euid: libc::uid_t = u32::MAX;
        let mut egid: libc::gid_t = u32::MAX;
        let rc = unsafe { libc::getpeereid(fd, &raw mut euid, &raw mut egid) };
        if rc != 0 {
            return false;
        }
        euid == expected_uid
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (fd, expected_uid);
        false
    }
}

fn write_helper_output<T: Serialize>(pipe_path: &Path, token: &str, res: Result<T, String>) -> i32 {
    let (exit_code, env) = match res {
        Ok(data) => (
            0,
            HelperEnvelope::Ok {
                token: token.to_string(),
                data,
            },
        ),
        Err(message) => (
            1,
            HelperEnvelope::Err {
                token: token.to_string(),
                message,
            },
        ),
    };
    let Ok(bytes) = serde_json::to_vec(&env) else {
        return 2;
    };
    #[cfg(windows)]
    {
        let Ok(mut f) = open_pipe_client_anonymous(pipe_path) else {
            return 2;
        };
        if f.write_all(&bytes).is_ok() && f.flush().is_ok() {
            exit_code
        } else {
            2
        }
    }
    #[cfg(unix)]
    {
        let Ok(mut s) = connect_unix_helper_socket(pipe_path) else {
            return 2;
        };
        if s.write_all(&bytes).is_ok() && s.flush().is_ok() {
            exit_code
        } else {
            2
        }
    }
}

fn format_usb_checked(
    disk_id: &str,
    label: &str,
    allow_fixed: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<FormattedUsb, String> {
    native_disk_service()
        .format_usb_verified(disk_id, label, allow_fixed, expected_size, expected_serial)
        .map_err(|e| e.to_string())
}

fn restore_usb_checked(
    disk_id: &str,
    label: &str,
    allow_fixed: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<RestoredUsb, String> {
    native_disk_service()
        .restore_usb_full_capacity(disk_id, label, allow_fixed, expected_size, expected_serial)
        .map_err(|e| e.to_string())
}

fn benchmark_usb_checked(
    disk_id: &str,
    allow_fixed: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<UsbSpeedBenchmarkReport, String> {
    native_disk_service()
        .benchmark_usb_for_togo(disk_id, allow_fixed, expected_size, expected_serial)
        .map_err(|e| e.to_string())
}

fn open_locked_source_file(path: &Path, label: &str) -> Result<std::fs::File, String> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // `FILE_SHARE_READ` (`0x1`) ONLY — deny concurrent write/delete across UAC TOCTOU window!
        opts.share_mode(0x0000_0001);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let f = opts.open(path).map_err(|e| {
        format!(
            "Cannot open {label} `{}` from elevated helper ({e}). If the file is on a mapped network drive, copy it to a local folder first.",
            path.display()
        )
    })?;
    let meta = f
        .metadata()
        .map_err(|e| format!("Cannot stat {label} `{}` ({e})", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!(
            "Refusing non-regular {label} path `{}`",
            path.display()
        ));
    }
    Ok(f)
}

fn verify_stream_sha256(
    file: &mut std::fs::File,
    expected_sha256: &str,
    label: &str,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<(), String> {
    use std::io::{Seek, SeekFrom};

    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let progress_label = format!("Verifying {label} SHA-256");
    let actual = gfl_usb::sha256_reader_with_progress(file, total, &progress_label, on_progress)
        .map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "{label} SHA-256 mismatch in elevated helper (expected {}, got {actual}) — refusing to flash modified cache file",
            expected_sha256.to_ascii_lowercase()
        ));
    }
    Ok(())
}

fn verify_pinned_offline_direct_packages(
    cache_dir: Option<&Path>,
    expected_direct: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let Some(dir) = cache_dir else {
        return Ok(());
    };
    if expected_direct.is_empty() {
        return Ok(());
    }
    let direct_dir = dir.join("direct");
    for (app_id, exp_sha) in expected_direct {
        let mut matched_any = false;
        for ext in ["deb", "rpm"] {
            let candidate = direct_dir.join(format!("{app_id}.{ext}"));
            if candidate.exists() {
                let mut f = open_locked_source_file(&candidate, "staged offline installer")?;
                let actual = gfl_usb::sha256_reader_with_progress(&mut f, 0, app_id, &mut |_| {})
                    .map_err(|e| e.to_string())?;
                if !actual.eq_ignore_ascii_case(exp_sha) {
                    return Err(format!(
                        "Offline cached package `{app_id}.{ext}` SHA-256 mismatch across elevation boundary (expected {}, got {actual})",
                        exp_sha.to_ascii_lowercase()
                    ));
                }
                matched_any = true;
            }
        }
        if !matched_any {
            return Err(format!(
                "Expected staged offline installer for `{app_id}` is missing from `{}`",
                direct_dir.display()
            ));
        }
    }
    Ok(())
}

fn execute_raw_flash_job(
    req: &FlashUsbJob,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<FlashUsbOutcome, String> {
    // Hold a write-deny handle on `iso_path` and verify pinned SHA-256 + ISO/GFLCACHE capacity
    // BEFORE opening or resetting the physical USB partition table (`IOCTL_DISK_CREATE_DISK`).
    let mut locked_iso = open_locked_source_file(&req.iso_path, "ISO")?;
    if let Some(ref exp_sha) = req.expected_iso_sha256 {
        verify_stream_sha256(&mut locked_iso, exp_sha, "ISO", on_progress)?;
    }
    verify_pinned_offline_direct_packages(
        req.offline_cache_dir.as_deref(),
        &req.expected_offline_direct_sha256,
    )?;

    let write_opts = gfl_usb::UsbWriteOptions {
        max_single_fat32_bytes: req.max_single_fat32_bytes,
        force_layout: None,
        iso9660_max_extent_bytes: None,
        offline_cache_dir: req.offline_cache_dir.clone(),
    };
    gfl_usb::preflight_iso_with_options(
        &req.iso_path,
        &req.payload,
        req.expected_size,
        &write_opts,
    )
    .map_err(|e| e.to_string())?;

    let mut raw = native_disk_service()
        .open_raw_usb_verified(
            &req.disk_id,
            req.allow_fixed_usb,
            req.expected_size,
            req.expected_serial.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    let disk_id = raw.disk_id.clone();
    let report = gfl_usb::write_usb_device_with_options(
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        &req.iso_path,
        &req.payload,
        write_opts,
        on_progress,
    )
    .map_err(|e| e.to_string())?;
    drop(locked_iso);

    // REL-01: Post-flash Primary & Backup GPT CRC-32 + `/gfl/flash-manifest.json` cryptographic
    // verification using explicit physical `raw.sector_align` before releasing the USB lock.
    on_progress(WriteProgress {
        bytes_done: report.bytes_written,
        bytes_total: report.bytes_written,
        current: "Verifying flashed GPT & SHA-256 manifest".to_string(),
    });
    let verify_report =
        gfl_usb::verify_usb_image_aligned(&mut raw.file, raw.size_bytes, raw.sector_align)
            .map_err(|e| e.to_string())?;
    raw.finish().map_err(|e| e.to_string())?;
    Ok(FlashUsbOutcome {
        disk_id,
        layout: report.layout,
        files_written: report.files_written,
        bytes_written: report.bytes_written,
        grub_cfgs_written: report.grub_cfgs_written,
        has_offline_cache: report.offline_cache_partition.is_some(),
        verified_files_count: verify_report.verified_files_count,
    })
}

fn execute_raw_togo_job(
    req: &FlashToGoJob,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<FlashToGoOutcome, String> {
    // Hold a write-deny handle on `image_path` and run non-destructive SHA-256 + GPT + ESP
    // `/EFI/BOOT/BOOTX64.EFI` + capacity pre-flight BEFORE opening or overwriting raw sectors on
    // the target USB SSD!
    let locked_image = open_locked_source_file(&req.image_path, "Linux To Go image")?;
    verify_pinned_offline_direct_packages(
        req.offline_cache_dir.as_deref(),
        &req.expected_offline_direct_sha256,
    )?;

    let togo_opts = ToGoWriteOptions {
        expected_compressed_sha256: req.expected_compressed_sha256.clone(),
        offline_cache_dir: req.offline_cache_dir.clone(),
        ..ToGoWriteOptions::default()
    };
    gfl_usb::preflight_linux_togo_image(
        &req.image_path,
        &req.seed_files,
        &togo_opts,
        req.expected_size,
        None,
        on_progress,
    )
    .map_err(|e| e.to_string())?;

    let mut raw = native_disk_service()
        .open_raw_usb_verified(
            &req.disk_id,
            req.allow_fixed_usb,
            req.expected_size,
            req.expected_serial.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    let disk_id = raw.disk_id.clone();
    let report = gfl_usb::write_linux_togo_device(
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        &req.image_path,
        &req.seed_files,
        togo_opts,
        None,
        on_progress,
    )
    .map_err(|e| e.to_string())?;
    drop(locked_image);

    on_progress(WriteProgress {
        bytes_done: report.raw_image_bytes,
        bytes_total: report.raw_image_bytes.max(1),
        current: "Verifying relocated Linux To Go GPT, ESP & GFLSEED".to_string(),
    });
    gfl_usb::verify_linux_togo_device(
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        &req.seed_files,
        report.has_offline_cache,
    )
    .map_err(|e| e.to_string())?;
    raw.finish().map_err(|e| e.to_string())?;
    Ok(FlashToGoOutcome {
        disk_id,
        report,
        seed_files_written: req.seed_files.len(),
    })
}

fn run_authenticated_helper_stream<R, W, J, O, F>(
    reader_src: R,
    mut writer: W,
    token: &str,
    job_label: &str,
    runner: F,
) -> i32
where
    R: Read,
    W: Write,
    J: DeserializeOwned,
    O: Serialize,
    F: FnOnce(&J, &mut dyn FnMut(WriteProgress)) -> Result<O, String>,
{
    // Client-first authentication handshake: prove knowledge of `--token` BEFORE the parent
    // transmits `AuthenticatedStreamRequest` (which carries Wi-Fi PSK and proxy credentials).
    let Ok(mut hello_bytes) = serde_json::to_vec(&ClientHello {
        token: token.to_string(),
    }) else {
        return 2;
    };
    hello_bytes.push(b'\n');
    if writer.write_all(&hello_bytes).is_err() || writer.flush().is_err() {
        return 2;
    }

    let mut req_line = String::new();
    {
        let mut reader = BufReader::new(reader_src.take(MAX_FLASH_REQUEST_BYTES + 1));
        if reader.read_line(&mut req_line).is_err() {
            return 2;
        }
    }

    let send_done = |w: &mut W, res: Result<O, String>| -> i32 {
        let (exit_code, env) = match res {
            Ok(data) => (
                0,
                HelperEnvelope::Ok {
                    token: token.to_string(),
                    data,
                },
            ),
            Err(message) => (
                1,
                HelperEnvelope::Err {
                    token: token.to_string(),
                    message,
                },
            ),
        };
        let msg = HelperStreamMsg::Done(env);
        let Ok(mut bytes) = serde_json::to_vec(&msg) else {
            return 2;
        };
        bytes.push(b'\n');
        if w.write_all(&bytes).is_ok() && w.flush().is_ok() {
            exit_code
        } else {
            2
        }
    };

    if req_line.len() as u64 > MAX_FLASH_REQUEST_BYTES || !req_line.ends_with('\n') {
        return send_done(
            &mut writer,
            Err(format!(
                "{job_label} request exceeded 8 MiB safety cap or was truncated"
            )),
        );
    }

    let auth_req: AuthenticatedStreamRequest<J> =
        match serde_json::from_str(req_line.trim_end_matches(['\r', '\n'])) {
            Ok(req) => req,
            Err(e) => {
                return send_done(
                    &mut writer,
                    Err(format!("invalid {job_label} request JSON: {e}")),
                );
            }
        };
    if auth_req.token != token {
        return 2;
    }

    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let res = runner(&auth_req.job, &mut |wp| {
        let is_complete = wp.bytes_total > 0 && wp.bytes_done >= wp.bytes_total;
        if is_complete || last_emit.elapsed() >= Duration::from_millis(120) {
            let pmsg = HelperStreamMsg::<O>::Progress {
                token: token.to_string(),
                current: wp.current,
                bytes_done: wp.bytes_done,
                bytes_total: wp.bytes_total,
            };
            if let Ok(mut bytes) = serde_json::to_vec(&pmsg) {
                bytes.push(b'\n');
                let _ = writer.write_all(&bytes);
                let _ = writer.flush();
            }
            last_emit = Instant::now();
        }
    });

    send_done(&mut writer, res)
}

fn run_flash_usb_raw_helper(pipe_path: &Path, token: &str) -> i32 {
    #[cfg(windows)]
    {
        let Ok(pipe_file) = open_pipe_client_duplex_anonymous(pipe_path) else {
            return 2;
        };
        run_authenticated_helper_stream(
            &pipe_file,
            &pipe_file,
            token,
            "flash-usb-raw",
            execute_raw_flash_job,
        )
    }
    #[cfg(unix)]
    {
        let Ok(stream) = connect_unix_helper_socket(pipe_path) else {
            return 2;
        };
        let Ok(writer) = stream.try_clone() else {
            return 2;
        };
        run_authenticated_helper_stream(
            stream,
            writer,
            token,
            "flash-usb-raw",
            execute_raw_flash_job,
        )
    }
}

fn run_flash_togo_raw_helper(pipe_path: &Path, token: &str) -> i32 {
    #[cfg(windows)]
    {
        let Ok(pipe_file) = open_pipe_client_duplex_anonymous(pipe_path) else {
            return 2;
        };
        run_authenticated_helper_stream(
            &pipe_file,
            &pipe_file,
            token,
            "flash-togo-raw",
            execute_raw_togo_job,
        )
    }
    #[cfg(unix)]
    {
        let Ok(stream) = connect_unix_helper_socket(pipe_path) else {
            return 2;
        };
        let Ok(writer) = stream.try_clone() else {
            return 2;
        };
        run_authenticated_helper_stream(
            stream,
            writer,
            token,
            "flash-togo-raw",
            execute_raw_togo_job,
        )
    }
}

fn run_helper_cli(args: &[String]) -> i32 {
    let Some(subcmd) = args.first().map(String::as_str) else {
        return 2;
    };
    let Ok(flags) = parse_helper_flags(&args[1..]) else {
        return 2;
    };
    let Some(pipe_str) = flags.pipe.as_deref() else {
        return 2;
    };
    let resolved_token = match (&flags.token, &flags.token_file) {
        (Some(t), None) => t.clone(),
        (None, Some(tf)) => match read_elev_token_file(tf) {
            Ok(t) => t,
            Err(_) => return 2,
        },
        _ => return 2,
    };
    let token = resolved_token.as_str();
    if !is_valid_elev_pipe_name(pipe_str) || !is_valid_hex_128(token) {
        return 2;
    }
    let pipe_path = Path::new(pipe_str);

    match subcmd {
        "read-wifi" => {
            let res = native_host_service()
                .read_current_wifi()
                .map_err(|e| e.to_string());
            write_helper_output(pipe_path, token, res)
        }
        "read-wifi-detailed" => {
            let res = native_host_service()
                .read_current_wifi_detailed()
                .map_err(|e| e.to_string());
            write_helper_output(pipe_path, token, res)
        }
        "format-usb" => {
            let Some(disk) = flags.disk.as_deref() else {
                return write_helper_output::<FormattedUsb>(
                    pipe_path,
                    token,
                    Err("missing --disk argument".into()),
                );
            };
            let Some(label) = flags.label.as_deref() else {
                return write_helper_output::<FormattedUsb>(
                    pipe_path,
                    token,
                    Err("missing --label argument".into()),
                );
            };
            let res = format_usb_checked(
                disk,
                label,
                flags.allow_fixed_usb,
                flags.expected_size,
                flags.expected_serial.as_deref(),
            );
            write_helper_output(pipe_path, token, res)
        }
        "restore-usb" => {
            let Some(disk) = flags.disk.as_deref() else {
                return write_helper_output::<RestoredUsb>(
                    pipe_path,
                    token,
                    Err("missing --disk argument".into()),
                );
            };
            let Some(label) = flags.label.as_deref() else {
                return write_helper_output::<RestoredUsb>(
                    pipe_path,
                    token,
                    Err("missing --label argument".into()),
                );
            };
            let res = restore_usb_checked(
                disk,
                label,
                flags.allow_fixed_usb,
                flags.expected_size,
                flags.expected_serial.as_deref(),
            );
            write_helper_output(pipe_path, token, res)
        }
        "benchmark-usb" => {
            let Some(disk) = flags.disk.as_deref() else {
                return write_helper_output::<UsbSpeedBenchmarkReport>(
                    pipe_path,
                    token,
                    Err("missing --disk argument".into()),
                );
            };
            let res = benchmark_usb_checked(
                disk,
                flags.allow_fixed_usb,
                flags.expected_size,
                flags.expected_serial.as_deref(),
            );
            write_helper_output(pipe_path, token, res)
        }
        "flash-usb-raw" => run_flash_usb_raw_helper(pipe_path, token),
        "flash-togo-raw" => run_flash_togo_raw_helper(pipe_path, token),
        _ => 2,
    }
}

/// Read the active Wi-Fi profile with 802.1X Enterprise classification, requesting UAC elevation
/// on Windows only when a personal WPA/WPA3 passphrase is DPAPI-protected.
pub fn read_wifi_detailed_privileged() -> Result<WifiImportOutcome, String> {
    #[cfg(not(windows))]
    {
        native_host_service()
            .read_current_wifi_detailed()
            .map_err(|e| e.to_string())
    }
    #[cfg(windows)]
    {
        if let Ok(outcome) = native_host_service().read_current_wifi_detailed() {
            return Ok(outcome);
        }
        if is_current_process_elevated() {
            return native_host_service()
                .read_current_wifi_detailed()
                .map_err(|e| e.to_string());
        }
        invoke_elevated_helper(&["read-wifi-detailed".to_string()])
    }
}

/// Read the active Wi-Fi profile, requesting UAC elevation on Windows only if needed.
pub fn read_wifi_privileged() -> Result<Option<WifiConfig>, String> {
    #[cfg(not(windows))]
    {
        native_host_service()
            .read_current_wifi()
            .map_err(|e| e.to_string())
    }
    #[cfg(windows)]
    {
        if let Ok(cfg) = native_host_service().read_current_wifi() {
            return Ok(cfg);
        }
        if is_current_process_elevated() {
            return native_host_service()
                .read_current_wifi()
                .map_err(|e| e.to_string());
        }
        invoke_elevated_helper(&["read-wifi".to_string()])
    }
}

#[cfg(any(windows, unix))]
fn build_disk_helper_args(
    subcmd: &str,
    disk_id: &str,
    label: Option<&str>,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Vec<String> {
    let mut args = vec![
        subcmd.to_string(),
        "--disk".to_string(),
        disk_id.to_string(),
    ];
    if let Some(lbl) = label {
        args.push("--label".to_string());
        args.push(lbl.to_string());
    }
    if allow_fixed_usb {
        args.push("--allow-fixed-usb".to_string());
    }
    if let Some(sz) = expected_size {
        args.push("--expected-size".to_string());
        args.push(sz.to_string());
    }
    if let Some(ser) = expected_serial.filter(|s| !s.trim().is_empty()) {
        args.push("--expected-serial".to_string());
        args.push(ser.to_string());
    }
    args
}

#[cfg(any(target_os = "linux", test))]
fn should_fallback_to_pkexec_on_linux(err: &str) -> bool {
    if err.contains("refused by safety guard")
        || err.contains("NotAuthorized")
        || err.contains("Dismissed")
        || err.contains("Cannot open ISO")
        || err.contains("Cannot open Linux To Go image")
    {
        return false;
    }
    err.contains("udisks2-dbus")
        || err.contains("cannot connect to system D-Bus socket")
        || err.contains("ServiceUnknown")
        || err.contains("NameHasNoOwner")
        || err.contains("org.freedesktop.UDisks2")
}

/// Format a physical USB stick as GPT + FAT32, requesting OS privilege elevation if needed.
pub fn format_usb_privileged(
    disk_id: &str,
    label: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<FormattedUsb, String> {
    #[cfg(windows)]
    {
        if is_current_process_elevated() {
            return format_usb_checked(
                disk_id,
                label,
                allow_fixed_usb,
                expected_size,
                expected_serial,
            );
        }
        let args = build_disk_helper_args(
            "format-usb",
            disk_id,
            Some(label),
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        invoke_elevated_helper(&args)
    }
    #[cfg(target_os = "macos")]
    {
        if is_unix_root() {
            return format_usb_checked(
                disk_id,
                label,
                allow_fixed_usb,
                expected_size,
                expected_serial,
            );
        }
        let args = build_disk_helper_args(
            "format-usb",
            disk_id,
            Some(label),
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        invoke_unix_elevated_helper(&args)
    }
    #[cfg(target_os = "linux")]
    {
        match format_usb_checked(
            disk_id,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        ) {
            Ok(res) => Ok(res),
            Err(err) if !is_unix_root() && should_fallback_to_pkexec_on_linux(&err) => {
                let args = build_disk_helper_args(
                    "format-usb",
                    disk_id,
                    Some(label),
                    allow_fixed_usb,
                    expected_size,
                    expected_serial,
                );
                invoke_unix_elevated_helper(&args)
            }
            Err(err) => Err(err),
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        format_usb_checked(
            disk_id,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        )
    }
}

/// Restore a physical USB stick back to a single full-capacity partition (`FAT32` or `exFAT`),
/// requesting UAC (Windows), Polkit/`UDisks2` or `pkexec` (Linux), or `osascript` (macOS) if needed.
pub fn restore_usb_privileged(
    disk_id: &str,
    label: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<RestoredUsb, String> {
    #[cfg(windows)]
    {
        if is_current_process_elevated() {
            return restore_usb_checked(
                disk_id,
                label,
                allow_fixed_usb,
                expected_size,
                expected_serial,
            );
        }
        let args = build_disk_helper_args(
            "restore-usb",
            disk_id,
            Some(label),
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        invoke_elevated_helper(&args)
    }
    #[cfg(target_os = "macos")]
    {
        if is_unix_root() {
            return restore_usb_checked(
                disk_id,
                label,
                allow_fixed_usb,
                expected_size,
                expected_serial,
            );
        }
        let args = build_disk_helper_args(
            "restore-usb",
            disk_id,
            Some(label),
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        invoke_unix_elevated_helper(&args)
    }
    #[cfg(target_os = "linux")]
    {
        match restore_usb_checked(
            disk_id,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        ) {
            Ok(res) => Ok(res),
            Err(err) if !is_unix_root() && should_fallback_to_pkexec_on_linux(&err) => {
                let args = build_disk_helper_args(
                    "restore-usb",
                    disk_id,
                    Some(label),
                    allow_fixed_usb,
                    expected_size,
                    expected_serial,
                );
                invoke_unix_elevated_helper(&args)
            }
            Err(err) => Err(err),
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        restore_usb_checked(
            disk_id,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        )
    }
}

/// Non-destructively benchmark physical 4 KiB random-write throughput (~1s, 64 spread-out 4 KiB
/// save-and-restore probes bypassing OS page cache) for `Linux To Go` qualification, requesting OS
/// privilege elevation if needed.
pub fn benchmark_usb_privileged(
    disk_id: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<UsbSpeedBenchmarkReport, String> {
    #[cfg(windows)]
    {
        if is_current_process_elevated() {
            return benchmark_usb_checked(disk_id, allow_fixed_usb, expected_size, expected_serial);
        }
        let args = build_disk_helper_args(
            "benchmark-usb",
            disk_id,
            None,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        invoke_elevated_helper(&args)
    }
    #[cfg(target_os = "macos")]
    {
        if is_unix_root() {
            return benchmark_usb_checked(disk_id, allow_fixed_usb, expected_size, expected_serial);
        }
        let args = build_disk_helper_args(
            "benchmark-usb",
            disk_id,
            None,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        invoke_unix_elevated_helper(&args)
    }
    #[cfg(target_os = "linux")]
    {
        match benchmark_usb_checked(disk_id, allow_fixed_usb, expected_size, expected_serial) {
            Ok(res) => Ok(res),
            Err(err) if !is_unix_root() && should_fallback_to_pkexec_on_linux(&err) => {
                let args = build_disk_helper_args(
                    "benchmark-usb",
                    disk_id,
                    None,
                    allow_fixed_usb,
                    expected_size,
                    expected_serial,
                );
                invoke_unix_elevated_helper(&args)
            }
            Err(err) => Err(err),
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        benchmark_usb_checked(disk_id, allow_fixed_usb, expected_size, expected_serial)
    }
}

/// Stream a bootable GPT + (`SingleFat32` or `DualEspIso9660`) image directly onto a verified
/// physical USB drive, requesting UAC (Windows), Polkit/`UDisks2` or `pkexec` (Linux), or
/// `osascript` (macOS) over a client-first authenticated IPC channel if needed.
pub fn flash_usb_raw_privileged(
    req: FlashUsbJob,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<FlashUsbOutcome, String> {
    #[cfg(windows)]
    {
        if is_current_process_elevated() {
            return execute_raw_flash_job(&req, on_progress);
        }
        invoke_elevated_stream_helper("flash-usb-raw", req, on_progress)
    }
    #[cfg(target_os = "macos")]
    {
        if is_unix_root() {
            return execute_raw_flash_job(&req, on_progress);
        }
        invoke_unix_elevated_stream_helper("flash-usb-raw", req, on_progress)
    }
    #[cfg(target_os = "linux")]
    {
        match execute_raw_flash_job(&req, on_progress) {
            Ok(res) => Ok(res),
            Err(err) if !is_unix_root() && should_fallback_to_pkexec_on_linux(&err) => {
                invoke_unix_elevated_stream_helper("flash-usb-raw", req, on_progress)
            }
            Err(err) => Err(err),
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        execute_raw_flash_job(&req, on_progress)
    }
}

/// Stream-decompress a `.raw.zst` Golden Portable Linux GPT image onto a verified USB SSD,
/// relocate Backup GPT, expand `GFLROOT`, and append `GFLSEED` + optional `GFLCACHE`.
pub fn flash_togo_raw_privileged(
    req: FlashToGoJob,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<FlashToGoOutcome, String> {
    #[cfg(windows)]
    {
        if is_current_process_elevated() {
            return execute_raw_togo_job(&req, on_progress);
        }
        invoke_elevated_stream_helper("flash-togo-raw", req, on_progress)
    }
    #[cfg(target_os = "macos")]
    {
        if is_unix_root() {
            return execute_raw_togo_job(&req, on_progress);
        }
        invoke_unix_elevated_stream_helper("flash-togo-raw", req, on_progress)
    }
    #[cfg(target_os = "linux")]
    {
        match execute_raw_togo_job(&req, on_progress) {
            Ok(res) => Ok(res),
            Err(err) if !is_unix_root() && should_fallback_to_pkexec_on_linux(&err) => {
                invoke_unix_elevated_stream_helper("flash-togo-raw", req, on_progress)
            }
            Err(err) => Err(err),
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        execute_raw_togo_job(&req, on_progress)
    }
}

pub fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            c => {
                out.push_str(&"\\".repeat(backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

#[cfg(windows)]
fn is_current_process_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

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

#[cfg(windows)]
fn encode_wide_nul(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn trusted_system32_wide() -> Option<Vec<u16>> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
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

#[cfg(windows)]
struct SendPipeHandle(isize);

#[cfg(windows)]
impl Drop for SendPipeHandle {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
        let h = self.0 as HANDLE;
        if h != INVALID_HANDLE_VALUE && !h.is_null() {
            unsafe {
                CloseHandle(h);
            }
        }
    }
}

#[cfg(windows)]
fn invoke_elevated_helper<T: serde::de::DeserializeOwned>(
    helper_args: &[String],
) -> Result<T, String> {
    use std::sync::Arc;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_CANCELLED, ERROR_NO_DATA, ERROR_OPERATION_ABORTED,
        ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, ReadFile,
    };
    use windows_sys::Win32::System::IO::CancelIoEx;
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    const MAX_PIPE_RESPONSE_BYTES: usize = 64 * 1024;

    let mut pipe_rand = [0u8; 16];
    let mut tok_rand = [0u8; 16];
    getrandom::fill(&mut pipe_rand).map_err(|e| format!("RNG failure: {e}"))?;
    getrandom::fill(&mut tok_rand).map_err(|e| format!("RNG failure: {e}"))?;
    let pipe_id = hex::encode(pipe_rand);
    let auth_token = hex::encode(tok_rand);
    let pipe_name = format!(r"\\.\pipe\gfl-elev-{pipe_id}");
    let pipe_w = encode_wide_nul(&pipe_name);

    let raw_pipe = unsafe {
        CreateNamedPipeW(
            pipe_w.as_ptr(),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            MAX_PIPE_RESPONSE_BYTES as u32,
            MAX_PIPE_RESPONSE_BYTES as u32,
            5_000,
            std::ptr::null(),
        )
    };
    if raw_pipe == INVALID_HANDLE_VALUE || raw_pipe.is_null() {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "Failed to create secure IPC pipe (Win32 error {code})"
        ));
    }
    let raw_pipe_addr = raw_pipe as isize;
    let send_pipe = Arc::new(SendPipeHandle(raw_pipe_addr));
    let send_pipe_reader = Arc::clone(&send_pipe);

    let exe = std::env::current_exe().map_err(|e| format!("cannot locate current exe: {e}"))?;
    let exe_str = exe.to_string_lossy().into_owned();

    let mut full_args = Vec::with_capacity(helper_args.len() + 5);
    full_args.push("--gfl-helper".to_string());
    full_args.extend(helper_args.iter().cloned());
    full_args.push("--pipe".to_string());
    full_args.push(pipe_name.clone());
    full_args.push("--token".to_string());
    full_args.push(auth_token.clone());

    let params_joined = full_args
        .iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ");

    let reader = std::thread::spawn(move || -> Result<Vec<u8>, String> {
        let h = send_pipe_reader.0 as HANDLE;
        let conn_ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
        if conn_ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_PIPE_CONNECTED && err != ERROR_NO_DATA {
                if err == ERROR_OPERATION_ABORTED {
                    return Ok(Vec::new());
                }
                return Err(format!("ConnectNamedPipe failed (Win32 error {err})"));
            }
        }
        let mut out = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let mut got = 0u32;
            let read_ok = unsafe {
                ReadFile(
                    h,
                    chunk.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &raw mut got,
                    std::ptr::null_mut(),
                )
            };
            if read_ok == 0 {
                let err = unsafe { GetLastError() };
                if err == ERROR_BROKEN_PIPE || err == ERROR_OPERATION_ABORTED {
                    break;
                }
                return Err(format!(
                    "ReadFile on helper pipe failed (Win32 error {err})"
                ));
            }
            if got == 0 {
                break;
            }
            if out.len() + (got as usize) > MAX_PIPE_RESPONSE_BYTES {
                return Err("Elevated helper response exceeded 64 KiB cap".into());
            }
            out.extend_from_slice(&chunk[..got as usize]);
        }
        Ok(out)
    });

    let verb_w = encode_wide_nul("runas");
    let file_w = encode_wide_nul(&exe_str);
    let params_w = encode_wide_nul(&params_joined);
    let sys32_dir = trusted_system32_wide();

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.lpVerb = verb_w.as_ptr();
    sei.lpFile = file_w.as_ptr();
    sei.lpParameters = params_w.as_ptr();
    sei.lpDirectory = sys32_dir.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
    sei.nShow = SW_HIDE;

    let ok = unsafe { ShellExecuteExW(&raw mut sei) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        unsafe {
            CancelIoEx(send_pipe.0 as HANDLE, std::ptr::null());
        }
        let _ = open_pipe_client_anonymous(Path::new(&pipe_name));
        let _ = reader.join();
        drop(send_pipe);
        if err == ERROR_CANCELLED {
            return Err("Administrator permission (UAC) was declined.".into());
        }
        return Err(format!(
            "Failed to launch elevated helper (Win32 error {err})"
        ));
    }

    let mut exit_code = 0u32;
    let mut timed_out = false;
    if !sei.hProcess.is_null() {
        let wait_rc = unsafe { WaitForSingleObject(sei.hProcess, 180_000) };
        if wait_rc != WAIT_OBJECT_0 {
            timed_out = true;
            unsafe {
                TerminateProcess(sei.hProcess, 1);
                CancelIoEx(send_pipe.0 as HANDLE, std::ptr::null());
            }
        }
        unsafe {
            GetExitCodeProcess(sei.hProcess, &raw mut exit_code);
            CloseHandle(sei.hProcess);
        }
    }

    unsafe {
        CancelIoEx(send_pipe.0 as HANDLE, std::ptr::null());
    }
    let _ = open_pipe_client_anonymous(Path::new(&pipe_name));

    let raw = reader
        .join()
        .map_err(|_| "Elevated helper pipe reader panicked".to_string())??;
    drop(send_pipe);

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

#[cfg(windows)]
fn invoke_elevated_stream_helper<J, O>(
    subcmd: &str,
    job: J,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<O, String>
where
    J: Serialize,
    O: DeserializeOwned + Send + 'static,
{
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_CANCELLED, ERROR_NO_DATA, ERROR_OPERATION_ABORTED,
        ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::IO::CancelIoEx;
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    const PIPE_BUF_BYTES: u32 = 64 * 1024;
    const MAX_PIPE_AUTH_ATTEMPTS: usize = 8;
    const FLASH_TIMEOUT: Duration = Duration::from_millis(1_800_000); // 30 minutes

    let mut pipe_rand = [0u8; 16];
    let mut tok_rand = [0u8; 16];
    getrandom::fill(&mut pipe_rand).map_err(|e| format!("RNG failure: {e}"))?;
    getrandom::fill(&mut tok_rand).map_err(|e| format!("RNG failure: {e}"))?;
    let pipe_id = hex::encode(pipe_rand);
    let auth_token = hex::encode(tok_rand);
    let pipe_name = format!(r"\\.\pipe\gfl-elev-{pipe_id}");
    let pipe_w = encode_wide_nul(&pipe_name);

    let auth_req = AuthenticatedStreamRequest {
        token: auth_token.clone(),
        job,
    };
    let mut req_bytes =
        serde_json::to_vec(&auth_req).map_err(|e| format!("serialize flash request: {e}"))?;
    req_bytes.push(b'\n');
    if req_bytes.len() as u64 > MAX_FLASH_REQUEST_BYTES {
        return Err("USB flash payload exceeded 8 MiB IPC safety cap.".into());
    }

    let raw_pipe = unsafe {
        CreateNamedPipeW(
            pipe_w.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            PIPE_BUF_BYTES,
            PIPE_BUF_BYTES,
            5_000,
            std::ptr::null(),
        )
    };
    if raw_pipe == INVALID_HANDLE_VALUE || raw_pipe.is_null() {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "Failed to create secure duplex IPC pipe (Win32 error {code})"
        ));
    }
    let raw_pipe_addr = raw_pipe as isize;
    let send_pipe = Arc::new(SendPipeHandle(raw_pipe_addr));
    let send_pipe_worker = Arc::clone(&send_pipe);

    let exe = std::env::current_exe().map_err(|e| format!("cannot locate current exe: {e}"))?;
    let exe_str = exe.to_string_lossy().into_owned();

    let full_args = [
        "--gfl-helper".to_string(),
        subcmd.to_string(),
        "--pipe".to_string(),
        pipe_name.clone(),
        "--token".to_string(),
        auth_token.clone(),
    ];
    let params_joined = full_args
        .iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ");

    let (prog_tx, prog_rx) = mpsc::channel::<WriteProgress>();
    let aborted = Arc::new(AtomicBool::new(false));
    let aborted_thread = Arc::clone(&aborted);
    let auth_token_thread = auth_token.clone();

    let io_worker = std::thread::spawn(move || -> Result<Option<Result<O, String>>, String> {
        let h = send_pipe_worker.0 as HANDLE;
        let mut line_buf = Vec::with_capacity(4096);

        let mut authenticated = false;
        for _ in 0..MAX_PIPE_AUTH_ATTEMPTS {
            if aborted_thread.load(Ordering::SeqCst) {
                return Ok(None);
            }
            let conn_ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
            if conn_ok == 0 {
                let err = unsafe { GetLastError() };
                if err != ERROR_PIPE_CONNECTED && err != ERROR_NO_DATA {
                    if err == ERROR_OPERATION_ABORTED || aborted_thread.load(Ordering::SeqCst) {
                        return Ok(None);
                    }
                    return Err(format!("ConnectNamedPipe failed (Win32 error {err})"));
                }
            }
            if aborted_thread.load(Ordering::SeqCst) {
                return Ok(None);
            }

            let mut hello_buf = Vec::with_capacity(128);
            let mut hello_chunk = [0u8; 256];
            let mut got_newline = false;
            let mut oversized_hello = false;

            while !got_newline {
                if aborted_thread.load(Ordering::SeqCst) {
                    return Ok(None);
                }
                let mut got = 0u32;
                let read_ok = unsafe {
                    ReadFile(
                        h,
                        hello_chunk.as_mut_ptr().cast(),
                        hello_chunk.len() as u32,
                        &raw mut got,
                        std::ptr::null_mut(),
                    )
                };
                if read_ok == 0 {
                    let err = unsafe { GetLastError() };
                    if err == ERROR_OPERATION_ABORTED || aborted_thread.load(Ordering::SeqCst) {
                        return Ok(None);
                    }
                    break;
                }
                if got == 0 {
                    break;
                }
                let slice = &hello_chunk[..got as usize];
                if let Some(nl_pos) = slice.iter().position(|&b| b == b'\n') {
                    if hello_buf.len() + nl_pos > MAX_CLIENT_HELLO_BYTES {
                        oversized_hello = true;
                        break;
                    }
                    hello_buf.extend_from_slice(&slice[..nl_pos]);
                    let after_nl = &slice[nl_pos + 1..];
                    if !after_nl.is_empty() {
                        line_buf.extend_from_slice(after_nl);
                    }
                    got_newline = true;
                } else {
                    if hello_buf.len() + slice.len() > MAX_CLIENT_HELLO_BYTES {
                        oversized_hello = true;
                        break;
                    }
                    hello_buf.extend_from_slice(slice);
                }
            }

            if aborted_thread.load(Ordering::SeqCst) {
                return Ok(None);
            }

            if got_newline
                && !oversized_hello
                && verify_client_hello_line(&hello_buf, &auth_token_thread)
            {
                authenticated = true;
                break;
            }

            line_buf.clear();
            unsafe {
                DisconnectNamedPipe(h);
            }
        }

        if !authenticated {
            if aborted_thread.load(Ordering::SeqCst) {
                return Ok(None);
            }
            return Err(
                "Elevated helper failed client authentication handshake (unauthenticated pipe client rejected)"
                    .into(),
            );
        }

        let mut written_total = 0usize;
        while written_total < req_bytes.len() {
            if aborted_thread.load(Ordering::SeqCst) {
                return Ok(None);
            }
            let rem = &req_bytes[written_total..];
            let to_write = rem.len().min(PIPE_BUF_BYTES as usize) as u32;
            let mut wrote = 0u32;
            let write_ok = unsafe {
                WriteFile(
                    h,
                    rem.as_ptr().cast(),
                    to_write,
                    &raw mut wrote,
                    std::ptr::null_mut(),
                )
            };
            if write_ok == 0 {
                if aborted_thread.load(Ordering::SeqCst) {
                    return Ok(None);
                }
                let err = unsafe { GetLastError() };
                return Err(format!(
                    "WriteFile on helper duplex pipe failed (Win32 error {err})"
                ));
            }
            if wrote == 0 {
                return Err("WriteFile wrote 0 bytes to helper duplex pipe".into());
            }
            written_total += wrote as usize;
        }
        let _ = unsafe { FlushFileBuffers(h) };

        let mut chunk = [0u8; 4096];
        let mut done_outcome: Option<Result<O, String>> = None;

        loop {
            let mut got = 0u32;
            let read_ok = unsafe {
                ReadFile(
                    h,
                    chunk.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &raw mut got,
                    std::ptr::null_mut(),
                )
            };
            if read_ok == 0 {
                let err = unsafe { GetLastError() };
                if err == ERROR_BROKEN_PIPE
                    || err == ERROR_OPERATION_ABORTED
                    || aborted_thread.load(Ordering::SeqCst)
                {
                    break;
                }
                return Err(format!(
                    "ReadFile on helper duplex pipe failed (Win32 error {err})"
                ));
            }
            if got == 0 {
                break;
            }

            let mut slice = &chunk[..got as usize];
            while let Some(nl_pos) = slice.iter().position(|&b| b == b'\n') {
                if line_buf.len() + nl_pos > MAX_STREAM_LINE_BYTES {
                    return Err("Elevated helper stream line exceeded 256 KiB cap".into());
                }
                line_buf.extend_from_slice(&slice[..nl_pos]);
                slice = &slice[nl_pos + 1..];
                if !line_buf.is_empty() {
                    let line_str = std::str::from_utf8(&line_buf)
                        .map_err(|_| "Elevated helper emitted non-UTF-8 stream line".to_string())?;
                    match parse_validated_stream_line::<O>(line_str, &auth_token_thread)? {
                        ValidatedStreamEvent::Progress(wp) => {
                            let _ = prog_tx.send(wp);
                        }
                        ValidatedStreamEvent::Outcome(outcome) => {
                            done_outcome = Some(outcome);
                        }
                    }
                    line_buf.clear();
                }
            }
            if line_buf.len() + slice.len() > MAX_STREAM_LINE_BYTES {
                return Err("Elevated helper stream line exceeded 256 KiB cap".into());
            }
            line_buf.extend_from_slice(slice);
        }

        if done_outcome.is_none() && !line_buf.is_empty() {
            let line_str = std::str::from_utf8(&line_buf)
                .map_err(|_| "Elevated helper emitted non-UTF-8 stream line".to_string())?;
            match parse_validated_stream_line::<O>(line_str, &auth_token_thread)? {
                ValidatedStreamEvent::Progress(wp) => {
                    let _ = prog_tx.send(wp);
                }
                ValidatedStreamEvent::Outcome(outcome) => {
                    done_outcome = Some(outcome);
                }
            }
        }

        Ok(done_outcome)
    });

    let verb_w = encode_wide_nul("runas");
    let file_w = encode_wide_nul(&exe_str);
    let params_w = encode_wide_nul(&params_joined);
    let sys32_dir = trusted_system32_wide();

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.lpVerb = verb_w.as_ptr();
    sei.lpFile = file_w.as_ptr();
    sei.lpParameters = params_w.as_ptr();
    sei.lpDirectory = sys32_dir.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
    sei.nShow = SW_HIDE;

    let ok = unsafe { ShellExecuteExW(&raw mut sei) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        aborted.store(true, Ordering::SeqCst);
        unsafe {
            CancelIoEx(send_pipe.0 as HANDLE, std::ptr::null());
        }
        let _ = open_pipe_client_duplex_anonymous(Path::new(&pipe_name));
        let _ = io_worker.join();
        drop(send_pipe);
        if err == ERROR_CANCELLED {
            return Err("Administrator permission (UAC) was declined.".into());
        }
        return Err(format!(
            "Failed to launch elevated helper (Win32 error {err})"
        ));
    }

    let deadline = Instant::now() + FLASH_TIMEOUT;
    let mut timed_out = false;
    loop {
        let now = Instant::now();
        if now >= deadline {
            timed_out = true;
            break;
        }
        let wait_slice = (deadline - now).min(Duration::from_millis(100));
        match prog_rx.recv_timeout(wait_slice) {
            Ok(wp) => on_progress(wp),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if !sei.hProcess.is_null() {
                    let rc = unsafe { WaitForSingleObject(sei.hProcess, 0) };
                    if rc == WAIT_OBJECT_0 {
                        break;
                    }
                }
            }
        }
    }

    let mut exit_code = 0u32;
    if !sei.hProcess.is_null() {
        if timed_out {
            aborted.store(true, Ordering::SeqCst);
            unsafe {
                TerminateProcess(sei.hProcess, 1);
                CancelIoEx(send_pipe.0 as HANDLE, std::ptr::null());
            }
            let _ = unsafe { WaitForSingleObject(sei.hProcess, 5_000) };
        } else {
            let rem_ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(10_000) as u32;
            let wait_rc = unsafe { WaitForSingleObject(sei.hProcess, rem_ms) };
            if wait_rc != WAIT_OBJECT_0 {
                timed_out = true;
                aborted.store(true, Ordering::SeqCst);
                unsafe {
                    TerminateProcess(sei.hProcess, 1);
                    CancelIoEx(send_pipe.0 as HANDLE, std::ptr::null());
                }
            }
        }
        unsafe {
            GetExitCodeProcess(sei.hProcess, &raw mut exit_code);
            CloseHandle(sei.hProcess);
        }
    }

    while let Ok(wp) = prog_rx.try_recv() {
        on_progress(wp);
    }

    aborted.store(true, Ordering::SeqCst);
    unsafe {
        CancelIoEx(send_pipe.0 as HANDLE, std::ptr::null());
    }
    let _ = open_pipe_client_duplex_anonymous(Path::new(&pipe_name));

    let done_outcome = io_worker
        .join()
        .map_err(|_| "Elevated helper duplex pipe worker panicked".to_string())??;
    drop(send_pipe);

    if timed_out {
        return Err("Elevated USB flash helper timed out after 30 minutes.".into());
    }

    match done_outcome {
        Some(Ok(outcome)) => {
            if exit_code != 0 {
                return Err(format!(
                    "Elevated helper reported non-zero exit code {exit_code}"
                ));
            }
            Ok(outcome)
        }
        Some(Err(message)) => Err(message),
        None => Err(format!(
            "Elevated helper exited without completion response (code {exit_code})"
        )),
    }
}

pub fn quote_posix_shell_arg(arg: &str) -> Result<String, String> {
    if arg.contains('\0') {
        return Err("NUL byte prohibited in POSIX helper argument".into());
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('\'');
    for ch in arg.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    Ok(out)
}

#[cfg(unix)]
fn is_unix_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[cfg(unix)]
struct UnixElevSocketGuard {
    dir_path: PathBuf,
    sock_path: PathBuf,
    tok_path: PathBuf,
    listener: std::os::unix::net::UnixListener,
}

#[cfg(unix)]
impl UnixElevSocketGuard {
    fn create_fresh() -> Result<(Self, String), String> {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

        let mut pipe_rand = [0u8; 16];
        let mut tok_rand = [0u8; 16];
        getrandom::fill(&mut pipe_rand).map_err(|e| format!("CSPRNG failed: {e}"))?;
        getrandom::fill(&mut tok_rand).map_err(|e| format!("CSPRNG failed: {e}"))?;
        let pipe_hex = hex::encode(pipe_rand);
        let token = hex::encode(tok_rand);

        let dir_path = PathBuf::from(format!("/tmp/gfl-elev-{pipe_hex}"));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir_path)
            .map_err(|e| {
                format!(
                    "failed to create 0700 elevation directory `{}`: {e}",
                    dir_path.display()
                )
            })?;

        let tok_path = dir_path.join("auth.tok");
        let write_tok_res = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tok_path)
            .and_then(|mut f| {
                f.write_all(token.as_bytes())?;
                f.flush()
            });
        if let Err(e) = write_tok_res {
            let _ = std::fs::remove_file(&tok_path);
            let _ = std::fs::remove_dir(&dir_path);
            return Err(format!("failed to stage 0600 elevation token file: {e}"));
        }

        let sock_path = dir_path.join("ipc.sock");
        let listener = match std::os::unix::net::UnixListener::bind(&sock_path) {
            Ok(l) => l,
            Err(e) => {
                let _ = std::fs::remove_file(&tok_path);
                let _ = std::fs::remove_dir(&dir_path);
                return Err(format!("failed to bind Unix elevation socket: {e}"));
            }
        };
        let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("failed to configure nonblocking elevation socket: {e}"))?;

        Ok((
            Self {
                dir_path,
                sock_path,
                tok_path,
                listener,
            },
            token,
        ))
    }
}

#[cfg(unix)]
impl Drop for UnixElevSocketGuard {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.tok_path, [0u8; 32]);
        let _ = std::fs::remove_file(&self.tok_path);
        let _ = std::fs::remove_file(&self.sock_path);
        let _ = std::fs::remove_dir(&self.dir_path);
    }
}

#[cfg(unix)]
fn spawn_unix_elevated_child(helper_args: &[String]) -> Result<std::process::Child, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("cannot locate GoForLinux executable for elevation: {e}"))?;
    let exe_str = exe
        .to_str()
        .ok_or_else(|| "executable path is not valid UTF-8".to_string())?;
    let _ = exe_str;

    let mut full_args = Vec::with_capacity(helper_args.len() + 1);
    full_args.push("--gfl-helper".to_string());
    full_args.extend_from_slice(helper_args);

    #[cfg(target_os = "macos")]
    {
        let mut quoted_parts = Vec::with_capacity(full_args.len() + 1);
        quoted_parts.push(quote_posix_shell_arg(exe_str)?);
        for a in &full_args {
            quoted_parts.push(quote_posix_shell_arg(a)?);
        }
        let shell_cmd = quoted_parts.join(" ");
        std::process::Command::new("/usr/bin/osascript")
            .current_dir("/")
            .arg("-e")
            .arg(
                "on run argv
do shell script (item 1 of argv) with administrator privileges
end run",
            )
            .arg("--")
            .arg(&shell_cmd)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("failed to launch macOS administrator dialog (osascript): {e}"))
    }

    #[cfg(not(target_os = "macos"))]
    {
        std::process::Command::new("pkexec")
            .current_dir("/")
            .arg(&exe)
            .args(&full_args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!(
                    "failed to launch Polkit `pkexec` helper ({e}). Install `udisks2` or `polkit`, or run with `sudo`."
                )
            })
    }
}

#[cfg(unix)]
fn invoke_unix_elevated_helper<T: serde::de::DeserializeOwned>(
    base_args: &[String],
) -> Result<T, String> {
    let (guard, token) = UnixElevSocketGuard::create_fresh()?;
    let sock_str = guard
        .sock_path
        .to_str()
        .ok_or_else(|| "invalid socket path".to_string())?
        .to_string();

    let tok_str = guard
        .tok_path
        .to_str()
        .ok_or_else(|| "invalid token file path".to_string())?
        .to_string();

    let mut helper_args = base_args.to_vec();
    helper_args.push("--pipe".into());
    helper_args.push(sock_str);
    helper_args.push("--token-file".into());
    helper_args.push(tok_str);

    let mut child = spawn_unix_elevated_child(&helper_args)?;
    let deadline = Instant::now() + Duration::from_secs(300);

    while Instant::now() < deadline {
        match guard.listener.accept() {
            Ok((mut stream, _)) => {
                if !verify_unix_peer_uid(&stream) {
                    continue;
                }
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                let mut buf = Vec::new();
                if std::io::Read::by_ref(&mut stream)
                    .take(MAX_FLASH_REQUEST_BYTES)
                    .read_to_end(&mut buf)
                    .is_ok()
                    && let Ok(env) = serde_json::from_slice::<HelperEnvelope<T>>(&buf)
                {
                    match env {
                        HelperEnvelope::Ok { token: t, data } if t == token => {
                            let _ = child.wait();
                            return Ok(data);
                        }
                        HelperEnvelope::Err { token: t, message } if t == token => {
                            let _ = child.wait();
                            return Err(message);
                        }
                        _ => {}
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if let Ok(Some(status)) = child.try_wait() {
                    if let Ok((mut stream, _)) = guard.listener.accept()
                        && verify_unix_peer_uid(&stream)
                    {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = Vec::new();
                        let _ = std::io::Read::by_ref(&mut stream)
                            .take(MAX_FLASH_REQUEST_BYTES)
                            .read_to_end(&mut buf);
                        if let Ok(env) = serde_json::from_slice::<HelperEnvelope<T>>(&buf) {
                            match env {
                                HelperEnvelope::Ok { token: t, data } if t == token => {
                                    return Ok(data);
                                }
                                HelperEnvelope::Err { token: t, message } if t == token => {
                                    return Err(message);
                                }
                                _ => {}
                            }
                        }
                    }
                    let mut stderr_txt = String::new();
                    if let Some(mut se) = child.stderr.take() {
                        let _ = se.read_to_string(&mut stderr_txt);
                    }
                    if stderr_txt.contains("User canceled")
                        || stderr_txt.contains("(-128)")
                        || status.code() == Some(126)
                    {
                        return Err("Administrator authorization was cancelled.".into());
                    }
                    return Err(format!(
                        "Elevated helper exited without completing request (status {status}): {}",
                        stderr_txt.trim()
                    ));
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => return Err(format!("Unix elevation socket accept failed: {e}")),
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    Err("Elevated USB helper timed out.".into())
}

#[cfg(unix)]
fn serve_unix_stream_handshake_once<J, O>(
    guard: &UnixElevSocketGuard,
    token: &str,
    req: &J,
    aborted: &std::sync::atomic::AtomicBool,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<Option<Result<O, String>>, String>
where
    J: Serialize + Clone,
    O: DeserializeOwned,
{
    serve_unix_stream_handshake_once_for_uid(guard, token, req, aborted, 0, on_progress)
}

#[cfg(unix)]
fn serve_unix_stream_handshake_once_for_uid<J, O>(
    guard: &UnixElevSocketGuard,
    token: &str,
    req: &J,
    aborted: &std::sync::atomic::AtomicBool,
    expected_peer_uid: libc::uid_t,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<Option<Result<O, String>>, String>
where
    J: Serialize + Clone,
    O: DeserializeOwned,
{
    use std::sync::atomic::Ordering;

    let deadline = Instant::now() + Duration::from_secs(1800);
    while !aborted.load(Ordering::SeqCst) && Instant::now() < deadline {
        match guard.listener.accept() {
            Ok((mut stream, _)) => {
                if !verify_unix_peer_uid_expected(&stream, expected_peer_uid) {
                    continue;
                }
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

                let mut hello_buf = Vec::with_capacity(128);
                let mut reader = BufReader::new(
                    stream
                        .try_clone()
                        .map_err(|e| format!("failed to clone Unix elevation stream: {e}"))?,
                );
                {
                    let mut bounded = (&mut reader).take((MAX_CLIENT_HELLO_BYTES + 1) as u64);
                    if bounded.read_until(b'\n', &mut hello_buf).is_err() {
                        continue;
                    }
                }
                if !verify_client_hello_line(&hello_buf, token) {
                    // Reject unauthenticated squatter without transmitting any job secrets!
                    continue;
                }

                // Authenticated! Stream `AuthenticatedStreamRequest` and read NDJSON progress.
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1800)));
                let mut req_bytes = serde_json::to_vec(&AuthenticatedStreamRequest {
                    token: token.to_string(),
                    job: req.clone(),
                })
                .map_err(|e| e.to_string())?;
                req_bytes.push(b'\n');
                if req_bytes.len() as u64 > MAX_FLASH_REQUEST_BYTES {
                    return Err("USB flash payload exceeded 8 MiB IPC safety cap.".into());
                }
                stream
                    .write_all(&req_bytes)
                    .and_then(|_| stream.flush())
                    .map_err(|e| format!("failed to send flash job to elevated helper: {e}"))?;

                let mut line_buf = Vec::with_capacity(1024);
                loop {
                    line_buf.clear();
                    let n = (&mut reader)
                        .take((MAX_STREAM_LINE_BYTES + 1) as u64)
                        .read_until(b'\n', &mut line_buf)
                        .map_err(|e| format!("lost connection to elevated flash helper: {e}"))?;
                    if n == 0 {
                        return Ok(None);
                    }
                    if line_buf.len() > MAX_STREAM_LINE_BYTES {
                        return Err("Elevated helper stream line exceeded 256 KiB cap".into());
                    }
                    let line = std::str::from_utf8(&line_buf)
                        .map_err(|_| "Elevated helper emitted non-UTF-8 stream line".to_string())?;
                    match parse_validated_stream_line::<O>(line, token)? {
                        ValidatedStreamEvent::Progress(wp) => on_progress(wp),
                        ValidatedStreamEvent::Outcome(res) => return Ok(Some(res)),
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(e) => return Err(format!("Unix elevation socket accept error: {e}")),
        }
    }
    Ok(None)
}

#[cfg(unix)]
fn invoke_unix_elevated_stream_helper<J, O>(
    subcmd: &str,
    req: J,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<O, String>
where
    J: Serialize + Clone + Send + 'static,
    O: DeserializeOwned + Send + 'static,
{
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError};

    let (guard, token) = UnixElevSocketGuard::create_fresh()?;
    let sock_str = guard
        .sock_path
        .to_str()
        .ok_or_else(|| "invalid socket path".to_string())?
        .to_string();

    let tok_str = guard
        .tok_path
        .to_str()
        .ok_or_else(|| "invalid token file path".to_string())?
        .to_string();

    let helper_args = vec![
        subcmd.to_string(),
        "--pipe".to_string(),
        sock_str,
        "--token-file".to_string(),
        tok_str,
    ];

    let mut child = spawn_unix_elevated_child(&helper_args)?;
    let aborted = Arc::new(AtomicBool::new(false));
    let aborted_worker = Arc::clone(&aborted);
    let (prog_tx, prog_rx) = mpsc::channel::<WriteProgress>();

    let worker = std::thread::spawn(move || {
        let res = serve_unix_stream_handshake_once::<J, O>(
            &guard,
            &token,
            &req,
            &aborted_worker,
            &mut |wp| {
                let _ = prog_tx.send(wp);
            },
        );
        drop(guard);
        res
    });

    let deadline = Instant::now() + Duration::from_secs(1800);
    let mut exit_status = None;
    let mut timed_out = false;
    loop {
        if Instant::now() >= deadline {
            timed_out = true;
            break;
        }
        match prog_rx.recv_timeout(Duration::from_millis(80)) {
            Ok(wp) => on_progress(wp),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if let Ok(Some(st)) = child.try_wait() {
                    exit_status = Some(st);
                    std::thread::sleep(Duration::from_millis(80));
                    aborted.store(true, Ordering::SeqCst);
                    break;
                }
            }
        }
    }

    while let Ok(wp) = prog_rx.try_recv() {
        on_progress(wp);
    }

    aborted.store(true, Ordering::SeqCst);
    if timed_out {
        let _ = child.kill();
        let _ = child.wait();
    } else if exit_status.is_none() {
        // Wait up to 10s for clean teardown before killing.
        let wait_end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < wait_end {
            if let Ok(Some(st)) = child.try_wait() {
                exit_status = Some(st);
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        if exit_status.is_none() {
            timed_out = true;
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    let worker_out = worker
        .join()
        .map_err(|_| "Unix elevated flash worker thread panicked".to_string())??;

    if timed_out {
        return Err("Elevated USB flash helper timed out after 30 minutes.".into());
    }

    match worker_out {
        Some(Ok(outcome)) => Ok(outcome),
        Some(Err(msg)) => Err(msg),
        None => {
            let mut stderr_txt = String::new();
            if let Some(mut se) = child.stderr.take() {
                let _ = se.read_to_string(&mut stderr_txt);
            }
            if stderr_txt.contains("User canceled")
                || stderr_txt.contains("(-128)")
                || exit_status.and_then(|s| s.code()) == Some(126)
            {
                return Err("Administrator authorization was cancelled.".into());
            }
            Err(format!(
                "Elevated flash helper exited before completing stream: {}",
                stderr_txt.trim()
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_arg_quoting_handles_spaces_quotes_and_trailing_slashes() {
        assert_eq!(quote_windows_arg("--gfl-helper"), "--gfl-helper");
        assert_eq!(quote_windows_arg(""), "\"\"");
        assert_eq!(
            quote_windows_arg(r"\\.\pipe\gfl-elev-abcdef"),
            r"\\.\pipe\gfl-elev-abcdef"
        );
        assert_eq!(
            quote_windows_arg(r"C:\Users\Alex Morgan\Temp\resp.json"),
            r#""C:\Users\Alex Morgan\Temp\resp.json""#
        );
        assert_eq!(
            quote_windows_arg(r#"C:\path with "quotes"\"#),
            r#""C:\path with \"quotes\"\\""#
        );
    }

    #[test]
    fn validates_pipe_names_and_sequential_helper_flags() {
        assert!(is_valid_elev_pipe_name(
            r"\\.\pipe\gfl-elev-0123456789abcdef0123456789abcdef"
        ));
        assert!(!is_valid_elev_pipe_name(r"C:\Users\Public\hijack.json"));
        assert!(!is_valid_elev_pipe_name(r"\\.\pipe\gfl-elev-short"));

        let args: Vec<String> = [
            "--pipe",
            r"\\.\pipe\gfl-elev-0123456789abcdef0123456789abcdef",
            "--token",
            "fedcba9876543210fedcba9876543210",
            "--disk",
            "PhysicalDrive2",
            "--label",
            "GOFORLINUX",
            "--allow-fixed-usb",
            "--expected-size",
            "32000000000",
            "--expected-serial",
            "--allow-fixed-usb",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let parsed = parse_helper_flags(&args).unwrap();
        assert!(parsed.allow_fixed_usb);
        assert_eq!(parsed.expected_size, Some(32_000_000_000));
        assert_eq!(parsed.expected_serial.as_deref(), Some("--allow-fixed-usb"));
    }

    #[test]
    fn restore_and_benchmark_usb_helper_flags_round_trip() {
        let args: Vec<String> = [
            "--disk",
            "PhysicalDrive4",
            "--label",
            "USB_DRIVE",
            "--allow-fixed-usb",
            "--expected-size",
            "64000000000",
            "--expected-serial",
            "SN-RESTORE-04",
            "--pipe",
            r"\\.\pipe\gfl-elev-0123456789abcdef0123456789abcdef",
            "--token",
            "0123456789abcdef0123456789abcdef",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let parsed = parse_helper_flags(&args).expect("restore-usb flags should parse");
        assert_eq!(parsed.disk.as_deref(), Some("PhysicalDrive4"));
        assert_eq!(parsed.label.as_deref(), Some("USB_DRIVE"));
        assert!(parsed.allow_fixed_usb);
        assert_eq!(parsed.expected_size, Some(64_000_000_000));
        assert_eq!(parsed.expected_serial.as_deref(), Some("SN-RESTORE-04"));
        assert!(parse_helper_flags(&["--unknown".to_string()]).is_err());

        let bench_args = build_disk_helper_args(
            "benchmark-usb",
            "/dev/sdb",
            None,
            true,
            Some(128_000_000_000),
            Some("SSD-SN-99"),
        );
        let parsed_bench = parse_helper_flags(&bench_args[1..]).unwrap();
        assert_eq!(parsed_bench.disk.as_deref(), Some("/dev/sdb"));
        assert!(parsed_bench.label.is_none());
        assert!(parsed_bench.allow_fixed_usb);
        assert_eq!(parsed_bench.expected_size, Some(128_000_000_000));
        assert_eq!(parsed_bench.expected_serial.as_deref(), Some("SSD-SN-99"));
    }

    #[test]
    fn client_hello_verification_enforces_token_and_4k_cap() {
        let tok = "0123456789abcdef0123456789abcdef";
        let valid = serde_json::to_vec(&ClientHello {
            token: tok.to_string(),
        })
        .unwrap();
        assert!(verify_client_hello_line(&valid, tok));
        assert!(!verify_client_hello_line(
            &valid,
            "ffffffffffffffffffffffffffffffff"
        ));
        assert!(!verify_client_hello_line(b"{}", tok));
        assert!(!verify_client_hello_line(b"", tok));
        let oversized = vec![b' '; MAX_CLIENT_HELLO_BYTES + 1];
        assert!(!verify_client_hello_line(&oversized, tok));
    }

    #[test]
    fn execute_raw_flash_and_togo_jobs_preflight_images_before_touching_usb_device() {
        let job = FlashUsbJob {
            disk_id: "PhysicalDrive2".into(),
            iso_path: PathBuf::from("/nonexistent/mapped-smb-drive/ubuntu.iso"),
            payload: GeneratedPayload {
                adapter_id: "ubuntu-autoinstall".into(),
                distro_id: "ubuntu-26.04-lts-desktop".into(),
                volume_label: "GOFORLINUX".into(),
                overlay_files: vec![],
                boot_menu: gfl_schema::BootMenu {
                    grub_cfg_paths: vec!["boot/grub/grub.cfg".into()],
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
                ventoy_json: "{}".into(),
                ventoy_files: vec![],
            },
            allow_fixed_usb: false,
            expected_size: None,
            expected_serial: None,
            max_single_fat32_bytes: None,
            offline_cache_dir: None,
            expected_iso_sha256: None,
            expected_offline_direct_sha256: Default::default(),
        };
        let err = execute_raw_flash_job(&job, &mut |_| {}).unwrap_err();
        assert!(
            err.contains("Cannot open ISO"),
            "expected pre-wipe ISO open failure before open_raw_usb_verified, got: {err}"
        );

        let togo_job = FlashToGoJob {
            disk_id: "PhysicalDrive2".into(),
            image_path: PathBuf::from("/nonexistent/mapped-smb-drive/togo.raw.zst"),
            seed_files: vec![],
            allow_fixed_usb: true,
            expected_size: Some(64_000_000_000),
            expected_serial: None,
            expected_compressed_sha256: None,
            offline_cache_dir: None,
            expected_offline_direct_sha256: Default::default(),
        };
        let togo_err = execute_raw_togo_job(&togo_job, &mut |_| {}).unwrap_err();
        assert!(
            togo_err.contains("Cannot open Linux To Go image"),
            "expected pre-wipe To-Go image open failure, got: {togo_err}"
        );
    }

    #[test]
    fn helper_stream_ndjson_round_trip_and_token_verification() {
        let tok = "0123456789abcdef0123456789abcdef";

        let prog = HelperStreamMsg::<FlashUsbOutcome>::Progress {
            token: tok.to_string(),
            current: "casper/filesystem.squashfs".to_string(),
            bytes_done: 5_000_000_000,
            bytes_total: 6_482_409_472,
        };
        let prog_line = serde_json::to_string(&prog).unwrap();
        assert!(!prog_line.contains('\n'));
        assert_eq!(
            parse_validated_stream_line::<FlashUsbOutcome>(&prog_line, tok).unwrap(),
            ValidatedStreamEvent::Progress(WriteProgress {
                bytes_done: 5_000_000_000,
                bytes_total: 6_482_409_472,
                current: "casper/filesystem.squashfs".to_string(),
            })
        );
        assert!(parse_validated_stream_line::<FlashUsbOutcome>(&prog_line, "wrong_token").is_err());

        let outcome = FlashUsbOutcome {
            disk_id: "PhysicalDrive2".to_string(),
            layout: UsbLayout::DualEspIso9660,
            files_written: 642,
            bytes_written: 6_482_500_000,
            grub_cfgs_written: vec!["boot/grub/grub.cfg".to_string()],
            has_offline_cache: false,
            verified_files_count: 14,
        };
        let done_ok = HelperStreamMsg::Done(HelperEnvelope::Ok {
            token: tok.to_string(),
            data: outcome.clone(),
        });
        let done_ok_line = serde_json::to_string(&done_ok).unwrap();
        assert!(!done_ok_line.contains('\n'));
        assert_eq!(
            parse_validated_stream_line::<FlashUsbOutcome>(&done_ok_line, tok).unwrap(),
            ValidatedStreamEvent::Outcome(Ok(outcome))
        );

        let done_err = HelperStreamMsg::<FlashUsbOutcome>::Done(HelperEnvelope::Err {
            token: tok.to_string(),
            message: "USB write failed".to_string(),
        });
        let done_err_line = serde_json::to_string(&done_err).unwrap();
        assert!(!done_err_line.contains('\n'));
        assert_eq!(
            parse_validated_stream_line::<FlashUsbOutcome>(&done_err_line, tok).unwrap(),
            ValidatedStreamEvent::Outcome(Err("USB write failed".to_string()))
        );
    }

    #[test]
    fn posix_shell_quoting_and_unix_socket_pipe_validation() {
        assert_eq!(
            quote_posix_shell_arg("--gfl-helper").unwrap(),
            "'--gfl-helper'"
        );
        assert_eq!(
            quote_posix_shell_arg("/Applications/GoForLinux.app/Contents/MacOS/GoForLinux")
                .unwrap(),
            "'/Applications/GoForLinux.app/Contents/MacOS/GoForLinux'"
        );
        assert_eq!(
            quote_posix_shell_arg("it's a 'quote'").unwrap(),
            r#"'it'\''s a '\''quote'\'''"#
        );
        assert!(quote_posix_shell_arg("bad\0nul").is_err());

        assert!(is_valid_elev_pipe_name(
            "/tmp/gfl-elev-0123456789abcdef0123456789abcdef/ipc.sock"
        ));
        assert!(!is_valid_elev_pipe_name(
            "/tmp/gfl-elev-0123456789abcdef0123456789abcdef/../ipc.sock"
        ));
        assert!(!is_valid_elev_pipe_name("/tmp/other/ipc.sock"));

        assert!(should_fallback_to_pkexec_on_linux(
            "command `udisks2-dbus` failed: cannot connect to system D-Bus socket `/run/dbus/system_bus_socket`"
        ));
        assert!(!should_fallback_to_pkexec_on_linux(
            "disk `/dev/sda` refused by safety guard: cannot touch the physical disk hosting the operating system"
        ));
        assert!(!should_fallback_to_pkexec_on_linux(
            "command `UDisks2.Block.OpenDevice` failed: org.freedesktop.UDisks2.Error.NotAuthorizedDismissed"
        ));
        assert!(!should_fallback_to_pkexec_on_linux(
            "Cannot open Linux To Go image `/mnt/smb/togo.raw.zst`"
        ));
    }

    #[cfg(unix)]
    #[test]
    fn unix_domain_socket_flash_and_togo_handshake_verifies_peer_uid_and_rejects_squatter() {
        use std::sync::atomic::AtomicBool;

        // 1. Installer USB (`flash-usb-raw`) handshake
        let (guard, token) = UnixElevSocketGuard::create_fresh().unwrap();
        let sock_path = guard.sock_path.clone();
        let dir_path = guard.dir_path.clone();
        assert!(sock_path.to_str().unwrap().len() < 100);

        let dummy_job = FlashUsbJob {
            disk_id: "/dev/sdb".into(),
            iso_path: PathBuf::from("/nonexistent/test-unix-ipc.iso"),
            payload: GeneratedPayload {
                adapter_id: "ubuntu-autoinstall".into(),
                distro_id: "ubuntu-26.04-lts-desktop".into(),
                volume_label: "GOFORLINUX".into(),
                overlay_files: vec![],
                boot_menu: gfl_schema::BootMenu {
                    grub_cfg_paths: vec!["boot/grub/grub.cfg".into()],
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
                ventoy_json: "{}".into(),
                ventoy_files: vec![],
            },
            allow_fixed_usb: false,
            expected_size: None,
            expected_serial: None,
            max_single_fat32_bytes: None,
            offline_cache_dir: None,
            expected_iso_sha256: None,
            expected_offline_direct_sha256: Default::default(),
        };

        let self_uid = unsafe { libc::geteuid() };
        let tok_from_file = read_elev_token_file(guard.tok_path.to_str().unwrap())
            .expect("0600 auth.tok inside 0700 socket dir must parse cleanly");
        assert_eq!(tok_from_file, token);

        let tok_for_client = token.clone();
        let sock_for_client = sock_path.clone();
        let client_thread = std::thread::spawn(move || {
            {
                let mut rogue = std::os::unix::net::UnixStream::connect(&sock_for_client).unwrap();
                if self_uid != 0 {
                    assert!(
                        !verify_unix_peer_uid(&rogue),
                        "production verify_unix_peer_uid MUST reject non-root same-UID peers!"
                    );
                }
                assert!(verify_unix_peer_uid_expected(&rogue, self_uid));
                rogue
                    .write_all(br#"{"token":"00000000000000000000000000000000"}"#)
                    .and_then(|_| rogue.write_all(b"\n"))
                    .unwrap();
                let mut leaked = Vec::new();
                let _ = rogue.read_to_end(&mut leaked);
                assert!(
                    leaked.is_empty(),
                    "server must never transmit secrets to unauthenticated squatter!"
                );
            }

            let code = run_flash_usb_raw_helper(&sock_for_client, &tok_for_client);
            assert_eq!(code, 1);
        });

        let aborted = AtomicBool::new(false);
        let outcome = serve_unix_stream_handshake_once_for_uid::<FlashUsbJob, FlashUsbOutcome>(
            &guard,
            &token,
            &dummy_job,
            &aborted,
            self_uid,
            &mut |_| {},
        )
        .unwrap()
        .expect("expected authenticated helper outcome");
        let err_msg = outcome.unwrap_err();
        assert!(err_msg.contains("Cannot open ISO"), "{err_msg}");

        client_thread.join().unwrap();
        drop(guard);
        assert!(
            !dir_path.exists(),
            "0700 elevation socket directory must be cleaned up on drop"
        );

        // 2. Linux To Go (`flash-togo-raw`) handshake
        let (togo_guard, togo_token) = UnixElevSocketGuard::create_fresh().unwrap();
        let togo_sock = togo_guard.sock_path.clone();
        let togo_job = FlashToGoJob {
            disk_id: "/dev/sdc".into(),
            image_path: PathBuf::from("/nonexistent/test-unix-togo.raw.zst"),
            seed_files: vec![],
            allow_fixed_usb: true,
            expected_size: Some(64_000_000_000),
            expected_serial: None,
            expected_compressed_sha256: None,
            offline_cache_dir: None,
            expected_offline_direct_sha256: Default::default(),
        };
        let tok2 = togo_token.clone();
        let togo_client = std::thread::spawn(move || run_flash_togo_raw_helper(&togo_sock, &tok2));
        let togo_outcome =
            serve_unix_stream_handshake_once_for_uid::<FlashToGoJob, FlashToGoOutcome>(
                &togo_guard,
                &togo_token,
                &togo_job,
                &aborted,
                self_uid,
                &mut |_| {},
            )
            .unwrap()
            .expect("expected authenticated To-Go helper outcome");
        assert!(
            togo_outcome
                .unwrap_err()
                .contains("Cannot open Linux To Go image")
        );
        assert_eq!(togo_client.join().unwrap(), 1);
    }
}
