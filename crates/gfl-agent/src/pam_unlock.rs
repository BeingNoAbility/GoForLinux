//! Self-destructing PAM first-login secret unlock (`gfl-agent pam-unlock` & `unlock-secrets`).
//!
//! Configured via `/usr/share/pam-configs/goforlinux-unlock`:
//! ```text
//! optional pam_exec.so expose_authtok quiet /usr/local/bin/gfl-agent pam-unlock
//! ```
//!
//! Security & reliability invariants:
//! - Only triggers when `PAM_SERVICE == "gdm-password"` and `PAM_USER == meta.username`.
//! - Pre-allocates a fixed `Zeroizing<Vec<u8>>` locked in RAM (`mlock` BEFORE `read()`) and holds
//!   the lock across `unseal_secrets()`, wiping before `munlock` on drop.
//! - Unseals `/var/lib/gfl/staging/secrets.age` (`GFLSEC01`: Argon2id 64 MiB + ChaCha20-Poly1305),
//!   materializes `0600` NetworkManager Wi-Fi keyfile + properly-scoped proxy drop-ins (user-private
//!   `0600 ~/.config/environment.d/` when credentials exist; `0644 /etc/environment.d/` otherwise),
//!   configures Docker proxy if enabled, shreds `secrets.age`, and removes the PAM hook cleanly via
//!   bounded-timeout `pam-auth-update --package --remove` BEFORE unlinking the config file.
//! - **In PAM mode, NEVER fails non-zero** so a user's GDM desktop login can NEVER be locked out!

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use gfl_schema::{
    NM_CONNECTION_PATH, TargetPlanMeta, TargetPlanSecrets, render_wifi_keyfile, unseal_secrets,
};
use zeroize::{Zeroize, Zeroizing};

use crate::sys::{AgentPaths, command_exists, write_file_mode, write_user_secret_file};

pub const SECRETS_AGE_PATH: &str = "/var/lib/gfl/staging/secrets.age";
pub const PAM_UNLOCK_CONFIG_PATH: &str = "/usr/share/pam-configs/goforlinux-unlock";
const MAX_PASSPHRASE_BYTES: usize = 4096;
const PAM_SUBPROCESS_TIMEOUT: Duration = Duration::from_secs(3);

/// Fixed-capacity RAM-locked passphrase buffer: `mlock`ed BEFORE reading stdin, kept locked
/// throughout Argon2id + ChaCha20-Poly1305 unsealing, and zeroized BEFORE `munlock` on drop.
pub(crate) struct MlockedPassphraseBuf {
    buf: Zeroizing<Vec<u8>>,
    len: usize,
    #[cfg(unix)]
    locked: bool,
}

impl MlockedPassphraseBuf {
    pub(crate) fn new() -> Self {
        let buf = Zeroizing::new(vec![0u8; MAX_PASSPHRASE_BYTES]);
        #[cfg(unix)]
        let locked = unsafe { libc::mlock(buf.as_ptr() as *const libc::c_void, buf.len()) == 0 };
        Self {
            buf,
            len: 0,
            #[cfg(unix)]
            locked,
        }
    }

    pub(crate) fn read_from<R: Read>(&mut self, mut reader: R) {
        let mut total = 0usize;
        while total < self.buf.len() {
            match reader.read(&mut self.buf[total..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    total += n;
                    if self.buf[..total]
                        .iter()
                        .any(|&b| b == 0 || b == b'\n' || b == b'\r')
                    {
                        break;
                    }
                }
            }
        }
        // `pam_exec expose_authtok` passes the token terminated by NUL (`\0`) or LF (`\n`).
        let end = self.buf[..total]
            .iter()
            .position(|&b| b == 0 || b == b'\n' || b == b'\r')
            .unwrap_or(total);
        // Zero any trailing bytes beyond the terminator immediately.
        if total > end {
            self.buf[end..total].zeroize();
        }
        self.len = end;
    }

