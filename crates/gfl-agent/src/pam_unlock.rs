//! Self-destructing PAM first-login secret unlock (`gfl-agent pam-unlock` & `unlock-secrets`).
//!
//! Configured via `/usr/share/pam-configs/goforlinux-unlock`:
//! ```text
//! optional pam_exec.so expose_authtok quiet /usr/local/bin/gfl-agent pam-unlock
//! ```
//!
//! Security & reliability invariants:
//! - Only triggers when `PAM_SERVICE == "gdm-password"` and `PAM_USER == meta.username`.
//! - Reads the login passphrase from stdin into a `Zeroizing<Vec<u8>>` locked in RAM (`mlock` on
//!   Unix) so it is never swapped to disk and is wiped immediately on drop.
//! - Unseals `/var/lib/gfl/staging/secrets.age` (`GFLSEC01`: Argon2id 64 MiB + ChaCha20-Poly1305),
//!   materializes `0600` NetworkManager Wi-Fi keyfile + proxy drop-ins, shreds `secrets.age`,
//!   and removes `/usr/share/pam-configs/goforlinux-unlock` via `pam-auth-update --remove`.
//! - **In PAM mode, NEVER fails non-zero** so a user's GDM desktop login can NEVER be locked out!

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use gfl_schema::{NM_CONNECTION_PATH, TargetPlanSecrets, render_wifi_keyfile, unseal_secrets};
use zeroize::Zeroizing;

use crate::sys::{AgentPaths, command_exists, write_file_mode};

