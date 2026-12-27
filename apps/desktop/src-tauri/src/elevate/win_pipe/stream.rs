//! Streaming duplex overlapped Named Pipe transport for elevated long-running USB helpers.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessId, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

use crate::elevate::protocol::{
    AuthenticatedStreamRequest, HelperProgress, MAX_CLIENT_HELLO_BYTES, MAX_FLASH_REQUEST_BYTES,
    MAX_STREAM_LINE_BYTES, ValidatedStreamEvent, format_flash_cap_error,
    parse_validated_stream_line, quote_windows_arg, verify_client_hello_line,
};

use super::{
    AbortSignal, MAX_PIPE_AUTH_ATTEMPTS, OwnedEvent, OwnedSecurityDescriptor, RESTRICTED_IPC_SDDL,
    RESTRICTED_STANDALONE_HELPER_SDDL, SendPipeHandle, WinTokenFileGuard, encode_wide_nul,
    overlapped_connect_named_pipe, overlapped_read_file, overlapped_write_all,
    send_win_cancel_and_disconnect, trusted_system32_wide, verify_connected_client_pid,
    wait_or_abort_pipe_worker,
};

pub fn invoke_elevated_stream_helper<J, O>(
    subcmd: &str,
    job: J,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<O, String>
where
    J: Serialize,
    O: DeserializeOwned + Send + 'static,
{
    const PIPE_BUF_BYTES: u32 = 64 * 1024;
    const FLASH_TIMEOUT: Duration = Duration::from_millis(1_800_000);

    let mut pipe_rand = [0u8; 16];
    getrandom::fill(&mut pipe_rand).map_err(|e| format!("RNG failure: {e}"))?;
    let pipe_id = hex::encode(pipe_rand);
    let pipe_name = format!(r"\\.\pipe\gfl-elev-{pipe_id}");
    let pipe_w = encode_wide_nul(&pipe_name);

    let standalone_helper = crate::elevate::resolve_standalone_helper_binary();
    let is_standalone = standalone_helper.is_some();

    let (auth_token, tok_guard, sddl) = if is_standalone {
        (String::new(), None, RESTRICTED_STANDALONE_HELPER_SDDL)
    } else {
        let mut tok_rand = [0u8; 16];
        getrandom::fill(&mut tok_rand).map_err(|e| format!("RNG failure: {e}"))?;
        let tok = hex::encode(tok_rand);
        let guard = WinTokenFileGuard::create(&pipe_id, &tok)?;
        (tok, Some(guard), RESTRICTED_IPC_SDDL)
    };
    let sd = OwnedSecurityDescriptor::from_sddl(sddl)?;
    let sa = sd.as_security_attributes();

    let auth_req = AuthenticatedStreamRequest {
        token: auth_token.clone(),
        job,
    };
    let mut req_bytes =
        serde_json::to_vec(&auth_req).map_err(|e| format!("serialize flash request: {e}"))?;
    req_bytes.push(b'\n');
    if req_bytes.len() as u64 > MAX_FLASH_REQUEST_BYTES {
        return Err(format_flash_cap_error(req_bytes.len()));
    }

    let raw_pipe = unsafe {
        CreateNamedPipeW(
            pipe_w.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            PIPE_BUF_BYTES,
            PIPE_BUF_BYTES,
            5_000,
            &raw const sa,
        )
    };
    if raw_pipe == INVALID_HANDLE_VALUE || raw_pipe.is_null() {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "Failed to create secure duplex IPC pipe (Win32 error {code})"
        ));
    }
    let send_pipe = Arc::new(SendPipeHandle(raw_pipe as isize));
    let send_pipe_worker = Arc::clone(&send_pipe);
    let expected_pid = Arc::new(AtomicU32::new(0));
    let expected_pid_worker = Arc::clone(&expected_pid);

    let (exe_str, full_args) = if let Some(helper_exe) = standalone_helper {
        let args = vec![
            "serve-stream".to_string(),
            "--kind".to_string(),
            subcmd.to_string(),
            "--pipe".to_string(),
            pipe_name.clone(),
        ];
        (helper_exe.to_string_lossy().into_owned(), args)
    } else {
        let exe = std::env::current_exe().map_err(|e| format!("cannot locate current exe: {e}"))?;
        let args = vec![
            "--gfl-helper".to_string(),
            subcmd.to_string(),
            "--pipe".to_string(),
            pipe_name.clone(),
            "--token-file".to_string(),
            tok_guard
                .as_ref()
                .expect("legacy mode creates tok_guard")
                .tok_path
                .to_string_lossy()
                .into_owned(),
        ];
        (exe.to_string_lossy().into_owned(), args)
    };
    if full_args.iter().any(|a| a.contains('\0')) {
        return Err("NUL byte prohibited in Windows elevation helper argument".into());
    }
    let params_joined = full_args
        .iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ");

    let (prog_tx, prog_rx) = mpsc::channel::<HelperProgress>();
    let abort = Arc::new(AbortSignal::new()?);
    let abort_thread = Arc::clone(&abort);
    let handshake_complete = Arc::new(AtomicBool::new(false));
    let handshake_thread = Arc::clone(&handshake_complete);
    let worker_done = Arc::new(AtomicBool::new(false));
    let worker_done_thread = Arc::clone(&worker_done);
    let auth_token_thread = auth_token.clone();

    let io_worker = std::thread::spawn(move || -> Result<Option<Result<O, String>>, String> {
        struct DoneFlag(Arc<AtomicBool>);
        impl Drop for DoneFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let _done_guard = DoneFlag(worker_done_thread);
        let io_event = OwnedEvent::new_manual_reset()?;
        let h = send_pipe_worker.0 as HANDLE;
        let mut line_buf = Vec::with_capacity(4096);

        let mut authenticated = false;
        for _ in 0..MAX_PIPE_AUTH_ATTEMPTS {
            if !overlapped_connect_named_pipe(h, &abort_thread, &io_event)? {
                return Ok(None);
            }
            if abort_thread.is_triggered() {
                unsafe {
                    DisconnectNamedPipe(h);
                }
                return Ok(None);
            }
            if !verify_connected_client_pid(h, &expected_pid_worker) {
                unsafe {
                    DisconnectNamedPipe(h);
                }
                continue;
            }

            let mut hello_buf = Vec::with_capacity(128);
            let mut hello_chunk = [0u8; 256];
            let mut got_newline = false;
            let mut oversized_hello = false;

            while !got_newline {
                let Some(got) =
                    overlapped_read_file(h, &mut hello_chunk, &abort_thread, &io_event)?
                else {
                    return Ok(None);
                };
                if got == 0 {
                    break;
                }
                let slice = &hello_chunk[..got];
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

            if abort_thread.is_triggered() {
                return Ok(None);
            }
            if got_newline
                && !oversized_hello
                && verify_client_hello_line(&hello_buf, &auth_token_thread)
            {
                authenticated = true;
                handshake_thread.store(true, Ordering::SeqCst);
                break;
            }
            line_buf.clear();
            unsafe {
                DisconnectNamedPipe(h);
            }
        }

        if !authenticated {
            if abort_thread.is_triggered() {
                return Ok(None);
            }
            return Err(
                "Elevated helper failed client authentication handshake (unauthenticated pipe client rejected)"
                    .into(),
            );
        }

        if !overlapped_write_all(
            h,
            &req_bytes,
            PIPE_BUF_BYTES as usize,
            &abort_thread,
            &io_event,
        )? {
            return Ok(None);
        }

        let mut chunk = [0u8; 4096];
        let mut done_outcome: Option<Result<O, String>> = None;

        while let Some(got) = overlapped_read_file(h, &mut chunk, &abort_thread, &io_event)? {
            if got == 0 {
                break;
            }

            let mut slice = &chunk[..got];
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

        if done_outcome.is_none() && abort_thread.is_triggered() {
            send_win_cancel_and_disconnect(h, &auth_token_thread);
            return Ok(None);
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
    sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    sei.lpVerb = verb_w.as_ptr();
    sei.lpFile = file_w.as_ptr();
    sei.lpParameters = params_w.as_ptr();
    sei.lpDirectory = sys32_dir.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
    sei.nShow = SW_HIDE;

    let ok = unsafe { ShellExecuteExW(&raw mut sei) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        abort.trigger();
        let _ = io_worker.join();
        drop(send_pipe);
        drop(tok_guard);
        if err == ERROR_CANCELLED {
            return Err("Administrator permission (UAC) was declined.".into());
        }
        return Err(format!(
            "Failed to launch elevated helper (Win32 error {err})"
        ));
    }

    if !sei.hProcess.is_null() {
        let pid = unsafe { GetProcessId(sei.hProcess) };
        expected_pid.store(pid, Ordering::SeqCst);
    }

    let deadline = Instant::now() + FLASH_TIMEOUT;
    let mut timed_out = false;
    let mut cancelled = false;
    loop {
        if cancel.as_ref().is_some_and(|c| c.load(Ordering::SeqCst)) {
            cancelled = true;
            break;
        }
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
    if timed_out || cancelled {
        // Signal `io_worker` via the manual-reset abort event to wake overlapped I/O immediately,
        // transmit `{"cmd":"cancel"}`, disconnect the pipe, and close the server handle FIRST so
        // the High-IL helper detects cancel/EOF and exits cleanly without relying on cross-IL
        // `TerminateProcess` (which UIPI blocks!).
        abort.trigger();
        let _ = io_worker.join();
        drop(send_pipe);

        if !sei.hProcess.is_null() {
            let wait_rc = unsafe { WaitForSingleObject(sei.hProcess, 5_000) };
            if wait_rc != WAIT_OBJECT_0 {
                unsafe {
                    TerminateProcess(sei.hProcess, 1);
                }
                let _ = unsafe { WaitForSingleObject(sei.hProcess, 1_000) };
            }
            unsafe {
                GetExitCodeProcess(sei.hProcess, &raw mut exit_code);
                CloseHandle(sei.hProcess);
            }
        }
        while let Ok(wp) = prog_rx.try_recv() {
            on_progress(wp);
        }
        drop(tok_guard);
        if cancelled {
            return Err("Build cancelled.".into());
        }
        return Err("Elevated USB flash helper timed out after 30 minutes.".into());
    }

    if !sei.hProcess.is_null() {
        let rem_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(10_000) as u32;
        let wait_rc = unsafe { WaitForSingleObject(sei.hProcess, rem_ms) };
        if wait_rc != WAIT_OBJECT_0 {
            abort.trigger();
            let _ = io_worker.join();
            drop(send_pipe);
            let wait_grace = unsafe { WaitForSingleObject(sei.hProcess, 5_000) };
            if wait_grace != WAIT_OBJECT_0 {
                unsafe {
                    TerminateProcess(sei.hProcess, 1);
                }
            }
            unsafe {
                GetExitCodeProcess(sei.hProcess, &raw mut exit_code);
                CloseHandle(sei.hProcess);
            }
            drop(tok_guard);
            return Err("Elevated USB flash helper timed out after 30 minutes.".into());
        }
        unsafe {
            GetExitCodeProcess(sei.hProcess, &raw mut exit_code);
            CloseHandle(sei.hProcess);
        }
    }

    while let Ok(wp) = prog_rx.try_recv() {
        on_progress(wp);
    }

    wait_or_abort_pipe_worker(&handshake_complete, &worker_done, &abort);

    let done_outcome = io_worker
        .join()
        .map_err(|_| "Elevated helper duplex pipe worker panicked".to_string())??;
    drop(send_pipe);
    drop(tok_guard);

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
