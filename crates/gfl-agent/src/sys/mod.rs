//! Low-level OS, filesystem, PCI/UEFI hardware probes, network probes, and RAII mount guards.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use gfl_schema::{TargetPlanMeta, TargetPlanSecrets};

pub const DEFAULT_LIB_DIR: &str = "/usr/local/lib/goforlinux";
pub const DEFAULT_STATE_DIR: &str = "/var/lib/goforlinux";
pub const DEFAULT_LOG_PATH: &str = "/var/log/goforlinux.log";
pub const PLAN_META_FILENAME: &str = "plan-meta.json";
pub const PLAN_SECRETS_FILENAME: &str = "plan-secrets.json";

/// Runtime path configuration (supports chroot / sandboxed `--root-prefix` for unit & Docker tests).
#[derive(Debug, Clone)]
pub struct AgentPaths {
    pub root_prefix: PathBuf,
    pub lib_dir: PathBuf,
    pub state_dir: PathBuf,
    pub log_path: PathBuf,
}

impl AgentPaths {
    pub fn resolve(
        root_prefix: Option<PathBuf>,
        plan_dir: Option<PathBuf>,
        state_dir: Option<PathBuf>,
    ) -> Self {
        let root = root_prefix.unwrap_or_default();
        let lib_dir = plan_dir.unwrap_or_else(|| join_root(&root, DEFAULT_LIB_DIR));
        let state_dir = state_dir.unwrap_or_else(|| join_root(&root, DEFAULT_STATE_DIR));
        let log_path = join_root(&root, DEFAULT_LOG_PATH);
        Self {
            root_prefix: root,
            lib_dir,
            state_dir,
            log_path,
        }
    }

    pub fn is_sandboxed(&self) -> bool {
        !self.root_prefix.as_os_str().is_empty()
    }

    pub fn root_path(&self, abs: &str) -> PathBuf {
        join_root(&self.root_prefix, abs)
    }

    pub fn plan_meta_path(&self) -> PathBuf {
        self.lib_dir.join(PLAN_META_FILENAME)
    }

    pub fn plan_secrets_path(&self) -> PathBuf {
        self.lib_dir.join(PLAN_SECRETS_FILENAME)
    }

    pub fn load_meta(&self) -> io::Result<TargetPlanMeta> {
        let raw = fs::read_to_string(self.plan_meta_path())?;
        serde_json::from_str(&raw).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid {}: {e}", self.plan_meta_path().display()),
            )
        })
    }

    pub fn load_secrets_optional(&self) -> io::Result<TargetPlanSecrets> {
        let p = self.plan_secrets_path();
        if !p.exists() {
            return Ok(TargetPlanSecrets::default());
        }
        let raw = fs::read_to_string(&p)?;
        serde_json::from_str(&raw).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid {}: {e}", p.display()),
            )
        })
    }

    pub fn log(&self, msg: &str) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let safe_msg = redact_url_credentials(msg);
        let line = format!("[{secs}] [gfl-agent] {safe_msg}\n");
        if let Ok(mut f) = open_agent_log_file(&self.log_path) {
            let _ = f.write_all(line.as_bytes());
        }
        let _ = io::stderr().write_all(line.as_bytes());
    }

    pub fn progress(&self, msg: &str) {
        self.log(msg);
        if !self.is_sandboxed()
            && command_exists("plymouth")
            && Command::new("plymouth")
                .arg("--ping")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        {
            let _ = Command::new("plymouth")
                .args(["display-message", &format!("--text=GoForLinux: {msg}")])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    pub fn mark_done(&self, name: &str) {
        let _ = fs::create_dir_all(&self.state_dir);
        let _ = fs::write(self.state_dir.join(format!("{name}.done")), b"");
    }

    pub fn is_done(&self, name: &str) -> bool {
        self.state_dir.join(format!("{name}.done")).exists()
    }

    pub fn record_failure(&self, item: &str) {
        let _ = fs::create_dir_all(&self.state_dir);
        let path = self.state_dir.join("failed");
        let mut set = read_lines_set(&path);
        set.insert(item.to_string());
        let _ = write_lines_set(&path, &set);
        self.log(&format!("FAILED: {item}"));
    }

    pub fn clear_failure(&self, item: &str) {
        let path = self.state_dir.join("failed");
        if !path.exists() {
            return;
        }
        let mut set = read_lines_set(&path);
        if set.remove(item) {
            let _ = write_lines_set(&path, &set);
        }
    }

    pub fn failures(&self) -> Vec<String> {
        read_lines_set(&self.state_dir.join("failed"))
            .into_iter()
            .collect()
    }

    pub fn has_failures(&self) -> bool {
        !self.failures().is_empty()
    }
}

/// Redact embedded credentials (`scheme://user:pass@host`) before logging so proxy passwords
/// never leak into `/var/log/goforlinux.log` or stderr.
pub fn redact_url_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(scheme_idx) = rest.find("://") {
        let after_scheme = scheme_idx + 3;
        out.push_str(&rest[..after_scheme]);
        let tail = &rest[after_scheme..];
        let auth_end = tail
            .find(|c: char| {
                matches!(c, '/' | '?' | '#' | '"' | '\'' | '<' | '>') || c.is_whitespace()
            })
            .unwrap_or(tail.len());
        let authority = &tail[..auth_end];
        if let Some(at_pos) = authority.rfind('@') {
            out.push_str("<redacted>@");
            out.push_str(&authority[at_pos + 1..]);
        } else {
            out.push_str(authority);
        }
        rest = &tail[auth_end..];
    }
    out.push_str(rest);
    out
}

