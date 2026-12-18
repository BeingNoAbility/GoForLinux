//! Fedora KDE Live adapter (GRUB multi-initrd Dracut `/updates` + native `systemd` `gfl-live-boot.service` + `gfl-agent`).

use std::collections::BTreeMap;
use std::io::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64_STD;
use flate2::Compression;
use flate2::write::GzEncoder;
use gfl_schema::{
    BootEntry, BootEntryKind, BootMenu, DistroSpec, GeneratedPayload, OverlayFile, RemoteCatalog,
    SafetyMode, UserIntent, VOLUME_LABEL,
};
use serde_json::json;

use crate::context::{GFL_AGENT_BIN, GFL_AGENT_PATH, LIB_DIR, ProvisionContext};
use crate::{AdapterError, DistroAdapter};

pub struct FedoraAnacondaLiveAdapter;

pub const KS_SAFE: &str = "gfl/ks-safe.cfg";
pub const KS_WIPE: &str = "gfl/ks-wipe.cfg";
/// Gzipped SVR4 `newc` cpio overlays loaded via GRUB multi-initrd (`initrd <iso_initrd> /gfl/live-overlay-*.img`)
/// and merged into `$NEWROOT` before `switch_root` by Dracut `90dmsquash-live`'s `20-apply-live-updates.sh`.
pub const LIVE_OVERLAY_SAFE: &str = "gfl/live-overlay-safe.img";
pub const LIVE_OVERLAY_WIPE: &str = "gfl/live-overlay-wipe.img";
/// Standard Anaconda `updates.img` paths used by `boot.iso` / Bazzite (`fedora-atomic-v1`).
pub const UPDATES_SAFE: &str = "gfl/updates-safe.img";
pub const UPDATES_WIPE: &str = "gfl/updates-wipe.img";

/// Kickstart target path loaded unconditionally by `anaconda --liveinst` and `gfl-agent live-boot`.
pub const ANACONDA_LIVE_DEFAULTS_KS: &str = "usr/share/anaconda/interactive-defaults.ks";
/// Native systemd oneshot service launched before `display-manager.service` on Fedora Live boots.
pub const GFL_LIVE_BOOT_SERVICE_PATH: &str = "etc/systemd/system/gfl-live-boot.service";
pub const GFL_LIVE_BOOT_WANTS_LINK: &str =
    "etc/systemd/system/multi-user.target.wants/gfl-live-boot.service";
/// High-priority systemd preset so PID 1's `first-boot` `preset-all` pass (triggered by empty
/// `/etc/machine-id` on Fedora Live media, where `99-default-disable.preset` ends with
/// `disable *`) keeps `gfl-live-boot.service` enabled instead of removing its `.wants` symlink.
pub const GFL_LIVE_BOOT_PRESET_PATH: &str = "etc/systemd/system-preset/00-gfl-live-boot.preset";
pub const GFL_LIVE_BOOT_PRESET_CONTENT: &str = "enable gfl-live-boot.service\n";
/// Minimal 1-line `livesys-late` forwarder used ONLY in Mode 4 (`vm_seed` on unmodified official ISO).
pub const FEDORA_LIVESYS_LATE_EXTRA_PATH: &str = "var/lib/livesys/livesys-session-late-extra";

/// Native `systemd` unit that invokes compiled Rust `gfl-agent live-boot` before the live desktop
/// display manager starts. `After=livesys.service livesys-late.service` is ordering-only (never
/// `Requires=`/`Wants=`), so it remains valid even if future Fedora spins rename or remove `livesys`.
pub const GFL_LIVE_BOOT_SERVICE_UNIT: &str = "\
[Unit]
Description=GoForLinux Fedora Live Boot Orchestrator
After=local-fs.target systemd-udev-settle.service livesys.service livesys-late.service
Wants=local-fs.target systemd-udev-settle.service
Before=display-manager.service plasmalogin.service sddm.service gdm.service

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStartPre=-/usr/sbin/restorecon -F /usr/local/bin/gfl-agent /usr/share/anaconda/interactive-defaults.ks
ExecStart=/usr/local/bin/gfl-agent live-boot

[Install]
WantedBy=multi-user.target
";

/// Minimal 1-line forwarder used exclusively in Mode 4 (`vm_seed` on unmodified official ISO where
/// the user passes `inst.updates=file:///run/gfl-seed/updates.img liveinst`).
const VM_SEED_LIVESYS_FORWARDER: &str =
    "[ -x /usr/local/bin/gfl-agent ] && /usr/local/bin/gfl-agent live-boot\n";

