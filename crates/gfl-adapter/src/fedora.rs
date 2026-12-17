//! Fedora KDE Live adapter (Anaconda Kickstart + Live `inst.updates` & Ventoy Live bridge + `gfl-agent`).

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
pub const UPDATES_SAFE: &str = "gfl/updates-safe.img";
pub const UPDATES_WIPE: &str = "gfl/updates-wipe.img";

/// Kickstart target path loaded unconditionally by `anaconda --liveinst`.
pub const ANACONDA_LIVE_DEFAULTS_KS: &str = "usr/share/anaconda/interactive-defaults.ks";

/// Path of our Fedora Live unattended Anaconda runner script (invoked by
/// `goforlinux-autoinstall.service` when Full Wipe single-disk storage-guard approves).
pub const FEDORA_LIVE_AUTOINSTALL_PATH: &str = "usr/local/bin/gfl-live-autoinstall.sh";

/// Path of the upstream `livesys-late` extension hook sourced at the end of
/// `/usr/libexec/livesys/livesys-late` on Fedora Live spins.
pub const FEDORA_LIVESYS_LATE_EXTRA_PATH: &str = "var/lib/livesys/livesys-session-late-extra";

/// Unattended Fedora Live Anaconda runner launched via `goforlinux-autoinstall.service`.
///
/// Why we run `anaconda --text --noninteractive --kickstart=...` with `liveimg --url=file://...`
/// instead of `liveinst --kickstart=...`:
/// 1. Upstream Fedora 45 `/usr/sbin/liveinst` rejects `inst.ks=`/`ks=` on Live ISOs.
/// 2. Upstream `pyanaconda/startup_utils.py:find_kickstart()` explicitly refuses to set
///    `flags.automatedInstall = True` whenever `--liveinst` is passed, leaving `StorageSpoke`
///    with `partitioning = NONE` and failing `--noninteractive`.
/// 3. Passing `liveimg --url=file://<squashfs.img>` without `--liveinst` uses Anaconda's
///    official `LiveImagePayload` (`DownloadImageTask` skips copy for `file://`, mounts the
///    squashfs read-only, runs the exact same `InstallFromImageTask` rsync + bootloader/BLS
///    generation + `%post` + `reboot`) with `flags.automatedInstall = True`.
const FEDORA_LIVE_AUTOINSTALL_SCRIPT: &str = r#"#!/usr/bin/bash
set -uo pipefail
exec > >(tee -a /var/log/goforlinux-live-autoinstall.log) 2>&1
echo "[GoForLinux] Starting unattended Fedora Live installation..."

# Ensure display manager does not consume RAM or fight for TTY/polkit during unattended install.
systemctl stop display-manager.service 2>/dev/null || true

# Match /usr/sbin/liveinst environment preparation.
for m in raid0 raid1 raid5 raid6 raid456 raid10 dm-mod dm-zero dm-mirror dm-snapshot dm-multipath dm-round-robin vfat dm-crypt cbc sha256 lrw xts; do
  modprobe "$m" 2>/dev/null || true
done
if [ -x /usr/sbin/setenforce ]; then
  /usr/sbin/setenforce 0 2>/dev/null || true
fi

if [ -f /etc/system-release ]; then
  export ANACONDA_PRODUCTNAME
  ANACONDA_PRODUCTNAME=$(sed -r -e 's/ *release.*//' /etc/system-release)
  export ANACONDA_PRODUCTVERSION
  ANACONDA_PRODUCTVERSION=$(sed -r -e 's/^.* ([0-9\.]+).*$/\1/' /etc/system-release)
fi
export ANACONDA_ISFINAL="true"
export PATH="/usr/local/sbin:/usr/local/bin:/sbin:/usr/sbin:/bin:/usr/bin"

# Locate the live squashfs rootfs image on the booted medium (USB, Virtual USB, VM ISO, or Ventoy).
LIVE_IMG=""
for cand in \
  /run/initramfs/live/LiveOS/squashfs.img \
  /run/initramfs/live/LiveOS/rootfs.img \
  /run/initramfs/squashed.img \
  /run/initramfs/rootfs.img; do
  if [ -f "$cand" ]; then
    LIVE_IMG="$cand"
    break
  fi
