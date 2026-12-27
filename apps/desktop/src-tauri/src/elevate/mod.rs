//! On-demand privilege elevation orchestrator for raw USB actions
//! (`flash-usb-raw`, `flash-raw-iso`, `restore-usb`, `read-wifi`).

pub mod protocol;
#[cfg(unix)]
pub mod unix_sock;
#[cfg(windows)]
pub mod win_pipe;
pub mod worker;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gfl_platform::{
    FastStartupResult, RestoredUsb, UefiBootOrderReport, WifiImportOutcome, native_host_service,
};
use gfl_schema::WifiConfig;
use gfl_usb::UsbVerifyReport;

pub use protocol::{
    FlashRawIsoJob, FlashRawIsoOutcome, FlashUsbJob, FlashUsbOutcome, HelperProgress,
    is_valid_elev_pipe_name, is_valid_elev_token_file_path, is_valid_hex_128,
    quote_posix_shell_arg, quote_windows_arg,
};

/// Locate the minimal standalone `gfl-helper` binary so UAC / Polkit elevates the tiny audited
/// helper instead of the full WebView2/Tauri GUI binary.
///
/// - Windows: sibling `gfl-helper.exe` next to `current_exe()`.
/// - Linux: `/usr/libexec/gfl-helper` (authorized by `io.github.beingnoability.goforlinux.policy`)
///   first, then sibling `gfl-helper`.
/// - macOS: sibling `gfl-helper`.
pub fn resolve_standalone_helper_binary() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let polkit_bin = PathBuf::from("/usr/libexec/gfl-helper");
        if polkit_bin.is_file() {
            return Some(polkit_bin);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    #[cfg(windows)]
    let name = "gfl-helper.exe";
    #[cfg(not(windows))]
    let name = "gfl-helper";
    let cand = dir.join(name);
    cand.is_file().then_some(cand)
}

/// Map legacy `--gfl-helper` subcommand arguments into standalone `gfl-helper` CLI arguments.
pub fn translate_to_standalone_helper_args(legacy_args: &[String]) -> Vec<String> {
    let Some(subcmd) = legacy_args.first().map(String::as_str) else {
        return Vec::new();
    };
    let rest = &legacy_args[1..];
    match subcmd {
        "disable-fast-startup" => {
            let mut out = vec!["set-fast-startup".to_string()];
            out.extend_from_slice(rest);
            out
        }
        "enable-fast-startup" => {
            let mut out = vec!["set-fast-startup".to_string(), "--enable".to_string()];
            out.extend_from_slice(rest);
            out
        }
        "fix-uefi-boot-ubuntu" => {
            let mut out = vec!["fix-uefi-boot-order".to_string()];
            out.extend_from_slice(rest);
            out
        }
        "fix-uefi-boot-windows" => {
            let mut out = vec![
                "fix-uefi-boot-order".to_string(),
                "--prefer-windows".to_string(),
            ];
            out.extend_from_slice(rest);
            out
        }
        "flash-usb-raw" | "flash-raw-iso" => {
            let mut out = vec![
                "serve-stream".to_string(),
                "--kind".to_string(),
                subcmd.to_string(),
            ];
            out.extend_from_slice(rest);
            out
        }
        _ => legacy_args.to_vec(),
    }
}

/// Intercept `--gfl-helper` before starting the GUI runtime (dev/test fallback when standalone
/// `gfl-helper` binary is not staged beside the executable).
pub fn maybe_run_helper_from_env() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some("--gfl-helper") {
        return None;
    }
    Some(worker::run_helper_cli(&args[2..]))
}

#[cfg(any(target_os = "linux", test))]
pub fn should_fallback_to_pkexec_on_linux(err: &str) -> bool {
    if err.contains("refused by safety guard")
        || err.contains("NotAuthorized")
        || err.contains("Dismissed")
        || err.contains("DeviceBusy")
        || err.contains("Cannot open ISO")
        || err.contains("Cannot open disk image")
    {
        return false;
    }
    err.contains("udisks2(dbus-connect)")
        || err.contains("udisks2-dbus")
        || err.contains("cannot connect to system D-Bus socket")
        || err.contains("ServiceUnknown")
        || err.contains("NameHasNoOwner")
        || err.contains("AccessDenied")
}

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
        if win_pipe::is_current_process_elevated() {
            return native_host_service()
                .read_current_wifi_detailed()
                .map_err(|e| e.to_string());
        }
        win_pipe::invoke_elevated_helper(&["read-wifi-detailed".to_string()])
    }
}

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
        if win_pipe::is_current_process_elevated() {
            return native_host_service()
                .read_current_wifi()
                .map_err(|e| e.to_string());
        }
        win_pipe::invoke_elevated_helper(&["read-wifi".to_string()])
    }
}

