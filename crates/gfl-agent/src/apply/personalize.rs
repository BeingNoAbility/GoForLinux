//! Wave 6A/6B Ubuntu 26.04 LTS / GNOME 50 desktop & workflow personalization.
//!
//! - **Stage-1 Instant Offline** (`apply_desktop_personalization`): Light/Dark, Night Light,
//!   10 native GNOME 50 accents synced 1:1 with stock `Yaru-*` themes, 6 built-in Ubuntu 26.04
//!   wallpapers, 3 native `ubuntu-dock` layouts (Ubuntu / Windows / macOS), ergonomics
//!   (clock format, battery %, touchpad tap & natural scroll, CapsLock remap, text scale),
//!   and Ptyxis 50.1 built-in color palette.
//! - **Stage-2 / Offline-Vault Install-Before-Switch** (`setup_user_shell`, `setup_terminal_font`):
//!   NEVER sets a login shell, Ptyxis custom command, or monospace font until the binary/package
//!   is verified present on disk (and listed in `/etc/shells` for `zsh`).
//! - **Local-Only Git Identity** (`setup_git_identity`): strictly writes `<user_home>/.gitconfig`
//!   with symlink-safe atomic `O_NOFOLLOW` + `lchown`, NEVER touching `/etc/skel/.gitconfig`.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use gfl_schema::{
    DesktopLayout, TargetPlanMeta, TerminalFont, UserShell, is_valid_git_email, is_valid_git_name,
};

use super::desktop::dconf_write;
use super::dpkg_package_installed;
use super::pkg::apt_install;
use crate::sys::{
    AgentPaths, ProxyPolicy, command_exists, lookup_passwd_user, run_logged,
    verify_no_symlinks_under,
};

const MAX_GITCONFIG_BYTES: usize = 64 * 1024;

/// Deterministic 32-hex GLib UUID for GoForLinux's default Ptyxis 50.1 profile.
pub const PTYXIS_PROFILE_UUID: &str = "9a1f2b3c4d5e4f608192a3b4c5d6e7f0";

pub(super) fn font_is_installed(paths: &AgentPaths, font: TerminalFont) -> bool {
    match font {
        TerminalFont::System => false,
        TerminalFont::JetbrainsMono => {
            if paths.is_sandboxed() {
                paths
                    .root_path("/usr/share/fonts/truetype/jetbrains-mono")
                    .is_dir()
            } else {
                dpkg_package_installed("fonts-jetbrains-mono")
            }
        }
        TerminalFont::CascadiaCode => {
            if paths.is_sandboxed() {
                paths
                    .root_path("/usr/share/fonts/truetype/cascadia-code")
                    .is_dir()
            } else {
                dpkg_package_installed("fonts-cascadia-code")
            }
        }
    }
}

pub(super) fn fish_is_installed(paths: &AgentPaths) -> bool {
    paths.root_path("/usr/bin/fish").is_file()
}

pub(super) fn zsh_is_valid_login_shell(paths: &AgentPaths) -> bool {
    if !paths.root_path("/usr/bin/zsh").is_file() {
        return false;
    }
    fs::read_to_string(paths.root_path("/etc/shells"))
        .map(|raw| raw.lines().any(|l| l.trim() == "/usr/bin/zsh"))
        .unwrap_or(false)
}