done
if [ -z "$LIVE_IMG" ]; then
  echo "[GoForLinux] ERROR: Could not locate live squashfs image under /run/initramfs!"
  exit 1
fi
echo "[GoForLinux] Using live image payload: $LIVE_IMG"

SRC_KS="/usr/share/anaconda/interactive-defaults.ks"
AUTO_KS="/run/gfl-unattended.ks"
umask 077
{
  echo "liveimg --url=file://${LIVE_IMG}"
  sed -e 's/^graphical$/text/' "$SRC_KS"
} > "$AUTO_KS"
chmod 0600 "$AUTO_KS"
umask 022

anaconda-cleanup 2>/dev/null || true
udevadm settle --timeout=15 2>/dev/null || true

echo "[GoForLinux] Launching Anaconda TUI unattended installer..."
dbus-run-session -- /usr/sbin/anaconda --text --noninteractive --kickstart="$AUTO_KS"
rc=$?
echo "[GoForLinux] Anaconda exited with status $rc"
if [ "$rc" -eq 0 ]; then
  sync
  systemctl reboot
fi
exit "$rc"
"#;

/// Sourced by Fedora Live's `/usr/libexec/livesys/livesys-late` at boot across all 4 live
/// delivery paths (UEFI USB, Virtual USB, VM Seed `OEMDRV`, and Ventoy `injection`).
///
/// - When the injected Kickstart carries `# GFL_INSTALL_MODE=wipe` AND `gfl-agent storage-guard`
///   approves a single internal target disk, masks `display-manager.service` in `/run` and starts
///   `goforlinux-autoinstall.service` asynchronously so `livesys-late.service` finishes cleanly
///   without blocking `multi-user.target` or hitting service timeouts.
/// - Otherwise (Safe Mode OR Dual-Disk Guard fallback with 0 or >= 2 internal disks), leaves the
///   live desktop intact, installs a live-RAM-only polkit rule for `liveuser` -> `liveinst`, and
///   registers `/etc/xdg/autostart/goforlinux-liveinst.desktop` so Anaconda WebUI opens cleanly
///   in the desktop session and pauses for manual disk confirmation.
const FEDORA_LIVESYS_LATE_EXTRA: &str = r#"# GoForLinux Fedora Live session-late launcher (Modes 1, 3, 4, 5)
if [ ! -e /run/gfl-live-launcher.done ]; then
  : > /run/gfl-live-launcher.done
  _gfl_ks="/usr/share/anaconda/interactive-defaults.ks"
  _gfl_unattended=0
  if [ -r "$_gfl_ks" ] && grep -q '^# GFL_INSTALL_MODE=wipe' "$_gfl_ks" 2>/dev/null; then
    if [ -x /usr/local/bin/gfl-agent ]; then
      /usr/local/bin/gfl-agent storage-guard --mode fedora-kickstart --out-ks /tmp/gfl-storage-probe.ks >/dev/null 2>&1 || true
      if grep -q '^autopart' /tmp/gfl-storage-probe.ks 2>/dev/null; then
        _gfl_unattended=1
      fi
    fi
  fi

  if [ "$_gfl_unattended" = "1" ]; then
    echo "[GoForLinux] Full Wipe single-disk approved; starting unattended Fedora Live installation." > /dev/console 2>/dev/null || true
    mkdir -p /run/systemd/system
    ln -snf /dev/null /run/systemd/system/display-manager.service
    cat >/run/systemd/system/goforlinux-autoinstall.service <<'GFL_UNIT_EOF'
[Unit]
Description=GoForLinux Unattended Fedora Live Installation
After=multi-user.target dbus-broker.service udisks2.service NetworkManager.service
Wants=dbus-broker.service udisks2.service
Conflicts=display-manager.service

