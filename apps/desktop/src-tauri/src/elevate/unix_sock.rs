//! Hardened Unix domain socket elevation transport (Linux `/usr/bin/pkexec` + macOS `/usr/bin/osascript`)
//! with `0700` socket dir, `0600` `O_NOFOLLOW` token file, `SO_PEERCRED`/`getpeereid` root check,
//! client-first handshake, and live cancellation propagation.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::elevate::protocol::{
    AuthenticatedStreamRequest, HelperControlCmd, HelperEnvelope, HelperProgress,
    MAX_CLIENT_HELLO_BYTES, MAX_FLASH_REQUEST_BYTES, MAX_STREAM_LINE_BYTES, ValidatedStreamEvent,
    format_flash_cap_error, parse_validated_stream_line, verify_client_hello_line,
};

fn send_unix_cancel_and_shutdown(stream: &mut UnixStream, token: &str) {
    if let Ok(mut bytes) = serde_json::to_vec(&HelperControlCmd::Cancel {
        token: token.to_string(),
    }) {
        bytes.push(b'\n');
        let _ = stream.write_all(&bytes);
        let _ = stream.flush();
    }
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

pub fn is_unix_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

pub fn connect_unix_helper_socket(sock_path: &Path) -> std::io::Result<UnixStream> {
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
    UnixStream::connect(sock_path)
}

pub fn verify_unix_peer_uid(stream: &UnixStream) -> bool {
    verify_unix_peer_uid_expected(stream, 0)
}

pub fn verify_unix_peer_uid_expected(stream: &UnixStream, expected_uid: libc::uid_t) -> bool {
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

pub struct UnixElevSocketGuard {
    pub dir_path: PathBuf,
    pub sock_path: PathBuf,
    pub tok_path: PathBuf,
    pub listener: UnixListener,
}

impl UnixElevSocketGuard {
    pub fn create_fresh() -> Result<(Self, String), String> {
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
        let listener = match UnixListener::bind(&sock_path) {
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

impl Drop for UnixElevSocketGuard {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.tok_path, [0u8; 32]);
        let _ = std::fs::remove_file(&self.tok_path);
        let _ = std::fs::remove_file(&self.sock_path);
        let _ = std::fs::remove_dir(&self.dir_path);
    }
}

fn spawn_unix_elevated_child(helper_args: &[String]) -> Result<std::process::Child, String> {
    let (exe, full_args) =
        if let Some(standalone) = crate::elevate::resolve_standalone_helper_binary() {
            let translated = crate::elevate::translate_to_standalone_helper_args(helper_args);
            (standalone, translated)
        } else {
            let exe = std::env::current_exe()
                .map_err(|e| format!("cannot locate GoForLinux executable for elevation: {e}"))?;
            let mut legacy = Vec::with_capacity(helper_args.len() + 1);
            legacy.push("--gfl-helper".to_string());
            legacy.extend_from_slice(helper_args);
            (exe, legacy)
        };
    let exe_str = exe
        .to_str()
        .ok_or_else(|| "executable path is not valid UTF-8".to_string())?;
    let _ = exe_str;

    #[cfg(target_os = "macos")]
    {
        use crate::elevate::protocol::quote_posix_shell_arg;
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
        // Always invoke absolute `/usr/bin/pkexec` (never PATH-resolved `pkexec`).
        std::process::Command::new("/usr/bin/pkexec")
            .current_dir("/")
            .arg(&exe)
            .args(&full_args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!(
                    "failed to launch Polkit `/usr/bin/pkexec` helper ({e}). Install `udisks2` or `polkit`, or run with `sudo`."
                )
            })
    }
}

fn read_unix_helper_envelope<T: DeserializeOwned>(
    stream: &mut UnixStream,
    token: &str,
    read_timeout: Duration,
) -> Option<Result<T, String>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(read_timeout));
    let mut buf = Vec::new();
    if std::io::Read::by_ref(stream)
        .take(MAX_FLASH_REQUEST_BYTES)
        .read_to_end(&mut buf)
        .is_ok()
        && let Ok(env) = serde_json::from_slice::<HelperEnvelope<T>>(&buf)
    {
        match env {
            HelperEnvelope::Ok { token: t, data } if t == token => return Some(Ok(data)),
            HelperEnvelope::Err { token: t, message } if t == token => return Some(Err(message)),
            _ => {}
        }
    }
    None
}

pub fn invoke_unix_elevated_helper<T: DeserializeOwned>(base_args: &[String]) -> Result<T, String> {
    invoke_unix_elevated_helper_with_timeout(base_args, Duration::from_secs(300))
}