/// Open the agent log file with mode `0600` and `O_NOFOLLOW` so logs never expose diagnostics or
/// sanitized command traces to unprivileged local users or follow planted symlinks.
fn open_agent_log_file(path: &Path) -> io::Result<fs::File> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let f = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
        Ok(f)
    }
    #[cfg(not(unix))]
    {
        OpenOptions::new().create(true).append(true).open(path)
    }
}

pub fn join_root(root: &Path, abs: &str) -> PathBuf {
    if root.as_os_str().is_empty() {
        PathBuf::from(abs)
    } else {
        root.join(abs.trim_start_matches('/'))
    }
}

fn read_lines_set(path: &Path) -> BTreeSet<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn write_lines_set(path: &Path, items: &BTreeSet<String>) -> io::Result<()> {
    let mut body = String::new();
    for item in items {
        body.push_str(item);
        body.push('\n');
    }
    write_file_mode(path, body.as_bytes(), 0o644)
}

/// Write `data` atomically (random temp file + `create_new` + `O_NOFOLLOW` + rename) with
/// explicit POSIX permissions so no symlink squatting or umask race window exists.
pub fn write_file_mode(path: &Path, data: &[u8], mode: u32) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut rand_bytes = [0u8; 8];
    if getrandom::fill(&mut rand_bytes).is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ (std::process::id() as u64);
        rand_bytes = nanos.to_le_bytes();
    }
    let tmp_name = format!(".gfl-tmp-{}", hex::encode(rand_bytes));
    let tmp = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        if let Err(e) = f.write_all(data).and_then(|_| f.sync_all()) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        if let Err(e) = fs::set_permissions(&tmp, fs::Permissions::from_mode(mode)) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        if let Err(e) = f.write_all(data) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Verify that `base` itself and every existing component from `base` down to `target` (inclusive)
/// contains NO symbolic links. Prevents root-to-user-home symlink privilege escalation when
/// writing or chowning files under an untrusted user's `$HOME`.
pub fn verify_no_symlinks_under(base: &Path, target: &Path) -> io::Result<()> {
    if let Ok(bm) = fs::symlink_metadata(base)
        && bm.file_type().is_symlink()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing symlinked base directory `{}`", base.display()),
        ));
    }
    let rel = target.strip_prefix(base).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "target `{}` escapes base `{}`",
                target.display(),
                base.display()
            ),
        )
    })?;
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(seg) => {
                cur.push(seg);
                match fs::symlink_metadata(&cur) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            format!(
                                "SECURITY: refusing symlink component `{}` under `{}`",
                                cur.display(),
                                base.display()
                            ),
                        ));
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                    Err(e) => return Err(e),
                }
            }
            std::path::Component::CurDir => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unsafe path component in `{}`", target.display()),
                ));
            }
        }
    }
    Ok(())
}

