//! Stage-0 `gfl-agent materialize-togo` live-boot materializer (`S0–S5`).
//!
//! Empirically proven on Hyper-V Gen 2 (`MicrosoftUEFICertificateAuthority` Secure Boot + vTPM):
//! - `S0`: cmdline guard (`bootstrap` unattended; `rescue` interactive `Type RESET`).
//! - `S1`: mathematical same-parent-disk + GPT Disk GUID + nonce lock; copies `P1` metadata &
//!   payload to RAM, then immediately unmounts `P1` (zero writes to real `P1` during `S2–S4`).
//! - `S2`: `mkfs.ext4 -F -m 1 -L GFL_ROOT -U <uuid> <P4>`.
//! - `S3`: kernel `overlayfs` (`minimal.<lang>.squashfs` + `minimal.squashfs`, NEVER `.standard`
//!   or `.live`) + `rsync -aHAX --numeric-ids` preserving POSIX capabilities.
//! - `S4`: `64 MiB` RAM loopback FAT32 `/run/gfl-efi-stage.img` mounted at `/mnt/togo-root/boot/efi`,
//!   `stage-payload`, `stage-vault` (without deleting `P3`!), 6-layer host isolation configs,
//!   offline chroot finalization (`chroot.rs`), clean unmount + `e2fsck -fn <P4>`.
//! - `S5`: mount real `P1`, atomically sync staged EFI binaries (zero `fbx64.efi`/`BOOTX64.CSV`),
//!   single atomic `rename` of `EFI/ubuntu/grub.cfg.new -> EFI/ubuntu/grub.cfg` + `fsync`,
//!   unmount, and `systemctl reboot --force`.

use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gfl_schema::{L2G_ROOT_VOLUME_LABEL, TargetPlanMeta};

use super::chroot::{run_s4_chroot, write_s4_static_files};
use super::verify::{
    S1VerifyInputs, confirm_interactive_rescue, parse_l2g_cmdline,
    prompt_interactive_rescue_password, select_squashfs_layers, verify_s1_pins,
};
use super::{L2gBootstrapFile, L2gCmdline, L2gNonceFile, L2gStage};
use crate::installer::{StagePayloadOptions, run_stage_payload, run_stage_vault};
#[cfg(unix)]
use crate::pam_unlock::TermiosEchoGuard;

const MATERIALIZE_LOG: &str = "/run/gfl-materialize.log";

fn open_materialize_log() -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    opts.open(MATERIALIZE_LOG)
}

fn open_tty_nonblocking(tty: &str) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    opts.open(tty)
}

pub(crate) fn mlog(msg: &str) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("[{secs}] [gfl-l2g] {msg}\n");
    if let Ok(mut f) = open_materialize_log() {
        let _ = f.write_all(line.as_bytes());
    }
    for tty in ["/dev/tty1", "/dev/ttyS0"] {
        if let Ok(mut f) = open_tty_nonblocking(tty) {
            let _ = f.write_all(line.as_bytes());
        }
    }
    let _ = std::io::stderr().write_all(line.as_bytes());
}

fn tty1_banner(step: u8, total: u8, msg: &str) {
    let line = format!("\n[GoForLinux Linux To Go] [{step}/{total}] {msg}\n");
    if let Ok(mut f) = open_tty_nonblocking("/dev/tty1") {
        let _ = f.write_all(line.as_bytes());
    }
}

#[cfg(unix)]
#[allow(clippy::useless_conversion)]
fn fs_used_bytes(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let cpath = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut st) };
    if rc != 0 {
        return None;
    }
    let blocks = u64::from(st.f_blocks);
    let bfree = u64::from(st.f_bfree);
    let frsize = u64::from(st.f_frsize);
    Some(blocks.saturating_sub(bfree).saturating_mul(frsize))
}

#[cfg(not(unix))]
fn fs_used_bytes(_path: &Path) -> Option<u64> {
    None
}