[Service]
Type=oneshot
TimeoutStartSec=0
StandardOutput=journal+console
StandardError=journal+console
ExecStart=/usr/local/bin/gfl-live-autoinstall.sh
GFL_UNIT_EOF
    systemctl daemon-reload 2>/dev/null || true
    systemctl start --no-block goforlinux-autoinstall.service 2>/dev/null || true
  else
    echo "[GoForLinux] Safe Mode / Dual-Disk Guard active; launching interactive Anaconda WebUI on desktop." > /dev/console 2>/dev/null || true
    mkdir -p /etc/polkit-1/rules.d /etc/xdg/autostart
    cat >/etc/polkit-1/rules.d/49-gfl-liveinst.rules <<'GFL_PK_EOF'
polkit.addRule(function(action, subject) {
  if (action.id == "org.fedoraproject.pkexec.liveinst" && subject.user == "liveuser") {
    return polkit.Result.YES;
  }
});
GFL_PK_EOF
    chmod 0644 /etc/polkit-1/rules.d/49-gfl-liveinst.rules
    cat >/etc/xdg/autostart/goforlinux-liveinst.desktop <<'GFL_DESK_EOF'
[Desktop Entry]
Type=Application
Name=GoForLinux Preconfigured Installer
Exec=/usr/bin/liveinst
Terminal=false
X-GNOME-Autostart-enabled=true
X-KDE-autostart-after=panel
GFL_DESK_EOF
    chmod 0644 /etc/xdg/autostart/goforlinux-liveinst.desktop
  fi
fi
"#;

/// Dracut `pre-pivot` hook unpacked by Ventoy's `injection` plugin under
/// `var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh` (the canonical Dracut hook directory on
/// both Fedora 45 Dracut 111+ and Bazzite, without ever creating `usr/lib/dracut/hooks/` which is
/// a symlink to `../../../var/lib/dracut/hooks` on Bazzite).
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
    if [ -x /usr/local/bin/gfl-live-autoinstall.sh ]; then
      mkdir -p /sysroot/usr/local/bin 2>/dev/null || true
      cp -f /usr/local/bin/gfl-live-autoinstall.sh /sysroot/usr/local/bin/gfl-live-autoinstall.sh 2>/dev/null || true
      chmod 0755 /sysroot/usr/local/bin/gfl-live-autoinstall.sh 2>/dev/null || true
    fi
    if [ -f /var/lib/livesys/livesys-session-late-extra ]; then
      mkdir -p /sysroot/var/lib/livesys 2>/dev/null || true
      cp -f /var/lib/livesys/livesys-session-late-extra /sysroot/var/lib/livesys/livesys-session-late-extra 2>/dev/null || true
      chmod 0755 /sysroot/var/lib/livesys/livesys-session-late-extra 2>/dev/null || true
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

/// Thin `%pre` storage-guard invocation calling our static `gfl-agent` binary.
pub(crate) fn render_single_disk_wipe_guard_ks() -> &'static str {
    r##"if [ -x /usr/local/bin/gfl-agent ]; then
  /usr/local/bin/gfl-agent storage-guard --mode fedora-kickstart --out-ks "$out_storage"
else
  echo "# gfl-agent unavailable: falling back to interactive Installation Destination spoke" >"$out_storage"
fi
"##
}