pub fn invoke_unix_elevated_helper_with_timeout<T: DeserializeOwned>(
    base_args: &[String],
    timeout: Duration,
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
    let deadline = Instant::now() + timeout;

    while Instant::now() < deadline {
        match guard.listener.accept() {
            Ok((mut stream, _)) => {
                if !verify_unix_peer_uid(&stream) {
                    continue;
                }
                let rem = deadline
                    .saturating_duration_since(Instant::now())
                    .max(Duration::from_secs(1));
                if let Some(outcome) = read_unix_helper_envelope::<T>(&mut stream, &token, rem) {
                    let _ = child.wait();
                    return outcome;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if let Ok(Some(status)) = child.try_wait() {
                    if let Ok((mut stream, _)) = guard.listener.accept()
                        && verify_unix_peer_uid(&stream)
                        && let Some(outcome) = read_unix_helper_envelope::<T>(
                            &mut stream,
                            &token,
                            Duration::from_secs(5),
                        )
                    {
                        return outcome;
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

    // Fallback best-effort kill without unconditional blocking `child.wait()` (which hangs
    // forever under setuid `/usr/bin/pkexec` when `kill()` returns `EPERM`).
    let _ = child.kill();
    let reap_end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < reap_end {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err("Elevated USB helper timed out.".into())
}

pub fn serve_unix_stream_handshake_once<J, O>(
    guard: &UnixElevSocketGuard,
    token: &str,
    req: &J,
    aborted: &AtomicBool,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<Option<Result<O, String>>, String>
where
    J: Serialize + Clone,
    O: DeserializeOwned,
{
    serve_unix_stream_handshake_impl(guard, token, req, aborted, None, 0, on_progress)
}

pub fn serve_unix_stream_handshake_once_for_uid<J, O>(
    guard: &UnixElevSocketGuard,
    token: &str,
    req: &J,
    aborted: &AtomicBool,
    expected_peer_uid: libc::uid_t,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<Option<Result<O, String>>, String>
where
    J: Serialize + Clone,
    O: DeserializeOwned,
{
    serve_unix_stream_handshake_impl(
        guard,
        token,
        req,
        aborted,
        None,
        expected_peer_uid,
        on_progress,
    )
}

fn serve_unix_stream_handshake_impl<J, O>(
    guard: &UnixElevSocketGuard,
    token: &str,
    req: &J,
    aborted: &AtomicBool,
    handshake_complete: Option<&AtomicBool>,
    expected_peer_uid: libc::uid_t,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<Option<Result<O, String>>, String>
where
    J: Serialize + Clone,
    O: DeserializeOwned,
{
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
                    continue;
                }
                if let Some(flag) = handshake_complete {
                    flag.store(true, Ordering::SeqCst);
                }

                let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                let mut req_bytes = serde_json::to_vec(&AuthenticatedStreamRequest {
                    token: token.to_string(),
                    job: req.clone(),
                })
                .map_err(|e| e.to_string())?;
                req_bytes.push(b'\n');
                if req_bytes.len() as u64 > MAX_FLASH_REQUEST_BYTES {
                    return Err(format_flash_cap_error(req_bytes.len()));
                }
                stream
                    .write_all(&req_bytes)
                    .and_then(|_| stream.flush())
                    .map_err(|e| format!("failed to send flash job to elevated helper: {e}"))?;

                let mut line_buf = Vec::with_capacity(1024);
                loop {
                    if aborted.load(Ordering::SeqCst) {
                        send_unix_cancel_and_shutdown(&mut stream, token);
                        return Ok(None);
                    }
                    line_buf.clear();
                    match (&mut reader)
                        .take((MAX_STREAM_LINE_BYTES + 1) as u64)
                        .read_until(b'\n', &mut line_buf)
                    {
                        Ok(0) => return Ok(None),
                        Ok(_) => {
                            if line_buf.len() > MAX_STREAM_LINE_BYTES {
                                return Err(
                                    "Elevated helper stream line exceeded 256 KiB cap".into()
                                );
                            }
                            let line = std::str::from_utf8(&line_buf).map_err(|_| {
                                "Elevated helper emitted non-UTF-8 stream line".to_string()
                            })?;
                            match parse_validated_stream_line::<O>(line, token)? {
                                ValidatedStreamEvent::Progress(wp) => on_progress(wp),
                                ValidatedStreamEvent::Outcome(res) => return Ok(Some(res)),
                            }
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) =>
                        {
                            if aborted.load(Ordering::SeqCst) || Instant::now() >= deadline {
                                send_unix_cancel_and_shutdown(&mut stream, token);
                                return Ok(None);
                            }
                            continue;
                        }
                        Err(e) => {
                            if aborted.load(Ordering::SeqCst) {
                                send_unix_cancel_and_shutdown(&mut stream, token);
                                return Ok(None);
                            }
                            return Err(format!("lost connection to elevated flash helper: {e}"));
                        }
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

pub fn invoke_unix_elevated_stream_helper<J, O>(
    subcmd: &str,
    req: J,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<O, String>
where
    J: Serialize + Clone + Send + 'static,
    O: DeserializeOwned + Send + 'static,
{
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
    let handshake_complete = Arc::new(AtomicBool::new(false));
    let handshake_worker = Arc::clone(&handshake_complete);
    let worker_done = Arc::new(AtomicBool::new(false));
    let worker_done_flag = Arc::clone(&worker_done);
    let (prog_tx, prog_rx) = mpsc::channel::<HelperProgress>();

    let worker = std::thread::spawn(move || {
        struct DoneGuard(Arc<AtomicBool>);
        impl Drop for DoneGuard {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let _done = DoneGuard(worker_done_flag);
        let res = serve_unix_stream_handshake_impl::<J, O>(
            &guard,
            &token,
            &req,
            &aborted_worker,
            Some(&handshake_worker),
            0,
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
    let mut cancelled = false;
    loop {
        if cancel.as_ref().is_some_and(|c| c.load(Ordering::SeqCst)) {
            cancelled = true;
            break;
        }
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
                    break;
                }
            }
        }
    }

    while let Ok(wp) = prog_rx.try_recv() {
        on_progress(wp);
    }

    if timed_out || cancelled {
        aborted.store(true, Ordering::SeqCst);
    } else if exit_status.is_some() {
        // The elevated child exited (e.g. Polkit/osascript cancel exit 126, or early helper exit).
        // If it never completed the authenticated handshake, abort the 30-minute `accept()` loop
        // immediately after a tiny grace window; if it DID complete the handshake, give a bounded
        // drain window for any buffered `Done` frame on socket EOF before forcing abort.
        let start = Instant::now();
        loop {
            if worker_done.load(Ordering::SeqCst) {
                break;
            }
            let limit = if handshake_complete.load(Ordering::SeqCst) {
                Duration::from_secs(3)
            } else {
                Duration::from_millis(150)
            };
            if start.elapsed() >= limit {
                aborted.store(true, Ordering::SeqCst);
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    // Join the socket worker FIRST so on cancel/timeout `{"cmd":"cancel"}` + `Shutdown::Write` +
    // socket EOF are delivered immediately to the elevated helper (and on normal exit, all
    // buffered frames drain cleanly before reaping the child).
    let worker_out = worker
        .join()
        .map_err(|_| "Unix elevated flash worker thread panicked".to_string())??;

    if timed_out || cancelled {
        let wait_end = Instant::now() + Duration::from_secs(5);
        while exit_status.is_none() && Instant::now() < wait_end {
            if let Ok(Some(st)) = child.try_wait() {
                exit_status = Some(st);
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        if exit_status.is_none() {
            // Fallback best-effort kill without unconditional blocking `child.wait()` (which can
            // hang forever on setuid `pkexec` if `kill()` returns `EPERM`).
            let _ = child.kill();
            let reap_end = Instant::now() + Duration::from_millis(300);
            while Instant::now() < reap_end {
                if let Ok(Some(st)) = child.try_wait() {
                    exit_status = Some(st);
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    } else if exit_status.is_none() {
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
            let reap_end = Instant::now() + Duration::from_millis(300);
            while Instant::now() < reap_end {
                if let Ok(Some(st)) = child.try_wait() {
                    exit_status = Some(st);
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }

    if cancelled {
        return Err("Build cancelled.".into());
    }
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn early_abort_before_handshake_exits_accept_loop_immediately() {
        let (guard, token) = UnixElevSocketGuard::create_fresh().expect("fresh unix socket");
        let aborted = Arc::new(AtomicBool::new(false));
        let aborted_w = Arc::clone(&aborted);
        let handshake = Arc::new(AtomicBool::new(false));
        let handshake_w = Arc::clone(&handshake);

        let t0 = Instant::now();
        let worker = std::thread::spawn(move || {
            serve_unix_stream_handshake_impl::<String, String>(
                &guard,
                &token,
                &"noop".to_string(),
                &aborted_w,
                Some(&handshake_w),
                unsafe { libc::geteuid() },
                &mut |_| {},
            )
        });

        std::thread::sleep(Duration::from_millis(60));
        assert!(!handshake.load(Ordering::SeqCst));
        aborted.store(true, Ordering::SeqCst);
        let res = worker.join().expect("unix worker join");
        assert!(matches!(res, Ok(None)));
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "unix accept loop should exit immediately on abort, took {:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn read_unix_helper_envelope_honors_configured_long_timeout() {
        let (mut server, mut client) = UnixStream::pair().expect("unix stream pair");
        let writer = std::thread::spawn(move || {
            // Simulate long-running USB hash after initial socket connection.
            std::thread::sleep(Duration::from_millis(180));
            let env = HelperEnvelope::Ok {
                token: "tok-123".to_string(),
                data: "verified-ok".to_string(),
            };
            let bytes = serde_json::to_vec(&env).unwrap();
            client.write_all(&bytes).unwrap();
        });
        let res =
            read_unix_helper_envelope::<String>(&mut server, "tok-123", Duration::from_secs(5));
        writer.join().unwrap();
        assert_eq!(res, Some(Ok("verified-ok".to_string())));
    }
}