fn ensure_dir_chain_nofollow(base: &Path, leaf: &Path) -> io::Result<()> {
    verify_no_symlinks_under(base, leaf)?;
    let Some(parent) = leaf.parent() else {
        return Ok(());
    };
    let rel = parent.strip_prefix(base).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path `{}` escapes `{}`", leaf.display(), base.display()),
        )
    })?;
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        let std::path::Component::Normal(seg) = comp else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unsafe component in directory chain",
            ));
        };
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_dir() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("SECURITY: refusing symlink/non-dir `{}`", cur.display()),
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => fs::create_dir(&cur)?,
            Err(e) => return Err(e),
        }
    }
    verify_no_symlinks_under(base, leaf)
}
/// Check whether a Unix group exists across NSS (`getent group`), `/etc/group`, AND
/// `/usr/lib/group` (critical for Fedora Atomic / Bazzite `nss-altfiles` where `wheel`
/// lives in `/usr/lib/group` rather than `/etc/group`).
pub fn group_exists(root_prefix: &Path, grp: &str) -> bool {
    if grp.is_empty() || grp.contains(':') {
        return false;
    }
    if root_prefix.as_os_str().is_empty()
        && command_exists("getent")
        && Command::new("getent")
            .args(["group", grp])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    {
        return true;
    }
    let prefix = format!("{grp}:");
    for db in ["/etc/group", "/usr/lib/group"] {
        if let Ok(raw) = fs::read_to_string(join_root(root_prefix, db))
            && raw.lines().any(|l| l.starts_with(&prefix))
        {
            return true;
        }
    }
    false
}

/// Read effective UID from `/proc/self/status` (pure Rust, zero libc dependency).
pub fn current_euid() -> u32 {
    if let Ok(raw) = fs::read_to_string("/proc/self/status") {
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                let mut parts = rest.split_whitespace();
                let _real = parts.next();
                if let Some(eff) = parts.next()
                    && let Ok(v) = eff.parse::<u32>()
                {
                    return v;
                }
            }
        }
    }
    u32::MAX
}

pub fn current_uid_gid() -> (u32, u32) {
    let mut uid = u32::MAX;
    let mut gid = u32::MAX;
    if let Ok(raw) = fs::read_to_string("/proc/self/status") {
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("Uid:")
                && let Some(first) = rest.split_whitespace().next()
                && let Ok(v) = first.parse::<u32>()
            {
                uid = v;
            } else if let Some(rest) = line.strip_prefix("Gid:")
                && let Some(first) = rest.split_whitespace().next()
                && let Ok(v) = first.parse::<u32>()
            {
                gid = v;
            }
        }
    }
    (uid, gid)
}

pub fn command_exists(bin: &str) -> bool {
    if bin.contains('/') {
        return Path::new(bin).is_file();
    }
    let Some(path_env) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_env) {
        let cand = dir.join(bin);
        if cand.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = fs::metadata(&cand)
                    && (meta.permissions().mode() & 0o111) != 0
                {
                    return true;
                }
            }
            #[cfg(not(unix))]
            {
                return true;
            }
        }
    }
    false
}

/// Detect whether we are currently running inside an installer chroot (`curtin in-target` / Anaconda `%post`).
pub fn is_in_chroot() -> bool {
    let detect_virt = command_exists("systemd-detect-virt")
        && Command::new("systemd-detect-virt")
            .arg("--chroot")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    #[cfg(unix)]
    {
        if detect_virt {
            return true;
        }
        use std::os::unix::fs::MetadataExt;
        if let (Ok(root_m), Ok(init_m)) = (fs::metadata("/"), fs::metadata("/proc/1/root/."))
            && (root_m.dev() != init_m.dev() || root_m.ino() != init_m.ino())
        {
            return true;
        }
        false
    }
    #[cfg(not(unix))]
    {
        detect_virt
    }
}

/// Look up `(uid, gid, home_dir)` for `username` from `<root>/etc/passwd`.
pub fn lookup_passwd_user(root_prefix: &Path, username: &str) -> Option<(u32, u32, PathBuf)> {
    let raw = fs::read_to_string(join_root(root_prefix, "/etc/passwd")).ok()?;
    for line in raw.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 6 && fields[0] == username {
            let uid = fields[2].parse::<u32>().ok()?;
            let gid = fields[3].parse::<u32>().ok()?;
            let home = if root_prefix.as_os_str().is_empty() {
                PathBuf::from(fields[5])
            } else {
                join_root(root_prefix, fields[5])
            };
            return Some((uid, gid, home));
        }
    }
    None
}

