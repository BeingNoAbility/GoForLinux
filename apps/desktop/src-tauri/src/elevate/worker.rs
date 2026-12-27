//! Privileged `--gfl-helper` worker execution with TOCTOU-hardened file descriptor verification,
//! offline cache manifest validation, and shared `gfl-engine` pure-Rust restore.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gfl_platform::{RestoredUsb, native_disk_service, native_host_service};
use gfl_usb::WriteProgress;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::elevate::protocol::{
    AuthenticatedStreamRequest, ClientHello, FlashRawIsoJob, FlashRawIsoOutcome, FlashUsbJob,
    FlashUsbOutcome, HelperEnvelope, HelperProgress, HelperStreamMsg, MAX_FLASH_REQUEST_BYTES,
    is_valid_elev_pipe_name, is_valid_hex_128, parse_helper_flags, read_elev_token_file,
};

pub fn restore_usb_checked(
    disk_id: &str,
    label: &str,
    allow_fixed: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<RestoredUsb, String> {
    let svc = native_disk_service();
    gfl_engine::usb::restore_usb_full_capacity(
        svc.as_ref(),
        disk_id,
        label,
        allow_fixed,
        expected_size,
        expected_serial,
    )
    .map_err(|e| e.to_string())
}

pub fn verify_usb_checked(
    disk_id: &str,
    allow_fixed: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<gfl_usb::UsbVerifyReport, String> {
    let svc = native_disk_service();
    gfl_engine::usb::verify_usb_device_checked(
        svc.as_ref(),
        disk_id,
        allow_fixed,
        expected_size,
        expected_serial,
    )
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

/// On Linux and macOS, resolve an already-opened, already-hashed `File` via `/proc/self/fd/<fd>`
/// or `/dev/fd/<fd>` so downstream `gfl_usb` calls open the EXACT verified inode without
/// re-traversing any untrusted parent path (eliminating Unix path-swap TOCTOU completely).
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
    use std::io::{Seek, SeekFrom};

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
            "{label} SHA-256 mismatch in elevated helper (expected {}) — refusing to flash modified cache file",
            expected_sha256.to_ascii_lowercase()
        ));
    }
    Ok(())
}