fn render_pre_script(wipe: bool) -> String {
    let mut pre = String::from(
        r##"set -eu
ks_tmp="${GFL_KS_TMP_DIR:-/tmp}"
rootfsbase="${GFL_ROOTFSBASE:-/run/rootfsbase}"
orig_ks="${GFL_ORIG_KS:-/usr/share/anaconda/gfl-orig-interactive-defaults.ks}"
upstream_ks=""
for cand in "$orig_ks" "$rootfsbase/usr/share/anaconda/gfl-orig-interactive-defaults.ks" "$rootfsbase/usr/share/anaconda/interactive-defaults.ks"; do
  if [ -r "$cand" ] && [ -s "$cand" ] && ! grep -q 'Generated by GoForLinux' "$cand" 2>/dev/null; then
    upstream_ks="$cand"
    break
  fi
done
out_upstream="$ks_tmp/gfl-upstream-defaults.ks"
out_storage="$ks_tmp/gfl-storage.ks"
pct=$(printf '\045')
mkdir -p "$ks_tmp"
: >"$out_upstream"
if [ -n "$upstream_ks" ] && [ -r "$upstream_ks" ]; then
  section_mode=0
  skip_cont=0
  while IFS= read -r line || [ -n "$line" ]; do
    trimmed="${line#"${line%%[![:space:]]*}"}"
    if [ "$section_mode" != 0 ]; then
      if [ "$section_mode" = keep ]; then
        printf "${pct}s\n" "$line" >>"$out_upstream"
      fi
      case "$trimmed" in
        "${pct}end"|"${pct}end"[[:space:]]*)
          section_mode=0
          ;;
      esac
      continue
    fi
    if [ "$skip_cont" = 1 ]; then
      case "$line" in
        *\\) skip_cont=1 ;;
        *) skip_cont=0 ;;
      esac
      continue
    fi
    if [ -z "$trimmed" ]; then
      printf '\n' >>"$out_upstream"
      continue
    fi
    case "$trimmed" in
      '#'*)
        printf "${pct}s\n" "$line" >>"$out_upstream"
        continue
        ;;
      "${pct}include"*|"${pct}ksappend"*)
        printf "${pct}s\n" "$line" >>"$out_upstream"
        continue
        ;;
      "${pct}anaconda"*|"${pct}addon"*)
        section_mode=keep
        printf "${pct}s\n" "$line" >>"$out_upstream"
        continue
        ;;
      "${pct}packages"*|"${pct}pre"*|"${pct}post"*|"${pct}onerror"*|"${pct}traceback"*)
        section_mode=skip
        continue
        ;;
    esac
    cmd="${trimmed%%[[:space:]]*}"
    cmd="${cmd%\\}"
    case "$cmd" in
      graphical|text|cmdline|lang|keyboard|timezone|rootpw|user|network|firstboot|reboot|poweroff|halt|shutdown|zerombr|clearpart|autopart|ignoredisk|part|reqpart|bootloader|volgroup|logvol|btrfs|raid|mount|nvdimm)
        case "$line" in
          *\\) skip_cont=1 ;;
        esac
        continue
        ;;
    esac
    printf "${pct}s\n" "$line" >>"$out_upstream"
  done <"$upstream_ks"
fi
"##,
    );

    if wipe {
        pre.push_str(render_single_disk_wipe_guard_ks());
    } else {
        pre.push_str("echo '# Safe interactive storage mode' >\"$out_storage\"\n");
    }

    pre
}

/// Anaconda `%post --nochroot` helper that:
/// 1. Installs `/usr/local/bin/gfl-agent` from the live/updates.img environment into `$sysroot/usr/local/bin/gfl-agent`.
/// 2. Exposes `LABEL=GFLCACHE` (or `/gfl/cache` on the live/Ventoy medium) at `<sysroot>/run/gfl-offline-cache` (`ro,nosuid,nodev,noexec`).
pub(crate) fn render_offline_cache_nochroot_mount() -> &'static str {
    r#"sysroot="${ANA_INSTALL_PATH:-/mnt/sysroot}"
[ -d "$sysroot" ] || sysroot="/mnt/sysimage"
if [ -f /usr/local/bin/gfl-agent ]; then
  mkdir -p "$sysroot/usr/local/bin"
  cp -f /usr/local/bin/gfl-agent "$sysroot/usr/local/bin/gfl-agent"
  chmod 0755 "$sysroot/usr/local/bin/gfl-agent"
fi
target_mp="$sysroot/run/gfl-offline-cache"
mkdir -p "$target_mp" 2>/dev/null || true
mounted=0
if [ -e /dev/disk/by-label/GFLCACHE ]; then
  mount -o ro,nosuid,nodev,noexec /dev/disk/by-label/GFLCACHE "$target_mp" 2>/dev/null && mounted=1 || true
fi
if [ "$mounted" = 0 ] && command -v blkid >/dev/null 2>&1; then
  cdev=$(blkid -L GFLCACHE 2>/dev/null || true)
  if [ -n "$cdev" ] && [ -b "$cdev" ]; then
    mount -o ro,nosuid,nodev,noexec "$cdev" "$target_mp" 2>/dev/null && mounted=1 || true
  fi