/// RAII 15-second progress heartbeat during `S3` `rsync` using `statvfs` (zero open FDs under
/// `/mnt/togo-root`, joins in `<10ms` on Drop even on `Err` so `umount` never hits `EBUSY`).
struct RsyncHeartbeatGuard {
    signal: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl RsyncHeartbeatGuard {
    fn start(target_root: PathBuf, started: Instant) -> Self {
        let signal = Arc::new((Mutex::new(false), Condvar::new()));
        let sig_bg = Arc::clone(&signal);
        let handle = std::thread::spawn(move || {
            let (lock, cvar) = &*sig_bg;
            let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*done {
                let (next, _) = cvar
                    .wait_timeout(done, Duration::from_secs(15))
                    .unwrap_or_else(|e| e.into_inner());
                done = next;
                if *done {
                    break;
                }
                let elapsed = started.elapsed().as_secs();
                if let Some(used) = fs_used_bytes(&target_root) {
                    let mib = used >> 20;
                    let gib = used as f64 / (1024.0 * 1024.0 * 1024.0);
                    mlog(&format!(
                        "S3_OVERLAY_RSYNC_PROGRESS elapsed_sec={elapsed} copied_mib={mib}"
                    ));
                    tty1_banner(
                        3,
                        5,
                        &format!(
                            "Copying Ubuntu 26.04 LTS system... {gib:.1} GiB copied ({elapsed}s elapsed)"
                        ),
                    );
                } else {
                    mlog(&format!("S3_OVERLAY_RSYNC_PROGRESS elapsed_sec={elapsed}"));
                }
            }
        });
        Self {
            signal,
            handle: Some(handle),
        }
    }
}

impl Drop for RsyncHeartbeatGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.signal;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cvar.notify_all();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub(super) fn run_checked(bin: &str, args: &[&str], env: &[(&str, &str)]) -> Result<(), String> {
    if let Ok(mut f) = open_materialize_log() {
        let _ = writeln!(f, "$ {bin} {}", args.join(" "));
        let _ = f.flush();
    }
    let mut cmd = Command::new(bin);
    cmd.args(args);
    for &(k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("spawn `{bin}` failed: {e}"))?;
    if let Ok(mut f) = open_materialize_log() {
        if !out.stdout.is_empty() {
            let _ = f.write_all(&out.stdout);
        }
        if !out.stderr.is_empty() {
            let _ = f.write_all(&out.stderr);
        }
    }
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail: String = stderr
            .chars()
            .rev()
            .take(400)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        return Err(format!(
            "`{bin} {}` failed ({}): {tail}",
            args.join(" "),
            out.status
        ));
    }
    Ok(())
}

