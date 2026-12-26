//! Target-side installer-stage orchestration (`gfl-agent live-boot`, `ks-pre`,
//! `cache-mount`, `cache-umount`, `stage-payload`).
//!
//! Replaces 440+ lines of brittle inline POSIX/Bash scripts previously embedded inside
//! `crates/gfl-adapter/src/{fedora.rs,fedora_atomic.rs,ubuntu.rs}` with compiled,
//! strongly-typed, unit-tested Rust.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::storage_guard::{
    StorageGuardConfig, apply_fedora_kickstart, discover_qualifying_internal_disks,
};
use crate::sys::{
    command_exists, find_mounted_subdir_with_file, find_mounted_ventoy_cache_dir,
    find_ventoy_data_block_device, is_valid_offline_cache_dir, join_root, write_file_mode,
};

/// Conflicting Kickstart top-level directives stripped from upstream `interactive-defaults.ks`
/// because GoForLinux emits authoritative user-chosen replacements.
const CONFLICTING_KS_COMMANDS: &[&str] = &[
    "graphical",
    "text",
    "cmdline",
    "lang",
    "keyboard",
    "timezone",
    "rootpw",
    "user",
    "network",
    "firstboot",
    "reboot",
    "poweroff",
    "halt",
    "shutdown",
    "zerombr",
    "clearpart",
    "autopart",
    "ignoredisk",
    "part",
    "reqpart",
    "bootloader",
    "volgroup",
    "logvol",
    "btrfs",
    "raid",
    "mount",
    "nvdimm",
];

const LIVE_IMAGE_CANDIDATES: &[&str] = &[
    "/run/initramfs/live/LiveOS/squashfs.img",
    "/run/initramfs/live/LiveOS/rootfs.img",
    "/run/initramfs/squashed.img",
    "/run/initramfs/rootfs.img",
];

const CACHE_DIR_CANDIDATES: &[&str] = &[
    "/run/initramfs/live/gfl/cache",
    "/run/install/repo/gfl/cache",
    "/run/install/source/gfl/cache",
    "/cdrom/gfl/cache",
    "/isodevice/gfl/cache",
    "/mnt/ventoy/gfl/cache",
];

const VENTOY_CACHE_STAGE_MP: &str = "/run/gfl-ventoy-cache-src";

const LIVE_DM_MODULES: &[&str] = &[
    "raid0",
    "raid1",
    "raid5",
    "raid6",
    "raid456",
    "raid10",
    "dm-mod",
    "dm-zero",
    "dm-mirror",
    "dm-snapshot",
    "dm-multipath",
    "dm-round-robin",
    "vfat",
    "dm-crypt",
    "cbc",
    "sha256",
    "lrw",
    "xts",
];

/// Entry in `gfl/payload/manifest.json` consumed by `gfl-agent stage-payload`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedPayloadEntry {
    pub staged: String,
    pub dest: String,
    pub mode: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KsPreMode {
    Live,
    Atomic,
}

#[derive(Debug, Clone)]
pub struct KsPreOptions {
    pub mode: KsPreMode,
    pub wipe: bool,
    pub ks_tmp_dir: PathBuf,
    pub rootfsbase: PathBuf,
    pub orig_ks: PathBuf,
    pub install_repo: PathBuf,
    pub post_scripts_dir: PathBuf,
    pub guard_cfg: StorageGuardConfig,
}

/// Optional CLI/environment path overrides for [`KsPreOptions::from_args`].
#[derive(Debug, Clone, Default)]
pub struct KsPrePathOverrides {
    pub ks_tmp_dir: Option<PathBuf>,
    pub rootfsbase: Option<PathBuf>,
    pub orig_ks: Option<PathBuf>,
    pub install_repo: Option<PathBuf>,
    pub post_scripts_dir: Option<PathBuf>,
}

impl KsPreOptions {
    pub fn from_args(
        mode: KsPreMode,
        wipe: bool,
        overrides: KsPrePathOverrides,
        guard_cfg: StorageGuardConfig,
    ) -> Self {
        Self {
            mode,
            wipe,
            ks_tmp_dir: overrides
                .ks_tmp_dir
                .or_else(|| env::var_os("GFL_KS_TMP_DIR").map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("/tmp")),
            rootfsbase: overrides
                .rootfsbase
                .or_else(|| env::var_os("GFL_ROOTFSBASE").map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("/run/rootfsbase")),
            orig_ks: overrides
                .orig_ks
                .or_else(|| env::var_os("GFL_ORIG_KS").map(PathBuf::from))
                .unwrap_or_else(|| {
                    PathBuf::from("/usr/share/anaconda/gfl-orig-interactive-defaults.ks")
                }),
            install_repo: overrides
                .install_repo
                .or_else(|| env::var_os("GFL_INSTALL_REPO").map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("/run/install/repo")),
            post_scripts_dir: overrides
                .post_scripts_dir
                .or_else(|| env::var_os("GFL_ANACONDA_POST_SCRIPTS").map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("/usr/share/anaconda/post-scripts")),
            guard_cfg,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LiveBootOptions {
    pub root_prefix: PathBuf,
    pub run_anaconda: bool,
    pub guard_cfg: StorageGuardConfig,
}

#[derive(Debug, Clone)]
pub struct StagePayloadOptions {
    pub from_dir: Option<PathBuf>,
    pub ventoy_subdir: Option<String>,
    pub target_root: PathBuf,
    pub cdrom_dir: PathBuf,
    pub by_label_dir: PathBuf,
    pub mount_dir: PathBuf,
    pub skip_host_probes: bool,
}

struct TempMountGuard {
    path: PathBuf,
    active: bool,
}

impl TempMountGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }
}

impl Drop for TempMountGuard {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            let _ = Command::new("umount")
                .arg(&self.path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = fs::remove_dir(&self.path);
        }
    }
}