/// Dracut `pre-pivot` hook unpacked by Ventoy's `injection` plugin under
/// `var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh` (canonical Dracut 111+ hook path;
/// NEVER touches `usr/lib/dracut/hooks/`, which is a symlink on Bazzite).
const VENTOY_DRACUT_LIVE_HOOK: &str = r#"#!/bin/sh
# GoForLinux Ventoy Kickstart Bridge for Fedora Live & Bazzite Anaconda (dracut pre-pivot)
if [ -x /usr/local/bin/gfl-agent ] && [ -d /sysroot ]; then
  mkdir -p /sysroot/usr/local/bin 2>/dev/null || true
  cp -f /usr/local/bin/gfl-agent /sysroot/usr/local/bin/gfl-agent 2>/dev/null || true
  chmod 0755 /sysroot/usr/local/bin/gfl-agent 2>/dev/null || true
fi
if [ -s /ventoy/autoinstall ] && [ -d /sysroot ]; then
  mkdir -p /sysroot/ventoy 2>/dev/null || true
  cp -f /ventoy/autoinstall /sysroot/ventoy/autoinstall 2>/dev/null || true
  chmod 0600 /sysroot/ventoy/autoinstall 2>/dev/null || true
fi
if [ -s /ventoy/autoinstall ] && [ -d /sysroot/usr/share/anaconda ]; then
  if [ ! -s /sysroot/usr/share/anaconda/gfl-orig-interactive-defaults.ks ] && [ -s /sysroot/usr/share/anaconda/interactive-defaults.ks ]; then
    cp /sysroot/usr/share/anaconda/interactive-defaults.ks /sysroot/usr/share/anaconda/gfl-orig-interactive-defaults.ks 2>/dev/null || true
    chmod 0644 /sysroot/usr/share/anaconda/gfl-orig-interactive-defaults.ks 2>/dev/null || true
  fi
  if [ -x /sysroot/usr/bin/liveinst ] || [ -x /sysroot/usr/sbin/liveinst ]; then
    cp /ventoy/autoinstall /sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
    chmod 0600 /sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
    if [ -f /etc/systemd/system/gfl-live-boot.service ]; then
      mkdir -p /sysroot/etc/systemd/system/multi-user.target.wants /sysroot/etc/systemd/system-preset 2>/dev/null || true
      cp -f /etc/systemd/system/gfl-live-boot.service /sysroot/etc/systemd/system/gfl-live-boot.service 2>/dev/null || true
      chmod 0644 /sysroot/etc/systemd/system/gfl-live-boot.service 2>/dev/null || true
      ln -snf /etc/systemd/system/gfl-live-boot.service /sysroot/etc/systemd/system/multi-user.target.wants/gfl-live-boot.service 2>/dev/null || true
      printf 'enable gfl-live-boot.service\n' >/sysroot/etc/systemd/system-preset/00-gfl-live-boot.preset 2>/dev/null || true
      chmod 0644 /sysroot/etc/systemd/system-preset/00-gfl-live-boot.preset 2>/dev/null || true
    fi
  elif [ -f /sysroot/usr/share/anaconda/interactive-defaults.ks ]; then
    : >/sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
    chmod 0644 /sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
  fi
fi
"#;

pub(crate) fn encode_b64_wrapped(data: &[u8]) -> String {
    let s = B64_STD.encode(data);
    let mut out = String::with_capacity(s.len() + s.len() / 76 + 1);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && i % 76 == 0 {
            out.push('\n');
        }
        out.push(c);
    }
    out
}

fn xlayout(layout: &str, variant: Option<&str>) -> String {
    match variant {
        Some(v) if !v.is_empty() => format!("{layout} ({v})"),
        _ => layout.to_string(),
    }
}

fn escape_ks_dquote(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(c),
        }
    }
    out
}