pub fn set_fast_startup_privileged(enabled: bool) -> Result<FastStartupResult, String> {
    #[cfg(windows)]
    {
        if win_pipe::is_current_process_elevated() {
            return gfl_platform::set_fast_startup(enabled).map_err(|e| e.to_string());
        }
        let sub = if enabled {
            "enable-fast-startup"
        } else {
            "disable-fast-startup"
        };
        win_pipe::invoke_elevated_helper(&[sub.to_string()])
    }
    #[cfg(not(windows))]
    {
        gfl_platform::set_fast_startup(enabled).map_err(|e| e.to_string())
    }
}

pub fn fix_uefi_boot_order_privileged(prefer_ubuntu: bool) -> Result<UefiBootOrderReport, String> {
    let sub = if prefer_ubuntu {
        "fix-uefi-boot-ubuntu"
    } else {
        "fix-uefi-boot-windows"
    };
    #[cfg(windows)]
    {
        if win_pipe::is_current_process_elevated() {
            return gfl_platform::fix_uefi_boot_order(prefer_ubuntu).map_err(|e| e.to_string());
        }
        win_pipe::invoke_elevated_helper(&[sub.to_string()])
    }
    #[cfg(target_os = "linux")]
    {
        if unix_sock::is_unix_root() {
            return gfl_platform::fix_uefi_boot_order(prefer_ubuntu).map_err(|e| e.to_string());
        }
        unix_sock::invoke_unix_elevated_helper(&[sub.to_string()])
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = sub;
        gfl_platform::fix_uefi_boot_order(prefer_ubuntu).map_err(|e| e.to_string())
    }
}