/// Render `/etc/dconf/db/local.d/20-goforlinux-personalization` for GNOME 50 / Ubuntu 26.04 LTS.
pub fn render_personalization_dconf(paths: &AgentPaths, meta: &TargetPlanMeta) -> String {
    let dark = meta.color_scheme.is_dark();
    let scheme = meta.color_scheme.gnome_color_scheme();
    let accent = meta.accent_color.gnome_nick();
    let yaru = meta.accent_color.yaru_theme(dark);
    let clock_fmt = meta.clock_format.gnome_value();
    let text_scale = meta.text_scale.gnome_factor();
    let (wp_light, wp_dark) = meta.wallpaper_preset.uri_pair();

    let mut out = String::new();

    // 1. GNOME 50 interface theme, accent, clock, battery %, text scale, and guarded monospace font.
    out.push_str("[org/gnome/desktop/interface]\n");
    out.push_str(&format!("color-scheme='{scheme}'\n"));
    out.push_str(&format!("accent-color='{accent}'\n"));
    out.push_str(&format!("gtk-theme='{yaru}'\n"));
    out.push_str(&format!("icon-theme='{yaru}'\n"));
    out.push_str(&format!("clock-format='{clock_fmt}'\n"));
    out.push_str(&format!(
        "show-battery-percentage={}\n",
        meta.show_battery_percentage
    ));
    out.push_str(&format!("text-scaling-factor={text_scale:.2}\n"));
    if font_is_installed(paths, meta.terminal_font)
        && let Some(pango_font) = meta.terminal_font.pango_font_name()
    {
        out.push_str(&format!("monospace-font-name='{pango_font}'\n"));
    }

    // 2. Ubuntu Shell theme sync (`org.gnome.shell.ubuntu color-scheme`).
    out.push_str("\n[org/gnome/shell/ubuntu]\n");
    out.push_str(&format!("color-scheme='{scheme}'\n"));

    // 3. Built-in Ubuntu 26.04 wallpaper pair (0 bytes on USB, 100% offline).
    out.push_str("\n[org/gnome/desktop/background]\n");
    out.push_str(&format!("picture-uri='{wp_light}'\n"));
    out.push_str(&format!("picture-uri-dark='{wp_dark}'\n"));
    out.push_str("picture-options='zoom'\n");

    // 4. Night Light warm color temperature toggle.
    out.push_str("\n[org/gnome/settings-daemon/plugins/color]\n");
    out.push_str(&format!("night-light-enabled={}\n", meta.night_light));
    if meta.night_light {
        out.push_str("night-light-schedule-automatic=true\n");
    }

    // 5. Native stock `ubuntu-dock` + GNOME 50 window-button layout (zero 3rd-party extensions).
    match meta.desktop_layout {
        DesktopLayout::Ubuntu => {
            out.push_str(
                "\n[org/gnome/shell/extensions/dash-to-dock]\n\
dock-position='LEFT'\n\
extend-height=true\n\
dock-fixed=true\n\n\
[org/gnome/desktop/wm/preferences]\n\
button-layout=':minimize,maximize,close'\n",
            );
        }
        DesktopLayout::Windows => {
            out.push_str(
                "\n[org/gnome/shell/extensions/dash-to-dock]\n\
dock-position='BOTTOM'\n\
extend-height=true\n\
dock-fixed=true\n\
show-apps-at-top=true\n\
click-action='minimize'\n\n\
[org/gnome/desktop/wm/preferences]\n\
button-layout=':minimize,maximize,close'\n",
            );
        }
        DesktopLayout::Macos => {
            out.push_str(
                "\n[org/gnome/shell/extensions/dash-to-dock]\n\
dock-position='BOTTOM'\n\
extend-height=false\n\
dock-fixed=true\n\
always-center-icons=true\n\
show-apps-at-top=false\n\
click-action='minimize'\n\n\
[org/gnome/desktop/wm/preferences]\n\
button-layout='close,minimize,maximize:'\n",
            );
        }
    }

    // 6. Touchpad ergonomics.
    out.push_str("\n[org/gnome/desktop/peripherals/touchpad]\n");
    out.push_str(&format!("tap-to-click={}\n", meta.touchpad_tap_to_click));
    out.push_str(&format!(
        "natural-scroll={}\n",
        meta.touchpad_natural_scroll
    ));

    // 7. Optional programmer CapsLock remap (`xkb-options` merges cleanly alongside `10-goforlinux-input`).
    if let Some(xkb_opt) = meta.caps_lock_remap.xkb_option() {
        out.push_str("\n[org/gnome/desktop/input-sources]\n");
        out.push_str(&format!("xkb-options=['{xkb_opt}']\n"));
    }

    // 8. Ptyxis 50.1 curated built-in palette & guarded Fish custom command.
    let palette = meta.terminal_palette.ptyxis_id();
    out.push_str(&format!(
        "\n[org/gnome/Ptyxis]\n\
default-profile-uuid='{PTYXIS_PROFILE_UUID}'\n\
profile-uuids=['{PTYXIS_PROFILE_UUID}']\n\
use-system-font=true\n\
interface-style='system'\n\n\
[org/gnome/Ptyxis/Profiles/{PTYXIS_PROFILE_UUID}]\n\
label='GoForLinux'\n\
palette='{palette}'\n"
    ));
    if meta.user_shell == UserShell::Fish && fish_is_installed(paths) {
        out.push_str("use-custom-command=true\ncustom-command='/usr/bin/fish'\n");
    }

    out.trim_end().to_string()
}