fi
if [ "$mounted" = 0 ]; then
  for d in /run/initramfs/live/gfl/cache /run/install/repo/gfl/cache /run/install/source/gfl/cache /isodevice/gfl/cache; do
    if [ -d "$d" ]; then
      if mount --bind "$d" "$target_mp" 2>/dev/null; then
        mount -o remount,bind,ro,nosuid,nodev,noexec "$target_mp" 2>/dev/null || true
        mounted=1
        break
      fi
    fi
  done
fi
"#
}

pub(crate) fn render_offline_cache_nochroot_umount() -> &'static str {
    r#"sysroot="${ANA_INSTALL_PATH:-/mnt/sysroot}"
[ -d "$sysroot" ] || sysroot="/mnt/sysimage"
umount "$sysroot/run/gfl-offline-cache" 2>/dev/null || true
rmdir "$sysroot/run/gfl-offline-cache" 2>/dev/null || true
"#
}

/// Render a Kickstart file (config files embedded cleanly; static `gfl-agent` binary delivered
/// via `updates.img` / Ventoy `live-bridge.tar.gz` and copied in `%post --nochroot`).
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
    ks.push_str(&render_pre_script(wipe));
    ks.push_str("%end\n\n");

    ks.push_str("%post --nochroot --log=/tmp/goforlinux-ks-cache-mount.log\n");
    ks.push_str(render_offline_cache_nochroot_mount());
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
    // Unattended TUI installs (`anaconda --text`) default the target OS to `multi-user.target`;
    // explicitly restore `graphical.target` and skip KDE's onboarding `plasma-setup` wizard since
    // GoForLinux has already provisioned user, locale, keyboard, timezone, and desktop settings.
    ks.push_str(
        "systemctl set-default graphical.target 2>/dev/null || ln -snf /usr/lib/systemd/system/graphical.target /etc/systemd/system/default.target\n",
    );
    ks.push_str(
        "if [ -x /usr/bin/plasma-setup ] || [ -f /etc/plasmalogin.conf ]; then touch /etc/plasma-setup-done 2>/dev/null || true; fi\n",
    );
    ks.push_str(
        "if [ -x /usr/sbin/restorecon ]; then /usr/sbin/restorecon -RF /usr/local/bin/gfl-agent /usr/local/lib/goforlinux /var/lib/goforlinux /etc/systemd/system /etc/NetworkManager/system-connections /etc/plasmalogin.conf.d 2>/dev/null || true; fi\n",
    );
    ks.push_str("%end\n\n");
    ks.push_str("%post --nochroot --log=/tmp/goforlinux-ks-cache-umount.log\n");
    ks.push_str(render_offline_cache_nochroot_umount());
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