/// Render a Kickstart file delegating `%pre`, offline cache mount/umount, and target configuration
/// to compiled static Rust `gfl-agent` subcommands.
pub fn render_kickstart(ctx: &ProvisionContext, wipe: bool) -> String {
    let i = &ctx.intent;
    let mut ks = String::new();
    ks.push_str(&format!(
        "# Generated by GoForLinux {} for {}\n",
        env!("CARGO_PKG_VERSION"),
        ctx.distro.id
    ));
    ks.push_str(if wipe {
        "# GFL_INSTALL_MODE=wipe\n"
    } else {
        "# GFL_INSTALL_MODE=safe\n"
    });
    ks.push_str("%include /tmp/gfl-upstream-defaults.ks\n");
    ks.push_str("graphical\n");
    ks.push_str(&format!("lang {}\n", i.localization.locale));
    ks.push_str(&format!(
        "keyboard --xlayouts='{}'\n",
        xlayout(
            &i.localization.keyboard_layout,
            i.localization.keyboard_variant.as_deref()
        )
    ));
    if wipe {
        ks.push_str(&format!("timezone {} --utc\n", i.localization.timezone));
    } else {
        ks.push_str(&format!("timezone {}\n", i.localization.timezone));
    }
    ks.push_str("rootpw --lock\n");
    ks.push_str(&format!(
        "user --name={} --gecos=\"{}\" --groups=wheel --iscrypted --password={}\n",
        i.identity.username,
        escape_ks_dquote(&i.identity.display_name),
        i.identity.password_sha512
    ));
    ks.push_str(&format!("network --hostname={}\n", i.identity.hostname));
    ks.push_str("firstboot --disable\n");
    if wipe {
        ks.push_str(
            "# FULL UNATTENDED MODE: %pre pins storage to a single internal disk via gfl-agent,\n\
             # or falls back to interactive disk selection when 0 or > 1 internal disks exist.\n",
        );
    } else {
        ks.push_str(
            "# SAFE MODE: no storage directives on purpose, so the installer stops ONLY at\n\
             # \"Installation Destination\" and lets you confirm the target disk.\n",
        );
    }
    ks.push_str("%include /tmp/gfl-storage.ks\n");
    ks.push_str("reboot\n\n");

    ks.push_str("%pre --log=/tmp/goforlinux-ks-pre.log\n");
    if wipe {
        ks.push_str(&format!("{GFL_AGENT_PATH} ks-pre --mode live --wipe\n"));
    } else {
        ks.push_str(&format!("{GFL_AGENT_PATH} ks-pre --mode live\n"));
    }
    ks.push_str("%end\n\n");

    ks.push_str("%post --nochroot --log=/tmp/goforlinux-ks-cache-mount.log\n");
    ks.push_str(&format!("{GFL_AGENT_PATH} cache-mount --copy-agent\n"));
    ks.push_str("%end\n\n");

    ks.push_str("%post --log=/var/log/goforlinux-ks-post.log\n");
    ks.push_str(&format!("mkdir -p {LIB_DIR} /var/lib/goforlinux\n"));
    for f in ctx.installed_config_files() {
        ks.push_str(&format!("mkdir -p {}\n", f.dir()));
        if f.mode & 0o004 != 0 {
            ks.push_str(&format!("chmod 0755 {}\n", f.dir()));
        }
    }
    ks.push_str("umask 077\n");
    for f in ctx.installed_config_files() {
        ks.push_str(&format!("base64 -d > {} <<'GFL_B64_EOF'\n", f.path));
        ks.push_str(&encode_b64_wrapped(&f.contents));
        ks.push_str("\nGFL_B64_EOF\n");
        ks.push_str(&format!("chmod {:o} {}\n", f.mode, f.path));
    }
    ks.push_str("umask 022\n");
    ks.push_str(&format!("{GFL_AGENT_PATH} apply --stage install || true\n"));
    ks.push_str(&format!(
        "{GFL_AGENT_PATH} apply --stage register-firstboot || true\n"
    ));
    ks.push_str("%end\n\n");

    ks.push_str("%post --nochroot --log=/tmp/goforlinux-ks-cache-umount.log\n");
    ks.push_str(&format!("{GFL_AGENT_PATH} cache-umount\n"));
    ks.push_str("%end\n");
    ks
}

fn push_cpio_newc(out: &mut Vec<u8>, ino: u32, mode: u32, nlink: u32, name: &str, data: &[u8]) {
    let namesize = name.len() + 1;
    let header = format!(
        "070701{ino:08X}{mode:08X}{uid:08X}{gid:08X}{nlink:08X}{mtime:08X}{filesize:08X}\
         {devmajor:08X}{devminor:08X}{rdevmajor:08X}{rdevminor:08X}{namesize:08X}{check:08X}",
        uid = 0u32,
        gid = 0u32,
        mtime = 1_700_000_000u32,
        filesize = data.len() as u32,
        devmajor = 0u32,
        devminor = 0u32,
        rdevmajor = 0u32,
        rdevminor = 0u32,
        namesize = namesize as u32,
        check = 0u32,
    );
    debug_assert_eq!(header.len(), 110);
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn gzip_compress(raw: &[u8]) -> Vec<u8> {
    let mut enc = GzEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::fast());
    enc.write_all(raw).expect("gzip write to Vec cannot fail");
    enc.finish().expect("gzip finish cannot fail")
}