    /// Read a single line directly into the `mlock`ed buffer without consuming bytes past `\n`
    /// (safe for consecutive password + confirmation prompts on `/dev/tty1` or `BufRead` streams).
    pub(crate) fn read_line_from<R: io::BufRead + ?Sized>(&mut self, reader: &mut R) {
        self.buf.as_mut_slice().zeroize();
        self.len = 0;
        let mut done = false;
        while !done {
            let Ok(avail) = reader.fill_buf() else {
                break;
            };
            if avail.is_empty() {
                break;
            }
            let mut take = avail.len();
            if let Some(nl) = avail.iter().position(|&b| b == b'\n' || b == 0) {
                take = nl + 1;
                done = true;
            }
            for &b in &avail[..take] {
                if b == b'\n' || b == b'\r' || b == 0 {
                    continue;
                }
                if self.len < self.buf.len() {
                    self.buf[self.len] = b;
                    self.len += 1;
                }
            }
            reader.consume(take);
        }
    }

    pub(crate) fn as_str(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.buf[..self.len])
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Drop for MlockedPassphraseBuf {
    fn drop(&mut self) {
        self.buf.zeroize();
        #[cfg(unix)]
        if self.locked {
            unsafe {
                let _ = libc::munlock(self.buf.as_ptr() as *const libc::c_void, self.buf.len());
            }
            self.locked = false;
        }
    }
}

#[cfg(unix)]
pub(crate) struct TermiosEchoGuard {
    fd: libc::c_int,
    orig: libc::termios,
    active: bool,
}

#[cfg(unix)]
impl TermiosEchoGuard {
    pub(crate) fn disable_echo_if_tty(fd: libc::c_int) -> Option<Self> {
        unsafe {
            if libc::isatty(fd) != 1 {
                return None;
            }
            let mut orig: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut orig) != 0 {
                return None;
            }
            let mut muted = orig;
            muted.c_lflag &= !libc::ECHO;
            if libc::tcsetattr(fd, libc::TCSANOW, &muted) != 0 {
                return None;
            }
            Some(Self {
                fd,
                orig,
                active: true,
            })
        }
    }
}

#[cfg(unix)]
impl Drop for TermiosEchoGuard {
    fn drop(&mut self) {
        if self.active {
            unsafe {
                let _ = libc::tcsetattr(self.fd, libc::TCSANOW, &self.orig);
            }
            self.active = false;
            eprintln!();
        }
    }
}