fn verify_offline_cache_directory(
    cache_dir: Option<&Path>,
    payload: &gfl_schema::GeneratedPayload,
) -> Result<(), String> {
    let Some(dir) = cache_dir else {
        return Ok(());
    };
    gfl_engine::offline::verify_offline_cache_against_payload(dir, payload)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn execute_raw_flash_job(
    req: &FlashUsbJob,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashUsbOutcome, String> {
    execute_raw_flash_job_inner(req, cancel, false, on_progress)
}

/// Same-process fast path when no elevation IPC boundary was crossed (the caller already verified
/// the ISO & offline cache hashes milliseconds ago in this same process).
pub fn execute_raw_flash_job_in_process(
    req: &FlashUsbJob,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashUsbOutcome, String> {
    execute_raw_flash_job_inner(req, cancel, true, on_progress)
}

fn execute_raw_flash_job_inner(
    req: &FlashUsbJob,
    cancel: Option<Arc<AtomicBool>>,
    same_process_already_verified: bool,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashUsbOutcome, String> {
    if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(gfl_usb::UsbError::Cancelled.to_string());
    }
    let mut locked_iso = open_locked_source_file(&req.iso_path, "ISO")?;
    if !same_process_already_verified && let Some(ref exp_sha) = req.expected_iso_sha256 {
        verify_stream_sha256(
            &mut locked_iso,
            exp_sha,
            "ISO",
            cancel.as_deref(),
            &mut |wp| {
                on_progress(HelperProgress {
                    progress: wp,
                    is_verify: true,
                })
            },
        )?;
    }
    if !same_process_already_verified {
        verify_offline_cache_directory(req.offline_cache_dir.as_deref(), &req.payload)?;
    }
    if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(gfl_usb::UsbError::Cancelled.to_string());
    }

    let iso_read_path = verified_read_path(&req.iso_path, &locked_iso);
    let write_opts = gfl_usb::UsbWriteOptions {
        efi_binaries: req.efi_binaries.clone(),
        offline_cache_dir: req.offline_cache_dir.clone(),
        cancel: cancel.clone(),
        ..Default::default()
    };
    gfl_usb::preflight_usb_iso(&iso_read_path, &req.payload, req.expected_size, &write_opts)
        .map_err(|e| e.to_string())?;

    if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(gfl_usb::UsbError::Cancelled.to_string());
    }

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
            cancel,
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

pub fn execute_raw_iso_job(
    req: &FlashRawIsoJob,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashRawIsoOutcome, String> {
    execute_raw_iso_job_inner(req, cancel, false, on_progress)
}

pub fn execute_raw_iso_job_in_process(
    req: &FlashRawIsoJob,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashRawIsoOutcome, String> {
    execute_raw_iso_job_inner(req, cancel, true, on_progress)
}

fn execute_raw_iso_job_inner(
    req: &FlashRawIsoJob,
    cancel: Option<Arc<AtomicBool>>,
    _same_process_already_verified: bool,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashRawIsoOutcome, String> {
    if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(gfl_usb::UsbError::Cancelled.to_string());
    }
    let mut locked_iso = open_locked_source_file(&req.iso_path, "ISO")?;
    // Raw ISO Pass-Through does not pre-verify in `commands/build.rs`, so always enforce
    // caller-supplied `expected_iso_sha256` in both in-process and elevated helper paths.
    if let Some(ref exp_sha) = req.expected_iso_sha256 {
        verify_stream_sha256(
            &mut locked_iso,
            exp_sha,
            "ISO",
            cancel.as_deref(),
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
            cancel,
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
}

fn read_authenticated_stream_job<R: Read, W: Write, J: DeserializeOwned, O: Serialize>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    token: &str,
    job_label: &str,
) -> Result<J, i32> {
    let Ok(mut hello_bytes) = serde_json::to_vec(&ClientHello {
        token: token.to_string(),
    }) else {
        return Err(2);
    };
    hello_bytes.push(b'\n');
    if writer.write_all(&hello_bytes).is_err() || writer.flush().is_err() {
        return Err(2);
    }

    let mut req_line = String::new();
    if reader
        .take(MAX_FLASH_REQUEST_BYTES + 1)
        .read_line(&mut req_line)
        .is_err()
    {
        return Err(2);
    }

    if req_line.len() as u64 > MAX_FLASH_REQUEST_BYTES || !req_line.ends_with('\n') {
        return Err(send_stream_done::<W, O>(
            writer,
            token,
            Err(format!(
                "{job_label} request exceeded {} MiB safety cap or was truncated",
                MAX_FLASH_REQUEST_BYTES / (1024 * 1024),
            )),
        ));
    }

    let auth_req: AuthenticatedStreamRequest<J> =
        match serde_json::from_str(req_line.trim_end_matches(['\r', '\n'])) {
            Ok(req) => req,
            Err(e) => {
                return Err(send_stream_done::<W, O>(
                    writer,
                    token,
                    Err(format!("invalid {job_label} request JSON: {e}")),
                ));
            }
        };
    if auth_req.token != token {
        return Err(2);
    }
    Ok(auth_req.job)
}

fn emit_throttled_progress<W: Write, O: Serialize>(
    writer: &mut W,
    token: &str,
    hp: HelperProgress,
    last_emit: &mut Instant,
    cancel: &AtomicBool,
) {
    let wp = hp.progress;
    let is_complete = wp.bytes_total > 0 && wp.bytes_done >= wp.bytes_total;
    if is_complete || last_emit.elapsed() >= Duration::from_millis(120) {
        let pmsg = HelperStreamMsg::<O>::Progress {
            token: token.to_string(),
            current: wp.current,
            bytes_done: wp.bytes_done,
            bytes_total: wp.bytes_total,
            is_verify: hp.is_verify,
        };
        if let Ok(mut bytes) = serde_json::to_vec(&pmsg) {
            bytes.push(b'\n');
            if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                // Broken pipe/socket while emitting progress -> parent disappeared; stop immediately.
                cancel.store(true, Ordering::SeqCst);
            }
        }
        *last_emit = Instant::now();
    }
}

#[cfg(unix)]
pub fn run_authenticated_helper_stream_unix<J, O, F>(
    stream: std::os::unix::net::UnixStream,
    token: &str,
    job_label: &str,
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
    let job = match read_authenticated_stream_job::<_, _, J, O>(
        &mut reader,
        &mut writer,
        token,
        job_label,
    ) {
        Ok(job) => job,
        Err(code) => return code,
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
                    // Parent closed write-half or exited (EOF) -> self-terminate immediately.
                    if !done_watch.load(Ordering::SeqCst) {
                        cancel_watch.store(true, Ordering::SeqCst);
                    }
                    break;
                }
                Ok(_) => {
                    if let Ok(line) = std::str::from_utf8(&line_buf)
                        && crate::elevate::protocol::verify_cancel_control_line(line, &tok_watch)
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
        if cancel_for_prog.load(Ordering::SeqCst) {
            return;
        }
        emit_throttled_progress::<_, O>(&mut writer, token, hp, &mut last_emit, &cancel_for_prog);
    });

    done.store(true, Ordering::SeqCst);
    let exit_code = send_stream_done(&mut writer, token, res);
    let _ = ctrl_thread.join();
    exit_code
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
pub fn run_authenticated_helper_stream_win<J, O, F>(
    pipe_file: std::fs::File,
    token: &str,
    job_label: &str,
    runner: F,
) -> i32
where
    J: DeserializeOwned,
    O: Serialize,
    F: FnOnce(&J, Arc<AtomicBool>, &mut dyn FnMut(HelperProgress)) -> Result<O, String>,
{
    let pipe_arc = Arc::new(pipe_file);
    let mut writer = SharedPipeFile(Arc::clone(&pipe_arc));
    let job = {
        let mut reader = BufReader::new(SharedPipeFile(Arc::clone(&pipe_arc)));
        match read_authenticated_stream_job::<_, _, J, O>(
            &mut reader,
            &mut writer,
            token,
            job_label,
        ) {
            Ok(job) => job,
            Err(code) => return code,
        }
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));

    // Use non-blocking `PeekNamedPipe` in a lightweight poller thread so we never deadlock
    // synchronous `WriteFile` calls while still detecting parent cancel/disconnect in <100ms.
    let pipe_watch = Arc::clone(&pipe_arc);
    let cancel_watch = Arc::clone(&cancel);
    let done_watch = Arc::clone(&done);
    let tok_watch = token.to_string();
    let ctrl_thread = std::thread::spawn(move || {
        while !done_watch.load(Ordering::SeqCst) && !cancel_watch.load(Ordering::SeqCst) {
            if crate::elevate::win_pipe::poll_pipe_cancelled_or_broken(&pipe_watch, &tok_watch) {
                cancel_watch.store(true, Ordering::SeqCst);
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    });

    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let cancel_for_prog = Arc::clone(&cancel);
    let res = runner(&job, Arc::clone(&cancel), &mut |hp| {
        // Only `ctrl_thread` reads from the synchronous Named Pipe handle; polling from both
        // threads can race `PeekNamedPipe` + `ReadFile` and deadlock `FO_SYNCHRONOUS_IO`.
        if cancel_for_prog.load(Ordering::SeqCst) {
            return;
        }
        emit_throttled_progress::<_, O>(&mut writer, token, hp, &mut last_emit, &cancel_for_prog);
    });

    done.store(true, Ordering::SeqCst);
    let _ = ctrl_thread.join();
    send_stream_done(&mut writer, token, res)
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
        let Ok(mut f) = crate::elevate::win_pipe::open_pipe_client_anonymous(pipe_path) else {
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
        let Ok(mut s) = crate::elevate::unix_sock::connect_unix_helper_socket(pipe_path) else {
            return 2;
        };
        if s.write_all(&bytes).is_ok() && s.flush().is_ok() {
            exit_code
        } else {
            2
        }
    }
}

pub fn run_flash_usb_raw_helper(pipe_path: &Path, token: &str) -> i32 {
    #[cfg(windows)]
    {
        let Ok(pipe_file) = crate::elevate::win_pipe::open_pipe_client_duplex_anonymous(pipe_path)
        else {
            return 2;
        };
        run_authenticated_helper_stream_win(
            pipe_file,
            token,
            "flash-usb-raw",
            |job, cancel, on_prog| execute_raw_flash_job(job, Some(cancel), on_prog),
        )
    }
    #[cfg(unix)]
    {
        let Ok(stream) = crate::elevate::unix_sock::connect_unix_helper_socket(pipe_path) else {
            return 2;
        };
        run_authenticated_helper_stream_unix(
            stream,
            token,
            "flash-usb-raw",
            |job, cancel, on_prog| execute_raw_flash_job(job, Some(cancel), on_prog),
        )
    }
}

pub fn run_flash_raw_iso_helper(pipe_path: &Path, token: &str) -> i32 {
    #[cfg(windows)]
    {
        let Ok(pipe_file) = crate::elevate::win_pipe::open_pipe_client_duplex_anonymous(pipe_path)
        else {
            return 2;
        };
        run_authenticated_helper_stream_win(
            pipe_file,
            token,
            "flash-raw-iso",
            |job, cancel, on_prog| execute_raw_iso_job(job, Some(cancel), on_prog),
        )
    }
    #[cfg(unix)]
    {
        let Ok(stream) = crate::elevate::unix_sock::connect_unix_helper_socket(pipe_path) else {
            return 2;
        };
        run_authenticated_helper_stream_unix(
            stream,
            token,
            "flash-raw-iso",
            |job, cancel, on_prog| execute_raw_iso_job(job, Some(cancel), on_prog),
        )
    }
}

pub fn run_helper_cli(args: &[String]) -> i32 {
    let Some(subcmd) = args.first().map(String::as_str) else {
        return 2;
    };
    let Ok(flags) = parse_helper_flags(&args[1..]) else {
        return 2;
    };
    let Some(pipe_str) = flags.pipe.as_deref() else {
        return 2;
    };
    let Some(tf) = flags.token_file.as_deref() else {
        return 2;
    };
    let Ok(resolved_token) = read_elev_token_file(tf) else {
        return 2;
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
        "verify-usb" => {
            let Some(disk) = flags.disk.as_deref() else {
                return write_helper_output::<gfl_usb::UsbVerifyReport>(
                    pipe_path,
                    token,
                    Err("missing --disk argument".into()),
                );
            };
            let res = verify_usb_checked(
                disk,
                flags.allow_fixed_usb,
                flags.expected_size,
                flags.expected_serial.as_deref(),
            );
            write_helper_output(pipe_path, token, res)
        }
        "disable-fast-startup" => {
            let res = gfl_platform::set_fast_startup(false).map_err(|e| e.to_string());
            write_helper_output(pipe_path, token, res)
        }
        "enable-fast-startup" => {
            let res = gfl_platform::set_fast_startup(true).map_err(|e| e.to_string());
            write_helper_output(pipe_path, token, res)
        }
        "fix-uefi-boot-ubuntu" => {
            let res = gfl_platform::fix_uefi_boot_order(true).map_err(|e| e.to_string());
            write_helper_output(pipe_path, token, res)
        }
        "fix-uefi-boot-windows" => {
            let res = gfl_platform::fix_uefi_boot_order(false).map_err(|e| e.to_string());
            write_helper_output(pipe_path, token, res)
        }
        "flash-usb-raw" => run_flash_usb_raw_helper(pipe_path, token),
        "flash-raw-iso" => run_flash_raw_iso_helper(pipe_path, token),
        _ => 2,
    }
}