/// Apply Stage-1 instant offline GNOME 50 desktop personalization via `dconf`.
pub fn apply_desktop_personalization(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    let body = render_personalization_dconf(paths, meta);
    dconf_write(paths, false, "20-goforlinux-personalization", &body, policy)
}

/// Install the requested monospace font package (if not already staged offline) and only then
/// refresh `20-goforlinux-personalization` so `monospace-font-name` activates safely.
pub(super) fn setup_terminal_font(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    let Some(pkg) = meta.terminal_font.apt_package() else {
        return true;
    };
    if !paths.is_sandboxed()
        && !font_is_installed(paths, meta.terminal_font)
        && !apt_install(paths, &[pkg], policy)
    {
        return false;
    }
    if !font_is_installed(paths, meta.terminal_font) {
        return false;
    }
    apply_desktop_personalization(paths, meta, policy)
}

/// Install and activate `zsh` (verified in `/etc/shells`) or `fish` (Ptyxis custom-command only,
/// keeping POSIX `/bin/bash` login shell for GDM Wayland session safety).
pub(super) fn setup_user_shell(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    match meta.user_shell {
        UserShell::Bash => true,
        UserShell::Zsh => {
            if !paths.is_sandboxed()
                && !paths.root_path("/usr/bin/zsh").is_file()
                && !apt_install(paths, &["zsh"], policy)
            {
                return false;
            }
            if !zsh_is_valid_login_shell(paths) {
                paths.log("skipping usermod -s /usr/bin/zsh: binary missing or not in /etc/shells");
                return false;
            }
            if paths.is_sandboxed() {
                return true;
            }
            if command_exists("usermod") {
                run_logged(
                    paths,
                    "usermod",
                    &["-s", "/usr/bin/zsh", &meta.username],
                    &[],
                )
            } else {
                false
            }
        }
        UserShell::Fish => {
            if !paths.is_sandboxed()
                && !fish_is_installed(paths)
                && !apt_install(paths, &["fish"], policy)
            {
                return false;
            }
            if !fish_is_installed(paths) {
                paths.log("skipping Ptyxis fish custom-command: /usr/bin/fish is not installed");
                return false;
            }
            // Refresh dconf now that `/usr/bin/fish` is verified on disk (login shell stays `/bin/bash`).
            apply_desktop_personalization(paths, meta, policy)
        }
    }
}

fn escape_git_config_value(val: &str) -> String {
    let trimmed = val.trim();
    if trimmed.contains(['"', '\\', '#', ';']) {
        let escaped = trimmed.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        trimmed.to_string()
    }
}

fn merge_gitconfig_user_section(existing: &str, name: Option<&str>, email: Option<&str>) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_user = false;
    let mut saw_user = false;
    let mut wrote_name = name.is_none();
    let mut wrote_email = email.is_none();

    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_user {
                if let Some(n) = name
                    && !wrote_name
                {
                    out.push(format!("\tname = {}", escape_git_config_value(n)));
                    wrote_name = true;
                }
                if let Some(e) = email
                    && !wrote_email
                {
                    out.push(format!("\temail = {}", escape_git_config_value(e)));
                    wrote_email = true;
                }
            }
            in_user = trimmed.eq_ignore_ascii_case("[user]");
            if in_user {
                saw_user = true;
            }
            out.push(line.to_string());
            continue;
        }
        if in_user
            && !trimmed.starts_with('#')
            && !trimmed.starts_with(';')
            && let Some((k, _)) = trimmed.split_once('=')
        {
            let key = k.trim();
            if key.eq_ignore_ascii_case("name")
                && let Some(n) = name
            {
                out.push(format!("\tname = {}", escape_git_config_value(n)));
                wrote_name = true;
                continue;
            }
            if key.eq_ignore_ascii_case("email")
                && let Some(e) = email
            {
                out.push(format!("\temail = {}", escape_git_config_value(e)));
                wrote_email = true;
                continue;
            }
        }
        out.push(line.to_string());
    }

    if in_user {
        if let Some(n) = name
            && !wrote_name
        {
            out.push(format!("\tname = {}", escape_git_config_value(n)));
        }
        if let Some(e) = email
            && !wrote_email
        {
            out.push(format!("\temail = {}", escape_git_config_value(e)));
        }
    } else if !saw_user {
        if !out.is_empty() && !out.last().is_some_and(String::is_empty) {
            out.push(String::new());
        }
        out.push("[user]".to_string());
        if let Some(n) = name {
            out.push(format!("\tname = {}", escape_git_config_value(n)));
        }
        if let Some(e) = email {
            out.push(format!("\temail = {}", escape_git_config_value(e)));
        }
    }

    out.join("\n") + "\n"
}