/// Build a gzipped SVR4 `newc` cpio archive loaded as an extra initrd on Fedora Live USB /
/// Virtual UEFI disks (`initrd <iso_initrd> /gfl/live-overlay-{safe,wipe}.img`).
///
/// Places everything under `updates/` so upstream Dracut `90dmsquash-live`'s standard pre-pivot
/// hook `20-apply-live-updates.sh` merges them directly into `$NEWROOT` before PID 1 starts,
/// preserving symlinks (`/lib -> usr/lib`) with zero kernel args and zero `livesys-late` coupling:
/// - `updates/usr/share/anaconda/interactive-defaults.ks` (`0600`)
/// - `updates/usr/local/bin/gfl-agent` (`0755`)
/// - `updates/etc/systemd/system/gfl-live-boot.service` (`0644`)
/// - `updates/etc/systemd/system/multi-user.target.wants/gfl-live-boot.service` (symlink -> unit)
pub fn build_fedora_live_initrd_overlay(kickstart: &str) -> Vec<u8> {
    let mut cpio = Vec::with_capacity(
        kickstart.len() + GFL_AGENT_BIN.len() + GFL_LIVE_BOOT_SERVICE_UNIT.len() + 4096,
    );
    let dirs = [
        "updates",
        "updates/usr",
        "updates/usr/share",
        "updates/usr/share/anaconda",
        "updates/usr/local",
        "updates/usr/local/bin",
        "updates/etc",
        "updates/etc/systemd",
        "updates/etc/systemd/system",
        "updates/etc/systemd/system/multi-user.target.wants",
        "updates/etc/systemd/system-preset",
    ];
    for (idx, dir) in dirs.iter().enumerate() {
        push_cpio_newc(&mut cpio, (idx + 1) as u32, 0o040_755, 2, dir, &[]);
    }
    push_cpio_newc(
        &mut cpio,
        20,
        0o100_600,
        1,
        &format!("updates/{ANACONDA_LIVE_DEFAULTS_KS}"),
        kickstart.as_bytes(),
    );
    push_cpio_newc(
        &mut cpio,
        21,
        0o100_755,
        1,
        &format!("updates/{}", GFL_AGENT_PATH.trim_start_matches('/')),
        GFL_AGENT_BIN,
    );
    push_cpio_newc(
        &mut cpio,
        22,
        0o100_644,
        1,
        &format!("updates/{GFL_LIVE_BOOT_SERVICE_PATH}"),
        GFL_LIVE_BOOT_SERVICE_UNIT.as_bytes(),
    );
    push_cpio_newc(
        &mut cpio,
        23,
        0o120_777,
        1,
        &format!("updates/{GFL_LIVE_BOOT_WANTS_LINK}"),
        format!("/{GFL_LIVE_BOOT_SERVICE_PATH}").as_bytes(),
    );
    push_cpio_newc(
        &mut cpio,
        24,
        0o100_644,
        1,
        &format!("updates/{GFL_LIVE_BOOT_PRESET_PATH}"),
        GFL_LIVE_BOOT_PRESET_CONTENT.as_bytes(),
    );
    push_cpio_newc(&mut cpio, 0, 0, 1, "TRAILER!!!", &[]);
    while !cpio.len().is_multiple_of(512) {
        cpio.push(0);
    }
    gzip_compress(&cpio)
}

/// Build a gzipped SVR4 `newc` cpio `updates.img` used ONLY for Mode 4 (`vm_seed` on unmodified
/// official Fedora Live ISO): delivers `interactive-defaults.ks`, `gfl-agent`, and a 1-line
/// `livesys-session-late-extra` forwarding to `gfl-agent live-boot`.
pub fn build_fedora_live_vm_seed_updates_img(kickstart: &str) -> Vec<u8> {
    let mut cpio = Vec::with_capacity(kickstart.len() + GFL_AGENT_BIN.len() + 2048);
    let dirs = [
        "usr",
        "usr/share",
        "usr/share/anaconda",
        "usr/local",
        "usr/local/bin",
        "var",
        "var/lib",
        "var/lib/livesys",
    ];
    for (idx, dir) in dirs.iter().enumerate() {
        push_cpio_newc(&mut cpio, (idx + 1) as u32, 0o040_755, 2, dir, &[]);
    }
    push_cpio_newc(
        &mut cpio,
        10,
        0o100_600,
        1,
        ANACONDA_LIVE_DEFAULTS_KS,
        kickstart.as_bytes(),
    );
    push_cpio_newc(
        &mut cpio,
        11,
        0o100_755,
        1,
        GFL_AGENT_PATH.trim_start_matches('/'),
        GFL_AGENT_BIN,
    );
    push_cpio_newc(
        &mut cpio,
        12,
        0o100_755,
        1,
        FEDORA_LIVESYS_LATE_EXTRA_PATH,
        VM_SEED_LIVESYS_FORWARDER.as_bytes(),
    );
    push_cpio_newc(&mut cpio, 0, 0, 1, "TRAILER!!!", &[]);
    while !cpio.len().is_multiple_of(512) {
        cpio.push(0);
    }
    gzip_compress(&cpio)
}

