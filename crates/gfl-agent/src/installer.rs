//! Target-side Ubuntu Subiquity installer-stage orchestration (`gfl-agent cache-mount`,
//! `cache-umount`, `stage-payload`).

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use gfl_schema::TargetPlanMeta;
use serde::{Deserialize, Serialize};

use crate::sys::{command_exists, join_root, sha256_file_hex, write_file_mode};

const CACHE_DIR_CANDIDATES: &[&str] = &[
    "/cdrom/gfl/cache",
    "/isodevice/gfl/cache",
    "/run/gfl-vault/cache",
];

/// Entry in `gfl/payload/manifest.json` consumed by `gfl-agent stage-payload`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedPayloadEntry {
    pub staged: String,
    pub dest: String,
    pub mode: u32,
}

#[derive(Debug, Clone)]
pub struct StagePayloadOptions {
    pub from_dir: Option<PathBuf>,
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

fn ensure_parent_chain_for_file(
    root: &Path,
    dest_path: &Path,
    entry_mode: u32,
) -> std::io::Result<()> {
    if let Some(parent) = dest_path.parent() {
        #[cfg(unix)]
        let mut missing_dirs: Vec<PathBuf> = Vec::new();
        #[cfg(unix)]
        {
            let mut cur = parent;
            while cur != root && cur.starts_with(root) && !cur.exists() {
                missing_dirs.push(cur.to_path_buf());
                match cur.parent() {
                    Some(p) => cur = p,
                    None => break,
                }
            }
        }
        #[cfg(not(unix))]
        let _ = (root, entry_mode);
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        if entry_mode & 0o004 != 0 {
            use std::os::unix::fs::PermissionsExt;
            for dir in &missing_dirs {
                let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
            }
        }
    }
    Ok(())
}

pub fn run_cache_mount(
    sysroot: Option<&Path>,
    target: Option<&Path>,
    copy_agent: bool,
    by_label_dir: &Path,
) -> Result<(), String> {
    let sysroot_dir = sysroot
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("/target"));

    if copy_agent {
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
        .unwrap_or_else(|| sysroot_dir.join("var/cache/gfl-offline-cache"));
    let _ = ensure_dir_0755(&target_mp);

    let mut mounted = false;
    for label in ["GFL_VAULT", "GFLCACHE"] {
        let label_dev = by_label_dir.join(label);
        if label_dev.exists()
            && Command::new("mount")
                .args([
                    "-o",
                    "ro,nosuid,nodev,noexec",
                    &label_dev.to_string_lossy(),
                    &target_mp.to_string_lossy(),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        {
            mounted = true;
            break;
        }
        if !mounted
            && command_exists("blkid")
            && let Ok(out) = Command::new("blkid").args(["-L", label]).output()
            && out.status.success()
        {
            let dev = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !dev.is_empty()
                && Path::new(&dev).exists()
                && Command::new("mount")
                    .args([
                        "-o",
                        "ro,nosuid,nodev,noexec",
                        &dev,
                        &target_mp.to_string_lossy(),
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            {
                mounted = true;
                break;
            }
        }
    }

    if !mounted {
        for p in CACHE_DIR_CANDIDATES.iter().map(Path::new) {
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
                break;
            }
        }
    }
    Ok(())
}

pub fn run_cache_umount(sysroot: Option<&Path>, target: Option<&Path>) -> Result<(), String> {
    let target_mp = target.map(Path::to_path_buf).unwrap_or_else(|| {
        sysroot
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/target"))
            .join("var/cache/gfl-offline-cache")
    });
    let _ = Command::new("umount")
        .arg(&target_mp)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = fs::remove_dir(&target_mp);
    Ok(())
}

/// Verify that a `*.sqfs` vault file's SHA-256 matches the pinned digest recorded in
/// `plan-meta.json` (`vault_sha256`). Fails closed if unpinned, malformed, or mismatched.
pub(crate) fn verify_vault_file_pinned(
    path: &Path,
    filename: &str,
    vault_sha256: &BTreeMap<String, String>,
) -> Result<(), String> {
    let Some(expected) = vault_sha256.get(filename).map(|s| s.trim()) else {
        return Err(format!(
            "SECURITY: refusing unpinned SquashFS vault `{filename}` (not listed in plan-meta.json vault_sha256)"
        ));
    };
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "SECURITY: malformed vault_sha256 pin for `{filename}`"
        ));
    }
    let actual =
        sha256_file_hex(path).map_err(|e| format!("failed to hash {}: {e}", path.display()))?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!(
            "SECURITY: SHA-256 mismatch for SquashFS vault `{filename}`: expected {}, got {actual}",
            expected.to_ascii_lowercase()
        ));
    }
    Ok(())
}

