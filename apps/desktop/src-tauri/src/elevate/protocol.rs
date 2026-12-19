//! Wire protocol, flag parsing, and strict pipe/token validation for `--gfl-helper` elevation IPC.

use std::io::Read;
use std::path::{Path, PathBuf};

use gfl_schema::{GeneratedPayload, OverlayFile};
use gfl_usb::{LinuxToGoWriteReport, UsbLayout, WriteProgress};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Maximum JSON request size (32 MiB) accepted by `--gfl-helper flash-usb-raw` / `flash-togo-raw`.
///
/// With base64-encoded `OverlayFile.contents` and slim `GeneratedPayload::for_usb_flash()`, real
/// distro payloads sit around 3.2–4.2 MiB, leaving ~8x headroom while keeping a strict anti-DoS cap.
pub const MAX_FLASH_REQUEST_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum byte length of the initial `ClientHello` authentication line (`<= 4096` bytes).
pub const MAX_CLIENT_HELLO_BYTES: usize = 4096;
/// Maximum byte length of a single NDJSON progress/outcome line (`256 KiB`) from `--gfl-helper`.
pub const MAX_STREAM_LINE_BYTES: usize = 256 * 1024;

pub fn format_flash_cap_error(actual_bytes: usize) -> String {
    format!(
        "USB flash payload ({:.1} MiB) exceeded {} MiB IPC safety cap.",
        actual_bytes as f64 / (1024.0 * 1024.0),
        MAX_FLASH_REQUEST_BYTES / (1024 * 1024),
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HelperEnvelope<T> {
    Ok { token: String, data: T },
    Err { token: String, message: String },
}

/// Client-first proof-of-token frame sent by `--gfl-helper flash-usb-raw` / `flash-togo-raw`
/// immediately upon connecting, before the parent transmits any job secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientHello {
    pub token: String,
}

/// Parent-to-helper out-of-band control frame sent over the duplex IPC channel so cancellation
/// works deterministically across privilege boundaries (Windows UAC UIPI, Linux pkexec, macOS osascript).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum HelperControlCmd {
    Cancel { token: String },
}

pub fn verify_cancel_control_line(line: &str, expected_token: &str) -> bool {
    match serde_json::from_str::<HelperControlCmd>(line.trim_end_matches(['\r', '\n'])) {
        Ok(HelperControlCmd::Cancel { token }) => token == expected_token,
        Err(_) => false,
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashToGoOutcome {
    pub disk_id: String,
    pub report: LinuxToGoWriteReport,
    pub seed_files_written: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AuthenticatedStreamRequest<J> {
    pub token: String,
    pub job: J,
}

/// Structured progress event emitted by the elevated helper, explicitly distinguishing
/// pre-write SHA-256 verification (`is_verify == true`) from actual disk writing (`false`)
/// so the UI progress bar never gets locked at 99% before writing begins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperProgress {
    pub progress: WriteProgress,
    pub is_verify: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HelperStreamMsg<O> {
    Progress {
        token: String,
        current: String,
        bytes_done: u64,
        bytes_total: u64,
        #[serde(default)]
        is_verify: bool,
    },
    Done(HelperEnvelope<O>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ValidatedStreamEvent<O> {
    Progress(HelperProgress),
    Outcome(Result<O, String>),
}

pub fn verify_client_hello_line(line_bytes: &[u8], expected_token: &str) -> bool {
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

pub fn parse_validated_stream_line<O: DeserializeOwned>(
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
            is_verify,
        } => {
            if token != expected_token {
                return Err("Elevated helper authentication token mismatch".into());
            }
            Ok(ValidatedStreamEvent::Progress(HelperProgress {
                progress: WriteProgress {
                    bytes_done,
                    bytes_total,
                    current,
                },
                is_verify,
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
pub struct ParsedHelperFlags {
    pub pipe: Option<String>,
    pub token_file: Option<String>,
    pub disk: Option<String>,
    pub label: Option<String>,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<String>,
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

/// Validates a private elevation token file path on either Unix (`/tmp/gfl-elev-<hex>/auth.tok`)
/// or local Windows drive paths (`<drive>:\...\gfl-elev-<hex>\auth.tok`, rejecting UNC & traversal).
pub fn is_valid_elev_token_file_path(s: &str) -> bool {
    if s.contains("..") || s.chars().any(char::is_control) {
        return false;
    }
    if s.strip_prefix("/tmp/gfl-elev-")
        .and_then(|rest| rest.strip_suffix("/auth.tok"))
        .is_some_and(is_valid_hex_128)
    {
        return true;
    }
    // Local Windows drive path (`C:\...\gfl-elev-<32-hex>\auth.tok`); reject UNC (`\\server\...`).
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
        && !s.starts_with(r"\\")
        && let Some(prefix) = s.strip_suffix(r"\auth.tok")
        && let Some((_, tail)) = prefix.rsplit_once('\\')
        && let Some(hex_id) = tail.strip_prefix("gfl-elev-")
    {
        return is_valid_hex_128(hex_id);
    }
    false
}

pub fn read_elev_token_file(path_str: &str) -> Result<String, &'static str> {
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
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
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

pub fn parse_helper_flags(args: &[String]) -> Result<ParsedHelperFlags, &'static str> {
    let mut out = ParsedHelperFlags::default();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--pipe" => out.pipe = Some(it.next().ok_or("missing --pipe value")?.clone()),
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

pub fn build_disk_helper_args(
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