/// Build a gzipped SVR4 `newc` cpio `updates.img` placing `kickstart` at
/// `/usr/share/anaconda/interactive-defaults.ks` AND our static `gfl-agent` binary at
/// `/usr/local/bin/gfl-agent` (used by `boot.iso` / Bazzite `80anaconda` installers).
pub fn build_anaconda_updates_img(kickstart: &str) -> Vec<u8> {
    let mut cpio = Vec::with_capacity(kickstart.len() + GFL_AGENT_BIN.len() + 2048);
    let dirs = [
        "usr",
        "usr/share",
        "usr/share/anaconda",
        "usr/local",
        "usr/local/bin",
    ];
    for (idx, dir) in dirs.iter().enumerate() {
        push_cpio_newc(&mut cpio, (idx + 1) as u32, 0o040_755, 2, dir, &[]);
    }
    push_cpio_newc(
        &mut cpio,
        10,
        0o100_600,
        1,
        ANACONDA_LIVE_DEFAULTS_KS,
        kickstart.as_bytes(),
    );
    push_cpio_newc(
        &mut cpio,
        11,
        0o100_755,
        1,
        GFL_AGENT_PATH.trim_start_matches('/'),
        GFL_AGENT_BIN,
    );
    push_cpio_newc(&mut cpio, 0, 0, 1, "TRAILER!!!", &[]);
    while !cpio.len().is_multiple_of(512) {
        cpio.push(0);
    }
    gzip_compress(&cpio)
}

fn push_tar_ustar_entry(out: &mut Vec<u8>, path: &str, mode: u32, typeflag: u8, data: &[u8]) {
    debug_assert!(path.len() <= 99, "tar entry path fits in 100-byte name");
    let mut hdr = [0u8; 512];
    hdr[..path.len()].copy_from_slice(path.as_bytes());
    hdr[100..107].copy_from_slice(format!("{mode:07o}").as_bytes());
    hdr[108..115].copy_from_slice(b"0000000");
    hdr[116..123].copy_from_slice(b"0000000");
    let size_val = if typeflag == b'5' { 0 } else { data.len() };
    hdr[124..135].copy_from_slice(format!("{size_val:011o}").as_bytes());
    hdr[136..147].copy_from_slice(format!("{:011o}", 1_700_000_000u64).as_bytes());
    hdr[148..156].fill(b' ');
    hdr[156] = typeflag;
    hdr[257..263].copy_from_slice(b"ustar\0");
    hdr[263..265].copy_from_slice(b"00");
    hdr[265..269].copy_from_slice(b"root");
    hdr[297..301].copy_from_slice(b"root");

    let chksum: u32 = hdr.iter().map(|&b| u32::from(b)).sum();
    hdr[148..154].copy_from_slice(format!("{chksum:06o}").as_bytes());
    hdr[154] = 0;
    hdr[155] = b' ';

    out.extend_from_slice(&hdr);
    if typeflag != b'5' && !data.is_empty() {
        out.extend_from_slice(data);
        let rem = data.len() % 512;
        if rem != 0 {
            out.resize(out.len() + (512 - rem), 0);
        }
    }
}