fn derive_plan_meta_path_from_staging(target_dir: &Path) -> Option<PathBuf> {
    let mut anc = target_dir;
    // Strip trailing `var/lib/gfl/staging` (4 components) to recover target root (`/target` or sandbox root).
    for expected in ["staging", "gfl", "lib", "var"] {
        if anc.file_name().and_then(|n| n.to_str()) != Some(expected) {
            return None;
        }
        anc = anc.parent()?;
    }
    Some(anc.join("usr/local/lib/goforlinux/plan-meta.json"))
}

/// Copy `*.sqfs` vaults (`apt-local.sqfs`, `flatpak-repo.sqfs`) and `gfl-cache-manifest.json`
/// from `P3 (GFL_VAULT)` onto internal target storage (`/target/var/lib/gfl/staging/`) during
/// Subiquity `late-commands`, verifying every `.sqfs` SHA-256 against `plan-meta.json` fail-closed.
pub fn run_stage_vault(
    from_dir: Option<&Path>,
    target_dir: &Path,
    by_label_dir: &Path,
    mount_dir: &Path,
    meta_path: Option<&Path>,
) -> Result<(), String> {
    let mut _guard: Option<TempMountGuard> = None;
    let src_dir = if let Some(d) = from_dir {
        d.to_path_buf()
    } else {
        let mut mounted_mp: Option<PathBuf> = None;
        for label in ["GFL_VAULT", "GFLCACHE"] {
            let mut candidates = vec![by_label_dir.join(label)];
            if command_exists("blkid")
                && let Ok(out) = Command::new("blkid").args(["-L", label]).output()
                && out.status.success()
            {
                let dev = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !dev.is_empty() {
                    candidates.push(PathBuf::from(dev));
                }
            }
            for dev in candidates {
                if !dev.exists() {
                    continue;
                }
                let _ = ensure_dir_0755(mount_dir);
                if Command::new("mount")
                    .args([
                        "-o",
                        "ro,nosuid,nodev,noexec",
                        &dev.to_string_lossy(),
                        &mount_dir.to_string_lossy(),
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
                {
                    _guard = Some(TempMountGuard::new(mount_dir.to_path_buf()));
                    mounted_mp = Some(mount_dir.to_path_buf());
                    break;
                }
            }
            if mounted_mp.is_some() {
                break;
            }
        }
        let Some(mp) = mounted_mp else {
            return Ok(());
        };
        mp
    };

    let resolved_meta_path = meta_path
        .map(Path::to_path_buf)
        .or_else(|| derive_plan_meta_path_from_staging(target_dir));
    let loaded_meta: Option<TargetPlanMeta> = resolved_meta_path
        .as_deref()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok());

    ensure_dir_0755(target_dir).map_err(|e| format!("create {}: {e}", target_dir.display()))?;
    for entry in fs::read_dir(&src_dir).map_err(|e| format!("read {}: {e}", src_dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".sqfs") {
            let Some(ref meta) = loaded_meta else {
                return Err(format!(
                    "SECURITY: refusing to stage `{name}` without readable plan-meta.json vault_sha256 pins"
                ));
            };
            // Check pin membership BEFORE copying (eliminates unpinned copy DoS).
            // On Linux To Go Cross-OS Shared P3, unrelated user `.sqfs` files are ignored safely
            // during Offline Rescue while official GFL vault names remain strictly fail-closed!
            if !meta.vault_sha256.contains_key(&name) {
                let is_gfl_vault = matches!(name.as_str(), "apt-local.sqfs" | "flatpak-repo.sqfs");
                if meta.linux_to_go && !is_gfl_vault {
                    continue;
                }
                return Err(format!(
                    "SECURITY: refusing unpinned SquashFS vault `{name}` (not listed in plan-meta.json vault_sha256)"
                ));
            }
            let dst = target_dir.join(&name);
            fs::copy(entry.path(), &dst).map_err(|e| {
                format!("copy {} -> {}: {e}", entry.path().display(), dst.display())
            })?;
            if let Err(err) = verify_vault_file_pinned(&dst, &name, &meta.vault_sha256) {
                let _ = fs::remove_file(&dst);
                return Err(err);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o644));
            }
        } else if name == "gfl-cache-manifest.json" {
            let dst = target_dir.join(&name);
            fs::copy(entry.path(), &dst).map_err(|e| {
                format!("copy {} -> {}: {e}", entry.path().display(), dst.display())
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o644));
            }
        }
    }
    Ok(())
}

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

    let src_dir: PathBuf = if let Some(ref d) = opts.from_dir {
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
            let mut devs: Vec<PathBuf> = ["CIDATA", "cidata", "GFL_VAULT", "GOFORLINUX"]
                .iter()
                .map(|lbl| opts.by_label_dir.join(lbl))
                .collect();
            if !opts.skip_host_probes && command_exists("blkid") {
                for lbl in ["CIDATA", "cidata", "GFL_VAULT", "GOFORLINUX"] {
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
                    for rel in ["gfl/payload", "gfl-payload"] {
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
                }
            }
        }
        found.ok_or_else(|| {
            "staged payload directory not found on /cdrom or CIDATA/GFL_VAULT".to_string()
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
                target_root: target,
                cdrom_dir: tmp.path().join("cdrom"),
                by_label_dir: tmp.path().join("by-label"),
                mount_dir: tmp.path().join("mnt"),
                skip_host_probes: true,
            })
            .is_err()
        );
    }

    #[test]
    fn stage_vault_verifies_pinned_sha256_and_rejects_tampered_or_unpinned_sqfs() {
        use gfl_schema::{ContainerRuntime, DistroFamily, ImePreset, RegionProfile};

        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("vault");
        let target_root = tmp.path().join("target");
        let target_staging = target_root.join("var/lib/gfl/staging");
        let meta_file = target_root.join("usr/local/lib/goforlinux/plan-meta.json");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(meta_file.parent().unwrap()).unwrap();

        let payload_bytes = b"hsqs-fake-squashfs-content-v2";
        fs::write(src.join("apt-local.sqfs"), payload_bytes).unwrap();
        let digest = sha256_file_hex(&src.join("apt-local.sqfs")).unwrap();

        let mut pins = BTreeMap::new();
        pins.insert("apt-local.sqfs".to_string(), digest);
        let meta = TargetPlanMeta {
            schema_version: 2,
            gfl_version: "2.0.0".into(),
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            family: DistroFamily::Ubuntu,
            dualboot_safe: true,
            ubuntu_codename: "resolute".into(),
            region: RegionProfile::Global,
            username: "alex".into(),
            display_name: "Alex".into(),
            hostname: "alex-pc".into(),
            locale: "en_US.UTF-8".into(),
            timezone: "UTC".into(),
            keyboard_layout: "us".into(),
            keyboard_variant: None,
            ime_preset: ImePreset::None,
            shuangpin_schema: Default::default(),
            cjk_font_tuning: false,
            multimedia_codecs: false,
            auto_gpu_driver: false,
            gaming_ready: false,
            desktop_layout: gfl_schema::DesktopLayout::Ubuntu,
            color_scheme: Default::default(),
            accent_color: Default::default(),
            wallpaper_preset: Default::default(),
            night_light: false,
            show_battery_percentage: true,
            clock_format: Default::default(),
            touchpad_tap_to_click: true,
            touchpad_natural_scroll: true,
            caps_lock_remap: Default::default(),
            text_scale: Default::default(),
            user_shell: Default::default(),
            terminal_font: Default::default(),
            terminal_palette: Default::default(),
            dualboot_default_os: Default::default(),
            git_name: None,
            git_email: None,
            zero_snap_experience: true,
            default_browser_desktop: "org.mozilla.firefox.desktop".into(),
            dev_toolchain: false,
            container_runtime: ContainerRuntime::None,
            recipe_share_url: "https://beingnoability.github.io/GoForLinux/".into(),
            auto_login: false,
            enable_ssh_server: false,
            ssh_authorized_keys: vec![],
            use_mirrors: false,
            pkg_mirrors: vec![],
            flathub_mirrors: vec![],
            apt_packages: vec![],
            online_apt_packages: vec![],
            vendor_apt_repos: vec![],
            flatpak_ids: vec![],
            needs_ffmpeg_full: false,
            online_guided: vec![],
            target_disk_serial: None,
            vault_sha256: pins,
            linux_to_go: false,
            togo_disk_guid: None,
            togo_p1_partuuid: None,
            togo_p2_partuuid: None,
            togo_p3_partuuid: None,
            togo_p4_partuuid: None,
            togo_root_fs_uuid: None,
            togo_nonce: None,
            togo_nvidia_open: false,
        };
        fs::write(&meta_file, serde_json::to_vec_pretty(&meta).unwrap()).unwrap();

        // 1. Pinned vault stages cleanly.
        run_stage_vault(
            Some(&src),
            &target_staging,
            &tmp.path().join("by-label"),
            &tmp.path().join("mnt"),
            None,
        )
        .unwrap();
        assert!(target_staging.join("apt-local.sqfs").is_file());

        // 2. Tampered vault fails closed AND deletes destination file!
        fs::write(src.join("apt-local.sqfs"), b"tampered-bytes").unwrap();
        let err = run_stage_vault(
            Some(&src),
            &target_staging,
            &tmp.path().join("by-label"),
            &tmp.path().join("mnt"),
            None,
        )
        .unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");
        assert!(!target_staging.join("apt-local.sqfs").exists());

        // 3. Unpinned extra `.sqfs` fails closed!
        fs::write(src.join("apt-local.sqfs"), payload_bytes).unwrap();
        fs::write(src.join("evil.sqfs"), b"evil").unwrap();
        let err2 = run_stage_vault(
            Some(&src),
            &target_staging,
            &tmp.path().join("by-label"),
            &tmp.path().join("mnt"),
            None,
        )
        .unwrap_err();
        assert!(err2.contains("unpinned"), "{err2}");
        assert!(!target_staging.join("evil.sqfs").exists());

        // 4. Linux To Go shared P3: unrelated user `.sqfs` is ignored cleanly (not copied!),
        //    while unpinned or tampered `apt-local.sqfs` / `flatpak-repo.sqfs` still fails closed!
        let _ = fs::remove_file(src.join("evil.sqfs"));
        let _ = fs::remove_file(target_staging.join("apt-local.sqfs"));
        let mut l2g_meta = meta;
        l2g_meta.linux_to_go = true;
        fs::write(&meta_file, serde_json::to_vec_pretty(&l2g_meta).unwrap()).unwrap();
        fs::write(src.join("user-backup.sqfs"), b"my-personal-squashfs").unwrap();
        run_stage_vault(
            Some(&src),
            &target_staging,
            &tmp.path().join("by-label"),
            &tmp.path().join("mnt"),
            None,
        )
        .expect("unrelated user .sqfs on L2G P3 must be ignored cleanly");
        assert!(target_staging.join("apt-local.sqfs").is_file());
        assert!(!target_staging.join("user-backup.sqfs").exists());

        // Unpinned official GFL vault name (`flatpak-repo.sqfs`) MUST still fail closed on L2G!
        fs::write(src.join("flatpak-repo.sqfs"), b"forged-vault").unwrap();
        let err3 = run_stage_vault(
            Some(&src),
            &target_staging,
            &tmp.path().join("by-label"),
            &tmp.path().join("mnt"),
            None,
        )
        .unwrap_err();
        assert!(err3.contains("unpinned"), "{err3}");
        assert!(!target_staging.join("flatpak-repo.sqfs").exists());
    }
}