fn ensure_dir_0755(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

fn ensure_parent_chain_0755(root: &Path, dest_path: &Path) -> std::io::Result<()> {
    ensure_parent_chain_for_file(root, dest_path, 0o644)
}

fn ensure_parent_chain_for_file(
    _root: &Path,
    dest_path: &Path,
    _entry_mode: u32,
) -> std::io::Result<()> {
    if let Some(parent) = dest_path.parent() {
        #[cfg(unix)]
        let mut missing_dirs: Vec<PathBuf> = Vec::new();
        #[cfg(unix)]
        {
            let mut cur = parent;
            while cur != _root && cur.starts_with(_root) && !cur.exists() {
                missing_dirs.push(cur.to_path_buf());
                match cur.parent() {
                    Some(p) => cur = p,
                    None => break,
                }
            }
        }
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        if _entry_mode & 0o004 != 0 {
            use std::os::unix::fs::PermissionsExt;
            // Only set 0755 on directories we just created (countering `umask 077` during
            // installer staging), never widening pre-existing restricted directories such as
            // `0700 /etc/NetworkManager/system-connections`.
            for dir in &missing_dirs {
                let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 1. `gfl-agent live-boot` (Fedora Live Boot Orchestrator & Unattended Runner)
// ---------------------------------------------------------------------------

/// Parse `/etc/system-release` (e.g. `Fedora Linux release 45 (KDE Plasma Desktop Edition)`)
/// into `(ANACONDA_PRODUCTNAME, ANACONDA_PRODUCTVERSION)`.
pub fn parse_system_release(raw: &str) -> (Option<String>, Option<String>) {
    let first_line = raw.lines().next().unwrap_or("").trim();
    if first_line.is_empty() {
        return (None, None);
    }
    let name = first_line
        .split("release")
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let version = first_line.split_whitespace().find_map(|tok| {
        let cleaned = tok.trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
        if !cleaned.is_empty() && cleaned.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            Some(cleaned.to_string())
        } else {
            None
        }
    });
    (name, version)
}

/// Transform a GoForLinux Kickstart into an unattended `liveimg` TUI Kickstart.
pub fn build_unattended_live_kickstart(src_ks: &str, live_img_path: &Path) -> String {
    let mut out = String::with_capacity(src_ks.len() + 128);
    out.push_str(&format!(
        "liveimg --url=file://{}\n",
        live_img_path.display()
    ));
    for line in src_ks.lines() {
        if line == "graphical" {
            out.push_str("text\n");
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn live_log_line(log_path: &Path, msg: &str) {
    if let Some(p) = log_path.parent() {
        let _ = fs::create_dir_all(p);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(f, "[GoForLinux] {msg}");
    }
    eprintln!("[GoForLinux] {msg}");
}

fn write_console_notice(sandboxed: bool, msg: &str) {
    eprintln!("[GoForLinux] {msg}");
    if !sandboxed && let Ok(mut f) = OpenOptions::new().write(true).open("/dev/console") {
        let _ = writeln!(f, "[GoForLinux] {msg}");
    }
}

pub fn run_live_boot(opts: &LiveBootOptions) -> Result<(), String> {
    if opts.run_anaconda {
        return run_live_boot_anaconda(opts);
    }
    let sandboxed = !opts.root_prefix.as_os_str().is_empty();
    let done_marker = join_root(&opts.root_prefix, "/run/gfl-live-boot.done");
    if done_marker.exists() {
        return Ok(());
    }
    write_file_mode(&done_marker, b"1\n", 0o644)
        .map_err(|e| format!("write {}: {e}", done_marker.display()))?;

    let ks_path = join_root(
        &opts.root_prefix,
        "/usr/share/anaconda/interactive-defaults.ks",
    );
    let ks_raw = fs::read_to_string(&ks_path).unwrap_or_default();
    let wants_wipe = ks_raw
        .lines()
        .any(|l| l.trim() == "# GFL_INSTALL_MODE=wipe");

    let approved_unattended = if wants_wipe {
        let qualifying = discover_qualifying_internal_disks(&opts.guard_cfg);
        qualifying.len() == 1
    } else {
        false
    };

    if approved_unattended {
        write_console_notice(
            sandboxed,
            "Full Wipe single-disk approved; starting unattended Fedora Live installation.",
        );
        let run_systemd = join_root(&opts.root_prefix, "/run/systemd/system");
        ensure_dir_0755(&run_systemd)
            .map_err(|e| format!("create {}: {e}", run_systemd.display()))?;

        #[cfg(unix)]
        {
            let dm_mask = run_systemd.join("display-manager.service");
            let _ = fs::remove_file(&dm_mask);
            std::os::unix::fs::symlink("/dev/null", &dm_mask)
                .map_err(|e| format!("mask {}: {e}", dm_mask.display()))?;
        }

        let unit_body = "\
[Unit]
Description=GoForLinux Unattended Fedora Live Installation
After=multi-user.target dbus-broker.service udisks2.service NetworkManager.service
Wants=dbus-broker.service udisks2.service
Conflicts=display-manager.service plasmalogin.service sddm.service gdm.service

[Service]
Type=oneshot
TimeoutStartSec=0
StandardOutput=journal+console
StandardError=journal+console
ExecStart=/usr/local/bin/gfl-agent live-boot --run-anaconda
";
        write_file_mode(
            &run_systemd.join("goforlinux-autoinstall.service"),
            unit_body.as_bytes(),
            0o644,
        )
        .map_err(|e| format!("write goforlinux-autoinstall.service: {e}"))?;

        if !sandboxed && command_exists("systemctl") {
            let _ = Command::new("systemctl").arg("daemon-reload").status();
            let _ = Command::new("systemctl")
                .args(["start", "--no-block", "goforlinux-autoinstall.service"])
                .status();
        }
    } else {
        write_console_notice(
            sandboxed,
            "Safe Mode / Dual-Disk Guard active; launching interactive Anaconda WebUI on desktop.",
        );
        let polkit_rules = "\
polkit.addRule(function(action, subject) {
  if (action.id == \"org.fedoraproject.pkexec.liveinst\" && subject.user == \"liveuser\") {
    return polkit.Result.YES;
  }
});
";
        let polkit_path = join_root(
            &opts.root_prefix,
            "/etc/polkit-1/rules.d/49-gfl-liveinst.rules",
        );
        ensure_parent_chain_0755(&opts.root_prefix, &polkit_path)
            .map_err(|e| format!("create polkit rules dir: {e}"))?;
        write_file_mode(&polkit_path, polkit_rules.as_bytes(), 0o644)
            .map_err(|e| format!("write {}: {e}", polkit_path.display()))?;

        let desktop_entry = "\
[Desktop Entry]
Type=Application
Name=GoForLinux Preconfigured Installer
Exec=/usr/bin/liveinst
Terminal=false
X-GNOME-Autostart-enabled=true
X-KDE-autostart-after=panel
";
        let desktop_path = join_root(
            &opts.root_prefix,
            "/etc/xdg/autostart/goforlinux-liveinst.desktop",
        );
        ensure_parent_chain_0755(&opts.root_prefix, &desktop_path)
            .map_err(|e| format!("create xdg autostart dir: {e}"))?;
        write_file_mode(&desktop_path, desktop_entry.as_bytes(), 0o644)
            .map_err(|e| format!("write {}: {e}", desktop_path.display()))?;
    }
    Ok(())
}

fn run_live_boot_anaconda(opts: &LiveBootOptions) -> Result<(), String> {
    let sandboxed = !opts.root_prefix.as_os_str().is_empty();
    let log_path = join_root(
        &opts.root_prefix,
        "/var/log/goforlinux-live-autoinstall.log",
    );
    live_log_line(&log_path, "Starting unattended Fedora Live installation...");

    if !sandboxed {
        if command_exists("systemctl") {
            let _ = Command::new("systemctl")
                .args([
                    "stop",
                    "display-manager.service",
                    "plasmalogin.service",
                    "sddm.service",
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        if command_exists("modprobe") {
            for m in LIVE_DM_MODULES {
                let _ = Command::new("modprobe")
                    .arg(m)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        if Path::new("/usr/sbin/setenforce").is_file() {
            let _ = Command::new("/usr/sbin/setenforce")
                .arg("0")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    let live_img = LIVE_IMAGE_CANDIDATES
        .iter()
        .map(|cand| join_root(&opts.root_prefix, cand))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            live_log_line(
                &log_path,
                "ERROR: Could not locate live squashfs image under /run/initramfs!",
            );
            "could not locate live squashfs image under /run/initramfs".to_string()
        })?;
    live_log_line(
        &log_path,
        &format!("Using live image payload: {}", live_img.display()),
    );

    let src_ks_path = join_root(
        &opts.root_prefix,
        "/usr/share/anaconda/interactive-defaults.ks",
    );
    let src_ks = fs::read_to_string(&src_ks_path)
        .map_err(|e| format!("read {}: {e}", src_ks_path.display()))?;
    let auto_ks_body = build_unattended_live_kickstart(&src_ks, &live_img);
    let auto_ks_path = join_root(&opts.root_prefix, "/run/gfl-unattended.ks");
    write_file_mode(&auto_ks_path, auto_ks_body.as_bytes(), 0o600)
        .map_err(|e| format!("write {}: {e}", auto_ks_path.display()))?;

    let rel_raw =
        fs::read_to_string(join_root(&opts.root_prefix, "/etc/system-release")).unwrap_or_default();
    let (prod_name, prod_ver) = parse_system_release(&rel_raw);

    if sandboxed {
        live_log_line(
            &log_path,
            &format!(
                "Sandboxed dry-run prepared {} (product={prod_name:?}, version={prod_ver:?})",
                auto_ks_path.display()
            ),
        );
        return Ok(());
    }

    if command_exists("anaconda-cleanup") {
        let _ = Command::new("anaconda-cleanup")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    if command_exists("udevadm") {
        let _ = Command::new("udevadm")
            .args(["settle", "--timeout=15"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    live_log_line(&log_path, "Launching Anaconda TUI unattended installer...");
    let mut cmd = Command::new("dbus-run-session");
    cmd.args([
        "--",
        "/usr/sbin/anaconda",
        "--text",
        "--noninteractive",
        &format!("--kickstart={}", auto_ks_path.display()),
    ])
    .env("ANACONDA_ISFINAL", "true")
    .env(
        "PATH",
        "/usr/local/sbin:/usr/local/bin:/sbin:/usr/sbin:/bin:/usr/bin",
    );
    if let Some(ref name) = prod_name {
        cmd.env("ANACONDA_PRODUCTNAME", name);
    }
    if let Some(ref ver) = prod_ver {
        cmd.env("ANACONDA_PRODUCTVERSION", ver);
    }

    let status = cmd
        .status()
        .map_err(|e| format!("failed to launch dbus-run-session / anaconda: {e}"))?;
    let code = status.code().unwrap_or(1);
    live_log_line(&log_path, &format!("Anaconda exited with status {code}"));
    if status.success() {
        let _ = Command::new("sync").status();
        if command_exists("systemctl") {
            let _ = Command::new("systemctl").arg("reboot").status();
        }
        Ok(())
    } else {
        Err(format!("anaconda exited with status {code}"))
    }
}

// ---------------------------------------------------------------------------
// 2. `gfl-agent ks-pre` (Unified Kickstart `%pre` State Machine)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KsSectionMode {
    Normal,
    Keep,
    Skip,
}

fn is_section_end(trimmed: &str) -> bool {
    trimmed == "%end"
        || trimmed
            .strip_prefix("%end")
            .is_some_and(|rest| rest.starts_with(char::is_whitespace))
}

fn starts_with_ks_section(trimmed: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| {
        trimmed == *p
            || trimmed
                .strip_prefix(p)
                .is_some_and(|rest| rest.starts_with(char::is_whitespace))
    })
}

/// Filter upstream `interactive-defaults.ks` lines cleanly without shell quoting hazards.
pub fn filter_upstream_kickstart(raw: &str, mode: KsPreMode) -> (String, bool) {
    let mut out = String::with_capacity(raw.len());
    let mut section = KsSectionMode::Normal;
    let mut skip_cont = false;
    let mut has_ostree = false;

    for line in raw.lines() {
        let trimmed = line.trim_start();
        if section != KsSectionMode::Normal {
            if section == KsSectionMode::Keep {
                out.push_str(line);
                out.push('\n');
            }
            if is_section_end(trimmed) {
                section = KsSectionMode::Normal;
            }
            continue;
        }
        if skip_cont {
            skip_cont = line.ends_with('\\');
            continue;
        }
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') || starts_with_ks_section(trimmed, &["%include", "%ksappend"]) {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if mode == KsPreMode::Atomic
            && (trimmed.starts_with("ostreecontainer") || trimmed.starts_with("ostreesetup"))
        {
            has_ostree = true;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if starts_with_ks_section(trimmed, &["%anaconda", "%addon"]) {
            section = KsSectionMode::Keep;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if starts_with_ks_section(
            trimmed,
            &["%packages", "%pre", "%post", "%onerror", "%traceback"],
        ) {
            section = if mode == KsPreMode::Atomic {
                KsSectionMode::Keep
            } else {
                KsSectionMode::Skip
            };
            if section == KsSectionMode::Keep {
                out.push_str(line);
                out.push('\n');
            }
            continue;
        }

        let cmd = trimmed
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches('\\');
        if CONFLICTING_KS_COMMANDS.contains(&cmd) {
            if line.ends_with('\\') {
                skip_cont = true;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }

    (out, has_ostree)
}

pub fn run_ks_pre(opts: &KsPreOptions) -> Result<(), String> {
    fs::create_dir_all(&opts.ks_tmp_dir)
        .map_err(|e| format!("create {}: {e}", opts.ks_tmp_dir.display()))?;

    let mut candidates = vec![
        opts.orig_ks.clone(),
        opts.rootfsbase
            .join("usr/share/anaconda/gfl-orig-interactive-defaults.ks"),
        opts.rootfsbase
            .join("usr/share/anaconda/interactive-defaults.ks"),
    ];
    if opts.mode == KsPreMode::Atomic {
        candidates.push(PathBuf::from("/run/install/source/interactive-defaults.ks"));
    }

    let upstream_raw = candidates.into_iter().find_map(|cand| {
        let raw = fs::read_to_string(&cand).ok()?;
        if raw.trim().is_empty() || raw.contains("Generated by GoForLinux") {
            None
        } else {
            Some(raw)
        }
    });

    let (mut out_upstream, mut has_ostree) = match upstream_raw {
        Some(raw) => filter_upstream_kickstart(&raw, opts.mode),
        None => (String::new(), false),
    };

    if opts.mode == KsPreMode::Atomic && !has_ostree && opts.install_repo.is_dir() {
        let mut subdirs: Vec<PathBuf> = fs::read_dir(&opts.install_repo)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("oci-layout").is_file())
            .collect();
        subdirs.sort();
        if let Some(oci_dir) = subdirs.first() {
            out_upstream.push_str(&format!(
                "ostreecontainer --url=\"{}\" --transport=oci --no-signature-verification\n",
                oci_dir.display()
            ));
            has_ostree = true;
        }
        if opts.post_scripts_dir.is_dir() {
            let mut frags: Vec<PathBuf> = fs::read_dir(&opts.post_scripts_dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().is_some_and(|ext| ext == "ks"))
                .collect();
            frags.sort();
            for frag in frags {
                out_upstream.push_str(&format!("%include {}\n", frag.display()));
            }
        }
    }
    let _ = has_ostree;

    let out_upstream_path = opts.ks_tmp_dir.join("gfl-upstream-defaults.ks");
    write_file_mode(&out_upstream_path, out_upstream.as_bytes(), 0o644)
        .map_err(|e| format!("write {}: {e}", out_upstream_path.display()))?;

    let out_storage_path = opts.ks_tmp_dir.join("gfl-storage.ks");
    if opts.wipe {
        apply_fedora_kickstart(&opts.guard_cfg, &out_storage_path).map_err(|e| e.to_string())?;
    } else {
        write_file_mode(
            &out_storage_path,
            b"# Safe interactive storage mode\n",
            0o644,
        )
        .map_err(|e| format!("write {}: {e}", out_storage_path.display()))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. `gfl-agent cache-mount` / `gfl-agent cache-umount`
// ---------------------------------------------------------------------------

fn resolve_sysroot(sysroot: Option<&Path>) -> PathBuf {
    if let Some(p) = sysroot {
        return p.to_path_buf();
    }
    if let Some(env_p) = env::var_os("ANA_INSTALL_PATH") {
        let p = PathBuf::from(env_p);
        if p.is_dir() {
            return p;
        }
    }
    let mnt_sysroot = PathBuf::from("/mnt/sysroot");
    if mnt_sysroot.is_dir() {
        mnt_sysroot
    } else {
        PathBuf::from("/mnt/sysimage")
    }
}

pub fn run_cache_mount(
    sysroot: Option<&Path>,
    target: Option<&Path>,
    copy_agent: bool,
    by_label_dir: &Path,
) -> Result<(), String> {
    let sysroot_dir = resolve_sysroot(sysroot);

    if copy_agent {
        // On bootc / OSTree systems (e.g. Bazzite), `/usr/local -> ../var/usrlocal` and
        // `/home -> var/home` exist as dangling symlinks during Anaconda `%post` before
        // `systemd-tmpfiles-setup.service` runs on first boot. Materialize `/var/*` targets
        // before creating `/usr/local/bin` so `create_dir_all` never fails with `EEXIST`.
        for (link_rel, var_rel) in [("usr/local", "var/usrlocal"), ("home", "var/home")] {
            let link = sysroot_dir.join(link_rel);
            if fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink())
                && !link.is_dir()
            {
                let _ = ensure_dir_0755(&sysroot_dir.join(var_rel));
            }
        }
        let src_agent = env::current_exe()
            .ok()
            .filter(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("/usr/local/bin/gfl-agent"));
        if src_agent.is_file() {
            let dst_bin_dir = sysroot_dir.join("usr/local/bin");
            ensure_dir_0755(&dst_bin_dir)
                .map_err(|e| format!("create {}: {e}", dst_bin_dir.display()))?;
            let dst_agent = dst_bin_dir.join("gfl-agent");
            let bytes =
                fs::read(&src_agent).map_err(|e| format!("read {}: {e}", src_agent.display()))?;
            write_file_mode(&dst_agent, &bytes, 0o755)
                .map_err(|e| format!("install {}: {e}", dst_agent.display()))?;
        }
    }

    let target_mp = target
        .map(Path::to_path_buf)
        .unwrap_or_else(|| sysroot_dir.join("run/gfl-offline-cache"));
    let _ = ensure_dir_0755(&target_mp);

    let mut mounted = false;
    let label_dev = by_label_dir.join("GFLCACHE");
    if label_dev.exists() {
        mounted = Command::new("mount")
            .args([
                "-o",
                "ro,nosuid,nodev,noexec",
                &label_dev.to_string_lossy(),
                &target_mp.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    }

    if !mounted
        && command_exists("blkid")
        && let Ok(out) = Command::new("blkid").args(["-L", "GFLCACHE"]).output()
        && out.status.success()
    {
        let dev = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !dev.is_empty() && Path::new(&dev).exists() {
            mounted = Command::new("mount")
                .args([
                    "-o",
                    "ro,nosuid,nodev,noexec",
                    &dev,
                    &target_mp.to_string_lossy(),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
        }
    }

    if !mounted {
        let mut dir_candidates: Vec<PathBuf> =
            CACHE_DIR_CANDIDATES.iter().map(PathBuf::from).collect();
        if let Some(ventoy_dir) = find_mounted_ventoy_cache_dir(Path::new("/proc/mounts"))
            && !dir_candidates.contains(&ventoy_dir)
        {
            dir_candidates.push(ventoy_dir);
        }
        for p in dir_candidates {
            if p.is_dir()
                && Command::new("mount")
                    .args(["--bind", &p.to_string_lossy(), &target_mp.to_string_lossy()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            {
                let _ = Command::new("mount")
                    .args([
                        "-o",
                        "remount,bind,ro,nosuid,nodev,noexec",
                        &target_mp.to_string_lossy(),
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                mounted = true;
                break;
            }
        }
    }

    if !mounted && let Some(vdev) = find_ventoy_data_block_device(by_label_dir) {
        let stage_mp = PathBuf::from(VENTOY_CACHE_STAGE_MP);
        let _ = ensure_dir_0755(&stage_mp);
        let ok = Command::new("mount")
            .args([
                "-o",
                "ro,nosuid,nodev,noexec",
                &vdev.to_string_lossy(),
                &stage_mp.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        let sub = stage_mp.join("gfl/cache");
        if ok && is_valid_offline_cache_dir(&sub) {
            if Command::new("mount")
                .args([
                    "--bind",
                    &sub.to_string_lossy(),
                    &target_mp.to_string_lossy(),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                let _ = Command::new("mount")
                    .args([
                        "-o",
                        "remount,bind,ro,nosuid,nodev,noexec",
                        &target_mp.to_string_lossy(),
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        } else if ok {
            let _ = Command::new("umount")
                .arg(&stage_mp)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = fs::remove_dir(&stage_mp);
        }
    }
    Ok(())
}

pub fn run_cache_umount(sysroot: Option<&Path>, target: Option<&Path>) -> Result<(), String> {
    let target_mp = target
        .map(Path::to_path_buf)
        .unwrap_or_else(|| resolve_sysroot(sysroot).join("run/gfl-offline-cache"));
    let _ = Command::new("umount")
        .arg(&target_mp)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = fs::remove_dir(&target_mp);
    let stage_mp = PathBuf::from(VENTOY_CACHE_STAGE_MP);
    if stage_mp.is_dir() {
        let _ = Command::new("umount")
            .arg(&stage_mp)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = fs::remove_dir(&stage_mp);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 4. `gfl-agent stage-payload` (Ubuntu Subiquity Staged Payload Installer)
// ---------------------------------------------------------------------------

fn validate_staged_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        return Err(format!("invalid staged payload filename `{name}`"));
    }
    Ok(())
}

fn validate_dest_abs(dest: &str) -> Result<(), String> {
    if !dest.starts_with('/') || dest.contains('\\') {
        return Err(format!("staged destination `{dest}` must be absolute"));
    }
    for comp in Path::new(dest).components() {
        if matches!(comp, Component::ParentDir) {
            return Err(format!("staged destination `{dest}` must not contain `..`"));
        }
    }
    Ok(())
}

pub fn run_stage_payload(opts: &StagePayloadOptions) -> Result<(), String> {
    let mut _guard: Option<TempMountGuard> = None;

    let src_dir: PathBuf = if let Some(ref d) = opts.from_dir
        && d.join("manifest.json").is_file()
    {
        d.clone()
    } else if let Some(ref vsub) = opts.ventoy_subdir {
        let clean = vsub.trim_start_matches('/');
        if clean.is_empty()
            || clean.contains("..")
            || clean.contains('\\')
            || Path::new(clean)
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::RootDir))
        {
            return Err(format!("unsafe --ventoy-subdir `{vsub}`"));
        }
        let mut found: Option<PathBuf> = None;
        for base in [opts.cdrom_dir.as_path(), Path::new("/mnt/ventoy")] {
            let cand = base.join(clean);
            if cand.join("manifest.json").is_file() {
                found = Some(cand);
                break;
            }
        }
        if found.is_none() && !opts.skip_host_probes {
            found =
                find_mounted_subdir_with_file(Path::new("/proc/mounts"), clean, "manifest.json");
        }
        if found.is_none()
            && !opts.skip_host_probes
            && let Some(vdev) = find_ventoy_data_block_device(&opts.by_label_dir)
        {
            let _ = ensure_dir_0755(&opts.mount_dir);
            if Command::new("mount")
                .args([
                    "-o",
                    "ro,nosuid,nodev,noexec",
                    &vdev.to_string_lossy(),
                    &opts.mount_dir.to_string_lossy(),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                let guard = TempMountGuard::new(opts.mount_dir.clone());
                let cand = opts.mount_dir.join(clean);
                if cand.join("manifest.json").is_file() {
                    found = Some(cand);
                    _guard = Some(guard);
                }
            }
        }
        found.ok_or_else(|| {
            format!(
                "Ventoy staged payload directory `{clean}` not found in live injection dir or on Ventoy USB"
            )
        })?
    } else if let Some(ref d) = opts.from_dir {
        d.clone()
    } else {
        let mut found: Option<PathBuf> = None;
        for rel in ["gfl/payload", "gfl-payload"] {
            let cand = opts.cdrom_dir.join(rel);
            if cand.is_dir() {
                found = Some(cand);
                break;
            }
        }
        if found.is_none() {
            let mut devs: Vec<PathBuf> = ["CIDATA", "cidata", "GOFORLINUX", "GFLBOOT"]
                .iter()
                .map(|lbl| opts.by_label_dir.join(lbl))
                .collect();
            if !opts.skip_host_probes && command_exists("blkid") {
                for lbl in ["CIDATA", "cidata", "GOFORLINUX", "GFLBOOT"] {
                    if let Ok(out) = Command::new("blkid").args(["-L", lbl]).output()
                        && out.status.success()
                    {
                        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        if !s.is_empty() {
                            devs.push(PathBuf::from(s));
                        }
                    }
                }
            }
            for dev in devs {
                if !dev.exists() {
                    continue;
                }
                let _ = ensure_dir_0755(&opts.mount_dir);
                if Command::new("mount")
                    .args([
                        "-o",
                        "ro,nosuid,nodev,noexec",
                        &dev.to_string_lossy(),
                        &opts.mount_dir.to_string_lossy(),
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
                {
                    let guard = TempMountGuard::new(opts.mount_dir.clone());
                    for rel in ["gfl-payload", "gfl/payload"] {
                        let cand = opts.mount_dir.join(rel);
                        if cand.is_dir() {
                            found = Some(cand);
                            _guard = Some(guard);
                            break;
                        }
                    }
                    if found.is_some() {
                        break;
                    }
                    // `_guard` was not taken, so `guard` drops here and unmounts cleanly.
                }
            }
        }
        found.ok_or_else(|| {
            "staged payload directory not found on /cdrom or CIDATA/GOFORLINUX".to_string()
        })?
    };

    let manifest_path = src_dir.join("manifest.json");
    let manifest_raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
    let entries: Vec<StagedPayloadEntry> = serde_json::from_str(&manifest_raw)
        .map_err(|e| format!("parse {}: {e}", manifest_path.display()))?;
    if entries.is_empty() {
        return Err("staged payload manifest.json is empty".into());
    }

    for entry in &entries {
        validate_staged_name(&entry.staged)?;
        validate_dest_abs(&entry.dest)?;
        let src_file = src_dir.join(&entry.staged);
        let bytes = fs::read(&src_file)
            .map_err(|e| format!("read staged file {}: {e}", src_file.display()))?;
        let dst_file = join_root(&opts.target_root, &entry.dest);
        ensure_parent_chain_for_file(&opts.target_root, &dst_file, entry.mode)
            .map_err(|e| format!("create parent dirs for {}: {e}", dst_file.display()))?;
        write_file_mode(&dst_file, &bytes, entry.mode)
            .map_err(|e| format!("install {}: {e}", dst_file.display()))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    fn mk_disk(sys_block: &Path, name: &str, sectors: u64, usb: bool) {
        let d = sys_block.join(name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("size"), format!("{sectors}\n")).unwrap();
        fs::write(d.join("ro"), "0\n").unwrap();
        fs::write(d.join("removable"), if usb { "1\n" } else { "0\n" }).unwrap();
        if usb {
            let fake_usb = sys_block.parent().unwrap().join("devices/pci0/usb1/target");
            fs::create_dir_all(&fake_usb).unwrap();
            #[cfg(unix)]
            let _ = std::os::unix::fs::symlink(&fake_usb, d.join("device"));
        }
    }

    fn sandbox_guard_cfg(tmp: &Path) -> StorageGuardConfig {
        let sys_block = tmp.join("sys_block");
        let sys_class = tmp.join("sys_class");
        let by_label = tmp.join("by_label");
        fs::create_dir_all(&sys_block).unwrap();
        fs::create_dir_all(&sys_class).unwrap();
        fs::create_dir_all(&by_label).unwrap();
        let mounts = tmp.join("mounts");
        let swaps = tmp.join("swaps");
        fs::write(&mounts, "").unwrap();
        fs::write(&swaps, "Filename\tType\n").unwrap();
        StorageGuardConfig {
            sys_block_dir: sys_block,
            sys_class_block_dir: sys_class,
            proc_mounts: mounts,
            proc_swaps: swaps,
            by_label_dir: by_label,
            log_file: tmp.join("guard.log"),
        }
    }

    #[test]
    fn parses_system_release_and_transforms_unattended_kickstart() {
        let (name, ver) =
            parse_system_release("Fedora Linux release 45 (KDE Plasma Desktop Edition)\n");
        assert_eq!(name.as_deref(), Some("Fedora Linux"));
        assert_eq!(ver.as_deref(), Some("45"));

        let out = build_unattended_live_kickstart(
            "# header\ngraphical\nlang zh_CN.UTF-8\n",
            Path::new("/run/initramfs/live/LiveOS/squashfs.img"),
        );
        assert!(out.starts_with("liveimg --url=file:///run/initramfs/live/LiveOS/squashfs.img\n"));
        assert!(out.contains("\ntext\n"));
        assert!(!out.contains("\ngraphical\n"));
    }

    #[test]
    fn live_boot_handles_safe_mode_and_unattended_single_disk_wipe() {
        // Case 1: Safe Mode -> polkit + autostart, NO display-manager mask.
        let tmp_safe = tempfile::tempdir().unwrap();
        let root_safe = tmp_safe.path().join("root");
        let ks_safe = root_safe.join("usr/share/anaconda/interactive-defaults.ks");
        fs::create_dir_all(ks_safe.parent().unwrap()).unwrap();
        fs::write(&ks_safe, "# GFL_INSTALL_MODE=safe\ngraphical\n").unwrap();
        let cfg_safe = sandbox_guard_cfg(tmp_safe.path());
        mk_disk(&cfg_safe.sys_block_dir, "nvme0n1", 500_000_000, false);

        run_live_boot(&LiveBootOptions {
            root_prefix: root_safe.clone(),
            run_anaconda: false,
            guard_cfg: cfg_safe,
        })
        .unwrap();
        assert!(
            root_safe
                .join("etc/polkit-1/rules.d/49-gfl-liveinst.rules")
                .is_file()
        );
        assert!(
            root_safe
                .join("etc/xdg/autostart/goforlinux-liveinst.desktop")
                .is_file()
        );
        assert!(
            !root_safe
                .join("run/systemd/system/display-manager.service")
                .exists()
        );

        // Case 2: Wipe + 1 internal disk -> masks display-manager + installs transient autoinstall unit.
        let tmp_wipe = tempfile::tempdir().unwrap();
        let root_wipe = tmp_wipe.path().join("root");
        let ks_wipe = root_wipe.join("usr/share/anaconda/interactive-defaults.ks");
        fs::create_dir_all(ks_wipe.parent().unwrap()).unwrap();
        fs::write(&ks_wipe, "# GFL_INSTALL_MODE=wipe\ngraphical\n").unwrap();
        let sq = root_wipe.join("run/initramfs/live/LiveOS/squashfs.img");
        fs::create_dir_all(sq.parent().unwrap()).unwrap();
        fs::write(&sq, b"hsqs").unwrap();
        fs::create_dir_all(root_wipe.join("etc")).unwrap();
        fs::write(
            root_wipe.join("etc/system-release"),
            "Fedora Linux release 45 (KDE Plasma Desktop Edition)\n",
        )
        .unwrap();

        let cfg_wipe = sandbox_guard_cfg(tmp_wipe.path());
        mk_disk(&cfg_wipe.sys_block_dir, "nvme0n1", 500_000_000, false);
        mk_disk(&cfg_wipe.sys_block_dir, "sda", 64_000_000, true);

        run_live_boot(&LiveBootOptions {
            root_prefix: root_wipe.clone(),
            run_anaconda: false,
            guard_cfg: cfg_wipe.clone(),
        })
        .unwrap();
        #[cfg(unix)]
        {
            let dm_link =
                fs::read_link(root_wipe.join("run/systemd/system/display-manager.service"))
                    .unwrap();
            assert_eq!(dm_link, Path::new("/dev/null"));
        }
        let unit =
            fs::read_to_string(root_wipe.join("run/systemd/system/goforlinux-autoinstall.service"))
                .unwrap();
        assert!(unit.contains("ExecStart=/usr/local/bin/gfl-agent live-boot --run-anaconda"));

        // Verify `--run-anaconda` sandbox dry-run writes `0600` `/run/gfl-unattended.ks`.
        run_live_boot(&LiveBootOptions {
            root_prefix: root_wipe.clone(),
            run_anaconda: true,
            guard_cfg: cfg_wipe,
        })
        .unwrap();
        let auto_ks = root_wipe.join("run/gfl-unattended.ks");
        let auto_txt = fs::read_to_string(&auto_ks).unwrap();
        assert!(auto_txt.contains("liveimg --url=file://"));
        assert!(auto_txt.contains("\ntext\n"));
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&auto_ks).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn ks_pre_atomic_preserves_ostree_and_discovers_oci_fallback_with_storage_guard() {
        let tmp = tempfile::tempdir().unwrap();
        let ks_tmp = tmp.path().join("ks_tmp");
        let repo = tmp.path().join("repo");
        let oci_dir = repo.join("bazzite-oci");
        let post_dir = tmp.path().join("post-scripts");
        fs::create_dir_all(&oci_dir).unwrap();
        fs::write(oci_dir.join("oci-layout"), "{}\n").unwrap();
        fs::create_dir_all(&post_dir).unwrap();
        fs::write(post_dir.join("01-bazzite.ks"), "%post\necho ok\n%end\n").unwrap();

        let orig_ks = tmp.path().join("upstream.ks");
        fs::write(
            &orig_ks,
            "# upstream\n\
             lang en_US.UTF-8\n\
             clearpart --all \\\n\
               --initlabel\n\
             url --url=https://example.invalid\n\
             %post\n\
             echo keep-me\n\
             %end\n",
        )
        .unwrap();

        let cfg = sandbox_guard_cfg(tmp.path());
        mk_disk(&cfg.sys_block_dir, "nvme0n1", 500_000_000, false);

        run_ks_pre(&KsPreOptions {
            mode: KsPreMode::Atomic,
            wipe: true,
            ks_tmp_dir: ks_tmp.clone(),
            rootfsbase: tmp.path().join("rootfsbase"),
            orig_ks,
            install_repo: repo,
            post_scripts_dir: post_dir,
            guard_cfg: cfg,
        })
        .unwrap();

        let up = fs::read_to_string(ks_tmp.join("gfl-upstream-defaults.ks")).unwrap();
        assert!(!up.contains("lang en_US.UTF-8"));
        assert!(!up.contains("clearpart"));
        assert!(!up.contains("--initlabel"));
        assert!(up.contains("url --url=https://example.invalid"));
        assert!(up.contains("echo keep-me"));
        assert!(up.contains("ostreecontainer --url="));
        assert!(up.contains("%include "));

        let st = fs::read_to_string(ks_tmp.join("gfl-storage.ks")).unwrap();
        assert!(st.contains("ignoredisk --only-use=nvme0n1"));
        assert!(st.contains("autopart"));
    }

    #[test]
    fn ks_pre_live_strips_upstream_post_and_safe_mode_leaves_storage_interactive() {
        let tmp = tempfile::tempdir().unwrap();
        let ks_tmp = tmp.path().join("ks_tmp");
        let orig_ks = tmp.path().join("orig.ks");
        fs::write(
            &orig_ks,
            "lang en_US.UTF-8\n\
             %anaconda\n\
             pwpolicy root --minlen=6\n\
             %end\n\
             %post\n\
             echo drop-me-in-live\n\
             %end\n",
        )
        .unwrap();
        let cfg = sandbox_guard_cfg(tmp.path());
        run_ks_pre(&KsPreOptions {
            mode: KsPreMode::Live,
            wipe: false,
            ks_tmp_dir: ks_tmp.clone(),
            rootfsbase: tmp.path().join("rootfsbase"),
            orig_ks,
            install_repo: tmp.path().join("repo"),
            post_scripts_dir: tmp.path().join("post"),
            guard_cfg: cfg,
        })
        .unwrap();
        let up = fs::read_to_string(ks_tmp.join("gfl-upstream-defaults.ks")).unwrap();
        assert!(up.contains("pwpolicy root"));
        assert!(!up.contains("drop-me-in-live"));
        let st = fs::read_to_string(ks_tmp.join("gfl-storage.ks")).unwrap();
        assert!(!st.contains("clearpart"));
        assert!(!st.contains("autopart"));
    }

    #[test]
    fn stage_payload_installs_manifest_files_with_exact_modes_and_rejects_traversal() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("cdrom/gfl/payload");
        let target = tmp.path().join("target");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&target).unwrap();

        fs::write(src.join("00-plan-meta.json"), b"{\"ok\":true}\n").unwrap();
        fs::write(src.join("01-plan-secrets.json"), b"{\"pw\":\"x\"}\n").unwrap();
        let manifest = vec![
            StagedPayloadEntry {
                staged: "00-plan-meta.json".into(),
                dest: "/usr/local/lib/goforlinux/plan-meta.json".into(),
                mode: 0o644,
            },
            StagedPayloadEntry {
                staged: "01-plan-secrets.json".into(),
                dest: "/usr/local/lib/goforlinux/plan-secrets.json".into(),
                mode: 0o600,
            },
        ];
        fs::write(
            src.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        run_stage_payload(&StagePayloadOptions {
            from_dir: None,
            ventoy_subdir: None,
            target_root: target.clone(),
            cdrom_dir: tmp.path().join("cdrom"),
            by_label_dir: tmp.path().join("by-label"),
            mount_dir: tmp.path().join("mnt"),
            skip_host_probes: true,
        })
        .unwrap();

        let meta_p = target.join("usr/local/lib/goforlinux/plan-meta.json");
        let sec_p = target.join("usr/local/lib/goforlinux/plan-secrets.json");
        assert_eq!(fs::read_to_string(&meta_p).unwrap(), "{\"ok\":true}\n");
        assert_eq!(fs::read_to_string(&sec_p).unwrap(), "{\"pw\":\"x\"}\n");
        #[cfg(unix)]
        {
            assert_eq!(
                fs::metadata(&meta_p).unwrap().permissions().mode() & 0o777,
                0o644
            );
            assert_eq!(
                fs::metadata(&sec_p).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(meta_p.parent().unwrap())
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o755
            );
        }

        // Reject path traversal in manifest.
        let bad_manifest = vec![StagedPayloadEntry {
            staged: "../etc/passwd".into(),
            dest: "/tmp/pwn".into(),
            mode: 0o644,
        }];
        fs::write(
            src.join("manifest.json"),
            serde_json::to_vec_pretty(&bad_manifest).unwrap(),
        )
        .unwrap();
        assert!(
            run_stage_payload(&StagePayloadOptions {
                from_dir: Some(src),
                ventoy_subdir: None,
                target_root: target,
                cdrom_dir: tmp.path().join("cdrom"),
                by_label_dir: tmp.path().join("by-label"),
                mount_dir: tmp.path().join("mnt"),
                skip_host_probes: true,
            })
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn cache_mount_copy_agent_materializes_dangling_ostree_usr_local_symlink() {
        let tmp = tempfile::tempdir().unwrap();
        let sysroot = tmp.path().join("sysroot");
        fs::create_dir_all(sysroot.join("usr")).unwrap();
        fs::create_dir_all(sysroot.join("var")).unwrap();
        std::os::unix::fs::symlink("../var/usrlocal", sysroot.join("usr/local")).unwrap();
        std::os::unix::fs::symlink("var/home", sysroot.join("home")).unwrap();
        assert!(!sysroot.join("usr/local").is_dir());

        let mp = tmp.path().join("cache-mp");
        let empty_by_label = tmp.path().join("empty-by-label");
        fs::create_dir_all(&empty_by_label).unwrap();
        run_cache_mount(Some(&sysroot), Some(&mp), true, &empty_by_label)
            .expect("run_cache_mount --copy-agent must materialize dangling OSTree /usr/local");
        assert!(sysroot.join("var/usrlocal/bin/gfl-agent").is_file());
        assert!(sysroot.join("var/home").is_dir());
    }
}
