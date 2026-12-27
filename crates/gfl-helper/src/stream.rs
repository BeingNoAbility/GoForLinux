//! Duplex NDJSON streaming worker for standalone `gfl-helper serve-stream`
//! (`flash-usb-raw` & `flash-raw-iso`) with TOCTOU-hardened ISO locking, offline vault manifest
//! verification, live progress throttling, and out-of-band cancel/EOF self-termination.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gfl_platform::native_disk_service;
use gfl_schema::GeneratedPayload;
use gfl_usb::{EfiBootBinaries, UsbLayout, WriteProgress};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const MAX_FLASH_REQUEST_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HelperEnvelope<T> {
    Ok { token: String, data: T },
    Err { token: String, message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ClientHello {
    token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum HelperControlCmd {
    Cancel { token: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AuthenticatedStreamRequest<J> {
    token: String,
    job: J,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum HelperStreamMsg<O> {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashUsbJob {
    pub disk_id: String,
    pub iso_path: PathBuf,
    pub payload: GeneratedPayload,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<String>,
    #[serde(default)]
    pub efi_binaries: Option<EfiBootBinaries>,
    #[serde(default)]
    pub offline_cache_dir: Option<PathBuf>,
    #[serde(default)]
    pub expected_iso_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashUsbOutcome {
    pub disk_id: String,
    pub layout: UsbLayout,
    pub iso_sha256: String,
    pub files_written: usize,
    pub bytes_written: u64,
    pub grub_cfgs_written: Vec<String>,
    #[serde(default)]
    pub has_offline_cache: bool,
    #[serde(default)]
    pub verified_files_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashRawIsoJob {
    pub disk_id: String,
    pub iso_path: PathBuf,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<String>,
    #[serde(default)]
    pub expected_iso_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashRawIsoOutcome {
    pub disk_id: String,
    pub bytes_written: u64,
    pub iso_sha256: String,
}

#[derive(Debug, Clone)]
pub struct HelperProgress {
    pub progress: WriteProgress,
    pub is_verify: bool,
}

pub fn verify_cancel_control_line(line: &str, expected_token: &str) -> bool {
    match serde_json::from_str::<HelperControlCmd>(line.trim_end_matches(['\r', '\n'])) {
        Ok(HelperControlCmd::Cancel { token }) => token == expected_token,
        Err(_) => false,
    }
}

fn open_locked_source_file(path: &Path, label: &str) -> Result<std::fs::File, String> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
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

fn verified_read_path(original: &Path, locked_file: &std::fs::File) -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let fd_path = PathBuf::from(format!("/proc/self/fd/{}", locked_file.as_raw_fd()));
        if fd_path.exists() {
            return fd_path;
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        let fd_path = PathBuf::from(format!("/dev/fd/{}", locked_file.as_raw_fd()));
        if fd_path.exists() {
            return fd_path;
        }
    }
    let _ = locked_file;
    original.to_path_buf()
}

fn verify_stream_sha256(
    file: &mut std::fs::File,
    expected_sha256: &str,
    label: &str,
    cancel: Option<&AtomicBool>,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<(), String> {
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let progress_label = format!("Verifying {label} SHA-256");
    let actual = gfl_usb::sha256_reader_with_progress_cancellable(
        file,
        total,
        &progress_label,
        cancel,
        on_progress,
    )
    .map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "{label} SHA-256 mismatch in elevated helper (expected {}) — refusing to flash modified file",
            expected_sha256.to_ascii_lowercase()
        ));
    }
    Ok(())
}

fn execute_flash_usb(
    req: &FlashUsbJob,
    cancel: Arc<AtomicBool>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashUsbOutcome, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(gfl_usb::UsbError::Cancelled.to_string());
    }
    let mut locked_iso = open_locked_source_file(&req.iso_path, "ISO")?;
    if let Some(ref exp_sha) = req.expected_iso_sha256 {
        verify_stream_sha256(
            &mut locked_iso,
            exp_sha,
            "ISO",
            Some(cancel.as_ref()),
            &mut |wp| {
                on_progress(HelperProgress {
                    progress: wp,
                    is_verify: true,
                })
            },
        )?;
    }
    if let Some(ref dir) = req.offline_cache_dir {
        gfl_engine::offline::verify_offline_cache_against_payload(dir, &req.payload)
            .map(|_| ())
            .map_err(|e| e.to_string())?;
    }
    let iso_read_path = verified_read_path(&req.iso_path, &locked_iso);
    let write_opts = gfl_usb::UsbWriteOptions {
        efi_binaries: req.efi_binaries.clone(),
        offline_cache_dir: req.offline_cache_dir.clone(),
        cancel: Some(Arc::clone(&cancel)),
        ..Default::default()
    };
    gfl_usb::preflight_usb_iso(&iso_read_path, &req.payload, req.expected_size, &write_opts)
        .map_err(|e| e.to_string())?;

    let svc = native_disk_service();
    let res = gfl_engine::usb::flash_usb_direct_cancellable(
        svc.as_ref(),
        gfl_engine::usb::UsbFlashSpec {
            disk_id: &req.disk_id,
            iso: &iso_read_path,
            payload: &req.payload,
            allow_fixed_usb: req.allow_fixed_usb,
            expected_size: req.expected_size,
            expected_serial: req.expected_serial.as_deref(),
            efi_binaries: req.efi_binaries.clone(),
            offline_cache_dir: req.offline_cache_dir.clone(),
            cancel: Some(cancel),
        },
        &mut |wp| {
            let is_verify = wp.current.starts_with("Verifying ");
            on_progress(HelperProgress {
                progress: wp,
                is_verify,
            });
        },
    )
    .map_err(|e| e.to_string())?;
    drop(locked_iso);

    Ok(FlashUsbOutcome {
        disk_id: res.disk_id,
        layout: res.write.layout,
        iso_sha256: res.write.iso_sha256,
        files_written: res.write.files_written,
        bytes_written: res.write.bytes_written,
        grub_cfgs_written: res.write.grub_cfgs_written,
        has_offline_cache: res.verified.has_offline_cache,
        verified_files_count: res.verified.verified_files_count,
    })
}

fn execute_flash_raw_iso(
    req: &FlashRawIsoJob,
    cancel: Arc<AtomicBool>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashRawIsoOutcome, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(gfl_usb::UsbError::Cancelled.to_string());
    }
    let mut locked_iso = open_locked_source_file(&req.iso_path, "ISO")?;
    if let Some(ref exp_sha) = req.expected_iso_sha256 {
        verify_stream_sha256(
            &mut locked_iso,
            exp_sha,
            "ISO",
            Some(cancel.as_ref()),
            &mut |wp| {
                on_progress(HelperProgress {
                    progress: wp,
                    is_verify: true,
                })
            },
        )?;
    }
    let iso_read_path = verified_read_path(&req.iso_path, &locked_iso);
    let svc = native_disk_service();
    let (disk_id, report) = gfl_engine::usb::flash_raw_iso_passthrough(
        svc.as_ref(),
        gfl_engine::usb::RawIsoFlashSpec {
            disk_id: &req.disk_id,
            iso: &iso_read_path,
            allow_fixed_usb: req.allow_fixed_usb,
            expected_size: req.expected_size,
            expected_serial: req.expected_serial.as_deref(),
            cancel: Some(cancel),
        },
        &mut |wp| {
            let is_verify = wp.current.starts_with("Verifying ");
            on_progress(HelperProgress {
                progress: wp,
                is_verify,
            });
        },
    )
    .map_err(|e| e.to_string())?;
    drop(locked_iso);

    Ok(FlashRawIsoOutcome {
        disk_id,
        bytes_written: report.iso_size_bytes,
        iso_sha256: report.iso_sha256,
    })
}

fn send_stream_done<W: Write, O: Serialize>(w: &mut W, token: &str, res: Result<O, String>) -> i32 {
    let (code, env) = match res {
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
    let Ok(mut bytes) = serde_json::to_vec(&HelperStreamMsg::Done(env)) else {
        return 2;
    };
    bytes.push(b'\n');
    if w.write_all(&bytes).is_ok() && w.flush().is_ok() {
        code
    } else {
        2
    }
}

fn read_job<R: Read, W: Write, J: DeserializeOwned, O: Serialize>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    token: &str,
    label: &str,
) -> Result<J, i32> {
    let Ok(mut hello) = serde_json::to_vec(&ClientHello {
        token: token.to_string(),
    }) else {
        return Err(2);
    };
    hello.push(b'\n');
    if writer.write_all(&hello).is_err() || writer.flush().is_err() {
        return Err(2);
    }
    let mut line = String::new();
    if reader
        .take(MAX_FLASH_REQUEST_BYTES + 1)
        .read_line(&mut line)
        .is_err()
    {
        return Err(2);
    }
    if line.len() as u64 > MAX_FLASH_REQUEST_BYTES || !line.ends_with('\n') {
        return Err(send_stream_done::<W, O>(
            writer,
            token,
            Err(format!(
                "{label} request exceeded 32 MiB cap or was truncated"
            )),
        ));
    }
    let req: AuthenticatedStreamRequest<J> =
        match serde_json::from_str(line.trim_end_matches(['\r', '\n'])) {
            Ok(r) => r,
            Err(e) => {
                return Err(send_stream_done::<W, O>(
                    writer,
                    token,
                    Err(format!("invalid {label} request JSON: {e}")),
                ));
            }
        };
    if req.token != token {
        return Err(2);
    }
    Ok(req.job)
}

fn emit_progress<W: Write, O: Serialize>(
    writer: &mut W,
    token: &str,
    hp: HelperProgress,
    last_emit: &mut Instant,
    cancel: &AtomicBool,
) {
    let wp = hp.progress;
    let is_complete = wp.bytes_total > 0 && wp.bytes_done >= wp.bytes_total;
    if is_complete || last_emit.elapsed() >= Duration::from_millis(120) {
        let msg = HelperStreamMsg::<O>::Progress {
            token: token.to_string(),
            current: wp.current,
            bytes_done: wp.bytes_done,
            bytes_total: wp.bytes_total,
            is_verify: hp.is_verify,
        };
        if let Ok(mut bytes) = serde_json::to_vec(&msg) {
            bytes.push(b'\n');
            if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                cancel.store(true, Ordering::SeqCst);
            }
        }
        *last_emit = Instant::now();
    }
}

#[cfg(windows)]
struct SharedPipeFile(Arc<std::fs::File>);

#[cfg(windows)]
impl Read for SharedPipeFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        (&*self.0).read(buf)
    }
}

#[cfg(windows)]
impl Write for SharedPipeFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        (&*self.0).write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        (&*self.0).flush()
    }
}