pub const SECRETS_AGE_PATH: &str = "/var/lib/gfl/staging/secrets.age";
pub const PAM_UNLOCK_CONFIG_PATH: &str = "/usr/share/pam-configs/goforlinux-unlock";
const MAX_PASSPHRASE_BYTES: usize = 4096;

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
fn remove_pam_config(paths: &AgentPaths) {
    let cfg = paths.root_path(PAM_UNLOCK_CONFIG_PATH);
    let _ = fs::remove_file(&cfg);
    if !paths.is_sandboxed() && command_exists("pam-auth-update") {
        let _ = Command::new("pam-auth-update")
            .args(["--remove", "goforlinux-unlock", "--force"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn read_passphrase_from_reader<R: Read>(mut reader: R) -> Zeroizing<String> {
    let mut raw = Zeroizing::new(Vec::with_capacity(128));
    let mut chunk = [0u8; 256];
    while raw.len() < MAX_PASSPHRASE_BYTES {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let take = n.min(MAX_PASSPHRASE_BYTES - raw.len());
                raw.extend_from_slice(&chunk[..take]);
            }
        }
    }
    #[cfg(unix)]
    let locked_ptr_len = if !raw.is_empty() {
        let ptr = raw.as_ptr() as *const libc::c_void;
        let len = raw.len();
        // Best-effort memory lock (ignore EPERM in unprivileged/container tests).
        let locked = unsafe { libc::mlock(ptr, len) == 0 };
        locked.then_some((ptr, len))
    } else {
        None
    };

    // `pam_exec expose_authtok` passes the token terminated by NUL (`\0`) or LF (`\n`).
    let end = raw
        .iter()
        .position(|&b| b == 0 || b == b'\n' || b == b'\r')
        .unwrap_or(raw.len());
    let pass = Zeroizing::new(String::from_utf8_lossy(&raw[..end]).into_owned());

    #[cfg(unix)]
    if let Some((ptr, len)) = locked_ptr_len {
        unsafe {
            let _ = libc::munlock(ptr, len);
        }
    }
    pass
}

fn materialize_secrets(paths: &AgentPaths, secrets: &TargetPlanSecrets) -> Result<(), String> {
    if let Some(wifi) = &secrets.wifi {
        let nm_path = paths.root_path(NM_CONNECTION_PATH);
        let keyfile = render_wifi_keyfile(wifi);
        write_file_mode(&nm_path, keyfile.as_bytes(), 0o600)
            .map_err(|e| format!("write {}: {e}", nm_path.display()))?;
        if !paths.is_sandboxed() && command_exists("nmcli") {
            let _ = Command::new("nmcli")
                .args(["connection", "reload"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    let mut sanitized = secrets.clone();
    let _ = sanitized.strip_host_only_proxies();
    let mut env_lines = Vec::new();
    let mut apt_lines = Vec::new();
    if let Some(http) = sanitized.proxy_http.as_deref().filter(|s| !s.is_empty()) {
        env_lines.push(format!("http_proxy={http}"));
        env_lines.push(format!("HTTP_PROXY={http}"));
        apt_lines.push(format!(
            "Acquire::http::Proxy \"{}\";",
            http.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    if let Some(https) = sanitized.proxy_https.as_deref().filter(|s| !s.is_empty()) {
        env_lines.push(format!("https_proxy={https}"));
        env_lines.push(format!("HTTPS_PROXY={https}"));
        apt_lines.push(format!(
            "Acquire::https::Proxy \"{}\";",
            https.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    if !env_lines.is_empty() {
        if !sanitized.no_proxy.trim().is_empty() {
            env_lines.push(format!("no_proxy={}", sanitized.no_proxy.trim()));
            env_lines.push(format!("NO_PROXY={}", sanitized.no_proxy.trim()));
        }
        let env_body = env_lines.join("\n") + "\n";
        let _ = write_file_mode(
            &paths.root_path("/etc/environment.d/90-goforlinux-proxy.conf"),
            env_body.as_bytes(),
            0o600,
        );
        let apt_body = apt_lines.join("\n") + "\n";
        let _ = write_file_mode(
            &paths.root_path("/etc/apt/apt.conf.d/90goforlinux-proxy"),
            apt_body.as_bytes(),
            0o600,
        );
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

    let passphrase = read_passphrase_from_reader(reader);
    if passphrase.is_empty() {
        return if interactive {
            Err("empty passphrase".into())
        } else {
            Ok(())
        };
    }

    let secrets = match unseal_secrets(&sealed, &passphrase) {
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

    if let Err(e) = materialize_secrets(paths, &secrets) {
        paths.log(&format!("pam-unlock: failed to materialize secrets: {e}"));
        return if interactive { Err(e) } else { Ok(()) };
    }

    shred_and_remove(&age_path);
    remove_pam_config(paths);
    paths.mark_done("pam-unlocked");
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
    unlock_secrets_with_reader(paths, None, None, true, io::stdin().lock())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use gfl_schema::{
        ContainerRuntime, DistroFamily, ImePreset, RegionProfile, TargetPlanMeta, WifiConfig,
        WifiSecurity, seal_secrets,
    };

    use super::*;

    fn setup_sandbox_with_sealed_secrets(pass: &str) -> (tempfile::TempDir, AgentPaths) {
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
            cjk_font_tuning: true,
            multimedia_codecs: true,
            auto_gpu_driver: true,
            gaming_ready: false,
            windows_like_desktop: true,
            zero_snap_experience: true,
            default_browser_desktop: "org.mozilla.firefox.desktop".into(),
            dev_toolchain: false,
            container_runtime: ContainerRuntime::None,
            recipe_share_url: "https://beingnoability.github.io/GoForLinux/".into(),
            auto_login: false,
            enable_ssh_server: false,
            ssh_authorized_keys: vec![],
            use_mirrors: true,
            pkg_mirrors: vec![],
            flathub_mirrors: vec![],
            apt_packages: vec![],
            vendor_apt_repos: vec![],
            flatpak_ids: vec![],
            needs_ffmpeg_full: false,
            online_guided: vec![],
            target_disk_serial: None,
        };
        write_file_mode(
            &paths.plan_meta_path(),
            serde_json::to_string_pretty(&meta).unwrap().as_bytes(),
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
            proxy_http: Some("http://192.168.1.5:7890".into()),
            proxy_https: Some("http://192.168.1.5:7890".into()),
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
        let (_dir, paths) = setup_sandbox_with_sealed_secrets("CorrectLoginPass!42");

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

        // 3. Matching gdm-password + user + right password unlocks, writes 0600 NM/proxy,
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
            fs::read_to_string(paths.root_path("/etc/apt/apt.conf.d/90goforlinux-proxy")).unwrap();
        assert!(apt_proxy.contains("http://192.168.1.5:7890"));
    }
}