/// Recursively `lchown` a path inside the target root to `(uid, gid)` when running as root.
/// Uses `symlink_metadata` + `lchown` so symlinks planted inside a user's home directory are
/// NEVER followed to arbitrary root-owned files (e.g. `/etc/shadow`).
pub fn chown_recursive_if_root(path: &Path, uid: u32, gid: u32) {
    #[cfg(unix)]
    {
        if current_euid() != 0 {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(path) else {
            return;
        };
        let _ = std::os::unix::fs::lchown(path, Some(uid), Some(gid));
        if meta.file_type().is_dir()
            && let Ok(entries) = fs::read_dir(path)
        {
            for entry in entries.flatten() {
                chown_recursive_if_root(&entry.path(), uid, gid);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, uid, gid);
    }
}

/// Compute the exact ancestor chain `[home/c1, home/c1/c2, ..., home/rel]` for a clean
/// relative path under `home`, rejecting empty paths, `.`, `..`, root dirs, or prefixes.
pub(crate) fn user_rel_chown_targets(home: &Path, rel: &str) -> Option<Vec<PathBuf>> {
    let mut targets = Vec::new();
    let mut cur = home.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            std::path::Component::Normal(seg) => {
                cur.push(seg);
                targets.push(cur.clone());
            }
            _ => return None,
        }
    }
    if targets.is_empty() {
        None
    } else {
        Some(targets)
    }
}

/// Write a file into `/etc/skel/<rel>` and `<home>/<rel>` with proper ownership, refusing any
/// symbolic link along `<home>/<rel>` to prevent root-to-user-home privilege escalation.
///
/// Updates ownership in O(depth) via non-recursive `lchown` along the exact path chain
/// (`user_rel_chown_targets`) instead of recursively traversing `$HOME/.local` or `$HOME/.var`.
pub fn write_user_file(
    paths: &AgentPaths,
    username: &str,
    rel_path: &str,
    content: &str,
) -> io::Result<()> {
    let rel = rel_path.trim_start_matches('/');
    if user_rel_chown_targets(Path::new("/"), rel).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unsafe user relative path `{rel_path}`"),
        ));
    }
    let payload: Vec<u8> = if content.is_empty() {
        Vec::new()
    } else {
        format!("{content}\n").into_bytes()
    };
    let skel_dst = paths.root_path(&format!("/etc/skel/{rel}"));
    write_file_mode(&skel_dst, &payload, 0o644)?;

    if let Some((uid, gid, home)) = lookup_passwd_user(&paths.root_prefix, username)
        && fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir())
    {
        let dst = home.join(rel);
        if let Err(e) = ensure_dir_chain_nofollow(&home, &dst) {
            paths.log(&format!("blocked unsafe user file write: {e}"));
            return Err(e);
        }
        write_file_mode(&dst, &payload, 0o644)?;
        verify_no_symlinks_under(&home, &dst)?;
        #[cfg(unix)]
        if current_euid() == 0
            && let Some(targets) = user_rel_chown_targets(&home, rel)
        {
            for target in targets {
                let _ = std::os::unix::fs::lchown(&target, Some(uid), Some(gid));
            }
        }
        #[cfg(not(unix))]
        let _ = (uid, gid);
    }
    Ok(())
}

/// Write a secret file strictly into `<home>/<rel>` with mode `0600` and proper ownership.
/// NEVER writes to `/etc/skel/` and refuses any symlink along `<home>/<rel>`.
pub fn write_user_secret_file(
    paths: &AgentPaths,
    username: &str,
    rel_path: &str,
    content: &str,
) -> io::Result<()> {
    let rel = rel_path.trim_start_matches('/');
    if user_rel_chown_targets(Path::new("/"), rel).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unsafe user relative path `{rel_path}`"),
        ));
    }
    let Some((uid, gid, home)) = lookup_passwd_user(&paths.root_prefix, username) else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("user `{username}` not found in /etc/passwd"),
        ));
    };
    if !fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir()) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "home directory `{}` is not a real directory",
                home.display()
            ),
        ));
    }
    let dst = home.join(rel);
    if let Err(e) = ensure_dir_chain_nofollow(&home, &dst) {
        paths.log(&format!("blocked unsafe user secret file write: {e}"));
        return Err(e);
    }
    let payload: Vec<u8> = if content.is_empty() {
        Vec::new()
    } else if content.ends_with('\n') {
        content.as_bytes().to_vec()
    } else {
        format!("{content}\n").into_bytes()
    };
    write_file_mode(&dst, &payload, 0o600)?;
    verify_no_symlinks_under(&home, &dst)?;
    #[cfg(unix)]
    if current_euid() == 0
        && let Some(targets) = user_rel_chown_targets(&home, rel)
    {
        for target in targets {
            let _ = std::os::unix::fs::lchown(&target, Some(uid), Some(gid));
        }
    }
    #[cfg(not(unix))]
    let _ = (uid, gid);
    Ok(())
}