#[cfg(windows)]
fn run_stream_win<J, O, F>(pipe: std::fs::File, token: &str, label: &str, runner: F) -> i32
where
    J: DeserializeOwned,
    O: Serialize,
    F: FnOnce(&J, Arc<AtomicBool>, &mut dyn FnMut(HelperProgress)) -> Result<O, String>,
{
    let pipe_arc = Arc::new(pipe);
    let mut writer = SharedPipeFile(Arc::clone(&pipe_arc));
    let job = {
        let mut reader = BufReader::new(SharedPipeFile(Arc::clone(&pipe_arc)));
        match read_job::<_, _, J, O>(&mut reader, &mut writer, token, label) {
            Ok(j) => j,
            Err(c) => return c,
        }
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let pipe_watch = Arc::clone(&pipe_arc);
    let cancel_watch = Arc::clone(&cancel);
    let done_watch = Arc::clone(&done);
    let tok_watch = token.to_string();
    let ctrl_thread = std::thread::spawn(move || {
        while !done_watch.load(Ordering::SeqCst) && !cancel_watch.load(Ordering::SeqCst) {
            if crate::win_ipc::poll_pipe_cancelled_or_broken(&pipe_watch, &tok_watch) {
                cancel_watch.store(true, Ordering::SeqCst);
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    });
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let cancel_for_prog = Arc::clone(&cancel);
    let res = runner(&job, Arc::clone(&cancel), &mut |hp| {
        if !cancel_for_prog.load(Ordering::SeqCst) {
            emit_progress::<_, O>(&mut writer, token, hp, &mut last_emit, &cancel_for_prog);
        }
    });
    done.store(true, Ordering::SeqCst);
    let _ = ctrl_thread.join();
    send_stream_done(&mut writer, token, res)
}

#[cfg(unix)]
fn run_stream_unix<J, O, F>(
    stream: std::os::unix::net::UnixStream,
    token: &str,
    label: &str,
    runner: F,
) -> i32
where
    J: DeserializeOwned,
    O: Serialize,
    F: FnOnce(&J, Arc<AtomicBool>, &mut dyn FnMut(HelperProgress)) -> Result<O, String>,
{
    let Ok(mut writer) = stream.try_clone() else {
        return 2;
    };
    let mut reader = BufReader::new(stream);
    let job = match read_job::<_, _, J, O>(&mut reader, &mut writer, token, label) {
        Ok(j) => j,
        Err(c) => return c,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let _ = reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(80)));
    let cancel_watch = Arc::clone(&cancel);
    let done_watch = Arc::clone(&done);
    let tok_watch = token.to_string();
    let ctrl_thread = std::thread::spawn(move || {
        let mut line_buf = Vec::with_capacity(256);
        while !done_watch.load(Ordering::SeqCst) {
            line_buf.clear();
            match (&mut reader).take(4096).read_until(b'\n', &mut line_buf) {
                Ok(0) => {
                    if !done_watch.load(Ordering::SeqCst) {
                        cancel_watch.store(true, Ordering::SeqCst);
                    }
                    break;
                }
                Ok(_) => {
                    if let Ok(line) = std::str::from_utf8(&line_buf)
                        && verify_cancel_control_line(line, &tok_watch)
                    {
                        cancel_watch.store(true, Ordering::SeqCst);
                        break;
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                Err(_) => {
                    if !done_watch.load(Ordering::SeqCst) {
                        cancel_watch.store(true, Ordering::SeqCst);
                    }
                    break;
                }
            }
        }
    });
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let cancel_for_prog = Arc::clone(&cancel);
    let res = runner(&job, Arc::clone(&cancel), &mut |hp| {
        if !cancel_for_prog.load(Ordering::SeqCst) {
            emit_progress::<_, O>(&mut writer, token, hp, &mut last_emit, &cancel_for_prog);
        }
    });
    done.store(true, Ordering::SeqCst);
    let code = send_stream_done(&mut writer, token, res);
    let _ = ctrl_thread.join();
    code
}

pub fn run_serve_stream(
    channel: crate::IpcChannel,
    kind: crate::StreamKind,
    token: &str,
) -> ExitCode {
    let code = match channel {
        #[cfg(windows)]
        crate::IpcChannel::WinPipe(file) => match kind {
            crate::StreamKind::FlashUsbRaw => {
                run_stream_win(file, token, "flash-usb-raw", execute_flash_usb)
            }
            crate::StreamKind::FlashRawIso => {
                run_stream_win(file, token, "flash-raw-iso", execute_flash_raw_iso)
            }
        },
        #[cfg(unix)]
        crate::IpcChannel::UnixSock(stream) => match kind {
            crate::StreamKind::FlashUsbRaw => {
                run_stream_unix(stream, token, "flash-usb-raw", execute_flash_usb)
            }
            crate::StreamKind::FlashRawIso => {
                run_stream_unix(stream, token, "flash-raw-iso", execute_flash_raw_iso)
            }
        },
        crate::IpcChannel::Stdout => {
            eprintln!("serve-stream requires --pipe");
            2
        }
    };
    ExitCode::from(code as u8)
}