pub(super) fn run_with_stdin(
    bin: &str,
    args: &[&str],
    env: &[(&str, &str)],
    stdin_data: &str,
) -> Result<(), String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for &(k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("spawn `{bin}` failed: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_data.as_bytes())
            .map_err(|e| format!("stdin write to `{bin}` failed: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("wait `{bin}` failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`{bin} {}` failed ({}): {}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn capture_first_line(bin: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("spawn `{bin}` failed: {e}"))?;
    if !out.status.success() {
        return Err(format!("`{bin} {}` failed", args.join(" ")));
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("empty output from `{bin} {}`", args.join(" ")))
}

struct MountGuard {
    path: PathBuf,
    active: bool,
}

impl MountGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn umount_now(&mut self) -> Result<(), String> {
        if self.active {
            self.active = false;
            run_checked("umount", &[&self.path.to_string_lossy()], &[])?;
        }
        Ok(())
    }
}

impl Drop for MountGuard {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            let _ = Command::new("umount")
                .arg(&self.path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn copy_dir_files(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("readdir {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            copy_dir_files(&p, &target)?;
        } else if entry.file_type().is_ok_and(|t| t.is_file()) {
            fs::copy(&p, &target)
                .map_err(|e| format!("copy {} -> {}: {e}", p.display(), target.display()))?;
        }
    }
    Ok(())
}

fn fsync_dir(dir: &Path) -> Result<(), String> {
    if let Ok(d) = File::open(dir)
        && let Err(e) = d.sync_all()
        && e.raw_os_error() != Some(22)
    {
        return Err(format!("fsync dir {}: {e}", dir.display()));
    }
    Ok(())
}

fn atomic_copy_synced(src: &Path, dst: &Path) -> Result<(), String> {
    let parent = dst
        .parent()
        .ok_or_else(|| format!("missing parent for {}", dst.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    let name = dst
        .file_name()
        .ok_or_else(|| format!("missing filename for {}", dst.display()))?
        .to_string_lossy();
    let tmp = parent.join(format!("{name}.tmp"));
    let data = fs::read(src).map_err(|e| format!("read {}: {e}", src.display()))?;
    {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)
            .map_err(|e| format!("create {}: {e}", tmp.display()))?;
        f.write_all(&data)
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("write/fsync {}: {e}", tmp.display()))?;
    }
    fs::rename(&tmp, dst)
        .map_err(|e| format!("rename {} -> {}: {e}", tmp.display(), dst.display()))?;
    fsync_dir(parent)
}

fn resolve_partuuid_dev(pu: &str) -> Result<PathBuf, String> {
    let link = PathBuf::from(format!("/dev/disk/by-partuuid/{pu}"));
    fs::canonicalize(&link)
        .map_err(|e| format!("FAIL_CLOSED: missing block device {}: {e}", link.display()))
}

fn shred_file_best_effort(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if !meta.file_type().is_file() {
        return;
    }
    if let Ok(mut f) = OpenOptions::new().write(true).open(path) {
        let len = meta.len() as usize;
        if len > 0 {
            let zeros = vec![0u8; len.min(64 * 1024)];
            let mut rem = len;
            while rem > 0 {
                let n = rem.min(zeros.len());
                if f.write_all(&zeros[..n]).is_err() {
                    break;
                }
                rem -= n;
            }
            let _ = f.sync_all();
        }
    }
    let _ = fs::remove_file(path);
}

/// Strictly AFTER `EFI/ubuntu/grub.cfg` is committed and synced in `S5`, shred Day-0 secrets
/// (`gfl/l2g-bootstrap.json` `$y$` hash and `gfl/payload/*-secrets.age` + `goforlinux-unlock`)
/// from unencrypted pocket FAT32 `P1` and atomically rewrite `gfl/payload/manifest.json` so
/// future Offline Rescue succeeds cleanly while keeping zero permanent secrets on `P1`.
pub(crate) fn shred_p1_bootstrap_secrets(p1_mount: &Path) -> Result<(), String> {
    shred_file_best_effort(&p1_mount.join("gfl/l2g-bootstrap.json"));
    let payload_dir = p1_mount.join("gfl/payload");
    if let Ok(rd) = fs::read_dir(&payload_dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with("secrets.age") || name.ends_with("goforlinux-unlock") {
                shred_file_best_effort(&entry.path());
            }
        }
    }
    let manifest_path = payload_dir.join("manifest.json");
    if manifest_path.is_file() {
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
        let mut entries: Vec<serde_json::Value> = serde_json::from_str(&raw)
            .map_err(|e| format!("parse {}: {e}", manifest_path.display()))?;
        entries.retain(|e| {
            let dest = e.get("dest").and_then(|v| v.as_str()).unwrap_or("");
            !dest.ends_with("/secrets.age") && !dest.ends_with("/goforlinux-unlock")
        });
        let updated = serde_json::to_vec_pretty(&entries)
            .map_err(|e| format!("serialize filtered manifest.json: {e}"))?;
        let tmp = payload_dir.join("manifest.json.tmp");
        {
            let mut f = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&tmp)
                .map_err(|e| format!("create {}: {e}", tmp.display()))?;
            f.write_all(&updated)
                .and_then(|_| f.sync_all())
                .map_err(|e| format!("write/fsync {}: {e}", tmp.display()))?;
        }
        fs::rename(&tmp, &manifest_path).map_err(|e| {
            format!(
                "rename {} -> {}: {e}",
                tmp.display(),
                manifest_path.display()
            )
        })?;
        fsync_dir(&payload_dir)?;
    }
    let _ = fsync_dir(&p1_mount.join("gfl"));
    Ok(())
}

pub(super) struct VerifiedS1 {
    pub(super) p1_dev: PathBuf,
    pub(super) p2_dev: PathBuf,
    pub(super) p3_dev: PathBuf,
    pub(super) p4_dev: PathBuf,
    pub(super) p1_vfat_uuid: String,
    pub(super) root_fs_uuid: String,
    pub(super) password_hash: String,
    pub(super) meta: TargetPlanMeta,
    pub(super) staged_payload_dir: PathBuf,
}

fn prompt_tty_rescue_password(username: &str) -> Result<String, String> {
    let tty_file = OpenOptions::new()
        .read(true)
        .open("/dev/tty1")
        .map_err(|e| format!("open /dev/tty1 for rescue password: {e}"))?;
    #[cfg(unix)]
    let _echo_guard = {
        use std::os::unix::io::AsRawFd;
        TermiosEchoGuard::disable_echo_if_tty(tty_file.as_raw_fd())
    };
    let mut tty_r = BufReader::new(tty_file);
    let mut tty_w = OpenOptions::new()
        .write(true)
        .open("/dev/tty1")
        .map_err(|e| format!("open /dev/tty1 for rescue password prompt: {e}"))?;
    prompt_interactive_rescue_password(&mut tty_r, &mut tty_w, username)
}

fn run_s1_verify(cmdline: &L2gCmdline) -> Result<VerifiedS1, String> {
    let _ = Command::new("udevadm")
        .args(["settle", "--timeout=15"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    let p1_dev = resolve_partuuid_dev(&cmdline.p1)?;
    let p2_dev = resolve_partuuid_dev(&cmdline.p2)?;
    let p3_dev = resolve_partuuid_dev(&cmdline.p3)?;
    let p4_dev = resolve_partuuid_dev(&cmdline.p4)?;

    let pk1 = capture_first_line("lsblk", &["-no", "PKNAME", &p1_dev.to_string_lossy()])?;
    let pk2 = capture_first_line("lsblk", &["-no", "PKNAME", &p2_dev.to_string_lossy()])?;
    let pk3 = capture_first_line("lsblk", &["-no", "PKNAME", &p3_dev.to_string_lossy()])?;
    let pk4 = capture_first_line("lsblk", &["-no", "PKNAME", &p4_dev.to_string_lossy()])?;

    let parent_dev = format!("/dev/{pk1}");
    let actual_guid = capture_first_line("blkid", &["-s", "PTUUID", "-o", "value", &parent_dev])?;
    let p1_vfat_uuid = capture_first_line(
        "blkid",
        &["-s", "UUID", "-o", "value", &p1_dev.to_string_lossy()],
    )?;

    let p1_ro = PathBuf::from("/run/gfl-p1-ro");
    let ram_payload = PathBuf::from("/run/gfl-l2g-payload");
    fs::create_dir_all(&p1_ro).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&ram_payload);
    run_checked(
        "mount",
        &[
            "-o",
            "ro,nosuid,nodev,noexec",
            &p1_dev.to_string_lossy(),
            &p1_ro.to_string_lossy(),
        ],
        &[],
    )?;
    let mut p1_guard = MountGuard::new(p1_ro.clone());

    let nonce_raw = fs::read_to_string(p1_ro.join("gfl/l2g-nonce.json"))
        .map_err(|e| format!("FAIL_CLOSED: read P1 gfl/l2g-nonce.json: {e}"))?;
    let boot_path = p1_ro.join("gfl/l2g-bootstrap.json");
    let boot_raw = if boot_path.is_file() {
        Some(
            fs::read_to_string(&boot_path)
                .map_err(|e| format!("FAIL_CLOSED: read P1 gfl/l2g-bootstrap.json: {e}"))?,
        )
    } else {
        None
    };
    let meta_raw = fs::read_to_string(p1_ro.join("gfl/payload/00-plan-meta.json"))
        .map_err(|e| format!("FAIL_CLOSED: read P1 gfl/payload/00-plan-meta.json: {e}"))?;
    copy_dir_files(&p1_ro.join("gfl/payload"), &ram_payload)?;
    p1_guard.umount_now()?;

    let nonce_file: L2gNonceFile = serde_json::from_str(&nonce_raw)
        .map_err(|e| format!("FAIL_CLOSED: parse l2g-nonce.json: {e}"))?;
    let bootstrap: Option<L2gBootstrapFile> = match boot_raw {
        Some(raw) => Some(
            serde_json::from_str(&raw)
                .map_err(|e| format!("FAIL_CLOSED: parse l2g-bootstrap.json: {e}"))?,
        ),
        None => None,
    };
    let meta: TargetPlanMeta = serde_json::from_str(&meta_raw)
        .map_err(|e| format!("FAIL_CLOSED: parse 00-plan-meta.json: {e}"))?;

    let rescue_pw_hash = if bootstrap.is_none() && cmdline.stage == L2gStage::Rescue {
        Some(prompt_tty_rescue_password(&meta.username)?)
    } else {
        None
    };

    let (root_fs_uuid, password_hash) = verify_s1_pins(&S1VerifyInputs {
        cmdline,
        parent_disks: [&pk1, &pk2, &pk3, &pk4],
        actual_disk_guid: &actual_guid,
        p1_vfat_uuid: &p1_vfat_uuid,
        meta: &meta,
        nonce_file: &nonce_file,
        bootstrap_file: bootstrap.as_ref(),
        rescue_password_hash: rescue_pw_hash.as_deref(),
    })?;

    mlog(&format!(
        "S1_TOPOLOGY_VERIFIED parent={parent_dev} guid={actual_guid} p1_uuid={p1_vfat_uuid}"
    ));
    Ok(VerifiedS1 {
        p1_dev,
        p2_dev,
        p3_dev,
        p4_dev,
        p1_vfat_uuid,
        root_fs_uuid,
        password_hash,
        meta,
        staged_payload_dir: ram_payload,
    })
}

/// Entrypoint for `gfl-agent materialize-togo`.
pub fn run_materialize_togo(cmdline_path: &Path) -> Result<(), String> {
    let raw_cmdline = fs::read_to_string(cmdline_path)
        .map_err(|e| format!("read {}: {e}", cmdline_path.display()))?;
    let Some(cmdline) = parse_l2g_cmdline(&raw_cmdline)? else {
        mlog("S0_NOT_L2G_BOOTSTRAP_EXITING_CLEANLY");
        return Ok(());
    };
    mlog(&format!("S0_ENTER stage={:?}", cmdline.stage));

    if cmdline.stage == L2gStage::Rescue {
        let mut tty_r = OpenOptions::new()
            .read(true)
            .open("/dev/tty1")
            .map(BufReader::new)
            .map_err(|e| format!("open /dev/tty1 for rescue prompt: {e}"))?;
        let mut tty_w = OpenOptions::new()
            .write(true)
            .open("/dev/tty1")
            .map_err(|e| format!("open /dev/tty1 for rescue output: {e}"))?;
        if !confirm_interactive_rescue(&mut tty_r, &mut tty_w)? {
            mlog("S0_RESCUE_CANCELLED_BY_USER");
            return Ok(());
        }
        mlog("S0_RESCUE_CONFIRMED_BY_USER");
    }

    let _ = Command::new("systemctl")
        .args([
            "stop",
            "gdm",
            "gdm3",
            "snap.ubuntu-desktop-bootstrap.subiquity-server.service",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    tty1_banner(
        1,
        5,
        "Verifying portable USB SSD identity and partition safety...",
    );
    let s1 = run_s1_verify(&cmdline)?;

    // S2: Format ONLY pinned P4 (`GFL_ROOT`).
    tty1_banner(2, 5, "Formatting Ubuntu system partition (GFL_ROOT)...");
    mlog(&format!(
        "S2_FORMATTING_P4 dev={} uuid={}",
        s1.p4_dev.display(),
        s1.root_fs_uuid
    ));
    run_checked(
        "mkfs.ext4",
        &[
            "-F",
            "-q",
            "-E",
            "nodiscard",
            "-m",
            "1",
            "-L",
            L2G_ROOT_VOLUME_LABEL,
            "-U",
            &s1.root_fs_uuid,
            &s1.p4_dev.to_string_lossy(),
        ],
        &[],
    )?;
    let target_root = PathBuf::from("/mnt/togo-root");
    fs::create_dir_all(&target_root).map_err(|e| e.to_string())?;
    run_checked(
        "mount",
        &[
            "-o",
            "noatime,noinit_itable",
            &s1.p4_dev.to_string_lossy(),
            &target_root.to_string_lossy(),
        ],
        &[],
    )?;
    let mut root_guard = MountGuard::new(target_root.clone());
    mlog("S2_P4_MOUNTED");

    // S3: Kernel OverlayFS extract (`minimal.squashfs` + matching `minimal.<lang>.squashfs`).
    tty1_banner(
        3,
        5,
        "Copying Ubuntu 26.04 LTS system (~2-3 minutes, do not unplug)...",
    );
    mlog("S3_MOUNT_SQUASHFS");
    let mut _iso_guard: Option<MountGuard> = None;
    let iso_mnt = if Path::new("/cdrom/casper/minimal.squashfs").is_file() {
        PathBuf::from("/cdrom")
    } else {
        let p = PathBuf::from("/run/gfl-p2-iso");
        fs::create_dir_all(&p).map_err(|e| e.to_string())?;
        run_checked(
            "mount",
            &[
                "-o",
                "ro",
                &s1.p2_dev.to_string_lossy(),
                &p.to_string_lossy(),
            ],
            &[],
        )?;
        _iso_guard = Some(MountGuard::new(p.clone()));
        p
    };

    let layers = select_squashfs_layers(&iso_mnt.join("casper"), &s1.meta.locale)?;
    let sq_min_mp = PathBuf::from("/run/gfl-sq-min");
    let sq_lang_mp = PathBuf::from("/run/gfl-sq-lang");
    let merged_mp = PathBuf::from("/run/gfl-merged");
    fs::create_dir_all(&sq_min_mp).map_err(|e| e.to_string())?;
    fs::create_dir_all(&merged_mp).map_err(|e| e.to_string())?;

    run_checked(
        "mount",
        &[
            "-t",
            "squashfs",
            "-o",
            "ro,loop",
            &layers[0].to_string_lossy(),
            &sq_min_mp.to_string_lossy(),
        ],
        &[],
    )?;
    let mut sq_min_guard = MountGuard::new(sq_min_mp.clone());

    let mut sq_lang_guard: Option<MountGuard> = None;
    if let Some(lang_sqfs) = layers.get(1) {
        fs::create_dir_all(&sq_lang_mp).map_err(|e| e.to_string())?;
        run_checked(
            "mount",
            &[
                "-t",
                "squashfs",
                "-o",
                "ro,loop",
                &lang_sqfs.to_string_lossy(),
                &sq_lang_mp.to_string_lossy(),
            ],
            &[],
        )?;
        sq_lang_guard = Some(MountGuard::new(sq_lang_mp.clone()));
        let lower_opt = format!(
            "ro,xino=off,lowerdir={}:{}",
            sq_lang_mp.display(),
            sq_min_mp.display()
        );
        run_checked(
            "mount",
            &[
                "-t",
                "overlay",
                "-o",
                &lower_opt,
                "overlay",
                &merged_mp.to_string_lossy(),
            ],
            &[],
        )?;
        mlog("S3_MOUNT_OVERLAY");
    } else {
        run_checked(
            "mount",
            &[
                "--bind",
                &sq_min_mp.to_string_lossy(),
                &merged_mp.to_string_lossy(),
            ],
            &[],
        )?;
    }
    let mut merged_guard = MountGuard::new(merged_mp.clone());

    let t0 = Instant::now();
    mlog("S3_OVERLAY_RSYNC_START");
    {
        let _heartbeat = RsyncHeartbeatGuard::start(target_root.clone(), t0);
        run_checked(
            "rsync",
            &[
                "-aHAX",
                "--numeric-ids",
                &format!("{}/", merged_mp.display()),
                &format!("{}/", target_root.display()),
            ],
            &[],
        )?;
    }
    merged_guard.umount_now()?;
    if let Some(mut lg) = sq_lang_guard {
        lg.umount_now()?;
    }
    sq_min_guard.umount_now()?;
    mlog(&format!(
        "S3_OVERLAY_RSYNC_DONE elapsed_sec={}",
        t0.elapsed().as_secs()
    ));

    // S4: Offline chroot finalize using a 64 MiB RAM loopback FAT32 /boot/efi staging image.
    tty1_banner(
        4,
        5,
        "Configuring portable bootloader, drivers, and host isolation...",
    );
    let efi_stage_img = PathBuf::from("/run/gfl-efi-stage.img");
    run_checked(
        "truncate",
        &["-s", "64M", &efi_stage_img.to_string_lossy()],
        &[],
    )?;
    run_checked(
        "mkfs.vfat",
        &[
            "-F",
            "32",
            "-n",
            "GFLSTAGE",
            &efi_stage_img.to_string_lossy(),
        ],
        &[],
    )?;
    let target_efi_mp = target_root.join("boot/efi");
    fs::create_dir_all(&target_efi_mp).map_err(|e| e.to_string())?;
    run_checked(
        "mount",
        &[
            "-o",
            "loop",
            &efi_stage_img.to_string_lossy(),
            &target_efi_mp.to_string_lossy(),
        ],
        &[],
    )?;
    let mut efi_stage_guard = MountGuard::new(target_efi_mp.clone());

    run_stage_payload(&StagePayloadOptions {
        from_dir: Some(s1.staged_payload_dir.clone()),
        target_root: target_root.clone(),
        cdrom_dir: iso_mnt.clone(),
        by_label_dir: PathBuf::from("/dev/disk/by-label"),
        mount_dir: PathBuf::from("/run/gfl-cidata"),
        skip_host_probes: true,
    })?;
    let p3_ro = PathBuf::from("/run/gfl-p3-ro");
    fs::create_dir_all(&p3_ro).map_err(|e| e.to_string())?;
    run_checked(
        "mount",
        &[
            "-o",
            "ro,nosuid,nodev,noexec",
            &s1.p3_dev.to_string_lossy(),
            &p3_ro.to_string_lossy(),
        ],
        &[],
    )?;
    let mut p3_guard = MountGuard::new(p3_ro.clone());
    run_stage_vault(
        Some(&p3_ro),
        &target_root.join("var/lib/gfl/staging"),
        Path::new("/dev/disk/by-label"),
        Path::new("/run/gfl-vault-stage"),
        Some(&target_root.join("usr/local/lib/goforlinux/plan-meta.json")),
    )?;
    p3_guard.umount_now()?;

    write_s4_static_files(&target_root, &s1, &cmdline)?;

    let dev_mp = target_root.join("dev");
    let pts_mp = target_root.join("dev/pts");
    let proc_mp = target_root.join("proc");
    let sys_mp = target_root.join("sys");
    let run_mp = target_root.join("run");
    let pool_mp = target_root.join("run/cdrom-pool");

    run_checked("mount", &["--bind", "/dev", &dev_mp.to_string_lossy()], &[])?;
    let mut dev_guard = MountGuard::new(dev_mp);
    run_checked(
        "mount",
        &["--bind", "/dev/pts", &pts_mp.to_string_lossy()],
        &[],
    )?;
    let mut pts_guard = MountGuard::new(pts_mp);
    run_checked(
        "mount",
        &["-t", "proc", "proc", &proc_mp.to_string_lossy()],
        &[],
    )?;
    let mut proc_guard = MountGuard::new(proc_mp);
    run_checked(
        "mount",
        &["-t", "sysfs", "sysfs", &sys_mp.to_string_lossy()],
        &[],
    )?;
    let mut sys_guard = MountGuard::new(sys_mp);
    run_checked("mount", &["--bind", "/run", &run_mp.to_string_lossy()], &[])?;
    let mut run_guard = MountGuard::new(run_mp);
    fs::create_dir_all(&pool_mp).map_err(|e| e.to_string())?;
    run_checked(
        "mount",
        &[
            "--bind",
            &iso_mnt.join("pool").to_string_lossy(),
            &pool_mp.to_string_lossy(),
        ],
        &[],
    )?;
    let mut pool_guard = MountGuard::new(pool_mp);

    run_s4_chroot(&target_root, &s1)?;

    for req_file in [
        target_root.join("boot/grub/grub.cfg"),
        target_root.join("boot/efi/EFI/ubuntu/grub.cfg"),
        target_root.join("boot/efi/EFI/BOOT/BOOTX64.EFI"),
    ] {
        if fs::metadata(&req_file).map(|m| m.len()).unwrap_or(0) == 0 {
            return Err(format!(
                "FAIL_CLOSED: missing or empty S4 boot artifact {}",
                req_file.display()
            ));
        }
    }
    for forbidden in [
        target_root.join("boot/efi/EFI/BOOT/fbx64.efi"),
        target_root.join("boot/efi/EFI/ubuntu/fbx64.efi"),
        target_root.join("boot/efi/EFI/ubuntu/BOOTX64.CSV"),
    ] {
        if forbidden.exists() {
            return Err(format!(
                "FAIL_CLOSED: forbidden NVRAM fallback file present: {}",
                forbidden.display()
            ));
        }
    }

    let efi_ready = PathBuf::from("/run/gfl-efi-ready/EFI");
    let _ = fs::remove_dir_all("/run/gfl-efi-ready");
    copy_dir_files(&target_root.join("boot/efi/EFI"), &efi_ready)?;

    pool_guard.umount_now()?;
    run_guard.umount_now()?;
    sys_guard.umount_now()?;
    proc_guard.umount_now()?;
    pts_guard.umount_now()?;
    dev_guard.umount_now()?;
    efi_stage_guard.umount_now()?;
    let _ = fs::remove_file(&efi_stage_img);
    let _ = Command::new("sync").status();
    root_guard.umount_now()?;

    run_checked("e2fsck", &["-fn", &s1.p4_dev.to_string_lossy()], &[])?;
    mlog("S4_E2FSCK_CLEAN_ZERO_ERRORS");

    // S5: Atomic Boot Pivot — ONLY write to real P1, finishing with ONE atomic rename!
    tty1_banner(
        5,
        5,
        "Finalizing Secure Boot partition and rebooting into Ubuntu...",
    );
    let p1_commit = PathBuf::from("/run/gfl-p1-commit");
    fs::create_dir_all(&p1_commit).map_err(|e| e.to_string())?;
    run_checked(
        "mount",
        &[&s1.p1_dev.to_string_lossy(), &p1_commit.to_string_lossy()],
        &[],
    )?;
    let mut p1_commit_guard = MountGuard::new(p1_commit.clone());

    for rel in [
        "BOOT/BOOTX64.EFI",
        "BOOT/mmx64.efi",
        "BOOT/grubx64.efi",
        "ubuntu/shimx64.efi",
        "ubuntu/mmx64.efi",
        "ubuntu/grubx64.efi",
    ] {
        let src = efi_ready.join(rel);
        if src.is_file() {
            atomic_copy_synced(&src, &p1_commit.join("EFI").join(rel))?;
        }
    }
    for bad in [
        "EFI/BOOT/fbx64.efi",
        "EFI/ubuntu/fbx64.efi",
        "EFI/ubuntu/BOOTX64.CSV",
    ] {
        let _ = fs::remove_file(p1_commit.join(bad));
    }
    atomic_copy_synced(
        &efi_ready.join("ubuntu/grub.cfg"),
        &p1_commit.join("EFI/ubuntu/grub.cfg"),
    )?;
    let _ = Command::new("sync").status();

    // STRICT ORDERING INVARIANT: ONLY AFTER `EFI/ubuntu/grub.cfg` is durable and synced on P1,
    // shred Day-0 `$y$` password hash and `secrets.age` from unencrypted FAT32 P1!
    shred_p1_bootstrap_secrets(&p1_commit)?;
    let _ = Command::new("sync").status();
    p1_commit_guard.umount_now()?;

    mlog("S5_ATOMIC_PIVOT_COMMITTED_REBOOTING");
    let _ = Command::new("systemctl")
        .args(["reboot", "--force"])
        .status();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_s5_p1_shred_removes_bootstrap_and_secrets_and_keeps_rescue_stage_payload_valid() {
        let tmp = tempfile::tempdir().unwrap();
        let p1 = tmp.path().join("p1");
        let payload = p1.join("gfl/payload");
        fs::create_dir_all(&payload).unwrap();
        fs::write(
            p1.join("gfl/l2g-bootstrap.json"),
            r#"{"password_hash":"$y$secret"}"#,
        )
        .unwrap();
        fs::write(payload.join("00-plan-meta.json"), r#"{"linux_to_go":true}"#).unwrap();
        fs::write(payload.join("10-secrets.age"), b"GFLSEC01secret-bytes").unwrap();
        fs::write(payload.join("11-goforlinux-unlock"), b"Name: unlock\n").unwrap();
        fs::write(
            payload.join("manifest.json"),
            serde_json::to_vec_pretty(&serde_json::json!([
                {"staged": "00-plan-meta.json", "dest": "/usr/local/lib/goforlinux/plan-meta.json", "mode": 420},
                {"staged": "10-secrets.age", "dest": "/var/lib/gfl/staging/secrets.age", "mode": 384},
                {"staged": "11-goforlinux-unlock", "dest": "/usr/share/pam-configs/goforlinux-unlock", "mode": 420}
            ]))
            .unwrap(),
        )
        .unwrap();

        shred_p1_bootstrap_secrets(&p1).unwrap();

        assert!(!p1.join("gfl/l2g-bootstrap.json").exists());
        assert!(!payload.join("10-secrets.age").exists());
        assert!(!payload.join("11-goforlinux-unlock").exists());
        assert!(payload.join("00-plan-meta.json").is_file());

        // Simulate future Offline Rescue running `run_stage_payload` against post-S5 P1 payload!
        let rescue_target = tmp.path().join("rescue-root");
        run_stage_payload(&StagePayloadOptions {
            from_dir: Some(payload),
            target_root: rescue_target.clone(),
            cdrom_dir: tmp.path().join("cdrom"),
            by_label_dir: tmp.path().join("by-label"),
            mount_dir: tmp.path().join("mnt"),
            skip_host_probes: true,
        })
        .expect("future Offline Rescue run_stage_payload must succeed cleanly after post-S5 shred");
        assert!(
            rescue_target
                .join("usr/local/lib/goforlinux/plan-meta.json")
                .is_file()
        );
        assert!(
            !rescue_target
                .join("var/lib/gfl/staging/secrets.age")
                .exists()
        );
        assert!(
            !rescue_target
                .join("usr/share/pam-configs/goforlinux-unlock")
                .exists()
        );
    }
}