/// Build a usrmerge-safe `.tar.gz` archive for Ventoy's `injection` plugin delivering:
/// - `var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh`
/// - `usr/local/bin/gfl-agent`
/// - `etc/systemd/system/gfl-live-boot.service`
///
/// Never creates `lib/` or `usr/lib/dracut/hooks/`.
pub fn build_ventoy_live_bridge_targz() -> Vec<u8> {
    let mut tar = Vec::with_capacity(GFL_AGENT_BIN.len() + 8192);
    for dir in [
        "var/",
        "var/lib/",
        "var/lib/dracut/",
        "var/lib/dracut/hooks/",
        "var/lib/dracut/hooks/pre-pivot/",
        "usr/",
        "usr/local/",
        "usr/local/bin/",
        "etc/",
        "etc/systemd/",
        "etc/systemd/system/",
    ] {
        push_tar_ustar_entry(&mut tar, dir, 0o755, b'5', &[]);
    }
    push_tar_ustar_entry(
        &mut tar,
        "var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh",
        0o755,
        b'0',
        VENTOY_DRACUT_LIVE_HOOK.as_bytes(),
    );
    push_tar_ustar_entry(
        &mut tar,
        "usr/local/bin/gfl-agent",
        0o755,
        b'0',
        GFL_AGENT_BIN,
    );
    push_tar_ustar_entry(
        &mut tar,
        GFL_LIVE_BOOT_SERVICE_PATH,
        0o644,
        b'0',
        GFL_LIVE_BOOT_SERVICE_UNIT.as_bytes(),
    );
    tar.resize(tar.len() + 1024, 0);
    gzip_compress(&tar)
}

/// Ubuntu `casper` / `initramfs-tools` `init-bottom` hook executed right before `switch_root`
/// so Ventoy's injected `/usr/local/bin/gfl-agent` and `0700` `/var/lib/gfl-vp` staged payload
/// survive into the live Subiquity rootfs.
const UBUNTU_VENTOY_INIT_BOTTOM_HOOK: &str = "\
#!/bin/sh
PREREQ=\"\"
prereqs() { echo \"$PREREQ\"; }
case \"${1:-}\" in
  prereqs) prereqs; exit 0 ;;