/// Run a child command with a strict wall-clock timeout so PAM login can never hang on D-Bus or
/// package manager locks.
fn run_cmd_with_timeout(cmd: &mut Command, timeout: Duration) -> bool {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Overwrite a secret file with zeros, sync, and unlink it so ciphertext does not linger on disk.
fn shred_and_remove(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_file()
    {
        let len = meta.len() as usize;
        if len > 0
            && let Ok(mut f) = OpenOptions::new().write(true).open(path)
        {
            let zeros = vec![0u8; len.min(65536)];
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
        let _ = fs::remove_file(path);
    }
}

/// Remove the PAM config drop-in and refresh `/etc/pam.d/*` so `pam-unlock` never fires again.
///
/// Runs `pam-auth-update --package --remove goforlinux-unlock` BEFORE unlinking the config file
/// so `pam-auth-update` can inspect the profile cleanly (without `--force` which overwrites
/// unrelated local admin PAM edits), and ONLY unlinks the config once `pam-auth-update` succeeds.
fn remove_pam_config(paths: &AgentPaths) {
    let mut removed_ok = true;
    if !paths.is_sandboxed() && command_exists("pam-auth-update") {
        let mut cmd = Command::new("pam-auth-update");
        cmd.env("DEBIAN_FRONTEND", "noninteractive").args([
            "--package",
            "--remove",
            "goforlinux-unlock",
        ]);
        removed_ok = run_cmd_with_timeout(&mut cmd, PAM_SUBPROCESS_TIMEOUT);
        if !removed_ok {
            paths.log(
                "WARNING: pam-auth-update --package --remove goforlinux-unlock did not succeed; retaining profile for next cleanup",
            );
        }
    }
    if removed_ok {
        let cfg = paths.root_path(PAM_UNLOCK_CONFIG_PATH);
        let _ = fs::remove_file(&cfg);
    }
}

fn normalize_socks5_scheme(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("socks5://") {
        format!("socks5h://{rest}")
    } else {
        url.to_string()
    }
}

fn url_has_credentials(url: &str) -> bool {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

fn is_valid_no_proxy(val: &str) -> bool {
    !val.is_empty() && gfl_schema::is_valid_no_proxy(val)
}

fn materialize_secrets(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
) -> Result<(), String> {
    if let Some(wifi) = &secrets.wifi {
        let nm_path = paths.root_path(NM_CONNECTION_PATH);
        let keyfile = render_wifi_keyfile(wifi);
        write_file_mode(&nm_path, keyfile.as_bytes(), 0o600)
            .map_err(|e| format!("write {}: {e}", nm_path.display()))?;
        if !paths.is_sandboxed() && command_exists("nmcli") {
            let mut cmd = Command::new("nmcli");
            cmd.args(["connection", "reload"]);
            let _ = run_cmd_with_timeout(&mut cmd, PAM_SUBPROCESS_TIMEOUT);
        }
    }

    let mut sanitized = secrets.clone();
    let _ = sanitized.strip_host_only_proxies();
    sanitized.proxy_http = sanitized
        .proxy_http
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(normalize_socks5_scheme);
    sanitized.proxy_https = sanitized
        .proxy_https
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(normalize_socks5_scheme);
    let clean_no_proxy = sanitized.no_proxy.trim().to_string();
    sanitized.no_proxy = if is_valid_no_proxy(&clean_no_proxy) {
        clean_no_proxy
    } else {
        String::new()
    };

    let mut env_lines = Vec::new();
    let mut has_credentials = false;
    if let Some(http) = sanitized.proxy_http.as_deref() {
        has_credentials |= url_has_credentials(http);
        env_lines.push(format!("http_proxy={http}"));
        env_lines.push(format!("HTTP_PROXY={http}"));
    }
    if let Some(https) = sanitized.proxy_https.as_deref() {
        has_credentials |= url_has_credentials(https);
        env_lines.push(format!("https_proxy={https}"));
        env_lines.push(format!("HTTPS_PROXY={https}"));
    }
    if !env_lines.is_empty() {
        if !sanitized.no_proxy.is_empty() {
            env_lines.push(format!("no_proxy={}", sanitized.no_proxy));
            env_lines.push(format!("NO_PROXY={}", sanitized.no_proxy));
        }
        let env_body = env_lines.join("\n") + "\n";
        if has_credentials {
            // Authenticated proxy URLs MUST NEVER be world-readable in `/etc/environment.d/`
            // nor unreadable `0600 root:root` there. Write strictly to user-private `0600`!
            write_user_secret_file(
                paths,
                &meta.username,
                ".config/environment.d/95-goforlinux-proxy.conf",
                &env_body,
            )
            .map_err(|e| format!("write user-private proxy environment.d: {e}"))?;
        } else {
            // Credential-free proxy URLs go in `0644 /etc/environment.d/` so user sessions can read them.
            write_file_mode(
                &paths.root_path("/etc/environment.d/95-goforlinux-proxy.conf"),
                env_body.as_bytes(),
                0o644,
            )
            .map_err(|e| format!("write /etc/environment.d/95-goforlinux-proxy.conf: {e}"))?;
        }
        // Split APT proxy into `0644 /etc/apt/apt.conf.d/95goforlinux-proxy` (credential-free)
        // + `0600 _apt:root /etc/apt/auth.conf.d/95goforlinux-proxy.conf` (credentials) per
        // `apt_auth.conf(5)` so non-root `apt-cache` works while `nobody`/`nogroup` are denied!
        crate::apply::write_apt_proxy_config(
            paths,
            sanitized.proxy_http.as_deref(),
            sanitized.proxy_https.as_deref(),
        )
        .map_err(|e| format!("write APT proxy config: {e}"))?;
        crate::apply::configure_docker_proxy(paths, meta, &sanitized);
    }
    Ok(())
}

/// Core testable unlock entry point.
pub fn unlock_secrets_with_reader<R: Read>(
    paths: &AgentPaths,
    pam_service: Option<&str>,
    pam_user: Option<&str>,
    interactive: bool,
    reader: R,
) -> Result<(), String> {
    let meta = match paths.load_meta() {
        Ok(m) => m,
        Err(e) => {
            if interactive {
                return Err(format!("load plan-meta.json: {e}"));
            }
            return Ok(());
        }
    };

    if !interactive {
        let svc_ok = pam_service == Some("gdm-password");
        let user_ok = pam_user == Some(meta.username.as_str());
        if !svc_ok || !user_ok {
            return Ok(());
        }
    }

    let age_path = paths.root_path(SECRETS_AGE_PATH);
    if !age_path.is_file() {
        remove_pam_config(paths);
        return Ok(());
    }

    let sealed = match fs::read(&age_path) {
        Ok(b) => b,
        Err(e) => {
            paths.log(&format!("pam-unlock: failed to read secrets.age: {e}"));
            return if interactive {
                Err(format!("read {}: {e}", age_path.display()))
            } else {
                Ok(())
            };
        }
    };

    let mut pass_buf = MlockedPassphraseBuf::new();
    pass_buf.read_from(reader);
    if pass_buf.is_empty() {
        return if interactive {
            Err("empty passphrase".into())
        } else {
            Ok(())
        };
    }

    let passphrase = match pass_buf.as_str() {
        Ok(s) => s,
        Err(_) => {
            paths.log("pam-unlock: passphrase is not valid UTF-8");
            return if interactive {
                Err("passphrase is not valid UTF-8".into())
            } else {
                Ok(())
            };
        }
    };

    let secrets = match unseal_secrets(&sealed, passphrase) {
        Ok(s) => s,
        Err(e) => {
            paths.log(&format!(
                "pam-unlock: could not decrypt secrets.age (leaving sealed for retry): {e}"
            ));
            return if interactive {
                Err(format!("decryption failed: {e}"))
            } else {
                Ok(())
            };
        }
    };
    drop(pass_buf);

    if let Err(e) = materialize_secrets(paths, &meta, &secrets) {
        paths.log(&format!("pam-unlock: failed to materialize secrets: {e}"));
        return if interactive { Err(e) } else { Ok(()) };
    }

    shred_and_remove(&age_path);
    remove_pam_config(paths);
    paths.mark_done("pam-unlocked");
    // If Stage 2 (`gfl-online-finish.service`) deferred earlier while waiting for sealed Wi-Fi /
    // proxy credentials, kick it non-blockingly now that NetworkManager/proxy are live.
    if !paths.is_sandboxed()
        && !paths.is_done("online-finish")
        && paths
            .root_path("/etc/systemd/system/gfl-online-finish.service")
            .is_file()
        && command_exists("systemctl")
    {
        let mut cmd = Command::new("systemctl");
        cmd.args(["start", "--no-block", "gfl-online-finish.service"]);
        let _ = run_cmd_with_timeout(&mut cmd, PAM_SUBPROCESS_TIMEOUT);
    }
    paths.log("pam-unlock: decrypted secrets.age, configured NetworkManager/proxy, shredded vault, and removed PAM hook");
    Ok(())
}

/// Entry point for `gfl-agent pam-unlock` (always returns `Ok(())` so GDM login is never blocked).
pub fn run_pam_unlock(paths: &AgentPaths) -> Result<(), String> {
    let svc = std::env::var("PAM_SERVICE").ok();
    let user = std::env::var("PAM_USER").ok();
    let _ = unlock_secrets_with_reader(
        paths,
        svc.as_deref(),
        user.as_deref(),
        false,
        io::stdin().lock(),
    );
    Ok(())
}

/// Interactive fallback (`sudo gfl-agent unlock-secrets`) when `auto_login = true` bypassed GDM PAM.
pub fn run_unlock_secrets_interactive(paths: &AgentPaths) -> Result<(), String> {
    eprint!("Enter GoForLinux login passphrase to unlock pre-seeded Wi-Fi/proxy: ");
    let _ = io::stderr().flush();
    #[cfg(unix)]
    let _echo_guard = TermiosEchoGuard::disable_echo_if_tty(libc::STDIN_FILENO);
    unlock_secrets_with_reader(paths, None, None, true, io::stdin().lock())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Cursor;

    use gfl_schema::{
        ContainerRuntime, DistroFamily, ImePreset, RegionProfile, TargetPlanMeta, WifiConfig,
        WifiSecurity, seal_secrets,
    };

    use super::*;

    fn setup_sandbox_with_sealed_secrets(
        pass: &str,
        proxy_http: &str,
        container_runtime: ContainerRuntime,
    ) -> (tempfile::TempDir, AgentPaths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(dir.path().to_path_buf()), None, None);
        let meta = TargetPlanMeta {
            schema_version: 2,
            gfl_version: "2.0.0".into(),
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            family: DistroFamily::Ubuntu,
            dualboot_safe: true,
            ubuntu_codename: "resolute".into(),
            region: RegionProfile::Cn,
            username: "alex".into(),
            display_name: "Alex".into(),
            hostname: "alex-pc".into(),
            locale: "zh_CN.UTF-8".into(),
            timezone: "Asia/Shanghai".into(),
            keyboard_layout: "us".into(),
            keyboard_variant: None,
            ime_preset: ImePreset::Pinyin,
            shuangpin_schema: Default::default(),
            cjk_font_tuning: true,
            multimedia_codecs: true,
            auto_gpu_driver: true,
            gaming_ready: false,
            desktop_layout: gfl_schema::DesktopLayout::Windows,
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
            container_runtime,
            recipe_share_url: "https://beingnoability.github.io/GoForLinux/".into(),
            auto_login: false,
            enable_ssh_server: false,
            ssh_authorized_keys: vec![],
            use_mirrors: true,
            pkg_mirrors: vec![],
            flathub_mirrors: vec![],
            apt_packages: vec![],
            online_apt_packages: vec![],
            vendor_apt_repos: vec![],
            flatpak_ids: vec![],
            needs_ffmpeg_full: false,
            online_guided: vec![],
            target_disk_serial: None,
            vault_sha256: BTreeMap::new(),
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
        write_file_mode(
            &paths.plan_meta_path(),
            serde_json::to_string_pretty(&meta).unwrap().as_bytes(),
            0o644,
        )
        .unwrap();
        fs::create_dir_all(paths.root_path("/home/alex")).unwrap();
        write_file_mode(
            &paths.root_path("/etc/passwd"),
            b"alex:x:1000:1000:Alex:/home/alex:/bin/bash\n",
            0o644,
        )
        .unwrap();

        let secrets = TargetPlanSecrets {
            wifi: Some(WifiConfig {
                ssid: "MyHome5G".into(),
                psk: Some("TopSecretWiFi99!".into()),
                security: Some(WifiSecurity::Wpa3Sae),
                hidden: false,
                inherited_from_windows: true,
            }),
            proxy_http: Some(proxy_http.into()),
            proxy_https: Some(proxy_http.into()),
            no_proxy: "localhost,127.0.0.1".into(),
        };
        let sealed = seal_secrets(&secrets, pass).unwrap();
        write_file_mode(&paths.root_path(SECRETS_AGE_PATH), &sealed, 0o600).unwrap();
        write_file_mode(
            &paths.root_path(PAM_UNLOCK_CONFIG_PATH),
            b"pam-cfg\n",
            0o644,
        )
        .unwrap();
        (dir, paths)
    }

    #[test]
    fn pam_unlock_ignores_non_gdm_service_and_wrong_password_without_blocking_login() {
        let (_dir, paths) = setup_sandbox_with_sealed_secrets(
            "CorrectLoginPass!42",
            "http://192.168.1.5:7890",
            ContainerRuntime::None,
        );

        // 1. Non-GDM PAM service (e.g. `sudo`) must be ignored silently.
        unlock_secrets_with_reader(
            &paths,
            Some("sudo"),
            Some("alex"),
            false,
            Cursor::new(b"CorrectLoginPass!42\0"),
        )
        .unwrap();
        assert!(paths.root_path(SECRETS_AGE_PATH).is_file());
        assert!(!paths.root_path(NM_CONNECTION_PATH).exists());

        // 2. Wrong password in PAM mode must leave vault intact and still succeed (exit 0).
        unlock_secrets_with_reader(
            &paths,
            Some("gdm-password"),
            Some("alex"),
            false,
            Cursor::new(b"WrongPassword\0"),
        )
        .unwrap();
        assert!(paths.root_path(SECRETS_AGE_PATH).is_file());
        assert!(!paths.root_path(NM_CONNECTION_PATH).exists());

        // 3. Matching gdm-password + user + right password unlocks, writes 0600 NM/APT proxy
        //    and 0644 `/etc/environment.d/95-goforlinux-proxy.conf` (credential-free),
        //    shreds secrets.age, and removes PAM config!
        unlock_secrets_with_reader(
            &paths,
            Some("gdm-password"),
            Some("alex"),
            false,
            Cursor::new(b"CorrectLoginPass!42\0"),
        )
        .unwrap();
        assert!(!paths.root_path(SECRETS_AGE_PATH).exists());
        assert!(!paths.root_path(PAM_UNLOCK_CONFIG_PATH).exists());
        assert!(paths.is_done("pam-unlocked"));

        let nm = fs::read_to_string(paths.root_path(NM_CONNECTION_PATH)).unwrap();
        assert!(nm.contains("ssid=MyHome5G\n"));
        assert!(nm.contains("psk=TopSecretWiFi99!\n"));
        let apt_proxy =
            fs::read_to_string(paths.root_path("/etc/apt/apt.conf.d/95goforlinux-proxy")).unwrap();
        assert!(apt_proxy.contains("http://192.168.1.5:7890"));
        let env_path = paths.root_path("/etc/environment.d/95-goforlinux-proxy.conf");
        assert!(
            fs::read_to_string(&env_path)
                .unwrap()
                .contains("http_proxy=http://192.168.1.5:7890")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&env_path).unwrap().permissions().mode() & 0o777,
                0o644
            );
        }
    }

    #[test]
    fn pam_unlock_routes_credentialed_socks5_proxy_to_user_0600_and_docker_dropin() {
        let (_dir, paths) = setup_sandbox_with_sealed_secrets(
            "CorrectLoginPass!42",
            "socks5://alice:MyS3cret99@192.168.1.5:1080",
            ContainerRuntime::Docker,
        );
        unlock_secrets_with_reader(
            &paths,
            Some("gdm-password"),
            Some("alex"),
            false,
            Cursor::new(b"CorrectLoginPass!42\0"),
        )
        .unwrap();

        // Credentialed proxy MUST NOT be written to `/etc/environment.d/` or `/etc/skel/`.
        assert!(
            !paths
                .root_path("/etc/environment.d/95-goforlinux-proxy.conf")
                .exists()
        );
        assert!(
            !paths
                .root_path("/etc/skel/.config/environment.d/95-goforlinux-proxy.conf")
                .exists()
        );

        // Must land in `0600 ~/.config/environment.d/95-goforlinux-proxy.conf` with `socks5h://`!
        let user_env = paths.root_path("/home/alex/.config/environment.d/95-goforlinux-proxy.conf");
        let body = fs::read_to_string(&user_env).unwrap();
        assert!(body.contains("http_proxy=socks5h://alice:MyS3cret99@192.168.1.5:1080"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&user_env).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        // Credentialed APT proxy MUST be split: `0644 apt.conf.d` (credential-free) + `0640 auth.conf.d`.
        let apt_conf =
            fs::read_to_string(paths.root_path("/etc/apt/apt.conf.d/95goforlinux-proxy")).unwrap();
        assert!(apt_conf.contains("socks5h://192.168.1.5:1080"));
        assert!(!apt_conf.contains("MyS3cret99"));
        let apt_auth =
            fs::read_to_string(paths.root_path("/etc/apt/auth.conf.d/95goforlinux-proxy.conf"))
                .unwrap();
        assert!(apt_auth.contains("machine 192.168.1.5:1080\nlogin alice\npassword MyS3cret99\n"));

        // Docker systemd drop-in must also be materialized with `socks5h://`!
        let docker_env = fs::read_to_string(
            paths.root_path("/etc/systemd/system/docker.service.d/95-goforlinux-proxy.conf"),
        )
        .unwrap();
        assert!(docker_env.contains("socks5h://alice:MyS3cret99@192.168.1.5:1080"));
    }
}