/// Safely resolve a user's localized Desktop directory without sourcing `user-dirs.dirs` as shell.
pub fn resolve_user_desktop_dir(home: &Path) -> PathBuf {
    let dirs_file = home.join(".config/user-dirs.dirs");
    if let Ok(raw) = fs::read_to_string(&dirs_file) {
        for line in raw.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("XDG_DESKTOP_DIR=\"$HOME/")
                && let Some(rel) = rest.strip_suffix('"')
                && !rel.is_empty()
                && !rel.contains("..")
                && !rel.starts_with('/')
            {
                return home.join(rel);
            }
        }
    }
    home.join("Desktop")
}

/// Run an external command, appending stdout+stderr to `paths.log_path`, returning exit status.
pub fn run_logged(paths: &AgentPaths, program: &str, args: &[&str], env: &[(&str, &str)]) -> bool {
    let mut cmd = Command::new(program);
    cmd.args(args);
    for &(k, v) in env {
        cmd.env(k, v);
    }
    match cmd.output() {
        Ok(out) => {
            append_output_to_log(paths, program, args, &out);
            out.status.success()
        }
        Err(e) => {
            paths.log(&format!("spawn failed: {program} {args:?}: {e}"));
            false
        }
    }
}

fn append_output_to_log(paths: &AgentPaths, program: &str, args: &[&str], out: &Output) {
    if let Ok(mut f) = open_agent_log_file(&paths.log_path) {
        let cmdline = redact_url_credentials(&format!("$ {program} {}", args.join(" ")));
        let _ = writeln!(f, "{cmdline}");
        if !out.stdout.is_empty() {
            let safe = redact_url_credentials(&String::from_utf8_lossy(&out.stdout));
            let _ = f.write_all(safe.as_bytes());
        }
        if !out.stderr.is_empty() {
            let safe = redact_url_credentials(&String::from_utf8_lossy(&out.stderr));
            let _ = f.write_all(safe.as_bytes());
        }
    }
}

mod net;
pub use net::*;

/// PCI GPU device record discovered directly from `/sys/bus/pci/devices/*` (zero `lspci | grep` SIGPIPE).
#[derive(Debug, Clone, serde::Serialize)]
pub struct PciGpuInfo {
    pub bdf: String,
    pub class: String,
    pub vendor: String,
    pub device: String,
    pub driver: String,
    #[serde(skip_serializing)]
    pub vendor_label: String,
}

pub fn pci_vendor_label(vendor: &str) -> &'static str {
    match vendor {
        "0x10de" => "NVIDIA",
        "0x1002" => "AMD/ATI",
        "0x8086" => "Intel",
        "0x1af4" => "VirtIO",
        "0x1234" => "QEMU",
        "0x15ad" => "VMware",
        _ => "PCI",
    }
}