esac
src=\"${GFL_VENTOY_SRC:-/usr/local/bin/gfl-agent}\"
vp_src=\"${GFL_VENTOY_VP_SRC:-/var/lib/gfl-vp}\"
target_root=\"${rootmnt:-/root}\"
if [ -x \"$src\" ] && [ -d \"$target_root\" ]; then
  mkdir -p \"$target_root/usr/local/bin\" 2>/dev/null || true
  cp -f \"$src\" \"$target_root/usr/local/bin/gfl-agent\" 2>/dev/null || true
  chmod 0755 \"$target_root/usr/local/bin/gfl-agent\" 2>/dev/null || true
fi
if [ -d \"$vp_src\" ] && [ -d \"$target_root\" ]; then
  umask 077
  mkdir -p \"$target_root/var/lib\" 2>/dev/null || true
  cp -rf \"$vp_src\" \"$target_root/var/lib/\" 2>/dev/null || true
  chmod 0700 \"$target_root/var/lib/gfl-vp\" 2>/dev/null || true
fi
exit 0
";

/// Dracut `pre-pivot` hook under canonical `var/lib/dracut/hooks/pre-pivot/` (never
/// `usr/lib/dracut/hooks/`) so Ubuntu Live stays symlink-safe if upstream adopts Dracut initrds.
const UBUNTU_VENTOY_DRACUT_HOOK: &str = "\
#!/bin/sh
src=\"${GFL_VENTOY_SRC:-/usr/local/bin/gfl-agent}\"
vp_src=\"${GFL_VENTOY_VP_SRC:-/var/lib/gfl-vp}\"
target_root=\"${NEWROOT:-/sysroot}\"
if [ -x \"$src\" ] && [ -d \"$target_root\" ]; then
  mkdir -p \"$target_root/usr/local/bin\" 2>/dev/null || true
  cp -f \"$src\" \"$target_root/usr/local/bin/gfl-agent\" 2>/dev/null || true
  chmod 0755 \"$target_root/usr/local/bin/gfl-agent\" 2>/dev/null || true
fi
if [ -d \"$vp_src\" ] && [ -d \"$target_root\" ]; then
  umask 077
  mkdir -p \"$target_root/var/lib\" 2>/dev/null || true
  cp -rf \"$vp_src\" \"$target_root/var/lib/\" 2>/dev/null || true
  chmod 0700 \"$target_root/var/lib/gfl-vp\" 2>/dev/null || true
fi
";

/// Ventoy `LiveInjection` hook registering `99-gfl-ventoy-agent` in Ubuntu `casper`'s `ORDER`.
const UBUNTU_VENTOY_LIVE_INJECTION_HOOK: &str = "\
#!/bin/sh
[ -d /ventoy/busybox ] && PATH=\"/ventoy/busybox:$PATH\"
for order in /scripts/casper-bottom/ORDER /scripts/init-bottom/ORDER; do
  if [ -f \"$order\" ] && [ -x /scripts/init-bottom/99-gfl-ventoy-agent ]; then
    if ! grep -q '99-gfl-ventoy-agent' \"$order\" 2>/dev/null; then
      printf '\\n/scripts/init-bottom/99-gfl-ventoy-agent \"$@\"\\n' >> \"$order\"
    fi
  fi
done
";

/// Build a compact usrmerge- & Dracut-symlink-safe Ventoy `injection` `.tar.gz` for Ubuntu Live
/// carrying `/usr/local/bin/gfl-agent`, boot hooks, AND the root-only (`0700`/`0600`) staged
/// config payload under `var/lib/gfl-vp/<digest>/` so zero secrets ever enter `user-data` YAML!
pub fn build_ventoy_ubuntu_payload_targz(
    digest: &str,
    manifest_json: &str,
    staged_files: &[(String, Vec<u8>)],
) -> Vec<u8> {
    let extra_bytes: usize = manifest_json.len()
        + staged_files
            .iter()
            .map(|(_, b)| b.len() + 512)
            .sum::<usize>();
    let mut tar = Vec::with_capacity(GFL_AGENT_BIN.len() + extra_bytes + 12288);
    for dir in [
        "var/",
        "var/lib/",
        "var/lib/dracut/",
        "var/lib/dracut/hooks/",
        "var/lib/dracut/hooks/pre-pivot/",
        "usr/",
        "usr/local/",
        "usr/local/bin/",
        "scripts/",
        "scripts/init-bottom/",
        "live_injection_7ed136ec_7a61_4b54_adc3_ae494d5106ea/",
    ] {
        push_tar_ustar_entry(&mut tar, dir, 0o755, b'5', &[]);
    }
    push_tar_ustar_entry(&mut tar, "var/lib/gfl-vp/", 0o700, b'5', &[]);
    let vp_dir = format!("var/lib/gfl-vp/{digest}/");
    push_tar_ustar_entry(&mut tar, &vp_dir, 0o700, b'5', &[]);
    push_tar_ustar_entry(
        &mut tar,
        &format!("{vp_dir}manifest.json"),
        0o600,
        b'0',
        manifest_json.as_bytes(),
    );
    for (staged_name, bytes) in staged_files {
        push_tar_ustar_entry(
            &mut tar,
            &format!("{vp_dir}{staged_name}"),
            0o600,
            b'0',
            bytes,
        );
    }
    push_tar_ustar_entry(
        &mut tar,
        "usr/local/bin/gfl-agent",
        0o755,
        b'0',
        GFL_AGENT_BIN,
    );
    push_tar_ustar_entry(
        &mut tar,
        "scripts/init-bottom/99-gfl-ventoy-agent",
        0o755,
        b'0',
        UBUNTU_VENTOY_INIT_BOTTOM_HOOK.as_bytes(),
    );
    push_tar_ustar_entry(
        &mut tar,
        "live_injection_7ed136ec_7a61_4b54_adc3_ae494d5106ea/hook.sh",
        0o755,
        b'0',
        UBUNTU_VENTOY_LIVE_INJECTION_HOOK.as_bytes(),
    );
    push_tar_ustar_entry(
        &mut tar,
        "var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-agent.sh",
        0o755,
        b'0',
        UBUNTU_VENTOY_DRACUT_HOOK.as_bytes(),
    );
    tar.resize(tar.len() + 1024, 0);
    gzip_compress(&tar)
}

impl DistroAdapter for FedoraAnacondaLiveAdapter {
    fn adapter_id(&self) -> &'static str {
        "fedora-anaconda-live-v1"
    }

    fn generate_with_pinned_hashes(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
        pinned_direct_shas: &BTreeMap<String, String>,
    ) -> Result<GeneratedPayload, AdapterError> {
        let ctx = ProvisionContext::build(intent, distro, catalog)?
            .with_pinned_direct_shas(pinned_direct_shas.clone());
        let wipe_enabled = intent.target.safety_mode == SafetyMode::FullWipeUnattended;
        if ctx.rpmfusion_mirrors.is_empty() {
            return Err(AdapterError::Render(format!(
                "{} has no RPM Fusion pool",
                distro.id
            )));
        }

        let safe_ks = render_kickstart(&ctx, false);
        let safe_overlay = build_fedora_live_initrd_overlay(&safe_ks);
        let mut overlay = vec![
            OverlayFile::text(KS_SAFE, safe_ks.clone()),
            OverlayFile::binary(LIVE_OVERLAY_SAFE, safe_overlay),
            OverlayFile::text("gfl/README.txt", ctx.medium_readme()),
            OverlayFile::text(
                "gfl/intent.redacted.json",
                serde_json::to_string_pretty(&intent.redacted()).unwrap_or_default(),
            ),
        ];
        let wipe_ks = wipe_enabled.then(|| render_kickstart(&ctx, true));
        if let Some(ref w) = wipe_ks {
            overlay.push(OverlayFile::text(KS_WIPE, w.clone()));
            overlay.push(OverlayFile::binary(
                LIVE_OVERLAY_WIPE,
                build_fedora_live_initrd_overlay(w),
            ));
        }

        // Safe and Full Wipe entries use GRUB native multi-initrd loading `/gfl/live-overlay-*.img`
        // (unpacked into `/updates` and applied to `$NEWROOT` before PID 1 by Dracut's
        // `20-apply-live-updates.sh`). Zero `inst.updates=`, zero `liveinst`, zero `livesys-late`!
        let mut entries = vec![BootEntry::with_extra_initrds(
            BootEntryKind::SafeInstall,
            format!(
                "GoForLinux: Safe Preconfigured Install of {} (Confirm Disk Only)",
                distro.name
            ),
            vec![],
            vec![format!("/{LIVE_OVERLAY_SAFE}")],
        )];
        if intent.target.include_live_entry {
            entries.push(BootEntry::standard(
                BootEntryKind::TryLive,
                format!("Try {} Live Desktop (No Changes to This PC)", distro.name),
                vec![],
            ));
        }
        if wipe_enabled {
            entries.push(BootEntry::with_extra_initrds(
                BootEntryKind::FullWipe,
                format!(
                    "GoForLinux: Full Unattended Install of {} (ERASES ENTIRE DISK)",
                    distro.name
                ),
                vec![],
                vec![format!("/{LIVE_OVERLAY_WIPE}")],
            ));
        }

        let boot_menu = BootMenu {
            grub_cfg_paths: vec!["EFI/BOOT/grub.cfg".into(), "boot/grub2/grub.cfg".into()],
            timeout_secs: 15,
            default_kernel: "/boot/x86_64/loader/linux".into(),
            default_initrd: "/boot/x86_64/loader/initrd".into(),
            default_base_args: vec![
                format!("root=live:CDLABEL={VOLUME_LABEL}"),
                "rd.live.image".into(),
                "quiet".into(),
                "rhgb".into(),
            ],
            default_post_args: vec![],
            uses_triple_dash: false,
            entries,
        };

        let vm_ks = wipe_ks.clone().unwrap_or_else(|| safe_ks.clone());
        let vm_updates = build_fedora_live_vm_seed_updates_img(&vm_ks);
        let vt_slug = ctx.ventoy_profile_slug();
        let safe_vt = format!("gfl/ventoy/{}--{vt_slug}-safe.ks", distro.id);
        let bridge_vt = format!("gfl/ventoy/{}-live-bridge.tar.gz", distro.id);
        let mut ventoy_files = vec![
            OverlayFile::text(safe_vt.clone(), safe_ks),
            OverlayFile::binary(bridge_vt.clone(), build_ventoy_live_bridge_targz()),
        ];
        let mut templates = vec![json!(format!("/{safe_vt}"))];
        if let Some(w) = wipe_ks {
            let wipe_vt = format!("gfl/ventoy/{}--{vt_slug}-full-wipe.ks", distro.id);
            ventoy_files.push(OverlayFile::text(wipe_vt.clone(), w));
            templates.push(json!(format!("/{wipe_vt}")));
        }
        let default_iso_path = format!("/{}", distro.iso.filename);
        let ventoy_json = serde_json::to_string_pretty(&json!({
            "auto_install": [{ "image": default_iso_path, "template": templates }],
            "injection": [{ "image": format!("/{}", distro.iso.filename), "archive": format!("/{bridge_vt}") }]
        }))
        .unwrap_or_default();

        Ok(GeneratedPayload {
            adapter_id: self.adapter_id().into(),
            distro_id: distro.id.clone(),
            volume_label: VOLUME_LABEL.into(),
            overlay_files: overlay,
            boot_menu,
            vm_seed_label: "OEMDRV".into(),
            vm_seed_files: vec![
                OverlayFile::text("ks.cfg", vm_ks),
                OverlayFile::binary("updates.img", vm_updates),
            ],
            vm_seed_kernel_args: vec![
                "systemd.mount-extra=LABEL=OEMDRV:/run/gfl-seed:iso9660:ro".into(),
                "inst.updates=file:///run/gfl-seed/updates.img".into(),
                "liveinst".into(),
            ],
            ventoy_json,
            ventoy_files,
        })
    }
}