pub fn restore_usb_privileged(
    disk_id: &str,
    label: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<RestoredUsb, String> {
    #[cfg(windows)]
    {
        if win_pipe::is_current_process_elevated() {
            return worker::restore_usb_checked(
                disk_id,
                label,
                allow_fixed_usb,
                expected_size,
                expected_serial,
            );
        }
        let args = protocol::build_disk_helper_args(
            "restore-usb",
            disk_id,
            Some(label),
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        win_pipe::invoke_elevated_helper(&args)
    }
    #[cfg(target_os = "macos")]
    {
        if unix_sock::is_unix_root() {
            return worker::restore_usb_checked(
                disk_id,
                label,
                allow_fixed_usb,
                expected_size,
                expected_serial,
            );
        }
        let args = protocol::build_disk_helper_args(
            "restore-usb",
            disk_id,
            Some(label),
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        unix_sock::invoke_unix_elevated_helper(&args)
    }
    #[cfg(target_os = "linux")]
    {
        match worker::restore_usb_checked(
            disk_id,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        ) {
            Ok(res) => Ok(res),
            Err(err) if !unix_sock::is_unix_root() && should_fallback_to_pkexec_on_linux(&err) => {
                let args = protocol::build_disk_helper_args(
                    "restore-usb",
                    disk_id,
                    Some(label),
                    allow_fixed_usb,
                    expected_size,
                    expected_serial,
                );
                unix_sock::invoke_unix_elevated_helper(&args)
            }
            Err(err) => Err(err),
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        worker::restore_usb_checked(
            disk_id,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        )
    }
}

pub fn verify_usb_privileged(
    disk_id: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<UsbVerifyReport, String> {
    #[cfg(windows)]
    {
        if win_pipe::is_current_process_elevated() {
            return worker::verify_usb_checked(
                disk_id,
                allow_fixed_usb,
                expected_size,
                expected_serial,
            );
        }
        let args = protocol::build_disk_helper_args(
            "verify-usb",
            disk_id,
            None,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        // Full multi-GiB USB read-back verification (e.g. 6+ GiB ISO + vault over USB 2.0) can
        // take several minutes; grant a generous 15-minute ceiling instead of the 3-minute default.
        win_pipe::invoke_elevated_helper_with_timeout(&args, std::time::Duration::from_secs(900))
    }
    #[cfg(target_os = "macos")]
    {
        if unix_sock::is_unix_root() {
            return worker::verify_usb_checked(
                disk_id,
                allow_fixed_usb,
                expected_size,
                expected_serial,
            );
        }
        let args = protocol::build_disk_helper_args(
            "verify-usb",
            disk_id,
            None,
            allow_fixed_usb,
            expected_size,
            expected_serial,
        );
        unix_sock::invoke_unix_elevated_helper_with_timeout(
            &args,
            std::time::Duration::from_secs(900),
        )
    }
    #[cfg(target_os = "linux")]
    {
        match worker::verify_usb_checked(disk_id, allow_fixed_usb, expected_size, expected_serial) {
            Ok(res) => Ok(res),
            Err(err) if !unix_sock::is_unix_root() && should_fallback_to_pkexec_on_linux(&err) => {
                let args = protocol::build_disk_helper_args(
                    "verify-usb",
                    disk_id,
                    None,
                    allow_fixed_usb,
                    expected_size,
                    expected_serial,
                );
                unix_sock::invoke_unix_elevated_helper_with_timeout(
                    &args,
                    std::time::Duration::from_secs(900),
                )
            }
            Err(err) => Err(err),
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        worker::verify_usb_checked(disk_id, allow_fixed_usb, expected_size, expected_serial)
    }
}

pub fn flash_usb_raw_privileged(
    mut req: FlashUsbJob,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashUsbOutcome, String> {
    req.payload = req.payload.for_usb_flash();
    #[cfg(windows)]
    {
        if win_pipe::is_current_process_elevated() {
            return worker::execute_raw_flash_job_in_process(&req, cancel, on_progress);
        }
        win_pipe::invoke_elevated_stream_helper("flash-usb-raw", req, cancel, on_progress)
    }
    #[cfg(target_os = "macos")]
    {
        if unix_sock::is_unix_root() {
            return worker::execute_raw_flash_job_in_process(&req, cancel, on_progress);
        }
        unix_sock::invoke_unix_elevated_stream_helper("flash-usb-raw", req, cancel, on_progress)
    }
    #[cfg(target_os = "linux")]
    {
        // Fast <5ms UDisks2 availability probe: jump straight to `pkexec` on headless/minimal
        // hosts rather than wasting a multi-GiB in-process pass only to fall back.
        if !unix_sock::is_unix_root() && !gfl_platform::linux_udisks2_available() {
            return unix_sock::invoke_unix_elevated_stream_helper(
                "flash-usb-raw",
                req,
                cancel,
                on_progress,
            );
        }
        match worker::execute_raw_flash_job_in_process(&req, cancel.clone(), on_progress) {
            Ok(res) => Ok(res),
            Err(err) if !unix_sock::is_unix_root() && should_fallback_to_pkexec_on_linux(&err) => {
                unix_sock::invoke_unix_elevated_stream_helper(
                    "flash-usb-raw",
                    req,
                    cancel,
                    on_progress,
                )
            }
            Err(err) => Err(err),
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        worker::execute_raw_flash_job_in_process(&req, cancel, on_progress)
    }
}

pub fn flash_raw_iso_privileged(
    req: FlashRawIsoJob,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(HelperProgress),
) -> Result<FlashRawIsoOutcome, String> {
    #[cfg(windows)]
    {
        if win_pipe::is_current_process_elevated() {
            return worker::execute_raw_iso_job_in_process(&req, cancel, on_progress);
        }
        win_pipe::invoke_elevated_stream_helper("flash-raw-iso", req, cancel, on_progress)
    }
    #[cfg(target_os = "macos")]
    {
        if unix_sock::is_unix_root() {
            return worker::execute_raw_iso_job_in_process(&req, cancel, on_progress);
        }
        unix_sock::invoke_unix_elevated_stream_helper("flash-raw-iso", req, cancel, on_progress)
    }
    #[cfg(target_os = "linux")]
    {
        if !unix_sock::is_unix_root() && !gfl_platform::linux_udisks2_available() {
            return unix_sock::invoke_unix_elevated_stream_helper(
                "flash-raw-iso",
                req,
                cancel,
                on_progress,
            );
        }
        match worker::execute_raw_iso_job_in_process(&req, cancel.clone(), on_progress) {
            Ok(res) => Ok(res),
            Err(err) if !unix_sock::is_unix_root() && should_fallback_to_pkexec_on_linux(&err) => {
                unix_sock::invoke_unix_elevated_stream_helper(
                    "flash-raw-iso",
                    req,
                    cancel,
                    on_progress,
                )
            }
            Err(err) => Err(err),
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        worker::execute_raw_iso_job_in_process(&req, cancel, on_progress)
    }
}

#[cfg(test)]
mod tests {
    use super::protocol::*;
    use super::worker::*;
    use super::*;
    use gfl_schema::GeneratedPayload;
    #[cfg(unix)]
    use gfl_usb::UsbLayout;
    use std::path::PathBuf;

    #[test]
    fn windows_arg_quoting_and_token_file_paths() {
        assert_eq!(quote_windows_arg("--gfl-helper"), "--gfl-helper");
        assert_eq!(quote_windows_arg(""), "\"\"");
        assert_eq!(
            quote_windows_arg(r#"C:\path with "quotes"\"#),
            r#""C:\path with \"quotes\"\\""#
        );
        assert!(is_valid_elev_token_file_path(
            "/tmp/gfl-elev-0123456789abcdef0123456789abcdef/auth.tok"
        ));
        assert!(is_valid_elev_token_file_path(
            r"C:\Users\Alex\AppData\Local\Temp\gfl-elev-0123456789abcdef0123456789abcdef\auth.tok"
        ));
        assert!(!is_valid_elev_token_file_path(
            r"C:\Users\Alex\..\gfl-elev-0123456789abcdef0123456789abcdef\auth.tok"
        ));
    }

    #[test]
    fn validates_pipe_names_and_helper_flags() {
        assert!(is_valid_elev_pipe_name(
            r"\\.\pipe\gfl-elev-0123456789abcdef0123456789abcdef"
        ));
        assert!(!is_valid_elev_pipe_name(r"C:\Users\Public\hijack.json"));

        let bench_args = build_disk_helper_args(
            "verify-usb",
            "/dev/sdb",
            None,
            true,
            Some(128_000_000_000),
            Some("SSD-SN-99"),
        );
        assert_eq!(translate_to_standalone_helper_args(&bench_args), bench_args);
        let parsed = parse_helper_flags(&bench_args[1..]).unwrap();
        assert_eq!(parsed.disk.as_deref(), Some("/dev/sdb"));
        assert!(parsed.allow_fixed_usb);
        assert_eq!(parsed.expected_size, Some(128_000_000_000));
        assert_eq!(parsed.expected_serial.as_deref(), Some("SSD-SN-99"));
        assert!(parse_helper_flags(&["--unknown".to_string()]).is_err());
    }

    #[test]
    fn client_hello_and_stream_ndjson_enforce_token() {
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
        assert!(!verify_client_hello_line(
            &vec![b' '; MAX_CLIENT_HELLO_BYTES + 1],
            tok
        ));

        let prog = HelperStreamMsg::<FlashUsbOutcome>::Progress {
            token: tok.to_string(),
            current: "casper/filesystem.squashfs".to_string(),
            bytes_done: 100,
            bytes_total: 200,
            is_verify: false,
        };
        let line = serde_json::to_string(&prog).unwrap();
        assert!(parse_validated_stream_line::<FlashUsbOutcome>(&line, tok).is_ok());
        assert!(parse_validated_stream_line::<FlashUsbOutcome>(&line, "wrong").is_err());
    }

    #[test]
    fn execute_raw_flash_and_passthrough_jobs_preflight_images_before_touching_usb() {
        let job = FlashUsbJob {
            disk_id: "PhysicalDrive2".into(),
            iso_path: PathBuf::from("/nonexistent/mapped-smb-drive/ubuntu.iso"),
            payload: GeneratedPayload {
                adapter_id: "ubuntu-subiquity-v2".into(),
                distro_id: "ubuntu-26.04-lts-desktop".into(),
                volume_label: "CIDATA".into(),
                overlay_files: vec![],
                boot_menu: gfl_schema::BootMenu {
                    grub_cfg_paths: vec!["EFI/ubuntu/grub.cfg".into()],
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
                l2g: None,
            },
            allow_fixed_usb: false,
            expected_size: None,
            expected_serial: None,
            efi_binaries: None,
            offline_cache_dir: None,
            expected_iso_sha256: None,
        };
        let err = execute_raw_flash_job(&job, None, &mut |_| {}).unwrap_err();
        assert!(err.contains("Cannot open ISO"), "{err}");

        let raw_job = FlashRawIsoJob {
            disk_id: "PhysicalDrive2".into(),
            iso_path: PathBuf::from("/nonexistent/mapped-smb-drive/custom.iso"),
            allow_fixed_usb: false,
            expected_size: None,
            expected_serial: None,
            expected_iso_sha256: None,
        };
        let raw_err = execute_raw_iso_job(&raw_job, None, &mut |_| {}).unwrap_err();
        assert!(raw_err.contains("Cannot open ISO"), "{raw_err}");
    }

    #[cfg(unix)]
    #[test]
    fn unix_domain_socket_handshake_verifies_peer_uid_and_rejects_squatter() {
        use std::io::{Read, Write};

        let (guard, token) = unix_sock::UnixElevSocketGuard::create_fresh().unwrap();
        let sock_path = guard.sock_path.clone();
        let dir_path = guard.dir_path.clone();
        let self_uid = unsafe { libc::geteuid() };

        let tok_from_file = read_elev_token_file(guard.tok_path.to_str().unwrap()).unwrap();
        assert_eq!(tok_from_file, token);

        let dummy_job = FlashUsbJob {
            disk_id: "/dev/sdb".into(),
            iso_path: PathBuf::from("/nonexistent/test-unix-ipc.iso"),
            payload: GeneratedPayload {
                adapter_id: "ubuntu-subiquity-v2".into(),
                distro_id: "ubuntu-26.04-lts-desktop".into(),
                volume_label: "CIDATA".into(),
                overlay_files: vec![],
                boot_menu: gfl_schema::BootMenu {
                    grub_cfg_paths: vec!["EFI/ubuntu/grub.cfg".into()],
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
                l2g: None,
            },
            allow_fixed_usb: false,
            expected_size: None,
            expected_serial: None,
            efi_binaries: None,
            offline_cache_dir: None,
            expected_iso_sha256: None,
        };

        let tok_for_client = token.clone();
        let sock_for_client = sock_path.clone();
        let client_thread = std::thread::spawn(move || {
            {
                let mut rogue = std::os::unix::net::UnixStream::connect(&sock_for_client).unwrap();
                if self_uid != 0 {
                    assert!(!unix_sock::verify_unix_peer_uid(&rogue));
                }
                assert!(unix_sock::verify_unix_peer_uid_expected(&rogue, self_uid));
                rogue
                    .write_all(br#"{"token":"00000000000000000000000000000000"}"#)
                    .and_then(|_| rogue.write_all(b"\n"))
                    .unwrap();
                let mut leaked = Vec::new();
                let _ = rogue.read_to_end(&mut leaked);
                assert!(leaked.is_empty());
            }
            let code = run_flash_usb_raw_helper(&sock_for_client, &tok_for_client);
            assert_eq!(code, 1);
        });

        let aborted = AtomicBool::new(false);
        let outcome = unix_sock::serve_unix_stream_handshake_once_for_uid::<
            FlashUsbJob,
            FlashUsbOutcome,
        >(&guard, &token, &dummy_job, &aborted, self_uid, &mut |_| {})
        .unwrap()
        .expect("expected authenticated helper outcome");
        assert!(outcome.unwrap_err().contains("Cannot open ISO"));
        client_thread.join().unwrap();
        drop(guard);
        assert!(!dir_path.exists());
        let _ = UsbLayout::Gpt3Partition;
    }

    #[cfg(unix)]
    #[test]
    fn unix_stream_helper_observes_cancel_control_frame_and_eof_self_termination() {
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};

        // 1. Explicit bidirectional `{"cmd":"cancel","token":"..."}` frame from parent aborts helper in <500ms.
        let (guard, token) = unix_sock::UnixElevSocketGuard::create_fresh().unwrap();
        let sock_path = guard.sock_path.clone();
        let self_uid = unsafe { libc::geteuid() };
        let tok_client = token.clone();
        let helper_observed_cancel = Arc::new(AtomicBool::new(false));
        let helper_observed_clone = Arc::clone(&helper_observed_cancel);

        let client_handle = std::thread::spawn(move || {
            let stream = unix_sock::connect_unix_helper_socket(&sock_path).unwrap();
            run_authenticated_helper_stream_unix::<String, String, _>(
                stream,
                &tok_client,
                "cancel-test",
                |_job, cancel, on_prog| {
                    on_prog(HelperProgress {
                        progress: gfl_usb::WriteProgress {
                            bytes_done: 10,
                            bytes_total: 100,
                            current: "flashing".into(),
                        },
                        is_verify: false,
                    });
                    let deadline = Instant::now() + Duration::from_secs(3);
                    while Instant::now() < deadline {
                        if cancel.load(Ordering::SeqCst) {
                            helper_observed_clone.store(true, Ordering::SeqCst);
                            return Err("USB write cancelled by user".into());
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Ok("unexpectedly finished".into())
                },
            )
        });

        let aborted = Arc::new(AtomicBool::new(false));
        let aborted_cb = Arc::clone(&aborted);
        let start = Instant::now();
        let out = unix_sock::serve_unix_stream_handshake_once_for_uid::<String, String>(
            &guard,
            &token,
            &"dummy-job".to_string(),
            &aborted,
            self_uid,
            &mut |_wp| {
                // Trigger cancel right after first progress frame arrives!
                aborted_cb.store(true, Ordering::SeqCst);
            },
        )
        .unwrap();
        assert!(out.is_none());
        let code = client_handle.join().unwrap();
        assert!(
            helper_observed_cancel.load(Ordering::SeqCst),
            "helper must receive cancel frame and flip AtomicBool"
        );
        assert_ne!(code, 0);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "cancel propagation took too long: {:?}",
            start.elapsed()
        );

        // 2. Abrupt parent disconnect (EOF without cancel frame) also flips cancel in helper!
        let (s_parent, s_helper) = std::os::unix::net::UnixStream::pair().unwrap();
        let eof_observed = Arc::new(AtomicBool::new(false));
        let eof_clone = Arc::clone(&eof_observed);
        let tok2 = "fedcba9876543210fedcba9876543210".to_string();
        let tok2_client = tok2.clone();
        let helper2 = std::thread::spawn(move || {
            run_authenticated_helper_stream_unix::<String, String, _>(
                s_helper,
                &tok2_client,
                "eof-test",
                |_job, cancel, _on_prog| {
                    let deadline = Instant::now() + Duration::from_secs(3);
                    while Instant::now() < deadline {
                        if cancel.load(Ordering::SeqCst) {
                            eof_clone.store(true, Ordering::SeqCst);
                            return Err("cancelled on EOF".into());
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Ok("never".into())
                },
            )
        });
        {
            use std::io::{BufRead, BufReader, Write};
            let mut r = BufReader::new(s_parent.try_clone().unwrap());
            let mut hello = String::new();
            r.read_line(&mut hello).unwrap();
            assert!(verify_client_hello_line(hello.as_bytes(), &tok2));
            let mut req = serde_json::to_vec(&AuthenticatedStreamRequest {
                token: tok2.clone(),
                job: "job".to_string(),
            })
            .unwrap();
            req.push(b'\n');
            (&s_parent).write_all(&req).unwrap();
            // Immediately drop parent stream to simulate parent crash / SIGKILL -> EOF!
            drop(r);
            drop(s_parent);
        }
        let code2 = helper2.join().unwrap();
        assert!(
            eof_observed.load(Ordering::SeqCst),
            "helper must self-terminate when parent disconnects (EOF)"
        );
        assert_ne!(code2, 0);
    }

    #[test]
    fn all_real_catalog_distros_usb_ipc_requests_stay_well_under_safety_cap() {
        use gfl_schema::{
            ExperienceConfig, IdentityConfig, ImePreset, IsoSource, LocalizationConfig,
            MirrorSelection, NetworkConfig, OutputConfig, OutputMode, ProxyConfig, RegionProfile,
            SafetyMode, SoftwareSelection, TargetConfig, UserIntent, hash_password_sha512,
        };
        use std::path::PathBuf;

        let catalog = gfl_catalog::bundled_catalog();
        let pw_hash = hash_password_sha512("GflIpcRegression2026!").expect("hash password");
        let token = "0123456789abcdef0123456789abcdef".to_string();

        for distro in &catalog.distros {
            let intent = UserIntent {
                schema_version: 1,
                target: TargetConfig {
                    distro_id: distro.id.clone(),
                    safety_mode: SafetyMode::FullWipeUnattended,
                    include_live_entry: true,
                    target_disk_serial: None,
                },
                identity: IdentityConfig {
                    display_name: "Test User".into(),
                    username: "testuser".into(),
                    password_sha512: pw_hash.clone(),
                    hostname: "test-pc".into(),
                    auto_login: false,
                    ssh_authorized_keys: vec![],
                    enable_ssh_server: true,
                    git_name: None,
                    git_email: None,
                },
                localization: LocalizationConfig {
                    locale: "zh_CN.UTF-8".into(),
                    timezone: "Asia/Shanghai".into(),
                    keyboard_layout: "us".into(),
                    keyboard_variant: None,
                    region_profile: RegionProfile::Cn,
                },
                network: NetworkConfig {
                    wifi: None,
                    proxy: ProxyConfig::default(),
                },
                mirrors: MirrorSelection::default(),
                experience: ExperienceConfig {
                    ime_preset: ImePreset::Pinyin,
                    cjk_font_tuning: true,
                    auto_gpu_driver: true,
                    multimedia_codecs: true,
                    gaming_ready: true,
                    desktop_layout: gfl_schema::DesktopLayout::Windows,
                    zero_snap_experience: true,
                    dev_toolchain: true,
                    container_runtime: gfl_schema::ContainerRuntime::Docker,
                    ..Default::default()
                },
                software: SoftwareSelection::default(),
                output: OutputConfig {
                    mode: OutputMode::UsbUefi,
                    target_disk_id: Some("/dev/sdb".into()),
                    iso_source: IsoSource::default(),
                    bundle_offline_packages: true,
                    ..Default::default()
                },
            };

            let full_payload =
                gfl_adapter::generate_payload(&intent, &catalog).expect("generate USB payload");
            let slim_payload = full_payload.for_usb_flash();
            assert!(slim_payload.vm_seed_files.is_empty());
            let usb_req = AuthenticatedStreamRequest {
                token: token.clone(),
                job: FlashUsbJob {
                    disk_id: "/dev/sdb".into(),
                    iso_path: PathBuf::from("/tmp/distro.iso"),
                    payload: slim_payload,
                    allow_fixed_usb: false,
                    expected_size: Some(16 * 1024 * 1024 * 1024),
                    expected_serial: Some("SERIAL-USB".into()),
                    efi_binaries: None,
                    offline_cache_dir: None,
                    expected_iso_sha256: None,
                },
            };
            let usb_bytes = serde_json::to_vec(&usb_req).expect("serialize real FlashUsbJob");
            assert!(
                (usb_bytes.len() as u64) < MAX_FLASH_REQUEST_BYTES / 2,
                "distro `{}` real FlashUsbJob ({} bytes) exceeded half of {} MiB IPC cap",
                distro.id,
                usb_bytes.len(),
                MAX_FLASH_REQUEST_BYTES / (1024 * 1024)
            );
            let usb_decoded: AuthenticatedStreamRequest<FlashUsbJob> =
                serde_json::from_slice(&usb_bytes).expect("roundtrip real FlashUsbJob");
            assert_eq!(
                usb_decoded.job.payload.overlay_files,
                full_payload.overlay_files
            );
        }
    }
}