pub fn detect_pci_gpus(sys_pci_dir: &Path) -> Vec<PciGpuInfo> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(sys_pci_dir) else {
        return out;
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dev_dir in dirs {
        let Ok(cls_raw) = fs::read_to_string(dev_dir.join("class")) else {
            continue;
        };
        let cls = cls_raw.trim().to_ascii_lowercase();
        // 0x0300xx = VGA controller, 0x0302xx = 3D controller (Optimus dGPU)
        if !cls.starts_with("0x0300") && !cls.starts_with("0x0302") {
            continue;
        }
        let bdf = dev_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let vendor = fs::read_to_string(dev_dir.join("vendor"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let device = fs::read_to_string(dev_dir.join("device"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let driver = fs::read_link(dev_dir.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unbound".to_string());
        let vendor_label = pci_vendor_label(&vendor).to_string();
        out.push(PciGpuInfo {
            bdf,
            class: cls,
            vendor,
            device,
            driver,
            vendor_label,
        });
    }
    out
}

pub fn has_pci_vendor(sys_pci_dir: &Path, vendor_hex: &str) -> bool {
    detect_pci_gpus(sys_pci_dir)
        .iter()
        .any(|g| g.vendor.eq_ignore_ascii_case(vendor_hex))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecureBootState {
    Enabled,
    Disabled,
    LegacyBios,
    Unknown,
}

impl SecureBootState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
            Self::LegacyBios => "legacy_bios",
            Self::Unknown => "uefi_unknown_sb",
        }
    }
}

pub fn detect_secure_boot(sys_efi_dir: &Path) -> SecureBootState {
    let sb_var = sys_efi_dir.join("efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c");
    if let Ok(bytes) = fs::read(&sb_var)
        && bytes.len() >= 5
    {
        return match bytes[4] {
            1 => SecureBootState::Enabled,
            0 => SecureBootState::Disabled,
            _ => SecureBootState::Unknown,
        };
    }
    if command_exists("mokutil")
        && let Ok(out) = Command::new("mokutil")
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .arg("--sb-state")
            .output()
    {
        let txt = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        if txt.contains("secureboot disabled")
            || txt.contains("doesn't support secure boot")
            || txt.contains("does not support secure boot")
        {
            return SecureBootState::Disabled;
        }
        if txt.contains("secureboot enabled") {
            return SecureBootState::Enabled;
        }
    }
    if !is_in_chroot() {
        if !sys_efi_dir.is_dir() {
            return SecureBootState::LegacyBios;
        }
        let efivars = sys_efi_dir.join("efivars");
        if efivars.is_dir()
            && !sb_var.exists()
            && fs::read_dir(&efivars)
                .ok()
                .is_some_and(|mut it| it.next().is_some())
        {
            return SecureBootState::Disabled;
        }
    }
    SecureBootState::Unknown
}

/// Unescape `/proc/mounts` octal escape sequences (e.g. `\040` -> `' '`).
pub(crate) fn unescape_proc_mount_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && bytes[i + 1..=i + 3]
                .iter()
                .all(|&b| (b'0'..=b'7').contains(&b))
        {
            let val =
                ((bytes[i + 1] - b'0') << 6) | ((bytes[i + 2] - b'0') << 3) | (bytes[i + 3] - b'0');
            out.push(val);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// RAII guard for `/run/gfl-offline-cache` mounts: guarantees `umount` + `rmdir` on Drop!
pub struct OfflineCacheGuard {
    pub dir: PathBuf,
    mount_point: Option<PathBuf>,
}

impl OfflineCacheGuard {
    pub fn locate_or_mount(paths: &AgentPaths) -> Option<Self> {
        let candidates = [
            paths.root_path("/var/lib/gfl/staging"),
            paths.root_path("/var/cache/gfl-offline-cache"),
            paths.root_path("/run/gfl-offline-cache"),
            PathBuf::from("/cdrom/gfl/cache"),
            PathBuf::from("/isodevice/gfl/cache"),
        ];
        for cand in candidates {
            if is_valid_offline_cache_dir(&cand) {
                return Some(Self {
                    dir: cand,
                    mount_point: None,
                });
            }
        }
        if paths.is_sandboxed() {
            return None;
        }
        for label in ["GFL_VAULT", "GFLCACHE"] {
            if let Some(dev) = find_block_by_label(label) {
                let mp = PathBuf::from("/run/gfl-offline-cache");
                let _ = fs::create_dir_all(&mp);
                let ok = Command::new("mount")
                    .args([
                        "-o",
                        "ro,nosuid,nodev,noexec",
                        &dev.to_string_lossy(),
                        &mp.to_string_lossy(),
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if ok && is_valid_offline_cache_dir(&mp) {
                    return Some(Self {
                        dir: mp.clone(),
                        mount_point: Some(mp),
                    });
                }
                if ok {
                    let _ = Command::new("umount").arg(&mp).status();
                }
                let _ = fs::remove_dir(&mp);
            }
        }
        None
    }
}

impl Drop for OfflineCacheGuard {
    fn drop(&mut self) {
        if let Some(ref mp) = self.mount_point {
            let _ = Command::new("umount")
                .arg(mp)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = fs::remove_dir(mp);
        }
    }
}

pub fn is_valid_offline_cache_dir(dir: &Path) -> bool {
    dir.join(".ostree/repo/summary.idx").is_file()
        || dir.join("gfl-cache-manifest.json").is_file()
        || dir.join("flatpak-repo.sqfs").is_file()
        || dir.join("apt-local.sqfs").is_file()
}

pub fn find_block_by_label(label: &str) -> Option<PathBuf> {
    for variant in [label.to_string(), label.to_ascii_lowercase()] {
        let p = Path::new("/dev/disk/by-label").join(&variant);
        if p.exists() {
            return Some(fs::canonicalize(&p).unwrap_or(p));
        }
    }
    if command_exists("blkid")
        && let Ok(out) = Command::new("blkid")
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .args(["-L", label])
            .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(PathBuf::from(s));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_url_credentials_scrubs_proxy_passwords_and_keeps_clean_urls() {
        assert_eq!(
            redact_url_credentials("proxy http://alice:p@ss123@127.0.0.1:7890/path ok"),
            "proxy http://<redacted>@127.0.0.1:7890/path ok"
        );
        assert_eq!(
            redact_url_credentials("curl https://example.org/file.deb user@domain.com"),
            "curl https://example.org/file.deb user@domain.com"
        );
    }

    #[test]
    fn locates_staged_offline_cache_under_var_lib_gfl_staging() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("sandbox-root");
        let staging = root.join("var/lib/gfl/staging");
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("gfl-cache-manifest.json"), b"{}").unwrap();
        let paths = AgentPaths::resolve(Some(root), None, None);
        let guard = OfflineCacheGuard::locate_or_mount(&paths)
            .expect("sandbox OfflineCacheGuard must discover /var/lib/gfl/staging");
        assert_eq!(guard.dir, staging);
    }

    #[test]
    fn user_rel_chown_targets_builds_exact_ancestor_chain_and_rejects_traversal() {
        let home = Path::new("/home/gamer");
        let targets =
            user_rel_chown_targets(home, ".local/share/bazzite/announcements_seen/32e48a89")
                .expect("valid relative path");
        assert_eq!(
            targets,
            vec![
                PathBuf::from("/home/gamer/.local"),
                PathBuf::from("/home/gamer/.local/share"),
                PathBuf::from("/home/gamer/.local/share/bazzite"),
                PathBuf::from("/home/gamer/.local/share/bazzite/announcements_seen"),
                PathBuf::from("/home/gamer/.local/share/bazzite/announcements_seen/32e48a89"),
            ]
        );
        assert!(user_rel_chown_targets(home, "").is_none());
        assert!(user_rel_chown_targets(home, "../etc/passwd").is_none());
        assert!(user_rel_chown_targets(home, "./foo").is_none());
        assert!(user_rel_chown_targets(home, "/abs/path").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn proxy_policy_strips_and_injects_env_and_redacts_probe_failures() {
        // 1. DirectOnly removes all 8 proxy env vars even when present on the command.
        let mut cmd = Command::new("/bin/sh");
        cmd.args([
            "-c",
            "printf '%s|%s|%s' \"$http_proxy\" \"$HTTPS_PROXY\" \"$NO_PROXY\"",
        ]);
        cmd.env("http_proxy", "http://127.0.0.1:7890");
        cmd.env("HTTPS_PROXY", "http://127.0.0.1:7890");
        cmd.env("NO_PROXY", "localhost");
        apply_proxy_policy(&mut cmd, &ProxyPolicy::DirectOnly, true);
        let out = cmd.output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "||");

        // 2. Explicit with allow_credentials=false omits authenticated URLs while clearing inherited vars.
        let sec_auth = TargetPlanSecrets {
            wifi: None,
            proxy_http: Some("http://alice:Secret99@192.168.1.2:7890".into()),
            proxy_https: Some("http://192.168.1.2:7890".into()),
            no_proxy: "localhost,127.0.0.1".into(),
        };
        let mut cmd2 = Command::new("/bin/sh");
        cmd2.args([
            "-c",
            "printf '%s|%s|%s' \"$http_proxy\" \"$HTTPS_PROXY\" \"$no_proxy\"",
        ]);
        cmd2.env("http_proxy", "http://stale:9999");
        apply_proxy_policy(&mut cmd2, &ProxyPolicy::Explicit(sec_auth.clone()), false);
        let out2 = cmd2.output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out2.stdout),
            "|http://192.168.1.2:7890|localhost,127.0.0.1"
        );

        // 3. Explicit with allow_credentials=true injects both URLs.
        let mut cmd3 = Command::new("/bin/sh");
        cmd3.args(["-c", "printf '%s|%s' \"$http_proxy\" \"$HTTPS_PROXY\""]);
        apply_proxy_policy(&mut cmd3, &ProxyPolicy::Explicit(sec_auth), true);
        let out3 = cmd3.output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out3.stdout),
            "http://alice:Secret99@192.168.1.2:7890|http://192.168.1.2:7890"
        );

        // 4. probe_url_with_detail redacts proxy credentials in failure messages.
        if command_exists("curl") {
            let dead_proxy = TargetPlanSecrets {
                wifi: None,
                proxy_http: Some("http://bob:ProbeSecret42@127.0.0.1:1".into()),
                proxy_https: Some("http://bob:ProbeSecret42@127.0.0.1:1".into()),
                no_proxy: String::new(),
            };
            let err = probe_url_with_detail(
                "https://127.0.0.1:1/summary.idx",
                &ProxyPolicy::Explicit(dead_proxy),
            )
            .unwrap_err();
            assert!(
                !err.contains("ProbeSecret42"),
                "probe error leaked creds: {err}"
            );
            assert!(
                err.contains("curl exited"),
                "expected curl exit code: {err}"
            );
        }

        // 5. first_stderr_line MUST redact credentials even when URL straddles the 240-char truncation boundary.
        let long_prefix = "x".repeat(220);
        let long_stderr =
            format!("{long_prefix} http://alice:BoundarySecret99@proxy.lan:7890 fail");
        let redacted = first_stderr_line(long_stderr.as_bytes());
        assert!(
            !redacted.contains("BoundarySecret99"),
            "first_stderr_line leaked creds across truncation boundary: {redacted}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn live_socket_probe_handles_range_416_captive_portal_and_unreachable_proxy_direct_fallback() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        if !command_exists("curl") {
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let resp: &[u8] = if req.contains("GET /captive") {
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 38\r\nConnection: close\r\n\r\n<!DOCTYPE html><html>Captive!</html>\r\n"
                } else if req.contains("GET /no-range")
                    && req.to_ascii_lowercase().contains("range:")
                {
                    b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 14\r\nConnection: close\r\n\r\nostree-summary"
                };
                let _ = stream.write_all(resp);
            }
        });

        // 1. Server rejecting `Range:` with 416 succeeds via automatic non-Range retry (2 requests).
        let no_range_url = format!("http://127.0.0.1:{port}/no-range");
        assert!(
            probe_url_with_detail(&no_range_url, &ProxyPolicy::DirectOnly).is_ok(),
            "expected Range-416 retry to succeed"
        );

        // 2. HTML captive portal is rejected explicitly (1 request).
        let captive_url = format!("http://127.0.0.1:{port}/captive");
        let captive_err =
            probe_url_with_detail(&captive_url, &ProxyPolicy::DirectOnly).unwrap_err();
        assert!(
            captive_err.contains("HTML captive portal"),
            "unexpected captive portal error: {captive_err}"
        );

        // 3. Unreachable routable proxy (`proxy.invalid`, RFC 2606 NXDOMAIN) falls back to DirectOnly (1 request).
        let tmp = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(tmp.path().to_path_buf()), None, None);
        let roaming_secrets = TargetPlanSecrets {
            wifi: None,
            proxy_http: Some("http://proxy.invalid:7890".into()),
            proxy_https: Some("http://proxy.invalid:7890".into()),
            no_proxy: String::new(),
        };
        let summary_url = format!("http://127.0.0.1:{port}/summary.idx");
        let resolved = resolve_proxy_policy_with_urls(&paths, &roaming_secrets, &[summary_url]);
        assert_eq!(resolved, ProxyPolicy::DirectOnly);

        let _ = server.join();
    }
}