/// Build a gzipped SVR4 `newc` cpio `updates.img` for Fedora Live spins placing:
/// - `/usr/share/anaconda/interactive-defaults.ks` (`0600`)
/// - `/usr/local/bin/gfl-agent` (`0755`)
/// - `/usr/local/bin/gfl-live-autoinstall.sh` (`0755`)
/// - `/var/lib/livesys/livesys-session-late-extra` (`0755`)
pub fn build_fedora_live_updates_img(kickstart: &str) -> Vec<u8> {
    let mut cpio = Vec::with_capacity(
        kickstart.len()
            + GFL_AGENT_BIN.len()
            + FEDORA_LIVE_AUTOINSTALL_SCRIPT.len()
            + FEDORA_LIVESYS_LATE_EXTRA.len()
            + 4096,
    );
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
        FEDORA_LIVE_AUTOINSTALL_PATH,
        FEDORA_LIVE_AUTOINSTALL_SCRIPT.as_bytes(),
    );
    push_cpio_newc(
        &mut cpio,
        13,
        0o100_755,
        1,
        FEDORA_LIVESYS_LATE_EXTRA_PATH,
        FEDORA_LIVESYS_LATE_EXTRA.as_bytes(),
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

/// Build a usrmerge-safe `.tar.gz` archive for Ventoy's `injection` plugin so Fedora Live /
/// Bazzite ISOs unpack `var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh`,
/// `usr/local/bin/gfl-agent`, `usr/local/bin/gfl-live-autoinstall.sh`, and
/// `var/lib/livesys/livesys-session-late-extra` without EVER clobbering Fedora's `/lib -> usr/lib`
/// or Bazzite's `usr/lib/dracut/hooks -> ../../../var/lib/dracut/hooks` symlinks!
pub fn build_ventoy_live_bridge_targz() -> Vec<u8> {
    let mut tar = Vec::with_capacity(GFL_AGENT_BIN.len() + 16384);
    for dir in [
        "var/",
        "var/lib/",
        "var/lib/dracut/",
        "var/lib/dracut/hooks/",
        "var/lib/dracut/hooks/pre-pivot/",
        "var/lib/livesys/",
        "usr/",
        "usr/local/",
        "usr/local/bin/",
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
        FEDORA_LIVE_AUTOINSTALL_PATH,
        0o755,
        b'0',
        FEDORA_LIVE_AUTOINSTALL_SCRIPT.as_bytes(),
    );
    push_tar_ustar_entry(
        &mut tar,
        FEDORA_LIVESYS_LATE_EXTRA_PATH,
        0o755,
        b'0',
        FEDORA_LIVESYS_LATE_EXTRA.as_bytes(),
    );
    tar.resize(tar.len() + 1024, 0);
    gzip_compress(&tar)
}

/// Ubuntu `initramfs-tools` `init-bottom` hook executed right before `switch_root` / `run-init`
/// so Ventoy's injected `/usr/local/bin/gfl-agent` is copied into `${rootmnt}/usr/local/bin/gfl-agent`
/// and survives the pivot into the live Subiquity rootfs.
const UBUNTU_VENTOY_INIT_BOTTOM_HOOK: &str = "\
#!/bin/sh
PREREQ=\"\"
prereqs() { echo \"$PREREQ\"; }
case \"${1:-}\" in
  prereqs) prereqs; exit 0 ;;
esac
src=\"${GFL_VENTOY_SRC:-/usr/local/bin/gfl-agent}\"
target_root=\"${rootmnt:-/root}\"
if [ -x \"$src\" ] && [ -d \"$target_root\" ]; then
  mkdir -p \"$target_root/usr/local/bin\" 2>/dev/null || true
  cp -f \"$src\" \"$target_root/usr/local/bin/gfl-agent\" 2>/dev/null || true
  chmod 0755 \"$target_root/usr/local/bin/gfl-agent\" 2>/dev/null || true
fi
exit 0
";

/// Ubuntu 26.04+ Dracut `pre-pivot` hook mirroring [`UBUNTU_VENTOY_INIT_BOTTOM_HOOK`] so Ventoy's
/// injected `/usr/local/bin/gfl-agent` survives `switch_root` on BOTH `initramfs-tools` and Dracut!
const UBUNTU_VENTOY_DRACUT_HOOK: &str = "\
#!/bin/sh
src=\"${GFL_VENTOY_SRC:-/usr/local/bin/gfl-agent}\"
target_root=\"${NEWROOT:-/sysroot}\"
if [ -x \"$src\" ] && [ -d \"$target_root\" ]; then
  mkdir -p \"$target_root/usr/local/bin\" 2>/dev/null || true
  cp -f \"$src\" \"$target_root/usr/local/bin/gfl-agent\" 2>/dev/null || true
  chmod 0755 \"$target_root/usr/local/bin/gfl-agent\" 2>/dev/null || true
fi
";

/// Ventoy `LiveInjection` hook executed by `ventoy_chain.sh` Step 3 right after unpacking both the
/// distro initramfs and our injection archive, and right before `exec /init`.
///
/// Ubuntu `initramfs-tools` (`run_scripts` in `/scripts/functions`) sources `/scripts/init-bottom/ORDER`
/// and `/scripts/casper-bottom/ORDER` directly rather than globbing those directories, so dropping a
/// file under `scripts/init-bottom/` alone is never invoked unless registered in `ORDER`.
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

/// Build a compact usrmerge-safe Ventoy `injection` `.tar.gz` delivering `/usr/local/bin/gfl-agent`,
/// `scripts/init-bottom/99-gfl-ventoy-agent` (`initramfs-tools`), Ventoy's `LiveInjection` hook
/// registering it into Ubuntu's `casper-bottom/ORDER` and `init-bottom/ORDER`, AND
/// `usr/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-agent.sh` (Dracut) so Ubuntu Live survives
/// `switch_root` regardless of initramfs generator.
pub fn build_ventoy_agent_only_targz() -> Vec<u8> {
    let mut tar = Vec::with_capacity(GFL_AGENT_BIN.len() + 8192);
    for dir in [
        "usr/",
        "usr/lib/",
        "usr/lib/dracut/",
        "usr/lib/dracut/hooks/",
        "usr/lib/dracut/hooks/pre-pivot/",
        "usr/local/",
        "usr/local/bin/",
        "scripts/",
        "scripts/init-bottom/",
        "live_injection_7ed136ec_7a61_4b54_adc3_ae494d5106ea/",
    ] {
        push_tar_ustar_entry(&mut tar, dir, 0o755, b'5', &[]);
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
        "usr/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-agent.sh",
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
        let safe_updates = build_fedora_live_updates_img(&safe_ks);
        let mut overlay = vec![
            OverlayFile::text(KS_SAFE, safe_ks.clone()),
            OverlayFile::binary(UPDATES_SAFE, safe_updates.clone()),
            OverlayFile::text("gfl/README.txt", ctx.medium_readme()),
            OverlayFile::text(
                "gfl/intent.redacted.json",
                serde_json::to_string_pretty(&intent.redacted()).unwrap_or_default(),
            ),
        ];
        let wipe_ks = wipe_enabled.then(|| render_kickstart(&ctx, true));
        let wipe_updates = wipe_ks.as_deref().map(build_fedora_live_updates_img);
        if let (Some(w), Some(wu)) = (&wipe_ks, &wipe_updates) {
            overlay.push(OverlayFile::text(KS_WIPE, w.clone()));
            overlay.push(OverlayFile::binary(UPDATES_WIPE, wu.clone()));
        }

        // Both Safe and Full Wipe entries pass `inst.updates=file:///... liveinst` WITHOUT
        // `inst.ks=` on `/proc/cmdline`:
        // 1. `/usr/libexec/livesys/livesys-late` invokes `/usr/sbin/liveinst`, which fetches and
        //    unpacks `updates-*.img` directly into `/` (installing `interactive-defaults.ks`,
        //    `gfl-agent`, `gfl-live-autoinstall.sh`, and `/var/lib/livesys/livesys-session-late-extra`).
        // 2. `livesys-late` then sources `/var/lib/livesys/livesys-session-late-extra`, which
        //    inspects `# GFL_INSTALL_MODE=wipe` + `gfl-agent storage-guard` to either launch
        //    unattended `anaconda --text --noninteractive` with `liveimg` OR open Anaconda WebUI
        //    cleanly on the live desktop without any "Kickstart is not supported" warning popup.
        let safe_args = vec![
            format!("inst.updates=file:///run/initramfs/live/{UPDATES_SAFE}"),
            "liveinst".to_string(),
        ];
        let wipe_args = vec![
            format!("inst.updates=file:///run/initramfs/live/{UPDATES_WIPE}"),
            "liveinst".to_string(),
        ];
        let mut entries = vec![BootEntry::standard(
            BootEntryKind::SafeInstall,
            format!(
                "GoForLinux: Safe Preconfigured Install of {} (Confirm Disk Only)",
                distro.name
            ),
            safe_args,
        )];
        if intent.target.include_live_entry {
            entries.push(BootEntry::standard(
                BootEntryKind::TryLive,
                format!("Try {} Live Desktop (No Changes to This PC)", distro.name),
                vec![],
            ));
        }
        if wipe_enabled {
            entries.push(BootEntry::standard(
                BootEntryKind::FullWipe,
                format!(
                    "GoForLinux: Full Unattended Install of {} (ERASES ENTIRE DISK)",
                    distro.name
                ),
                wipe_args,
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
        let vm_updates = wipe_updates.unwrap_or(safe_updates);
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