/// Safely read an existing regular file with `O_NOFOLLOW` + `fstat` regular-file check + strict
/// byte cap so root can NEVER be tricked into reading `/etc/shadow`, FIFOs, or giant files via a
/// TOCTOU symlink swap inside an untrusted user's `$HOME`.
fn read_regular_file_nofollow_bounded(path: &Path, max_bytes: usize) -> io::Result<Option<String>> {
    #[cfg(unix)]
    let file = {
        use std::os::unix::fs::OpenOptionsExt;
        match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
    };
    #[cfg(not(unix))]
    let file = {
        match fs::symlink_metadata(path) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "refusing symlink on read",
                ));
            }
            Ok(m) if !m.file_type().is_file() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "refusing non-regular file on read",
                ));
            }
            Ok(_) => OpenOptions::new().read(true).open(path)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
    };

    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "refusing non-regular file",
        ));
    }
    if meta.len() > max_bytes as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("existing file exceeds {max_bytes}-byte safety cap"),
        ));
    }
    let mut buf = Vec::with_capacity((meta.len() as usize).min(max_bytes));
    file.take((max_bytes as u64) + 1).read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("existing file exceeds {max_bytes}-byte safety cap"),
        ));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Atomically create, `fchmod`, `fchown` (on the open FD *before* rename), and rename a file
/// inside `home` using `O_CREAT | O_EXCL | O_NOFOLLOW` so no root-owned temp file or post-rename
/// `lchown` TOCTOU window ever exists.
pub(super) fn write_owned_file_atomic_nofollow(
    home: &Path,
    dest: &Path,
    data: &[u8],
    mode: u32,
    uid: u32,
    gid: u32,
) -> io::Result<()> {
    verify_no_symlinks_under(home, dest)?;
    let mut rand_bytes = [0u8; 8];
    if getrandom::fill(&mut rand_bytes).is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ (std::process::id() as u64);
        rand_bytes = nanos.to_le_bytes();
    }
    let tmp_dir = dest.parent().unwrap_or(home);
    let tmp = tmp_dir.join(format!(".gfl-owned-tmp-{}", hex::encode(rand_bytes)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        let res = (|| -> io::Result<()> {
            f.write_all(data)?;
            f.sync_all()?;
            f.set_permissions(fs::Permissions::from_mode(mode))?;
            if crate::sys::current_euid() == 0 {
                std::os::unix::fs::fchown(&f, Some(uid), Some(gid))?;
            }
            Ok(())
        })();
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (mode, uid, gid);
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        if let Err(e) = f.write_all(data) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    }
    if let Err(e) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Write local-only Git `user.name` / `user.email` strictly into `<user_home>/.gitconfig`.
///
/// Security invariants:
/// - NEVER writes to `/etc/skel/.gitconfig` (local identity must never leak to future accounts).
/// - Re-validates both fields against INI/control-char injection.
/// - Reads existing `.gitconfig` via `O_NOFOLLOW` + `fstat` regular-file check + 64 KiB cap.
/// - Creates temp file with `O_CREAT|O_EXCL|O_NOFOLLOW`, `fchmod` + `fchown` on the FD *before*
///   atomic `rename`, eliminating root-to-user-home TOCTOU file disclosure and ownership races.
pub fn setup_git_identity(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    let clean_name = meta
        .git_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let clean_email = meta
        .git_email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if clean_name.is_none() && clean_email.is_none() {
        return true;
    }
    if let Some(n) = clean_name
        && !is_valid_git_name(n)
    {
        paths.log("refusing unsafe git_name value");
        return false;
    }
    if let Some(e) = clean_email
        && !is_valid_git_email(e)
    {
        paths.log("refusing unsafe git_email value");
        return false;
    }

    let Some((uid, gid, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username) else {
        paths.log(&format!(
            "deferring .gitconfig setup until user `{}` exists in /etc/passwd",
            meta.username
        ));
        return false;
    };
    if !fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir()) {
        paths.log(&format!(
            "deferring .gitconfig setup until home directory `{}` exists",
            home.display()
        ));
        return false;
    }

    let gitconfig = home.join(".gitconfig");
    if let Err(e) = verify_no_symlinks_under(&home, &gitconfig) {
        paths.log(&format!("blocked unsafe .gitconfig write: {e}"));
        return false;
    }
    let existing = match read_regular_file_nofollow_bounded(&gitconfig, MAX_GITCONFIG_BYTES) {
        Ok(Some(s)) => s,
        Ok(None) => String::new(),
        Err(e) => {
            paths.log(&format!("blocked unsafe .gitconfig read: {e}"));
            return false;
        }
    };
    let updated = merge_gitconfig_user_section(&existing, clean_name, clean_email);
    if let Err(e) =
        write_owned_file_atomic_nofollow(&home, &gitconfig, updated.as_bytes(), 0o644, uid, gid)
    {
        paths.log(&format!("failed to write .gitconfig: {e}"));
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_schema::{
        AccentColor, CapsLockRemap, ClockFormat, ColorScheme, TerminalPalette, TextScale,
        WallpaperPreset,
    };

    #[test]
    fn personalization_dconf_covers_layouts_accents_wallpapers_ergonomics_and_ptyxis() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(dir.path().to_path_buf()), None, None);
        let mut meta = super::super::tests::sample_meta();
        meta.desktop_layout = DesktopLayout::Macos;
        meta.color_scheme = ColorScheme::Dark;
        meta.accent_color = AccentColor::Teal;
        meta.wallpaper_preset = WallpaperPreset::SimpleRaccoon;
        meta.night_light = true;
        meta.clock_format = ClockFormat::H12;
        meta.show_battery_percentage = false;
        meta.touchpad_tap_to_click = false;
        meta.touchpad_natural_scroll = false;
        meta.caps_lock_remap = CapsLockRemap::Ctrl;
        meta.text_scale = TextScale::Large;
        meta.terminal_palette = TerminalPalette::TokyoNight;
        meta.terminal_font = TerminalFont::JetbrainsMono;
        meta.user_shell = UserShell::Fish;

        // Before font & fish are installed on disk, install-before-switch guards MUST omit them!
        let before = render_personalization_dconf(&paths, &meta);
        assert!(before.contains("color-scheme='prefer-dark'"));
        assert!(before.contains("accent-color='teal'"));
        assert!(before.contains("gtk-theme='Yaru-prussiangreen-dark'"));
        assert!(before.contains("icon-theme='Yaru-prussiangreen-dark'"));
        assert!(before.contains("clock-format='12h'"));
        assert!(before.contains("show-battery-percentage=false"));
        assert!(before.contains("text-scaling-factor=1.25"));
        assert!(before.contains("cnusr25-Simple_Raccoon_Light.png"));
        assert!(before.contains("cnusr25-Simple_Raccoon_Dark.png"));
        assert!(before.contains("night-light-enabled=true"));
        assert!(before.contains("extend-height=false"));
        assert!(before.contains("always-center-icons=true"));
        assert!(before.contains("button-layout='close,minimize,maximize:'"));
        assert!(before.contains("xkb-options=['caps:ctrl_modifier']"));
        assert!(before.contains("palette='Tokyo Night'"));
        assert!(!before.contains("monospace-font-name="));
        assert!(!before.contains("use-custom-command=true"));

        // Once font & /usr/bin/fish exist on disk, both activate cleanly even if
        // `step-desktop-personalization` was already marked done earlier (W6-SYS-P1-1).
        paths.mark_done("step-desktop-personalization");
        fs::create_dir_all(paths.root_path("/usr/share/fonts/truetype/jetbrains-mono")).unwrap();
        fs::create_dir_all(paths.root_path("/usr/bin")).unwrap();
        fs::write(paths.root_path("/usr/bin/fish"), b"#!/bin/sh\n").unwrap();
        assert!(setup_terminal_font(&paths, &meta, &ProxyPolicy::DirectOnly));
        assert!(setup_user_shell(&paths, &meta, &ProxyPolicy::DirectOnly));
        let written = fs::read_to_string(
            paths.root_path("/etc/dconf/db/local.d/20-goforlinux-personalization"),
        )
        .unwrap();
        assert!(written.contains("monospace-font-name='JetBrains Mono 11'"));
        assert!(written.contains("use-custom-command=true"));
        assert!(written.contains("custom-command='/usr/bin/fish'"));

        // Ubuntu and Windows layouts align with Ubuntu 26.04 stock `':minimize,maximize,close'` (no legacy `appmenu:`).
        meta.desktop_layout = DesktopLayout::Windows;
        let win = render_personalization_dconf(&paths, &meta);
        assert!(win.contains("button-layout=':minimize,maximize,close'"));
        assert!(!win.contains("appmenu:"));
        meta.desktop_layout = DesktopLayout::Ubuntu;
        let ubu = render_personalization_dconf(&paths, &meta);
        assert!(ubu.contains("button-layout=':minimize,maximize,close'"));
        assert!(!ubu.contains("appmenu:"));
    }

    #[test]
    fn zsh_install_before_switch_requires_binary_and_etc_shells() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(dir.path().to_path_buf()), None, None);
        let mut meta = super::super::tests::sample_meta();
        meta.user_shell = UserShell::Zsh;

        // Missing binary -> refuses switch
        assert!(!setup_user_shell(&paths, &meta, &ProxyPolicy::DirectOnly));

        // Binary present, but /etc/shells missing `/usr/bin/zsh` -> still refuses switch!
        fs::create_dir_all(paths.root_path("/usr/bin")).unwrap();
        fs::write(paths.root_path("/usr/bin/zsh"), b"ELF").unwrap();
        fs::create_dir_all(paths.root_path("/etc")).unwrap();
        fs::write(paths.root_path("/etc/shells"), "/bin/sh\n/bin/bash\n").unwrap();
        assert!(!setup_user_shell(&paths, &meta, &ProxyPolicy::DirectOnly));

        // Both present -> succeeds!
        fs::write(
            paths.root_path("/etc/shells"),
            "/bin/sh\n/bin/bash\n/usr/bin/zsh\n",
        )
        .unwrap();
        assert!(setup_user_shell(&paths, &meta, &ProxyPolicy::DirectOnly));
    }

    #[test]
    fn git_identity_writes_only_user_home_preserves_existing_and_blocks_injection() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(dir.path().to_path_buf()), None, None);
        fs::create_dir_all(paths.root_path("/home/alex")).unwrap();
        fs::create_dir_all(paths.root_path("/etc")).unwrap();
        fs::write(
            paths.root_path("/etc/passwd"),
            "alex:x:1000:1000:Alex:/home/alex:/bin/bash\n",
        )
        .unwrap();
        fs::write(
            paths.root_path("/home/alex/.gitconfig"),
            "[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();

        let mut meta = super::super::tests::sample_meta();
        meta.git_name = Some("Alex Morgan".into());
        meta.git_email = Some("alex@example.com".into());
        assert!(setup_git_identity(&paths, &meta));

        let gc = fs::read_to_string(paths.root_path("/home/alex/.gitconfig")).unwrap();
        assert!(gc.contains("[init]\n\tdefaultBranch = main"));
        assert!(gc.contains("[user]\n\tname = Alex Morgan\n\temail = alex@example.com\n"));
        assert!(
            !paths.root_path("/etc/skel/.gitconfig").exists(),
            "local Git identity must NEVER be written to /etc/skel/.gitconfig"
        );

        // INI injection rejected even if bypassed earlier
        meta.git_name = Some("Alex\n[core]\nsshCommand=id".into());
        assert!(!setup_git_identity(&paths, &meta));

        // Oversized .gitconfig (> 64 KiB) rejected by bounded O_NOFOLLOW reader
        meta.git_name = Some("Alex Morgan".into());
        fs::write(
            paths.root_path("/home/alex/.gitconfig"),
            "a".repeat(MAX_GITCONFIG_BYTES + 16),
        )
        .unwrap();
        assert!(!setup_git_identity(&paths, &meta));

        #[cfg(unix)]
        {
            let secret = paths.root_path("/etc/shadow_secret");
            fs::write(&secret, "root:$y$SECRET_HASH\n").unwrap();
            let _ = fs::remove_file(paths.root_path("/home/alex/.gitconfig"));
            std::os::unix::fs::symlink(&secret, paths.root_path("/home/alex/.gitconfig")).unwrap();
            assert!(!setup_git_identity(&paths, &meta));
            assert!(
                read_regular_file_nofollow_bounded(
                    &paths.root_path("/home/alex/.gitconfig"),
                    MAX_GITCONFIG_BYTES
                )
                .is_err(),
                "O_NOFOLLOW reader must refuse symlinked .gitconfig"
            );
            assert_eq!(
                fs::read_to_string(&secret).unwrap(),
                "root:$y$SECRET_HASH\n"
            );
        }
    }
}
